---
type: Research Finding
title: The code predictor's k-row verify on the phone NPU
description: On a Galaxy Z Fold5 (Snapdragon 8 Gen 2) LiteRT runs the code predictor's verify pass whole on Qualcomm's NPU, matching torch only once grouped-query attention is written as a reshape; a pass then costs about 4.2 ms at 1 to 8 rows against ggml's 2.94 ms one row, so a K=4 chain meets the speculative bar by about 9% with its heads on the CPU, before costs not yet measured, and K=8 does not.
tags: [android, qwen3-tts, litert, npu, code-predictor, speculative, speed]
status: draft
generated: { by: claude-code/opus-5.5, at: 2026-12-03T20:30:00-07:00 }
sources:
  - { id: story, resource: "https://github.com/dandelion-love/ggtts/issues/756", title: "Measure the code predictor's batched verify cost on the phone NPU (issue 756)" }
  - { id: cpu, resource: "/research/litert-verify-on-the-phone.md", title: "The code predictor's k-row verify on LiteRT, on a phone" }
  - { id: frame, resource: "/research/cp-frame-on-the-phone.md", title: "Where a 1.7B frame's time goes on the phone" }
---
# The code predictor's k-row verify on the phone NPU

Measured 2026-12-03 on a Samsung Galaxy Z Fold5 (SM-F946W, Snapdragon 8 Gen 2, Hexagon V73), plugged in. For
#756.[^story] On the CPU, a LiteRT verify pass is flat to 8 rows but its one row is slow, so speculative codebooks did
not pay.[^cpu] An NPU is built for a flat cost per pass. The question is whether that cost is low enough.

## Runtime

* **LiteRT 2.4.1**, `Accelerator.NPU` with automatic CPU fallback off, so a graph the NPU cannot run whole is refused
  rather than timed on the CPU. The HTP is set to burst.
* **The model is compiled on the phone.** `litert-npu-runtime-qualcomm` (Apache-2.0) supplies LiteRT's dispatch and
  compiler plugin. `com.qualcomm.qti:qnn-runtime:2.52.0` supplies Qualcomm's QNN HTP libraries. No host SDK is needed.
  Compiling takes 8.1 to 9.8 s at load and puts every op on the NPU in one partition.
* **Licence.** The QNN runtime is under Qualcomm's AI Stack License: revocable, with an indemnity, and redistributable
  only as object code inside an app. It was accepted for benchmarking only. The bench pulls it in only when built with
  `-Pggtts.litertNpu=true`, under its own package name (`ggtts.litertbench.npu`). Nothing here ships it.
* **Run from the shell.** The bench's `Main` entry runs from `adb shell` through `app_process`. Samsung's freezer
  stopped the activity whenever the screen locked.

## Parity, and the export it needed

The gate is a correlation of at least 0.999 against a reference, before any timing.
`scripts/litert/cp_npu_case.py` builds the inputs the model actually sees: codec embeddings through the 1.7B's
projection, with a cache the predictor filled itself. It writes torch's outputs beside them. The bench reads them
with `inputs=DIR`, and `scripts/litert/cp_npu_parity.py` compares every output. Hidden outputs are compared row by row.
Caches are compared over the slots the pass writes.

* **As exported for the CPU, the NPU's hidden output is wrong.** Its correlation with torch is -0.04 to 0.03 at every
  row count, while the caches match. Cutting the graph inside layer 0 showed where:
  * q after its norm and RoPE matches (1.000000).
  * The attention scores saturate at ±11,576 (correlation 0.67, mostly from the mask).
  * The softmax is wrong, and the attention output is a constant 98,304.
  * The q·Kᵀ product overflows because K and V reach it through `repeat_interleave`, which expands the 8 KV heads to
    16.
* **Not fp16 overflow.** Activation peaks on real inputs are at most 20 in the residual and 40 in the MLP. Dividing
  each RMS norm's input by 256 changed nothing on the NPU.
* **`--gqa reshape` fixes it.** It groups q's heads onto the KV heads by a reshape (`[1, 16, k, 128]` to
  `[1, 8, 2k, 128]`), which is the same function. The CPU matches torch to 2e-6 either way.
* **On the NPU, against torch:**

| Signature | Hidden, worst row | k cache, written slots | v cache, written slots |
|---|---|---|---|
| v1 | 0.999992 | 0.999985 | 0.999984 |
| v2 | 0.999980 | 0.999993 | 0.999987 |
| v4 | 0.999974 | 0.999988 | 0.999975 |
| v8 | **0.999942** | 0.999992 | 0.999980 |
| head (against the CPU) | 1.000000 | | |

* **The gate can fail.** The same script refuses the `repeat` export's NPU run at -0.159.
* **The reference is needed.** A stale export run on both the CPU and the NPU agreed with neither torch nor a fresh
  export. Only the torch reference showed that.

## Cost of one pass

Three rounds, 30 s apart. In each round, 20 timed runs of every NPU signature on the real case. Then ggml's
`cp_verify_bench`, built from this branch (`android_armv8.6_1`, repack), with the 1.7B q8_0 talker: 30 iterations at
each row count, on 1 thread and on 4. Each cell is the median of the three rounds' medians, with the rounds in brackets.
LiteRT CPU's head is one round of 20 runs.

