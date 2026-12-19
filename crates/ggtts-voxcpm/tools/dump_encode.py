#!/usr/bin/env python3
"""Dump the reference implementation's latent frames for a clip, for the encoder parity test (`tests/encode.rs`).

Encodes a made-up signal with the upstream `voxcpm` package's VAE in float32 on the CPU and records the samples
and the frames together, so the Rust test needs nothing else. The signal is arithmetic alone (two gliding tones
under a slow swell, and a little noise from a fixed generator), so the fixture holds nobody's voice.

    python dump_encode.py --snapshot DIR --frames 12 --out fixtures/encode/voxcpm2

Writes OUT/c01.json (shapes, the sample rate) and OUT/c01.f32 (the arrays named in the JSON's "arrays",
little-endian float32, back to back): `samples` is (1, samples), and `frames` is (1, channels, frames), channel by
channel.
"""

import argparse
import json
import math
import os
import struct
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from dump_reference import float32_copy  # noqa: E402


def signal(n, rate):
    """`n` samples in -1..1 that depend only on `n` and `rate`."""
    state = 20261218
    out = []
    for i in range(n):
        t = i / rate
        state = (state * 1664525 + 1013904223) & 0xFFFFFFFF
        noise = (state >> 8) / (1 << 24) - 0.5
        swell = 0.5 - 0.5 * math.cos(2 * math.pi * 3.0 * t)
        tone = math.sin(2 * math.pi * (140.0 * t + 60.0 * t * t)) + 0.5 * math.sin(2 * math.pi * (900.0 * t - 200.0 * t * t))
        out.append(0.4 * swell * tone + 0.02 * noise)
    return out


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--snapshot", required=True)
    ap.add_argument("--frames", type=int, default=12)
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
    rate = int(vae.sample_rate)
    hop = int(vae.hop_length)
    samples = torch.tensor(signal(args.frames * hop, rate), dtype=torch.float32).reshape(1, -1)
    with torch.inference_mode():
        frames = vae.encode(samples, rate).float()
    assert frames.shape[-1] == args.frames, frames.shape
    out = [("samples", samples), ("frames", frames)]
    os.makedirs(args.out, exist_ok=True)
    record = {
        "id": "c01",
        "architecture": arch,
        "sample_rate": rate,
        "samples_per_frame": hop,
        "layout": "frames are (1, channels, frames), channel by channel",
        "arrays": [{"name": name, "shape": list(t.shape)} for name, t in out],
    }
    json.dump(record, open(os.path.join(args.out, "c01.json"), "w", encoding="utf-8"), indent=1)
    with open(os.path.join(args.out, "c01.f32"), "wb") as f:
        for _, t in out:
            flat = t.reshape(-1).tolist()
            f.write(struct.pack(f"<{len(flat)}f", *flat))
    print(f"{arch}: {samples.shape[-1]} samples at {rate} Hz -> {tuple(frames.shape)}, largest value {float(frames.abs().max()):.3f}", flush=True)


if __name__ == "__main__":
    main()
