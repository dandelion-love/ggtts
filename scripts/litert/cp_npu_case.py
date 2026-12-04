"""Build the code predictor's inputs as the model feeds them, and torch's outputs for them (#756).

    python3 scripts/litert/cp_npu_case.py SNAPSHOT_DIR OUT_DIR [--seed 756] [--start 1]

Each row's input is what the 1.7B feeds its code predictor: a codec embedding row (group g, a random code) through
`small_to_mtp_projection`. The cache holds `start` earlier slots, filled by running the predictor itself one row at a
time, so every cached k and v is one the model makes. For each k in 1, 2, 4, 8 it writes `v{k}-i{n}.bin` (raw
little-endian, inputs in the export's order: embed f32, pos i32, mask f32, k_all, v_all) and `head-i0.bin`, which the
litert bench reads with `inputs=OUT_DIR`, and torch's fp32 outputs as `torch-v{k}-o{0,1,2}.f32` and
`torch-head-o0.f32` for `scripts/litert/cp_npu_parity.py`.

A reference that no accelerator computes is the point: on the phone, a stale export run on both the CPU and the NPU
agreed with neither torch nor a fresh export, and only a torch reference could tell.
"""

import argparse
import os
import sys

import numpy as np
import torch
import torch.nn.functional as F
from safetensors import safe_open

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import cp_verify_export as E  # noqa: E402


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("snapshot")
    ap.add_argument("out")
    ap.add_argument("--seed", type=int, default=756)
    ap.add_argument("--start", type=int, default=1)
    a = ap.parse_args()
    assert 0 <= a.start and a.start + 8 <= E.CACHE
    os.makedirs(a.out, exist_ok=True)
    weights, heads = E.load(a.snapshot)
    module = E.Verify(weights).eval()
    r = safe_open(os.path.join(a.snapshot, "model.safetensors"), framework="pt")
    P = E.PREFIX
    proj_w = r.get_tensor(P + "small_to_mtp_projection.weight").float()
    proj_b = r.get_tensor(P + "small_to_mtp_projection.bias").float()
    emb = [r.get_tensor(f"{P}model.codec_embedding.{g}.weight").float() for g in range(15)]
    rng = np.random.default_rng(a.seed)

    def row(g):
        return F.linear(emb[g][int(rng.integers(0, emb[g].shape[0]))], proj_w, proj_b)

    def mask_for(pos):
        m = np.where(np.arange(E.CACHE)[None, :] <= pos[:, None], 0.0, -30000.0)
        return torch.tensor(m.astype(np.float32).reshape(1, 1, len(pos), E.CACHE))

    def write(name, t):
        t.numpy().astype("<i4" if t.dtype == torch.int32 else "<f4").tofile(os.path.join(a.out, name))

    torch.set_grad_enabled(False)
    for k in [1, 2, 4, 8]:
        kc = torch.zeros(E.LAYERS, 1, E.KV_HEADS, E.CACHE, E.HEAD_DIM)
        vc = torch.zeros_like(kc)
        for s in range(a.start):
            one = torch.tensor([s], dtype=torch.int32)
            _, kc, vc = module(row(s).reshape(1, -1), one, mask_for(one.numpy()), kc, vc)
        embed = torch.stack([row(a.start + j) for j in range(k)])
        pos = torch.arange(a.start, a.start + k, dtype=torch.int32)
        inputs = (embed, pos, mask_for(pos.numpy()), kc, vc)
        for n, t in enumerate(inputs):
            write(f"v{k}-i{n}.bin", t)
        for n, t in enumerate(module(*inputs)):
            write(f"torch-v{k}-o{n}.f32", t)
    hidden = torch.tensor(rng.standard_normal((1, E.HIDDEN)).astype(np.float32))
    write("head-i0.bin", hidden)
    write("torch-head-o0.f32", F.linear(hidden, heads[0]))
    print(f"wrote the case for v1, v2, v4, v8 and head to {a.out}")


if __name__ == "__main__":
    main()
