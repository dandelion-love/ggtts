#!/usr/bin/env python3
"""Dump what the reference VoxCPM implementation computes for a text, for the generator's parity check.

Runs the upstream `voxcpm` package (2.0.3) in float32 on the CPU, with no prompt clip, and records for one text:

* the text tokens the model read (the tokenizer's ids, then the audio-start token);
* the two hidden states after the text is read (base and residual language model, last position);
* every latent patch it generated, and the stop head's scores before each;
* the patch generation stopped at, and whether the model or the cap stopped it.

The flow's starting noise is the engine's own (`--noise engine`, the default): this file holds the generator
`src/noise.rs` documents, and hands its values to the reference in place of the library's draws, so the Rust parity
test needs only the seed. `--noise reference` keeps the library's draws and records them, with the flow's other
inputs, which is the dump to make when hunting a difference.

The model is loaded from a copy of its snapshot directory whose config says float32, so nothing inside the package
is patched.

    python dump_reference.py --snapshot DIR --text-file TEXTS.txt --ids a,b --out OUT [--steps 10] [--guidance 2.0]
    python dump_reference.py --noise-check        # the first four values of seed 20261218, patch 0

Each text gets OUT/<id>.json (shapes, tokens, settings, the stop patch) and OUT/<id>.f32 (the arrays named in the
JSON's "arrays", little-endian float32, back to back in that order).
"""
import argparse
import json
import math
import os
import struct
import sys
import tempfile

MASK = (1 << 64) - 1


def engine_noise(seed, patch, count):
    """The engine's noise for one patch: `src/noise.rs`, restated."""

    def rotl(x, k):
        return ((x << k) | (x >> (64 - k))) & MASK

    state = (seed + patch * 0xD1B54A32D192ED03) & MASK
    s = []
    for _ in range(4):
        state = (state + 0x9E3779B97F4A7C15) & MASK
        z = state
        z = ((z ^ (z >> 30)) * 0xBF58476D1CE4E5B9) & MASK
        z = ((z ^ (z >> 27)) * 0x94D049BB133111EB) & MASK
        s.append(z ^ (z >> 31))

    def uniform():
        out = (rotl((s[0] + s[3]) & MASK, 23) + s[0]) & MASK
        t = (s[1] << 17) & MASK
        s[2] ^= s[0]
        s[3] ^= s[1]
        s[1] ^= s[2]
        s[0] ^= s[3]
        s[2] ^= t
        s[3] = rotl(s[3], 45)
        return (out >> 11) * (1.0 / (1 << 53))

    values = []
    while len(values) < count:
        a, b = uniform(), uniform()
        r = math.sqrt(-2.0 * math.log(1.0 - a))
        angle = 2.0 * math.pi * b
        values += [r * math.cos(angle), r * math.sin(angle)]
    return values[:count]