| Rows | NPU trunk | ggml q8_0, 1 thread | ggml q8_0, 4 threads |
|---|---|---|---|
| 1 | 4.18 ms (4.18 / 4.18 / 4.14) | **2.94 ms** (2.90 / 2.94 / 2.96) | 4.14 ms (4.08 / 4.14 / 4.15) |
| 2 | 4.13 ms (4.16 / 4.13 / 4.11) | 5.78 ms | 6.32 ms |
| 4 | 4.18 ms (4.20 / 4.18 / 4.16) | 4.27 ms (4.25 / 4.27 / 4.38) | 5.04 ms (6.54 / 5.04 / 5.00) |
| 8 | 4.30 ms (4.33 / 4.30 / 4.28) | 8.44 ms | 9.17 ms |
| one head | 0.80 ms on the NPU; 0.075 ms on LiteRT's CPU | (inside each row) | |

* **The NPU's cost is flat.** Eight rows cost 1.03 times one row.
* **The NPU's one row is slower than ggml's.** It is 4.18 ms against 2.94 ms on one thread. So moving the whole code
  predictor to the NPU, one row at a time, is 1.42x slower.
* **A head on the NPU costs ten times what it costs on the CPU.** So a pass runs its heads on the CPU.
* **ggml's one row is fastest on one thread.** Four threads give 4.14 ms against 2.94, as on the S9.[^frame]

## Verdict

A speculative pass pays when its cost is below what its accepted codes cost one row at a time:
`pass < one row × codes_per_pass − drafter`. Here:

* the pass is the NPU trunk plus k heads on LiteRT's CPU;
* one row is this phone's ggml figure, 2.94 ms;
* the drafter is K−1 head calls on LiteRT's CPU;
* acceptance is 1.745 codes a pass at K=4 and 1.78 at K=8.

| Chain | Bar | Pass | Meets |
|---|---|---|---|
| K=4, 1.745 | 2.94 × 1.745 − 3 × 0.075 = **4.90 ms** | 4.18 + 4 × 0.075 = **4.48 ms** | **yes, by 0.42 ms (9%)** |
| K=8, 1.78 | 2.94 × 1.78 − 7 × 0.075 = **4.71 ms** | 4.30 + 8 × 0.075 = **4.90 ms** | no |

* **Per code, K=4 on the NPU is about 8% cheaper.** It is (4.48 + 0.23) / 1.745 = 2.70 ms, against 2.94 ms on ggml.
  Against ggml on 4 threads (4.14 ms) the margin is wide. One thread is the better ggml setting, so it is the bar.
* **The margin depends on where the drafter runs.** With ggml's own drafter heads (about 0.8 ms for three),[^cpu] the
  K=4 bar falls to 4.33 ms and the pass does not meet it.
* **The margin is smaller than the costs not yet measured:**
  * writing the two 348 KB caches into the NPU's buffers each pass (here they were written once, outside the timing);
  * moving each row's hidden state to the CPU heads;
  * sampling and acceptance on the host;
  * running two runtimes in one frame beside the talker and decoder.

  Each of these is paid on every pass. A 0.42 ms margin covers them only if together they stay under about 0.1 ms a
  code.
* **What the NPU does change.** Its cost is the first flat verify cost here that a short chain can nearly beat. And it
  leaves the CPU free while it runs, which ggml's one row does not. Whether that is worth building needs a frame that
  overlaps the NPU pass with the talker or decoder. Nothing here measures that.
* **Tab S9: not measured.** It was not connected while this ran. It has the same Snapdragon 8 Gen 2, but its ggml one
  row was 3.89 ms on 4 threads in an earlier clean run.[^cpu]

## Reproduce

```sh
# Export with grouped q, and build the case and torch's outputs (host, the litert-torch environment)
python3 scripts/litert/cp_verify_export.py SNAPSHOT_DIR cp_verify_gqa.tflite --quant fp32 --gqa reshape --check
python3 scripts/litert/cp_npu_case.py SNAPSHOT_DIR case/
# The NPU bench, under its own package
gradle -p android -Pggtts.litertBench=true -Pggtts.litertNpu=true -Pggtts.jniLibs=<empty dir> -Pggtts.meta=<empty dir> :litert-bench:assembleDebug
adb install android/litert-bench/build/outputs/apk/debug/litert-bench-debug.apk
adb push cp_verify_gqa.tflite /sdcard/Android/data/ggtts.litertbench.npu/files/
adb push case /data/local/tmp/case
# On the phone (adb shell), for accel=npu and accel=cpu:
#   APK=$(pm path ggtts.litertbench.npu | cut -d: -f2); L=$(dirname $APK)/lib/arm64
#   LD_LIBRARY_PATH=$L ADSP_LIBRARY_PATH=$L CLASSPATH=$APK app_process /system/bin ggtts.litertbench.Main libs=$L \
#     model=/sdcard/Android/data/ggtts.litertbench.npu/files/cp_verify_gqa.tflite accel=npu \
#     signatures=v1,v2,v4,v8,head runs=20 inputs=/data/local/tmp/case out=/data/local/tmp/out tag=npu
adb pull /data/local/tmp/out .
cp case/torch-* out/
python3 scripts/litert/cp_npu_parity.py out torch npu      # exits 1 below 0.999
# ggml's one row on the same phone
adb shell 'cd /data/local/tmp/b && LD_LIBRARY_PATH=. ./cp_verify_bench talker-1.7b-q8_0.gguf --threads 1 --iters 30 --rows 1,2,4,8'
```

[^story]: Measure the code predictor's batched verify cost on the phone NPU, issue 756.
[^cpu]: The code predictor's k-row verify on LiteRT, on a phone.
[^frame]: Where a 1.7B frame's time goes on the phone.
