#!/usr/bin/env python3
"""Export VoxCPM2's flow head (the velocity estimator) to a LiteRT graph.

    voxcpm_flow_export.py MODEL.gguf OUT.tflite [--rows 1 4] [--fp16] [--check TRACE.f32]

MODEL.gguf is a VoxCPM2 model file with unquantized flow weights (an f16 or f32 conversion); a file whose flow
weights are quantized is refused, because the graph would then carry the quantizer's rounding as if it were the
model. OUT.tflite gets two signatures for each row count in --rows (the engine draws one chunk, or four together),
all over one set of weights. Each is one evaluation of the flow head for R rows:

    r<R>g  x, previous, steer, time  ->  steered, unsteered   (guidance: 2 R sequences in one pass)
    r<R>   x, previous, steer, time  ->  steered              (guidance 1: R sequences)

`x` holds each row's noisy patch and `previous` the patch before it (R x 4 x 64: frame by frame, each frame its
channels), `steer` each row's steering (R x 2 x 1024) and `time` the sinusoidal embedding of the solver's time
(1 x 1024, one time for every row), which the caller computes as the engine's `solver::time_embedding` does. The
velocities are R x 4 x 64. A row's unsteered sequence is its steered one with the steering set to zero, as the
model's own guidance has it. Rows do not see each other, so a pass with fewer live rows than R is padded with any
values. The solver's steps and the guidance arithmetic stay with the caller.

--fp16 stores the weights as 16-bit floats. --check runs the module in PyTorch on a trace the engine wrote
(`voxcpm_flow_trace`, in crates/ggtts-voxcpm/examples) and prints the largest difference from the engine's answers.

Needs torch, the `gguf` package and litert-torch 0.9.1. Nothing it writes is committed.
"""
import argparse
import hashlib
import math
import os
import sys

import numpy as np
import torch
from torch import nn

RECORD = (("x", 256), ("previous", 256), ("steer", 2048), ("t", 1), ("steered", 256), ("unsteered", 256),
          ("alone", 256))


def sha256(path):
    digest = hashlib.sha256()
    with open(path, "rb") as source:
        for block in iter(lambda: source.read(1 << 20), b""):
            digest.update(block)
    return digest.hexdigest()


def read_trace(path):
    """The records of a `voxcpm_flow_trace` file, each a dict of float32 arrays."""
    width = sum(n for _, n in RECORD)
    data = np.fromfile(path, dtype="<f4")
    if data.size == 0 or data.size % width:
        raise SystemExit(f"{path}: {data.size} values is not a whole number of {width}-value records")
    out = []
    for row in data.reshape(-1, width):
        record, at = {}, 0
        for name, n in RECORD:
            record[name] = row[at:at + n]
            at += n
        out.append(record)
    return out


def time_embedding(t, dim):
    """The sinusoidal embedding of a time, as the engine's `solver::time_embedding`: sines, then cosines."""
    half = dim // 2
    rate = np.float32(-(math.log(10000.0) / (max(half, 2) - 1)))
    angle = np.float32(1000.0) * np.float32(t) * np.exp(np.arange(half, dtype=np.float32) * rate)
    return np.concatenate([np.sin(angle), np.cos(angle)]).astype(np.float32)


def read_model(path):
    """The flow head's tensors (as float32 torch tensors, in PyTorch's layout) and the keys it needs."""
    import gguf

    reader = gguf.GGUFReader(path)
    key = lambda name: reader.fields[name].contents()
    if key("voxcpm_architecture") != "voxcpm2":
        raise SystemExit(f"{path}: architecture {key('voxcpm_architecture')}, not voxcpm2")
    tensors = {}
    for t in reader.tensors:
        if not t.name.startswith("locdit."):
            continue
        if t.tensor_type.name not in ("F32", "F16"):
            raise SystemExit(f"{path}: {t.name} is {t.tensor_type.name}; export from an f16 or f32 model file")
        tensors[t.name[len("locdit."):]] = torch.from_numpy(np.array(t.data, dtype=np.float32))
    config = {
        "hidden": int(key("voxcpm_dit_config_hidden_dim")),
        "layers": int(key("voxcpm_dit_config_num_layers")),
        "heads": int(key("voxcpm_dit_config_num_heads")),
        "head_dim": int(key("voxcpm_dit_config_kv_channels")),
        "kv_heads": int(key("voxcpm_lm_config_num_key_value_heads")),
        "eps": float(key("voxcpm_lm_config_rms_norm_eps")),
        "theta": float(key("voxcpm_lm_config_rope_theta")),
        "factors": [float(v) for v in key("voxcpm_lm_config_rope_scaling_short_factor")],
        "max_positions": int(key("voxcpm_lm_config_max_position_embeddings")),
        "original_positions": int(key("voxcpm_lm_config_rope_scaling_original_max_position_embeddings")),
        "feat": int(key("voxcpm_feat_dim")),
        "patch": int(key("voxcpm_patch_size")),
    }
    return tensors, config


