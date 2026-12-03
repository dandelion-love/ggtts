---
type: Research Finding
title: The code predictor's k-row verify on LiteRT, on a phone
description: On two Snapdragon 8 Gen 2 phones, a k-row verify of the Qwen3-TTS code predictor on LiteRT's CPU costs almost the same at 8 rows as at 1, but its one row is 1.7 to 2.2x ggml's; measured clean, no speculative pass (K=4, K=8, 8-row tree) meets the bar against either runtime's one row, so speculative codebooks have reached their practical maximum on mobile CPU; the GPU is slower than both.
tags: [android, qwen3-tts, litert, code-predictor, speculative, speed]
status: draft
generated: { by: claude-code/opus-5.5, at: 2026-12-02T22:40:00-07:00 }
sources:
  - { id: story, resource: "https://github.com/dandelion-love/ggtts/issues/585", title: "Run the Qwen3-TTS talker and code predictor on LiteRT (issue 585)" }
  - { id: verify, resource: "https://github.com/dandelion-love/ggtts/issues/722", title: "The code predictor's k-row verify cost (issue 722)" }
  - { id: codec, resource: "/research/litert-codec-on-the-phone.md", title: "The LiteRT codec decoder on a phone" }
---
# The code predictor's k-row verify on LiteRT, on a phone

Measured 2026-12-02 on a Samsung Galaxy Z Fold5 (SM-F946W, Snapdragon 8 Gen 2), plugged in, screen on, 4 threads. For
#585.[^story] The question: LiteRT's CPU decodes the codec 1.7x faster than ggml,[^codec] so does it make a k-row
verify of the code predictor cheap enough for speculative codebooks to pay on the phone? On ggml they do not, because
a 4-row verify costs about 1.3 one-row passes there.[^verify]

## What was compared

