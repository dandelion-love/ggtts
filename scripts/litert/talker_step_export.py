"""Export one talker step of the Qwen3-TTS 1.7B (hidden 2048) to LiteRT, for timing it on a phone's NPU (#795).

    python3 scripts/litert/talker_step_export.py SNAPSHOT OUT.tflite --layers L [--cache 320] [--quant fp32]
        [--case DIR] [--check]
    python3 scripts/litert/talker_step_export.py --compare DIR TAG [--min 0.999]

One step is what the frame loop runs per frame: one new row (`embed`, [1, 2048]) at position `pos` through the
talker's decoder layers against a KV cache of `--cache` slots, then the final norm and the codec head. Signature
`step`, inputs `embed` f32 [1, 2048], `pos` i32 [1], `mask` f32 [1, 1, 1, C], `k_all` and `v_all` f32
[L, 1, 8, C, 128]; outputs the codec logits [1, 3072], the hidden row [1, 2048], and this row's k and v,
[L, 1, 8, 1, 128] each. The graph returns only the new row's k and v, so the cache input can stay in place between
steps. The layers are the code predictor's (`cp_verify_export.Verify`): q and k norms, rotary positions, grouped-query
attention written as a reshape (the only form Qualcomm's NPU computes right, #756), and a SiLU MLP. The talker's
rotary is sectioned (mrope 24/20/20). With text input its three position ids are equal, so it reduces to the plain
rotary used here.

A flatbuffer holds at most 2 GB, and the 28 layers are 5.6 GB in fp32, so `--layers L` keeps the first L. A step's time
is then measured at two layer counts and extended to 28 by the line through them.

`--case DIR` writes a step's inputs as the litert bench reads them (`step-i{n}.bin`), and torch's fp32 outputs
(`torch-step-o{n}.f32`). The cache is filled by running the same layers over 48 earlier rows, so every cached k and v
is one the model makes. Each row is the codec embedding of a random code, a real row of the model's own table.
`--check` runs the export on LiteRT's CPU against torch. `--compare DIR TAG` compares `TAG-step-o{n}.f32` (the
bench's outputs) with torch's by correlation, and refuses a missing output or one below `--min`.
"""

import argparse
import glob
import os
import sys

import numpy as np
import torch
import torch.nn.functional as F
from safetensors import safe_open
from torch import nn

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import cp_verify_export as E  # noqa: E402

HIDDEN, HEADS, KV_HEADS, HEAD_DIM, VOCAB, LAYERS_ALL = 2048, 16, 8, 128, 3072, 28
PREFIX = "talker.model."
FILL = 48


def load(snapshot, layers):
    r = safe_open(os.path.join(snapshot, "model.safetensors"), framework="pt")
    w = {}
    for k in r.keys():
        if k.startswith(PREFIX + "layers."):
            i = int(k[len(PREFIX + "layers.") :].split(".")[0])
            if i < layers:
                w[k[len(PREFIX) :]] = r.get_tensor(k).to(torch.float32)
    w["norm.weight"] = r.get_tensor(PREFIX + "norm.weight").to(torch.float32)
    head = r.get_tensor("talker.codec_head.weight").to(torch.float32)
    table = r.get_tensor(PREFIX + "codec_embedding.weight").to(torch.float32)
    return w, head, table


