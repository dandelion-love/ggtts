#!/usr/bin/env python3
"""Compare the cut signatures of `codec_bisect_export.py` run on two delegates, stage by stage (#747).

    python3 scripts/litert/codec_bisect_report.py DIR REF_TAG TEST_TAG

DIR holds the bench app's `<tag>-c<NN>.f32` outputs (`android/litert-bench`, `--ei frames N`). For each stage it prints
the relative RMS error of TEST against REF, their correlation, TEST's non-finite count and both ranges. The first stage
whose error jumps holds the op that goes wrong.
"""
import argparse
import ast
import os

import numpy as np


def stages(name="STAGES"):
    """A stage list (STAGES or FINE) from the exporter, read without importing it: the exporter needs torch, this
    needs only numpy."""
    src = os.path.join(os.path.dirname(os.path.abspath(__file__)), "codec_bisect_export.py")
    with open(src, encoding="utf-8") as f:
        for node in ast.parse(f.read()).body:
            if isinstance(node, ast.Assign) and any(getattr(t, "id", None) == name for t in node.targets):
                return ast.literal_eval(node.value)
    raise SystemExit(f"codec_bisect_export.py has no {name}")


def load(path):
    return np.fromfile(path, dtype="<f4") if os.path.exists(path) else None


def main():
    p = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    p.add_argument("dir")
    p.add_argument("ref")
    p.add_argument("test")
    p.add_argument("--fine", action="store_true", help="the f<NN> cuts inside upsample[0] (exported with --fine)")
    a = p.parse_args()
    print(f"{'stage':<6} {'rel rms':>10} {'corr':>9} {'nonfinite':>9}  {'ref range':>22}  {'test range':>22}  what")
    for i, what in enumerate(stages("FINE" if a.fine else "STAGES")):
        sig = f"{'f' if a.fine else 'c'}{i:02d}"
        r, t = load(os.path.join(a.dir, f"{a.ref}-{sig}.f32")), load(os.path.join(a.dir, f"{a.test}-{sig}.f32"))
        if r is None or t is None or r.size != t.size or r.size == 0:
            print(f"{sig:<6} missing or mismatched ({None if r is None else r.size} / {None if t is None else t.size})")
            continue
        bad = int((~np.isfinite(t)).sum())
        tf = np.where(np.isfinite(t), t, 0.0)
        rel = float(np.sqrt(np.mean((tf - r) ** 2)) / (np.sqrt(np.mean(r**2)) + 1e-12))
        corr = float(np.corrcoef(r, tf)[0, 1]) if r.std() > 0 and tf.std() > 0 else float("nan")
        rr = f"[{r.min():.3g}, {r.max():.3g}]"
        tr = f"[{np.nanmin(t):.3g}, {np.nanmax(t):.3g}]"
        print(f"{sig:<6} {rel:>10.4g} {corr:>9.5f} {bad:>9}  {rr:>22}  {tr:>22}  {what}")


if __name__ == "__main__":
    main()