class FlowHead(nn.Module):
    """One evaluation of the flow head for some rows: the engine's `Model::velocity`, as plain operations."""

    def __init__(self, tensors, config, both):
        super().__init__()
        c = config
        self.both, self.eps = both, c["eps"]
        self.heads, self.kv_heads, self.head_dim = c["heads"], c["kv_heads"], c["head_dim"]
        self.patch, self.steer_tokens = c["patch"], 2
        for name, value in tensors.items():
            self.register_buffer("w_" + name.replace(".", "_"), value)
        self.layers = c["layers"]
        # The second time embedding is of a difference the released models always leave at zero: a constant.
        zero = torch.from_numpy(time_embedding(0.0, c["hidden"]))[None]
        self.register_buffer("delta", self.mlp("delta_time_mlp", zero))
        n = self.steer_tokens + 1 + 2 * self.patch
        pairs = c["head_dim"] // 2
        if len(c["factors"]) != pairs:
            raise SystemExit(f"{len(c['factors'])} rotary factors for a head of {c['head_dim']}")
        o = c["original_positions"]
        scale = 1.0 if o in (0, 1) else math.sqrt(1.0 + math.log(c["max_positions"] / o) / math.log(o))
        inv = torch.tensor([1.0 / c["theta"] ** (2 * i / c["head_dim"]) for i in range(pairs)])
        angle = torch.arange(n, dtype=torch.float32)[:, None] / torch.tensor(c["factors"])[None] * inv[None]
        angle = torch.cat([angle, angle], dim=-1)
        self.register_buffer("cos", (angle.cos() * scale)[None, None])
        self.register_buffer("sin", (angle.sin() * scale)[None, None])

    def w(self, name):
        return getattr(self, "w_" + name.replace(".", "_"))

    def linear(self, name, x):
        return x @ self.w(name + ".weight").T + self.w(name + ".bias")

    def mlp(self, name, x):
        return self.linear(name + ".linear_2", nn.functional.silu(self.linear(name + ".linear_1", x)))

    def norm(self, x, name):
        return x * torch.rsqrt(x.pow(2).mean(dim=-1, keepdim=True) + self.eps) * self.w(name + ".weight")

    def rotate(self, x):
        half = self.head_dim // 2
        turned = torch.cat([-x[..., half:], x[..., :half]], dim=-1)
        return x * self.cos + turned * self.sin

    def forward(self, x, previous, steer, time):
        rows = x.shape[0]
        time = (self.mlp("time_mlp", time) + self.delta)[:, None].expand(rows, 1, -1)
        tail = torch.cat([self.linear("cond_proj", previous), self.linear("in_proj", x)], dim=1)
        seq = torch.cat([steer, time, tail], dim=1)
        if self.both:
            seq = torch.cat([seq, torch.cat([torch.zeros_like(steer), time, tail], dim=1)], dim=0)
        s, n, _ = seq.shape
        groups = self.heads // self.kv_heads
        for i in range(self.layers):
            p = f"blk.{i}."
            h = self.norm(seq, p + "attn_norm")
            q = (h @ self.w(p + "attn_q.weight").T).reshape(s, n, self.heads, self.head_dim).transpose(1, 2)
            k = (h @ self.w(p + "attn_k.weight").T).reshape(s, n, self.kv_heads, self.head_dim).transpose(1, 2)
            v = (h @ self.w(p + "attn_v.weight").T).reshape(s, n, self.kv_heads, self.head_dim).transpose(1, 2)
            q, k = self.rotate(q), self.rotate(k)
            # A query head reads the key-value head it shares: head h reads h // groups.
            k = k[:, :, None].expand(s, self.kv_heads, groups, n, self.head_dim).reshape(s, self.heads, n, -1)
            v = v[:, :, None].expand(s, self.kv_heads, groups, n, self.head_dim).reshape(s, self.heads, n, -1)
            att = torch.softmax(q @ k.transpose(-1, -2) / math.sqrt(self.head_dim), dim=-1) @ v
            att = att.transpose(1, 2).reshape(s, n, self.heads * self.head_dim)
            seq = seq + att @ self.w(p + "attn_output.weight").T
            h = self.norm(seq, p + "ffn_norm")
            gate = nn.functional.silu(h @ self.w(p + "ffn_gate.weight").T)
            seq = seq + (gate * (h @ self.w(p + "ffn_up.weight").T)) @ self.w(p + "ffn_down.weight").T
        out = self.linear("out_proj", self.norm(seq, "output_norm")[:, n - self.patch:])
        if self.both:
            return out[:rows], out[rows:]
        return out