class Step(nn.Module):
    """One row through `layers` decoder layers against a `cache`-slot cache; returns logits, hidden, new k and v."""

    def __init__(self, weights, head, layers, cache):
        super().__init__()
        for key, tensor in weights.items():
            self.register_buffer(key.replace(".", "_"), tensor, persistent=False)
        self.register_buffer("head", head, persistent=False)
        inv = 1.0 / (1e6 ** (torch.arange(0, HEAD_DIM, 2, dtype=torch.float32) / HEAD_DIM))
        self.register_buffer("inv_freq", inv, persistent=False)
        self.register_buffer("slots", torch.arange(cache, dtype=torch.float32), persistent=False)
        self.layers, self.cache = layers, cache

    def w(self, i, name):
        return getattr(self, f"layers_{i}_{name}".replace(".", "_"))

    def forward(self, embed, pos, mask, k_all, v_all):
        x = embed.reshape(1, 1, HIDDEN)
        angles = pos.float().reshape(1, 1) * self.inv_freq.reshape(1, -1)
        angles = torch.cat((angles, angles), dim=-1)
        cos, sin = angles.cos().reshape(1, 1, 1, HEAD_DIM), angles.sin().reshape(1, 1, 1, HEAD_DIM)
        hot = (self.slots.reshape(1, self.cache) == pos.float().reshape(1, 1)).float()  # [1, C]
        written = hot.reshape(1, 1, self.cache, 1)
        scatter = hot.t().reshape(1, 1, self.cache, 1)
        k_new, v_new = [], []
        g = HEADS // KV_HEADS
        for i in range(self.layers):
            h = E.rms(x, self.w(i, "input_layernorm.weight"))
            q = F.linear(h, self.w(i, "self_attn.q_proj.weight")).view(1, 1, HEADS, HEAD_DIM)
            kk = F.linear(h, self.w(i, "self_attn.k_proj.weight")).view(1, 1, KV_HEADS, HEAD_DIM)
            vv = F.linear(h, self.w(i, "self_attn.v_proj.weight")).view(1, 1, KV_HEADS, HEAD_DIM)
            q = E.rms(q, self.w(i, "self_attn.q_norm.weight")).transpose(1, 2)
            kk = E.rms(kk, self.w(i, "self_attn.k_norm.weight")).transpose(1, 2)
            vv = vv.transpose(1, 2)
            q = q * cos + E.rotate_half(q) * sin
            kk = kk * cos + E.rotate_half(kk) * sin
            k_new.append(kk)
            v_new.append(vv)
            kc = k_all[i] * (1.0 - written) + torch.matmul(scatter, kk)
            vc = v_all[i] * (1.0 - written) + torch.matmul(scatter, vv)
            qg = q.reshape(1, KV_HEADS, g, HEAD_DIM)
            att = torch.matmul(qg, kc.transpose(2, 3)) * (HEAD_DIM**-0.5) + torch.cat([mask] * g, dim=2)
            out = torch.matmul(att.softmax(dim=-1), vc).reshape(1, 1, HEADS * HEAD_DIM)
            x = x + F.linear(out, self.w(i, "self_attn.o_proj.weight"))
            h2 = E.rms(x, self.w(i, "post_attention_layernorm.weight"))
            gate = F.silu(F.linear(h2, self.w(i, "mlp.gate_proj.weight")))
            x = x + F.linear(gate * F.linear(h2, self.w(i, "mlp.up_proj.weight")), self.w(i, "mlp.down_proj.weight"))
        x = E.rms(x, self.norm_weight).reshape(1, HIDDEN)
        return F.linear(x, self.head), x, torch.stack(k_new), torch.stack(v_new)


def sample(layers, cache):
    return (torch.zeros(1, HIDDEN), torch.zeros(1, dtype=torch.int32), torch.zeros(1, 1, 1, cache),
            torch.zeros(layers, 1, KV_HEADS, cache, HEAD_DIM), torch.zeros(layers, 1, KV_HEADS, cache, HEAD_DIM))


def build_case(module, table, layers, cache, seed=795):
    """Fill FILL slots by stepping the module itself, then return the next step's inputs."""
    rng = np.random.default_rng(seed)
    kc = torch.zeros(layers, 1, KV_HEADS, cache, HEAD_DIM)
    vc = torch.zeros_like(kc)

    def inputs(p):
        e = table[int(rng.integers(0, 2048))].reshape(1, HIDDEN)
        m = torch.where(torch.arange(cache) <= p, 0.0, -30000.0).reshape(1, 1, 1, cache)
        return e, torch.tensor([p], dtype=torch.int32), m

    with torch.no_grad():
        for p in range(FILL):
            e, pos, m = inputs(p)
            _, _, kn, vn = module(e, pos, m, kc, vc)
            kc[:, :, :, p : p + 1] = kn
            vc[:, :, :, p : p + 1] = vn
    e, pos, m = inputs(FILL)
    return [e, pos, m, kc, vc]


