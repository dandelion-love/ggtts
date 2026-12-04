---
type: Research Finding
title: The code predictor's k-row verify on the phone NPU
description: On a Galaxy Z Fold5 (Snapdragon 8 Gen 2) LiteRT runs the code predictor's verify pass whole on Qualcomm's NPU, matching torch only once grouped-query attention is written as a reshape; the NPU's part costs about 4.2 ms at 1 to 8 rows, but a whole speculative pass with its heads on the CPU costs 3.18 ms a code at K=4 against ggml's 2.95 ms one row, so speculation does not pay on the NPU either. One batched head call with int8 heads brings K=4 to 2.93 ms a code, 4.9% under ggml's 3.08 in the same rounds, short of the 5% that would justify a second runtime. On a Tab S9 the same pass reads 2.87 ms a code against ggml's 3.09, 7.2% under.
tags: [android, qwen3-tts, litert, npu, code-predictor, speculative, speed]
status: draft
generated: { by: claude-code/opus-5.5, at: 2026-12-03T23:40:00-07:00 }
sources:
  - { id: story, resource: "https://github.com/dandelion-love/ggtts/issues/756", title: "Measure the code predictor's batched verify cost on the phone NPU (issue 756)" }
  - { id: cpu, resource: "/research/litert-verify-on-the-phone.md", title: "The code predictor's k-row verify on LiteRT, on a phone" }
  - { id: spec, resource: "https://github.com/dandelion-love/ggtts/issues/793", title: "Test K=4 speculation with the NPU verify in a whole render (issue 793)" }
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
* **Pins.** Both artefacts are pinned by version in `android/litert-bench/build.gradle.kts`. Their sha256 hashes are
  recorded there, as downloaded on 2026-12-03, but not verified by the build: the project has no Gradle dependency
  verification, and turning it on for two artefacts would need an entry for every other dependency.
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
The head on LiteRT's CPU here is one round of 20 runs. The whole pass below times it again, three rounds, in place.

| Rows | NPU trunk | ggml q8_0, 1 thread | ggml q8_0, 4 threads |
|---|---|---|---|
| 1 | 4.18 ms (4.18 / 4.18 / 4.14) | **2.94 ms** (2.90 / 2.94 / 2.96) | 4.14 ms (4.08 / 4.14 / 4.15) |
| 2 | 4.13 ms (4.16 / 4.13 / 4.11) | 5.78 ms | 6.32 ms |
| 4 | 4.18 ms (4.20 / 4.18 / 4.16) | 4.27 ms (4.25 / 4.27 / 4.38) | 5.04 ms (6.54 / 5.04 / 5.00) |
| 8 | 4.30 ms (4.33 / 4.30 / 4.28) | 8.44 ms | 9.17 ms |
| one head | 0.80 ms on the NPU; 0.075 ms on LiteRT's CPU, alone (one round) | (inside each row) | |

* **The NPU's cost is flat.** Eight rows cost 1.03 times one row.
* **The NPU's one row is slower than ggml's.** It is 4.18 ms against 2.94 ms on one thread. So moving the whole code
  predictor to the NPU, one row at a time, is 1.42x slower.
* **A head on the NPU costs ten times what it costs on the CPU.** So a pass runs its heads on the CPU.
* **ggml's one row is fastest on one thread.** Four threads give 4.14 ms against 2.94, as on the S9.[^frame]

## Verdict

A speculative pass pays when it costs less per accepted code than ggml's one row. Acceptance is 1.745 codes a pass at
K=4 and 1.78 at K=8. One row is this phone's ggml figure on one thread, its fastest setting.

### From the parts timed above (not enough)

Taking the trunk from the table and a head at 0.075 ms (one round, timed alone):

| Chain | Bar: one row × codes − drafter | Pass: trunk + k heads | Meets |
|---|---|---|---|
| K=4 | 2.94 × 1.745 − 3 × 0.075 = 4.90 ms | 4.18 + 4 × 0.075 = 4.48 ms | yes, by 0.42 ms (9%) |
| K=8 | 2.94 × 1.78 − 7 × 0.075 = 4.71 ms | 4.30 + 8 × 0.075 = 4.90 ms | no |

That sum leaves out every cost around the trunk. A head counted seven times at K=4 also means that a head of 0.135
ms instead of 0.075 would erase the margin. So the pass was timed whole.

### A whole pass, timed (the verdict)

The bench's `spec=K` loop runs a pass as a frame would, on the real case, with the `--gqa reshape` export:

