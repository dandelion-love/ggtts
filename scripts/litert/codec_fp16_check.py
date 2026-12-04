#!/usr/bin/env python3
"""Decide whether LiteRT's GPU fp16 codec decode is as good as fp32, against a measured floor (#759).

    python3 scripts/litert/codec_fp16_check.py DIR [--lines scripts/litert/fp16_lines.txt] [--asr MODEL]
        [--threads N] [--json OUT]

DIR holds, per line `lNN` (00, 01, ...; one per line of --lines):

* `lNN.json`: the `ggtts-codes/1` line ggtts-render wrote with --codes (one chunk);
* `lNN.f32`: ggml's decode of those codes (the `decode` example, 24 kHz float32);
* `gpu32-lNN-t192.f32` and `gpu16-lNN-t192.f32`: the litert-bench app's GPU decode of the same codes at fp32 and
  fp16 precision, signature t192 (zero-padded past the line's frames).

Every decode is cut to the line's frames x 1920 samples. Arms: `ggml`, `fp32`, `fp16`, and two planted defects made
from fp32, white noise at 30 dB and at 20 dB SNR (seeded). For each line it prints the ASR round-trip CER of each arm,
and the log-mel L1 distance (80 mels, 1024/256, log10 with a 1e-5 floor) of fp16 and the planted arms against fp32
and against ggml, beside the no-op control fp32 against ggml.

The decision rule, fixed before any fp16 number was read:

1. **The instrument must see the planted defect.** The 20 dB arm's median mel distance to fp32 must exceed the no-op
   floor's largest (fp32 against ggml, over all lines). If it does not, the check is VOID and decides nothing.
2. **fp16 is CLOSE** when its median mel distance to fp32 is at most the floor's largest, and its mean CER is at most
   fp32's mean CER plus the floor's CER spread (the mean absolute CER difference between fp32 and ggml, at least
   0.01).
3. Otherwise fp16 is **APART**: measurably different from fp32, and the summary says by how much (its median against
   the floor's largest).

Neither verdict decides whether fp16 sounds worse. A distance can rule fp16 out only on a functional failure
(silence, garbage, a CER far outside the floor's spread), and the CER is printed for that. Whether a difference is
heard is a blind listen's question (#759 AC3), in either case.

Exit 0 for CLOSE or APART, 2 for VOID.
"""
import argparse
import json
import os
import statistics as st

import numpy as np

SR = 24000
SAMPLES_PER_FRAME = 1920
ARMS = ("ggml", "fp32", "fp16", "noise30", "noise20")


def cer(ref, hyp):
    """Character error rate over non-space, non-punctuation characters (Levenshtein)."""
    keep = lambda s: [c for c in s if c.isalnum()]
    r, h = keep(ref), keep(hyp)
    if not r:
        return 0.0
    prev = list(range(len(h) + 1))
    for i, rc in enumerate(r, 1):
        cur = [i]
        for j, hc in enumerate(h, 1):
            cur.append(min(prev[j] + 1, cur[j - 1] + 1, prev[j - 1] + (rc != hc)))
        prev = cur
    return prev[-1] / len(r)


def noisy(x, snr_db, seed):
    """x plus white noise at snr_db below x's power."""
    rng = np.random.default_rng(seed)
    p = float(np.mean(x.astype(np.float64) ** 2))
    return (x + rng.standard_normal(len(x)) * np.sqrt(p / 10 ** (snr_db / 10))).astype(np.float32)


def logmel(x):
    import librosa

    m = librosa.feature.melspectrogram(y=x, sr=SR, n_fft=1024, hop_length=256, n_mels=80)
    return np.log10(np.maximum(m, 1e-5))


def mel_l1(a, b):
    return float(np.mean(np.abs(logmel(a) - logmel(b))))


def load(d, n):
    frames = json.load(open(os.path.join(d, f"{n}.json")))["frames"]
    k = frames * SAMPLES_PER_FRAME
    out = {}
    for arm, f in (("ggml", f"{n}.f32"), ("fp32", f"gpu32-{n}-t192.f32"), ("fp16", f"gpu16-{n}-t192.f32")):
        x = np.fromfile(os.path.join(d, f), dtype="<f4")
        if len(x) < k:
            raise SystemExit(f"{f}: {len(x)} samples, fewer than the line's {k}")
        out[arm] = x[:k]
    seed = int(n[1:])
    out["noise30"] = noisy(out["fp32"], 30, 1000 + seed)
    out["noise20"] = noisy(out["fp32"], 20, 2000 + seed)
    return frames, out


