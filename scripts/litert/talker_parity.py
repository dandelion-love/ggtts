#!/usr/bin/env python3
"""The parity gate for the talker exports (#795), on numpy alone.

    python3 scripts/litert/talker_parity.py DIR TAG [--min 0.999]

Compares each `TAG-step-o{n}.f32` the litert bench wrote in DIR with torch's `torch-step-o{n}.f32` (both from
`talker_step_export.py --case`), by correlation. It refuses, and exits 1, when an output is missing, its size differs,
its correlation is below `--min`, or its correlation is undefined. An undefined correlation (NaN) comes from a
constant output, such as all zeros: `min(1.0, nan)` is 1.0 in Python, so a gate that takes a plain minimum passes a
run that wrote nothing but zeros. `lowest` is the minimum that keeps a NaN, and `talker_export.py --check` uses it too.
"""
import argparse
import glob
import math
import os
import sys

import numpy as np


def lowest(*values):
    """The smallest value, or NaN if any is NaN."""
    return math.nan if any(math.isnan(v) for v in values) else min(values)


def corr(a, b):
    """Pearson correlation of two arrays, NaN when either is constant."""
    a, b = np.ravel(a).astype(np.float64), np.ravel(b).astype(np.float64)
    a, b = a - a.mean(), b - b.mean()
    den = math.sqrt(float((a * a).sum()) * float((b * b).sum()))
    return math.nan if den == 0.0 else float((a * b).sum()) / den


def compare(d, tag, minimum=0.999):
    worst, n = 1.0, 0
    for ref in sorted(glob.glob(os.path.join(d, "torch-step-o*.f32"))):
        i = ref.rsplit("-o", 1)[1][:-4]
        test = os.path.join(d, f"{tag}-step-o{i}.f32")
        n += 1
        if not os.path.exists(test):
            print(f"o{i}: {tag} wrote no output")
            worst = math.nan
            continue
        a, b = np.fromfile(ref, "<f4"), np.fromfile(test, "<f4")
        if a.size != b.size:
            print(f"o{i}: size {b.size}, torch {a.size}")
            worst = math.nan
            continue
        c = corr(a, b)
        if math.isnan(c):
            print(f"o{i}: correlation undefined (a constant output; {tag} max |value| {np.abs(b).max():.3e})")
        else:
            print(f"o{i}: correlation {c:.6f}, max |diff| {np.abs(a - b).max():.3e} of {np.abs(a).max():.3e}")
        worst = lowest(worst, c)
    ok = n > 0 and not math.isnan(worst) and worst >= minimum
    print(f"{'PASS' if ok else 'REFUSED'}: worst correlation {worst:.6f} over {n} outputs (min {minimum})")
    return 0 if ok else 1


def main():
    ap = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    ap.add_argument("dir")
    ap.add_argument("tag")
    ap.add_argument("--min", type=float, default=0.999)
    a = ap.parse_args()
    sys.exit(compare(a.dir, a.tag, a.min))


if __name__ == "__main__":
    main()