* **LiteRT:** `scripts/litert/cp_verify_export.py` exports the code predictor's verify pass with one signature per row
  count (`v1`, `v2`, `v4`, `v8`) and one head (`head`). Each row attends to a 17-slot cache and to the rows before it,
  and is written to its slot with a one-hot update, as in Google's decode-step graph. The heads are left out of `v{k}`
  because each row takes a different head, so a k-row pass costs `v{k}` plus k heads. Three weight formats: fp32,
  fp16 (litert-torch's `full_fp16_recipe`) and int8 (`full_dynamic_recipe`). Timed with the `android/litert-bench`
  app (LiteRT 2.4.1), which now fills every input of a non-codec signature with zeros: one warm-up, then 30 runs per
  signature; 3 rounds on the CPU (XNNPACK), 2 on the GPU, 30 s apart. The figure is the median of the rounds' medians.
* **ggml:** `cp_verify_bench` (#722) built for Android from this branch, ggml's run-time variant (`android_armv8.6_1`,
  with repack), a 0.6B q8_0 talker, 30 iterations, 3 rounds 30 s apart. Its pass includes each row's head.

The predictor's body is the same shape in both model sizes (hidden 1024, five layers, 16 heads); the 1.7B adds a
projection on a frame's first row only, which a verify pass never runs. So these figures hold for both sizes.

The phone was not idle: other apps held about 11 of its 11.1 GB and 4 GB of swap during the runs.

## Cost of one verify pass

| Rows | ggml q8_0 CPU | LiteRT int8 CPU | LiteRT fp16 CPU | LiteRT fp32 CPU | LiteRT fp16 GPU | LiteRT fp32 GPU |
|---|---|---|---|---|---|---|
| 1 | **4.43 ms** (1.00) | 9.03 ms (1.00) | 13.03 ms (1.00) | 13.30 ms (1.00) | 12.13 ms (1.00) | 14.07 ms (1.00) |
| 2 | 6.90 ms (1.56) | 6.89 ms (0.76) | 13.07 ms (1.00) | 13.28 ms (1.00) | 15.35 ms (1.27) | 15.72 ms (1.12) |
| 4 | **5.40 ms** (1.27) | 7.09 ms (0.78) | 13.36 ms (1.02) | 13.57 ms (1.02) | 15.82 ms (1.30) | 14.80 ms (1.05) |
| 8 | 9.70 ms (2.20) | **8.48 ms** (0.94) | 14.37 ms (1.10) | 14.18 ms (1.07) | 16.38 ms (1.35) | 15.89 ms (1.13) |

In brackets: the pass against the same runtime's one row. ggml's three rounds read 1.00/1.56/1.20/2.20,
1.00/1.60/1.27/2.27 and 1.00/1.52/1.36/2.12, as #722 found. LiteRT's CPU rounds agree within 6% at every row count; its
first int8 round's one row read 9.51 ms.

## Reading

* **LiteRT's cost hardly grows with rows, because its one row is slow.** Every CPU format is flat to 8 rows, which is
  what a pass bound by reading the weights looks like. fp16 takes as long as fp32, which fits XNNPACK widening fp16
  weights to fp32 when it loads them, so both read about 320 MB a pass (likely, not checked). But its one row is 2.0x ggml's in int8 and 2.9x in fp16 or fp32, and int8's one row is slower than its two rows, so its
  one-row path is the weak one.
* **Against the best one-row path, which is ggml's, LiteRT's passes are not cheaper.** In ggml one-row passes, a
  LiteRT int8 pass costs 1.56 at 2 rows, 1.60 at 4 and 1.91 at 8; ggml's own costs 1.56, 1.27 and 2.20. LiteRT is
  cheaper only at 8 rows.
* **So speculative codebooks still do not pay on the phone.** At K=4 a pass accepts about 1.75 codes with trained
  drafter offsets.[^verify] A LiteRT int8 pass is then 4.06 ms per code against ggml's 4.43 ms per code without
  speculation, an 8% margin that the drafter's three head calls (about 0.8 ms a pass on this phone) take back before
  any other overhead. A K=8 chain or an 8-row tree would need at least 1.91 codes per pass to break even; #722 found an
  8-row tree adds about 0.1 code a pass over a 4-row chain.
* **The GPU is the slowest.** At 12 to 16 ms a pass it is slower than both CPU paths at every row count; its output was
  not checked, and the codec's GPU output is wrong (#747).
* **int8's accuracy is not established.** fp32 and fp16 match torch to 1.5e-5 of the largest value at every row count
  (`--check`), and in torch k rows at once match k one-row steps to 3e-4. int8 differs from torch by 11 to 21% of the
  largest value on the check's random inputs, which are not the predictor's real inputs. Its timing stands; whether its
  codes do is open.

Nothing here measures the talker on LiteRT (the rest of #585).

## Where a LiteRT pass goes, and the gate

A second pass (same day, int8, CPU, 3 rounds of 30 runs each unless stated) profiled the pass to see whether a
fixed per-call cost could be cut. The rule a pass must meet for speculation to pay is
`pass_ms < 4.43 × codes_per_pass − drafter_ms`, with ggml's one row (4.43 ms; re-measured 4.10 and 4.56 in this
session) as the cost of a code without speculation.

| What was varied | Result |
|---|---|
| Per-call overhead (wall time against LiteRT's native inference time, buffers created once and reused) | 0.03 to 0.1 ms a call. A whole `head` call takes 0.02 to 0.04 ms. There is no large fixed cost to cut |
| One layer instead of five (`--layers 1`) | `v1` 1.9 ms, `v4` 1.9, `v8` 3.2. Five layers cost about 4x one, so about 0.4 ms of a pass does not scale with layers; the rest is the layers' weights |
| Threads 1 / 2 / 4 / 6 | `v1` 9.5 / 7.4 / 8.0 / 9.0 ms; `v4` 10.3 / 7.4 / 7.0 / 7.1; `v8` 15.0 / 9.7 / 8.3 / 8.0. Two threads already reach the plateau; one row barely uses a second thread |
| XNNPACK weight cache (`wcache`) | No change once built (`v4` 7.4 ms; the first round builds the cache and is slow) |
| Drafter heads, each with its own weights, between passes (`cycle`) | 0.07 to 0.12 ms a head: 0.30 ms for K=4's three, 0.59 ms for K=8's seven, against about 0.8 ms for three on ggml |
| `v4` run after the heads, round-robin, as a frame would (`cycle`) | 8.93 ms (8.85 / 10.81 / 8.93) straight after loading, against 7.00 run back to back (7.24 / 6.96 / 7.00). `v8`: 10.21 against 8.31. The next rows show the gap is the CPU's clock, not the heads |
| The same round-robin with no heads (`cycle`, `v4` alone) | 8.96 ms (7.37 / 9.13 / 9.83 / 8.79): as slow as with the heads, so the heads are not the cause |
| Round-robin after 100 warm-up rounds (`warm 100`), 21:56 to 22:01 | heads then `v4`: 7.17 ms (6.90 / 6.91 / 7.42 / 9.09). **Void: another benchmark ran on the same phone in this window.** Its load is the likely reason these runs were faster, so they are not used below |

## The clean rerun, and the gate

The warmed rounds were rerun with nothing else on the device, on two phones with the same Snapdragon 8 Gen 2: a
Galaxy Tab S9 (SM-X710) idle apart from the system, and the Fold5 again. Each round runs every LiteRT configuration,
then ggml's `cp_verify_bench` on the same device, so each bar comes from its own device's ggml.

| Clean, 30 runs a round | Tab S9, 3 rounds | Fold5, 2 rounds |
|---|---|---|
| ggml q8_0, one row | 3.98 / 4.03 / 3.70 / 3.80 ms (median 3.89) | 4.42 / 3.83 / 3.75 ms (median 3.83) |
| ggml q8_0, 4 rows | 4.81 / 4.98 / 3.19 / 4.77 ms | 5.49 / 4.84 / 5.80 ms |
| LiteRT int8, one row, warmed | **6.56 ms** (6.52 / 6.61 / 6.56) | **8.29 ms** (8.70 / 7.87) |
| LiteRT int8, heads then `v4`, warmed | **6.87 ms** (6.87 / 6.87 / 6.80); heads 0.06 to 0.09 ms each | **8.98 ms** (8.86 / 9.10) |
| LiteRT int8, `v4` alone, warmed | 6.89 ms | not run |
| LiteRT int8, heads then `v8`, warmed | 7.78 ms; seven heads 0.45 ms | not run |
| LiteRT int8, back to back after `v1`, `v2` (`v4` / `v8`) | 6.84 / 7.89 ms | 7.17 / 9.54 ms |

Warm-up does not explain the gap on the Fold5: warmed, the verify after the heads is 8.98 ms there, and 6.87 ms on
the S9 with or without heads. What stays true on both devices: per-call overhead is negligible, the heads do not slow
the verify after them, and LiteRT's one row is far slower than ggml's.

The acceptances are the ones recorded for #722 and #724: 1.745 codes a pass for a K=4 chain, 1.78 for K=8, and about
1.85 for the best 8-row tree (the K=4 chain plus 0.10). The gate asks for both baselines:

* **(a) Against ggml's one row** (the code predictor stays on ggml, the verify moves to LiteRT):
  `verify < ggml one row × codes − drafter`.
* **(b) Against LiteRT's own one row** (the whole code predictor moves to LiteRT). This baseline only applies if
  LiteRT's one row is the faster one, and it is not: 6.56 ms against ggml's 3.89 on the S9, 8.29 against 3.83 on the
  Fold5. A predictor wholly on LiteRT would run each code 1.7x to 2.2x slower before any speculation.

| Pass | (a) bar, S9 | LiteRT verify, S9 | (a) bar, Fold5 | LiteRT verify, Fold5 | Meets (a) |
|---|---|---|---|---|---|
| K=4 chain, 1.745 | 3.89 × 1.745 − 0.21 = **6.58 ms** | 6.87 ms | 3.83 × 1.745 − 0.15 = **6.53 ms** | 8.98 ms | no |
| K=8 chain, 1.78 | 3.89 × 1.78 − 0.45 = **6.47 ms** | 7.78 ms | **6.37 ms** or less | not run | no |
| 8-row tree, about 1.85 | **6.75 ms** or less | 7.78 ms | **6.63 ms** or less | not run | no |

Under (b), a K=4 chain on LiteRT would be (6.87 + 0.21) / 1.745 = 4.06 ms a code on the S9: 1.6x faster than LiteRT's
own one row, but still 4% slower than ggml's one row with no speculation. So (b) does not pay either, and moving the
code predictor to LiteRT outright is not a speedup on these phones.

**Speculative codebooks have reached their practical maximum on mobile CPU: none of K=4, K=8 or an 8-row tree meets
the bar on either device, against either baseline**, and the best case (K=4 on LiteRT int8, S9) is 4% short before
host-side sampling and acceptance, two runtimes in one frame, and int8 accuracy, none of which is measured. The earlier
"about 5%" came from the void rounds above. Pipelining the drafts is not possible for a chain (a pass's first draft
needs the code the previous pass accepted), and LiteRT's Kotlin options expose no thread affinity. Reopen only if a
LiteRT frame (#583) shows a per-row cost well under ggml's.

The one-row path's slowness is a thread split, not overhead: `v1` gains little from a second thread while `v2` does.
That is XNNPACK's choice for a one-row fully connected layer and is not exposed through LiteRT's CPU options.

`cycle`, `warm`, `xnnflags` and `wcache` are the bench app's extras for this; `--layers` and `--heads` are the export's.

## Reproduce

```sh
# Export, check against torch (the convert environment of #582)
python3 scripts/litert/cp_verify_export.py SNAPSHOT_DIR cp_verify_int8.tflite --quant int8 --check   # also fp16, fp32
# Time on the phone
gradle -p android -Pggtts.litertBench=true -Pggtts.jniLibs=<empty dir> -Pggtts.meta=<empty dir> :litert-bench:assembleDebug
adb install android/litert-bench/build/outputs/apk/debug/litert-bench-debug.apk
adb push cp_verify_int8.tflite /sdcard/Android/data/ggtts.litertbench/files/
adb shell am start -W -n ggtts.litertbench/.LiteRtBench --es model /sdcard/Android/data/ggtts.litertbench/files/cp_verify_int8.tflite \
    --es accel cpu --ei threads 4 --ei runs 30 --es signatures v1,v2,v4,v8,head --es tag cpu-int8-r1
# ggml, from cargo ndk's output pushed with the ggml libraries and libc++_shared.so
LD_LIBRARY_PATH=. ./cp_verify_bench talker.gguf --threads 4 --iters 30
```

[^story]: Run the Qwen3-TTS talker and code predictor on LiteRT, issue 585.
[^codec]: [The LiteRT codec decoder on a phone](/research/litert-codec-on-the-phone.md).
[^verify]: The code predictor's k-row verify cost, issue 722.