def main():
    p = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    p.add_argument("dir")
    p.add_argument("--lines", default=os.path.join(os.path.dirname(__file__), "fp16_lines.txt"))
    p.add_argument("--asr", default="openai/whisper-large-v3")
    p.add_argument("--threads", type=int, default=4)
    p.add_argument("--json")
    a = p.parse_args()

    import librosa
    import torch
    from transformers import pipeline

    torch.set_num_threads(a.threads)
    asr = pipeline("automatic-speech-recognition", model=a.asr, device=-1, torch_dtype=torch.float32)

    def hear(x):
        y = librosa.resample(x, orig_sr=SR, target_sr=16000)
        r = asr({"raw": y, "sampling_rate": 16000}, generate_kwargs={"language": "cantonese", "task": "transcribe"})
        return r["text"].strip()

    texts = [t.strip() for t in open(a.lines, encoding="utf-8") if t.strip()]
    rows = []
    print("line frames | CER ggml fp32 fp16 n30 n20 | mel vs fp32: ggml(floor) fp16 n30 n20 | mel vs ggml: fp16")
    for i, text in enumerate(texts):
        n = f"l{i:02d}"
        frames, x = load(a.dir, n)
        hyp = {arm: hear(x[arm]) for arm in ARMS}
        row = {
            "line": n,
            "frames": frames,
            "text": text,
            "hyp": hyp,
            "cer": {arm: cer(text, hyp[arm]) for arm in ARMS},
            "mel_vs_fp32": {arm: mel_l1(x[arm], x["fp32"]) for arm in ("ggml", "fp16", "noise30", "noise20")},
            "mel_fp16_vs_ggml": mel_l1(x["fp16"], x["ggml"]),
            "corr_fp16_fp32": float(np.corrcoef(x["fp16"], x["fp32"])[0, 1]),
        }
        rows.append(row)
        c, m = row["cer"], row["mel_vs_fp32"]
        print(f"{n} {frames:4d} | " + " ".join(f"{c[k]:.3f}" for k in ARMS)
              + f" | {m['ggml']:.4f} {m['fp16']:.4f} {m['noise30']:.4f} {m['noise20']:.4f}"
              + f" | {row['mel_fp16_vs_ggml']:.4f}", flush=True)

    floor = [r["mel_vs_fp32"]["ggml"] for r in rows]
    floor_max = max(floor)
    med = lambda arm: st.median(r["mel_vs_fp32"][arm] for r in rows)
    mean_cer = {arm: st.mean(r["cer"][arm] for r in rows) for arm in ARMS}
    cer_spread = max(0.01, st.mean(abs(r["cer"]["fp32"] - r["cer"]["ggml"]) for r in rows))
    summary = {
        "lines": len(rows),
        "mean_cer": mean_cer,
        "cer_floor_spread": cer_spread,
        "mel_floor_median": st.median(floor),
        "mel_floor_max": floor_max,
        "mel_median": {arm: med(arm) for arm in ("fp16", "noise30", "noise20")},
        "mel_fp16_vs_ggml_median": st.median(r["mel_fp16_vs_ggml"] for r in rows),
        "corr_fp16_fp32_median": st.median(r["corr_fp16_fp32"] for r in rows),
    }
    if summary["mel_median"]["noise20"] <= floor_max:
        verdict = "VOID"
    elif summary["mel_median"]["fp16"] <= floor_max and mean_cer["fp16"] <= mean_cer["fp32"] + cer_spread:
        verdict = "CLOSE"
    else:
        verdict = "APART"
    summary["verdict"] = verdict
    print("\nmean CER: " + "  ".join(f"{k} {v:.3f}" for k, v in mean_cer.items()) + f"  (floor spread {cer_spread:.3f})")
    print(f"mel L1 against fp32, median: floor (ggml) {summary['mel_floor_median']:.4f} (max {floor_max:.4f}), "
          + ", ".join(f"{k} {v:.4f}" for k, v in summary["mel_median"].items()))
    print(f"fp16 against ggml, median mel L1 {summary['mel_fp16_vs_ggml_median']:.4f}; "
          f"fp16 against fp32, median corr {summary['corr_fp16_fp32_median']:.5f}")
    print(f"\nverdict: {verdict}"
          + (f" (fp16's median is {summary['mel_median']['fp16'] / floor_max:.1f}x the floor's largest)"
             if verdict == "APART" else ""))
    if a.json:
        json.dump({"summary": summary, "rows": rows}, open(a.json, "w", encoding="utf-8"), ensure_ascii=False, indent=1)
    raise SystemExit(2 if verdict == "VOID" else 0)


if __name__ == "__main__":
    main()