def inputs_of(record, config):
    """A trace record's inputs as the graph takes them."""
    shape = (1, config["patch"], config["feat"])
    return (
        torch.from_numpy(record["x"].reshape(shape).copy()),
        torch.from_numpy(record["previous"].reshape(shape).copy()),
        torch.from_numpy(record["steer"].reshape(1, 2, config["hidden"]).copy()),
        torch.from_numpy(time_embedding(record["t"][0], config["hidden"]))[None],
    )


def check(pair, single, config, trace, limit=40):
    """The largest difference of the modules from the engine's answers over a trace's first `limit` calls."""
    worst = {"steered": 0.0, "unsteered": 0.0, "alone": 0.0}
    peak = 0.0
    with torch.inference_mode():
        for record in trace[:limit]:
            args = inputs_of(record, config)
            steered, unsteered = pair(*args)
            alone = single(*args)
            for name, got in (("steered", steered), ("unsteered", unsteered), ("alone", alone)):
                worst[name] = max(worst[name], float(np.abs(got.numpy().ravel() - record[name]).max()))
            peak = max(peak, float(np.abs(record["steered"]).max()))
    return worst, peak


def main():
    parser = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    parser.add_argument("model")
    parser.add_argument("out")
    parser.add_argument("--rows", type=int, nargs="+", default=[1, 4], help="the row counts to export")
    parser.add_argument("--fp16", action="store_true", help="store the weights as 16-bit floats")
    parser.add_argument("--check", metavar="TRACE.f32", help="compare with the engine's answers, in PyTorch")
    args = parser.parse_args()
    if any(r < 1 for r in args.rows) or len(set(args.rows)) != len(args.rows):
        parser.error("row counts must be positive and distinct")
    torch.set_num_threads(4)
    tensors, config = read_model(args.model)
    pair, single = FlowHead(tensors, config, True).eval(), FlowHead(tensors, config, False).eval()
    print("FLOW_TENSORS", len(tensors), "VALUES", sum(t.numel() for t in tensors.values()), flush=True)
    if args.check:
        trace = read_trace(args.check)
        worst, peak = check(pair, single, config, trace)
        print(f"CHECK over {min(len(trace), 40)} calls, against a peak of {peak:.3f}: "
              + ", ".join(f"{k} {v:.3e}" for k, v in worst.items()), flush=True)
    import litert_torch

    converter = litert_torch
    for rows in sorted(args.rows):
        sample = (
            torch.zeros(rows, config["patch"], config["feat"]),
            torch.zeros(rows, config["patch"], config["feat"]),
            torch.zeros(rows, 2, config["hidden"]),
            torch.zeros(1, config["hidden"]),
        )
        converter = converter.signature(f"r{rows}g", pair, sample).signature(f"r{rows}", single, sample)
    if args.fp16:
        from litert_torch.generative.quantize import quant_recipes

        edge = converter.convert(quant_config=quant_recipes.full_fp16_recipe())
    else:
        edge = converter.convert()
    edge.export(args.out)
    print("EXPORTED", args.out, os.path.getsize(args.out), sha256(args.out), flush=True)


if __name__ == "__main__":
    sys.exit(main())