1. copy the previous pass's cache outputs into the cache inputs (2 × 348 KB);
2. write the rows' embeddings, positions and mask;
3. run `v<K>` on the NPU;
4. read the hidden rows back;
5. run one head per row on LiteRT's CPU (4 threads), with an argmax over its 2048 logits;
6. run K−1 more head calls for the next pass's drafts.

Three rounds of 20 passes after 20 warm-up passes, 30 s apart. Each round also ran ggml's `cp_verify_bench` on one
thread. Each cell is the median of the rounds' medians, with the rounds in brackets.

| Part (ms) | K=4 | K=8 |
|---|---|---|
| cache copy | 0.19 (0.24 / 0.18 / 0.19) | 0.20 (0.23 / 0.19 / 0.20) |
| write embeddings, positions, mask | 0.004 | 0.005 |
| NPU trunk | 4.20 (4.28 / 4.17 / 4.20) | 4.31 (4.37 / 4.31 / 4.31) |
| read the hidden rows | 0.012 | 0.017 |
| K heads, with argmax | 0.74 (0.76 / 0.74 / 0.62) | 1.22 (1.27 / 1.22 / 0.97) |
| K−1 drafter heads | 0.39 (0.44 / 0.39 / 0.37) | 0.95 (1.07 / 0.95 / 0.79) |
| **whole pass** | **5.55** (5.82 / 5.55 / 5.42) | **6.65** (7.00 / 6.65 / 6.30) |
| **per code** | 5.55 / 1.745 = **3.18** | 6.65 / 1.78 = **3.74** |
| ggml q8_0 one row, 1 thread | **2.95** (3.09 / 2.95 / 2.93) | 2.95 |
| **against ggml** | **+7.9%: does not pay** | **+26.6%: does not pay** |

* **Speculative codebooks do not pay on the NPU either.** At K=4 a code costs 3.18 ms against ggml's 2.95 ms one row.
* **The trunk is not what fails.** The trunk and the cache copy together are 4.40 ms, which alone would be 2.52 ms a
  code.
* **The heads take the margin.** In a pass, a head costs about 0.185 ms (0.74 / 4). That covers writing its 1,024
  inputs, the call, reading back 2,048 logits and the argmax. Timed alone the call was 0.075 ms. At K=4 the seven
  head calls cost 1.13 ms.
* **One head call per pass, with int8 heads, was then measured.** It misses the bar by a tenth of a point; see below.
* **ggml's own drafter heads would not help.** They cost about 0.8 ms for three,[^cpu] twice the CPU heads here.
* **Tab S9: measured later,** for the int8 `hb4` pass only; see the Tab S9 section below.

### One head call per pass, and int8 heads (#793)

The heads above were timed with head 0's weights on every call, so its 8 MB of fp32 weights stayed in the CPU's cache.
A real pass reads K verify heads and K - 1 drafter heads, each its own 8 MB. `--batched-heads` exports `hb<K>`, which
takes the K hidden rows and returns all K verify rows and the K - 1 draft rows (from the last row) in one call. Its
weights are heads 0..K-1 to verify and 1..K-1 to draft. The bench's `batch=true` times it in place of the separate
calls. `heads=<file>` loads the heads from a second model on the CPU (`--heads-only`), so they can be int8 or fp16
while the trunk stays fp32 on the NPU.[^spec]

Three rounds of 20 passes each, ggml's one row in every round. Each cell is the median of the rounds' medians:

| K=4 heads | heads (ms) | whole pass (ms) | per code (ms) | against ggml in the same rounds |
|---|---|---|---|---|
| head 0 seven times, fp32 (as above) | 0.58 + 0.37 | 5.35 | 3.06 | +1.2% (ggml 3.03) |
| one `hb4` call, fp32, batched matmul | 1.54 + 0.03 | 6.09 | 3.49 | +16.9% (ggml 2.99) |
| one `hb4` call, fp32, one FC op a row | 1.57 + 0.03 | 6.08 | 3.48 | +15.1% (ggml 3.03) |
| one `hb4` call, fp16 heads | 1.59 + 0.03 | 6.15 | 3.53 | +14.5% (ggml 3.08) |
| **one `hb4` call, int8 heads** | **0.64 + 0.03** | **5.11** | **2.93** | **−4.9% (ggml 3.08)** |
| one `hb8` call, int8 heads (K=8) | 1.18 + 0.07 | 5.85 | 3.29 | +6.7% (ggml 3.08) |

