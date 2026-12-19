#!/usr/bin/env python3
"""Dump the reference implementation's decoded audio for the decoder parity test (`tests/decode.rs`).

Takes latent patches the reference generated (a dump made by `dump_reference.py`), decodes the first few with the
upstream `voxcpm` package's VAE in float32 on the CPU, and records the latents and the audio together, so the Rust
test needs nothing else.

    python dump_decode.py --snapshot DIR --dumps fixtures/parity/voxcpm2 --ids t01,t25 --patches 8 \
        --out fixtures/decode/voxcpm2

Each id gets OUT/<id>.json (shapes, the sample rate) and OUT/<id>.f32 (the arrays named in the JSON's "arrays",
little-endian float32, back to back): `latents` is (1, channels, frames), channel by channel, and `audio` is the
decoded samples.
"""

import argparse
import json
import os
import struct
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from dump_reference import float32_copy  # noqa: E402


def load(json_path):
    meta = json.load(open(json_path, encoding="utf-8"))
    raw = open(json_path[: -len(".json")] + ".f32", "rb").read()
    at, arrays = 0, {}
    for a in meta["arrays"]:
        n = 1
        for d in a["shape"]:
            n *= d
        arrays[a["name"]] = (a["shape"], struct.unpack(f"<{n}f", raw[at : at + 4 * n]))
        at += 4 * n
    return meta, arrays


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--snapshot", required=True)
    ap.add_argument("--dumps", required=True, help="a folder of dump_reference.py dumps")
    ap.add_argument("--ids", required=True, help="comma separated")
    ap.add_argument("--patches", type=int, default=8)
    ap.add_argument("--out", required=True)
    args = ap.parse_args()
    import torch

    torch.set_num_threads(max(1, (os.cpu_count() or 2) // 2))
    arch = json.load(open(os.path.join(args.snapshot, "config.json"), encoding="utf-8")).get("architecture", "voxcpm")
    if arch == "voxcpm2":
        from voxcpm.model.voxcpm2 import VoxCPM2Model as Model
    else:
        from voxcpm.model.voxcpm import VoxCPMModel as Model
    model = Model.from_local(float32_copy(args.snapshot), optimize=False, device="cpu")
    model.eval()
    vae = model.audio_vae.float()
    os.makedirs(args.out, exist_ok=True)
    for case in args.ids.split(","):
        meta, arrays = load(os.path.join(args.dumps, f"{case}.json"))
        assert meta["architecture"] == arch, (meta["architecture"], arch)
        n = min(args.patches, meta["patches"])
        patches = [torch.tensor(arrays[f"patch.{i}"][1]).reshape(arrays[f"patch.{i}"][0]) for i in range(n)]
        latents = torch.cat(patches, dim=-1).float()
        with torch.inference_mode():
            audio = vae.decode(latents).float().reshape(1, -1)
        out = [("latents", latents), ("audio", audio)]
        record = {
            "id": case,
            "architecture": arch,
            "patches": n,
            "sample_rate": int(getattr(vae, "out_sample_rate", vae.sample_rate)),
            "layout": "latents are (1, channels, frames), channel by channel",
            "arrays": [{"name": name, "shape": list(t.shape)} for name, t in out],
        }
        json.dump(record, open(os.path.join(args.out, f"{case}.json"), "w", encoding="utf-8"), indent=1)
        with open(os.path.join(args.out, f"{case}.f32"), "wb") as f:
            for _, t in out:
                flat = t.reshape(-1).tolist()
                f.write(struct.pack(f"<{len(flat)}f", *flat))
        peak = float(audio.abs().max())
        print(f"{case}: {n} patches, {latents.shape[-1]} frames -> {audio.shape[-1]} samples, peak {peak:.3f}", flush=True)


if __name__ == "__main__":
    main()
