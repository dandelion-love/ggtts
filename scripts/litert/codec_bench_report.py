#!/usr/bin/env python3
"""Summarise the LiteRT codec benchmark pulled from a phone, and check its output against ggml's (#584, #747).

    python3 scripts/litert/codec_bench_report.py DIR [--min-corr 0.999] [--max-rms 0.0024]

DIR holds the litert-bench app's `<tag>.json` and `<tag>-t<frames>.f32` files (tags starting `cpu` or `gpu`) and
`g1.flac`, ggtts-render's output for the same codes. Prints each output's correlation and RMS difference against
g1.flac over the frames both cover, then each run's create time, peak RSS and time per second of audio by signature.

**A speed is reported only for an output that matches ggml** (correlation at least --min-corr and RMS difference at
most --max-rms, #582's tolerance). A signature whose output fails, or left no output file, prints REFUSED with the
reason instead of its time, and is left out of the per-arm medians. LiteRT's GPU delegate once ran the decoder 5.5x
faster than its CPU and returned uncorrelated audio (#747), so a time is not a result until its output is checked.
Exit status 1 if anything was refused.
"""
import argparse
import glob
import json
import os
import statistics as st

import numpy as np
import soundfile as sf

FRAMES_IN_G1 = 127  # the frames g1.i32 holds; longer windows decode zero-padded codes past them
SAMPLES_PER_FRAME = 1920


def parity(path, ref, min_corr, max_rms):
    """(ok, text) for one `<tag>-t<frames>.f32` output against ggml's audio."""
    if not os.path.exists(path):
        return False, "no output file"
    x = np.fromfile(path, dtype="<f4")
    sig = int(os.path.basename(path).rsplit("-t", 1)[1][:-4])
    n = min(sig, FRAMES_IN_G1) * SAMPLES_PER_FRAME
    n = min(n, len(x), len(ref))
    a, b = x[:n], ref[:n]
    corr = float(np.corrcoef(a, b)[0, 1]) if a.std() > 0 and b.std() > 0 else float("nan")
    rms = float(np.sqrt(np.mean((a - b) ** 2)))
    ok = bool(np.isfinite(a).all()) and corr >= min_corr and rms <= max_rms
    return ok, f"corr {corr:.5f} rms {rms:.5f} over {n} samples"


def main():
    p = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    p.add_argument("dir")
    p.add_argument("--min-corr", type=float, default=0.999)
    p.add_argument("--max-rms", type=float, default=0.0024)
    a = p.parse_args()

    ref, sr = sf.read(os.path.join(a.dir, "g1.flac"), dtype="float32")
    print("ggml g1.flac", len(ref), sr, "frames", len(ref) / SAMPLES_PER_FRAME)
    refused = 0
    rows = {}
    print(f"\nparity against ggml g1.flac (corr >= {a.min_corr}, rms <= {a.max_rms}):")
    for f in sorted(glob.glob(os.path.join(a.dir, "cpu*.json")) + glob.glob(os.path.join(a.dir, "gpu*.json"))):
        j = json.load(open(f))
        tag = os.path.basename(f)[:-5]
        if "error" in j:
            print(tag, "ERROR", j["error"])
            refused += 1
            continue
        print(tag, f"accel {j.get('accel')} precision {j.get('precision')}", "create_ms %.0f" % j["create_ms"],
              "vm_hwm_MB %.0f" % (j["vm_hwm_kb"] / 1024))
        for s in j["signatures"]:
            ok, why = parity(os.path.join(a.dir, f"{tag}-{s['signature']}.f32"), ref, a.min_corr, a.max_rms)
            if not ok:
                refused += 1
                print("  ", s["signature"], "REFUSED:", why)
                continue
            arm = j.get("accel", tag[:3]) + ("" if j.get("accel", "cpu") == "cpu" else "-" + j.get("precision", "?"))
            rows.setdefault((arm, s["signature"]), []).append(s)
            print("  ", s["signature"], "median %.0f ms" % s["median_ms"], "%.0f ms/s" % s["ms_per_audio_s"], why)

    print("\nper arm and signature, median over rounds of each round median (outputs that passed only):")
    for (arm, sig), ss in sorted(rows.items()):
        meds = [s["ms_per_audio_s"] for s in ss]
        print(arm, sig, "ms per audio s: rounds", ["%.0f" % m for m in meds], "median %.0f" % st.median(meds))
    if refused:
        print(f"\n{refused} output(s) REFUSED: their speeds are not results")
    raise SystemExit(1 if refused else 0)


if __name__ == "__main__":
    main()