* **Seven different heads cost about 1.5 ms in fp32,** about 59 MB read from memory. Batching the call does not change that,
  and neither does the form of the op. fp16 weights ran at fp32's speed on LiteRT's CPU here.
* **int8 heads cut the bytes by four and the heads to 0.64 ms.** The pass is then 5.11 ms and a code 2.93 ms, 4.9%
  under ggml's 3.08 in the same rounds. ggml's own one row read 2.99 and 3.03 in the earlier sweeps, and against those
  the margin is 2 to 3%.
* **Does not pay, under the stop rule set before this ran:** speculation on the NPU had to come in at least 5% under ggml
  per code. It does not, and the margin it has is inside ggml's own spread between sweeps.
* **What the number leaves out, all against the NPU:** sampling (an argmax here), the talker and decoder sharing the
  CPU, and acceptance under int8 heads. The 1.745 codes a pass were measured with exact heads. Here int8 `hb` heads
  agree with fp32 on the argmax of 94.3% of rows on Gaussian hidden states, and on all of the real case's rows
  (`argmax_sum` 230720 both ways).
* **Batching hurts K=8,** whose 15 heads read 2.2x the bytes of K=4's 7.

### The same pass on a Tab S9

Measured 2026-12-03 on a Samsung Galaxy Tab S9 (SM-X710, Snapdragon 8 Gen 2), plugged in, with the same exports and
bench as the Fold5's int8 row above.[^story]

* **Parity passes on both accelerators.** Against torch's case, the NPU's worst correlation is 0.999942 (`v8`'s
  output, max relative difference 1.7e-2) and LiteRT's CPU reads 1.000000 throughout, against the 0.999 bar.
* **One `hb4` call with int8 heads:** three rounds of 20 passes, ggml's one row (4 threads) in every round.

| round | whole pass (ms) | per code (ms) | ggml one row (ms) | against ggml |
|---|---|---|---|---|
| 1 | 5.037 | 2.886 | 2.973 | −2.9% |
| 2 | 5.007 | 2.869 | 3.098 | −7.4% |
| 3 | 4.962 | 2.843 | 3.093 | −8.1% |
| median | **5.007** | **2.869** | **3.093** | **−7.2%** |

* **It clears the 5% stop rule on the S9, and only just.** Round 1 alone did not, and the Fold5's same row came in at
  −4.9%. Two phones of the same chip straddle the bar, so the margin is about the size of the spread between devices
  and between sweeps.
* **The NPU trunk took 4.21 ms, as on the Fold5 (about 4.2);** the int8 heads took 0.48 to 0.55 ms. Every round's
  `argmax_sum` is 230720, as on the Fold5. A code is the pass over the 1.745 codes a pass accepts.
* The phone ran at 52.8 to 54.0 °C. Model creation took about 8.4 s and the process peaked at 2.47 GB resident.
* **What it leaves out** is what the Fold5 row leaves out: sampling, the talker and decoder sharing the CPU, and
  acceptance under int8 heads.
* **Not integrated.** The code predictor is about half a frame, so 7% of it is 3 to 4% of generation. That is
  inside the rounds' spread, the Fold5 does not clear the bar, and it would bring an NPU runtime into the APK.
  Speculative decoding is closed on every path.[^story]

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
python3 scripts/litert/cp_npu_parity.py out torch npu      # exits 1 below 0.999 or on a missing output
python3 scripts/litert/test_cp_npu_parity.py              # the gate's planted failures
# A whole speculative pass: add spec=4 (or 8) warm=20 runs=20 to the Main line above, accel=npu
# One head call (#793): export with --batched-heads fc, and heads-only models with
#   python3 scripts/litert/cp_verify_export.py $SNAP cp_heads_int8.tflite --rows 4 8 --quant int8 --batched-heads fc --heads-only --check
# then add batch=true heads=/sdcard/Android/data/ggtts.litertbench.npu/files/cp_heads_int8.tflite
# ggml's one row on the same phone
adb shell 'cd /data/local/tmp/b && LD_LIBRARY_PATH=. ./cp_verify_bench talker-1.7b-q8_0.gguf --threads 1 --iters 30 --rows 1,2,4,8'
```

[^story]: Measure the code predictor's batched verify cost on the phone NPU, issue 756.
[^cpu]: The code predictor's k-row verify on LiteRT, on a phone.
[^frame]: Where a 1.7B frame's time goes on the phone.