def float32_copy(snapshot):
    """A directory that is `snapshot` with `dtype: float32` in its config; the weights are linked, not copied."""
    tmp = tempfile.mkdtemp(prefix="voxcpm-f32-")
    for name in os.listdir(snapshot):
        src = os.path.realpath(os.path.join(snapshot, name))
        if name == "config.json":
            cfg = json.load(open(src, encoding="utf-8"))
            cfg["dtype"] = "float32"
            json.dump(cfg, open(os.path.join(tmp, name), "w", encoding="utf-8"))
        else:
            os.symlink(src, os.path.join(tmp, name))
    return tmp


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--snapshot")
    ap.add_argument("--text-file", help="one text a line")
    ap.add_argument("--ids", help="an id for each line to dump, in line order, comma separated; '-' skips a line")
    ap.add_argument("--out")
    ap.add_argument("--noise", choices=["engine", "reference"], default="engine")
    ap.add_argument("--noise-check", action="store_true")
    ap.add_argument("--steps", type=int, default=10)
    ap.add_argument("--guidance", type=float, default=2.0)
    ap.add_argument("--seed", type=int, default=20261218)
    ap.add_argument("--max-patches", type=int, default=0, help="stop after this many patches (0: the model's own cap)")
    args = ap.parse_args()
    if args.noise_check:
        print(" ".join(repr(struct.unpack("<f", struct.pack("<f", v))[0]) for v in engine_noise(20261218, 0, 4)))
        return
    if not (args.snapshot and args.text_file and args.ids and args.out):
        sys.exit("--snapshot, --text-file, --ids and --out are needed")
    import torch

    torch.set_num_threads(max(1, (os.cpu_count() or 2) // 2))
    arch = json.load(open(os.path.join(args.snapshot, "config.json"), encoding="utf-8")).get("architecture", "voxcpm")
    if arch == "voxcpm2":
        from voxcpm.model.voxcpm2 import VoxCPM2Model as Model
    else:
        from voxcpm.model.voxcpm import VoxCPMModel as Model
    model = Model.from_local(float32_copy(args.snapshot), optimize=False, device="cpu")
    model.eval()
    assert next(model.base_lm.parameters()).dtype == torch.float32

    texts = open(args.text_file, encoding="utf-8").read().split("\n")
    ids = args.ids.split(",")
    os.makedirs(args.out, exist_ok=True)

    for text, case in zip(texts, ids):
        if case == "-":
            continue
        rec = {"noise": [], "mu": [], "cond": [], "patch": [], "stop": []}
        cfm = model.feat_decoder
        real_randn = torch.randn

        def randn(shape, **k):
            if args.noise == "engine":
                values = engine_noise(args.seed, len(rec["noise"]), math.prod(shape))
                z = torch.tensor(values, dtype=torch.float32).reshape(shape)
            else:
                z = real_randn(shape, **k)
            rec["noise"].append(z.detach().float().clone())
            return z

        cfm_forward = cfm.forward

        def forward(mu, n_timesteps, patch_size, cond, **k):
            rec["mu"].append(mu.detach().float().clone())
            rec["cond"].append(cond.detach().float().clone())
            torch.randn = randn
            try:
                out = cfm_forward(mu=mu, n_timesteps=n_timesteps, patch_size=patch_size, cond=cond, **k)
            finally:
                torch.randn = real_randn
            rec["patch"].append(out.detach().float().clone())
            return out

        hidden = {}

        # A hook that returns a value replaces the module's output, so these return nothing.
        def keep(name):
            def hook(_module, _inputs, out):
                hidden.setdefault(name, out[0][0, -1].detach().float().clone())

            return hook

        def keep_stop(_module, _inputs, out):
            rec["stop"].append(out.detach().float().clone())

        hooks = [
            model.base_lm.register_forward_hook(keep("base")),
            model.residual_lm.register_forward_hook(keep("residual")),
            model.stop_head.register_forward_hook(keep_stop),
        ]
        cfm.forward = forward
        tokens = list(model.text_tokenizer(text)) + [model.audio_start_token]
        cap = min(int((len(tokens) - 1) * 6.0 + 10), 2000)
        if args.max_patches:
            cap = min(cap, args.max_patches)
        torch.manual_seed(args.seed)
        try:
            with torch.inference_mode():
                gen = model._generate(
                    target_text=text,
                    inference_timesteps=args.steps,
                    cfg_value=args.guidance,
                    max_len=cap,
                    retry_badcase=False,
                )
                next(gen)
                gen.close()
        finally:
            cfm.forward = cfm_forward
            for h in hooks:
                h.remove()

        n = len(rec["patch"])
        assert n == len(rec["noise"]) == len(rec["mu"]) == len(rec["cond"]), (n, len(rec["noise"]))
        # The stop head runs once a patch, on the hidden state the patch was made from.
        stop = [int(s.argmax(dim=-1)[0].item()) for s in rec["stop"]]
        arrays = [("base_hidden", hidden["base"]), ("residual_hidden", hidden["residual"])]
        for i in range(n):
            if args.noise == "reference":
                arrays += [(f"noise.{i}", rec["noise"][i]), (f"mu.{i}", rec["mu"][i]), (f"cond.{i}", rec["cond"][i])]
            arrays += [(f"patch.{i}", rec["patch"][i]), (f"stop_logits.{i}", rec["stop"][i])]
        meta = {
            "id": case,
            "text": text,
            "architecture": arch,
            "tokens": [int(t) for t in tokens],
            "steps": args.steps,
            "guidance": args.guidance,
            "noise": args.noise,
            "seed": args.seed,
            "cap": cap,
            "patches": n,
            "stop_flags": stop,
            "stopped_by_model": n < cap,
            "layout": "a patch is (1, channels, frames), channel by channel",
            "arrays": [{"name": name, "shape": list(t.shape)} for name, t in arrays],
        }
        json.dump(meta, open(os.path.join(args.out, f"{case}.json"), "w", encoding="utf-8"), ensure_ascii=False, indent=1)
        with open(os.path.join(args.out, f"{case}.f32"), "wb") as f:
            for _, t in arrays:
                flat = t.reshape(-1).tolist()
                f.write(struct.pack(f"<{len(flat)}f", *flat))
        print(f"{case}: {len(tokens)} tokens, {n} patches (cap {cap}), stopped by model: {n < cap}", flush=True)


if __name__ == "__main__":
    main()
