"""Compare the code predictor's outputs from two runs on the same inputs (#756).

    python3 scripts/litert/cp_npu_parity.py DIR REF_TAG TEST_TAG [--min 0.999]

`DIR` holds `<tag>-<signature>-o<i>.f32` files (raw little-endian float32): the litert bench's outputs with
`inputs=DIR` or `filled=true`, or torch's from `scripts/litert/cp_npu_case.py` (tag `torch`). For every signature and
output both tags wrote, it prints the Pearson correlation and the largest absolute difference relative to the
reference's largest magnitude. It exits 1 if any output's correlation is below `--min`, or if the two tags share no
outputs, so a failing or missing run cannot be timed as if it had passed.

A `v{k}` signature's hidden output is read row by row, and the worst row counts. The caches (`k_all`, `v_all`) pass
the input cache through except in the slots the pass writes, which inflates their correlation, so they are read over
the written slots alone: the cache is [5, 1, 8, 17, 128] and a pass of k rows writes slots 1..k (the cases of
`cp_npu_case.py` and the bench's filled case both start at slot 1).
"""

import argparse
import glob
import os
import re
import sys

import numpy as np

CACHE = (5, 1, 8, 17, 128)
HIDDEN = 1024


def corr(a, b):
    a = a.astype(np.float64).ravel()
    b = b.astype(np.float64).ravel()
    if a.std() == 0 or b.std() == 0:
        return float("nan")
    return float(np.corrcoef(a, b)[0, 1])


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("dir")
    ap.add_argument("ref")
    ap.add_argument("test")
    ap.add_argument("--min", type=float, default=0.999)
    args = ap.parse_args()
    pat = re.compile(re.escape(args.ref) + r"-(.+)-o(\d+)\.f32$")
    rows, worst = [], 1.0
    for path in sorted(glob.glob(os.path.join(args.dir, f"{args.ref}-*-o*.f32"))):
        m = pat.search(os.path.basename(path))
        if not m:
            continue
        sig, i = m.group(1), int(m.group(2))
        other = os.path.join(args.dir, f"{args.test}-{sig}-o{i}.f32")
        if not os.path.exists(other):
            continue
        a = np.fromfile(path, dtype="<f4")
        b = np.fromfile(other, dtype="<f4")
        if a.shape != b.shape:
            print(f"{sig} o{i}: sizes differ ({a.size} against {b.size})")
            worst = float("nan")
            continue
        k = int(sig[1:]) if sig.startswith("v") and sig[1:].isdigit() else 0
        kind = "cache" if a.size == np.prod(CACHE) else "out"
        where = ""
        if kind == "cache" and k:
            sel = (slice(None), slice(None), slice(None), slice(1, k + 1), slice(None))
            r = corr(a.reshape(CACHE)[sel], b.reshape(CACHE)[sel])
            where = f" (written slots 1..{k})"
        elif k and a.size == k * HIDDEN:
            r = min(corr(x, y) for x, y in zip(a.reshape(k, HIDDEN), b.reshape(k, HIDDEN)))
            where = f" (worst of {k} rows)"
        else:
            r = corr(a, b)
        rel = float(np.abs(a - b).max() / max(np.abs(a).max(), 1e-30))
        rows.append((sig, i, kind, a.size, r, rel))
        worst = min(worst, r) if not np.isnan(r) else float("nan")
        print(f"{sig:>5} o{i} {kind:>5} n={a.size:>6}  corr {r:.6f}{where}  max|diff|/max|ref| {rel:.2e}"
              f"  ref nan {int(np.isnan(a).sum())} test nan {int(np.isnan(b).sum())}")
    if not rows:
        print(f"no outputs shared by {args.ref} and {args.test} in {args.dir}")
        return 1
    ok = not np.isnan(worst) and worst >= args.min
    print(f"worst correlation {worst:.6f}: {'PASS' if ok else 'REFUSED'} at {args.min}")
    return 0 if ok else 1


if __name__ == "__main__":
    sys.exit(main())