def compare(d, tag, minimum):
    worst, n = 1.0, 0
    for ref in sorted(glob.glob(os.path.join(d, "torch-step-o*.f32"))):
        i = ref.rsplit("-o", 1)[1][:-4]
        test = os.path.join(d, f"{tag}-step-o{i}.f32")
        if not os.path.exists(test):
            print(f"o{i}: {tag} wrote no output")
            worst = float("nan")
            continue
        a, b = np.fromfile(ref, "<f4"), np.fromfile(test, "<f4")
        if a.size != b.size:
            print(f"o{i}: size {b.size}, torch {a.size}")
            worst = float("nan")
            continue
        c = float(np.corrcoef(a, b)[0, 1])
        print(f"o{i}: correlation {c:.6f}, max |diff| {np.abs(a - b).max():.3e} of {np.abs(a).max():.3e}")
        worst = min(worst, c) if not np.isnan(worst) else worst
        n += 1
    ok = n > 0 and not np.isnan(worst) and worst >= minimum
    print(f"{'PASS' if ok else 'REFUSED'}: worst correlation {worst:.6f} over {n} outputs (min {minimum})")
    return 0 if ok else 1


def main():
    ap = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    ap.add_argument("snapshot", nargs="?")
    ap.add_argument("out", nargs="?")
    ap.add_argument("--layers", type=int, default=4)
    ap.add_argument("--cache", type=int, default=320)
    ap.add_argument("--quant", choices=["fp32", "fp16", "int8"], default="fp32")
    ap.add_argument("--case")
    ap.add_argument("--check", action="store_true")
    ap.add_argument("--compare", nargs=2, metavar=("DIR", "TAG"))
    ap.add_argument("--min", type=float, default=0.999)
    a = ap.parse_args()
    if a.compare:
        sys.exit(compare(*a.compare, a.min))
    assert 1 <= a.layers <= LAYERS_ALL and FILL < a.cache
    weights, head, table = load(a.snapshot, a.layers)
    module = Step(weights, head, a.layers, a.cache).eval()
    case = None
    if a.case:
        os.makedirs(a.case, exist_ok=True)
        case = build_case(module, table, a.layers, a.cache)
        for n, t in enumerate(case):
            t.numpy().astype("<i4" if t.dtype == torch.int32 else "<f4").tofile(os.path.join(a.case, f"step-i{n}.bin"))
        with torch.no_grad():
            for n, o in enumerate(module(*case)):
                o.numpy().astype("<f4").tofile(os.path.join(a.case, f"torch-step-o{n}.f32"))
        print(f"case in {a.case}: {FILL} cached rows, step at position {FILL}")
    if a.out:
        import litert_torch

        kw = {}
        if a.quant != "fp32":
            from litert_torch.generative.quantize import quant_recipes

            kw["quant_config"] = (quant_recipes.full_fp16_recipe() if a.quant == "fp16"
                                  else quant_recipes.full_dynamic_recipe())
        litert_torch.signature("step", module, sample(a.layers, a.cache)).convert(**kw).export(a.out)
        print(f"exported {a.out}: {a.layers} of {LAYERS_ALL} layers, cache {a.cache}, {a.quant}, "
              f"{os.path.getsize(a.out):,} bytes")
    if a.check and a.out and case is not None:
        from ai_edge_litert.compiled_model import CompiledModel

        m = CompiledModel.from_file(a.out)
        ins, outs = m.create_input_buffers(0), m.create_output_buffers(0)
        for buf, t in zip(ins, case):
            buf.write(np.ascontiguousarray(t.numpy()))
        m.run_by_index(0, ins, outs)
        with torch.no_grad():
            ref = [o.numpy() for o in module(*case)]
        for n, (buf, r) in enumerate(zip(outs, ref)):
            got = buf.read(r.size, np.float32).reshape(r.shape)
            print(f"LiteRT CPU o{n}: max |diff| {np.abs(got - r).max():.2e} of {np.abs(r).max():.2e}")


if __name__ == "__main__":
    main()
