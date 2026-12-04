---
type: Research Finding
title: The 1.7B talker step on the phone NPU
description: On a Galaxy Z Fold5 (Snapdragon 8 Gen 2) a 1.7B talker step through LiteRT on Qualcomm's NPU matches torch, but costs about 3.15 ms a layer, about 88 ms for 28 layers against ggml's 44.5 ms on 4 CPU threads, and int8 weights do not make it faster, so the talker stays on the CPU.
tags: [android, qwen3-tts, litert, npu, talker, speed]
status: draft
generated: { by: claude-code/opus-5.5, at: 2026-12-03T22:20:00-07:00 }
sources:
  - { id: story, resource: "https://github.com/dandelion-love/ggtts/issues/795", title: "Measure one 1.7B talker step on a phone's NPU against ggml (issue 795)" }
  - { id: npu, resource: "/research/npu-verify-on-the-phone.md", title: "The code predictor's k-row verify on the phone NPU" }
  - { id: profile, resource: "https://github.com/dandelion-love/ggtts/blob/rc/docs/android/data/frame-profile-2026-11-29/README.md", title: "Fold5 frame profile, 2026-11-29" }
---
# The 1.7B talker step on the phone NPU

Measured 2026-12-03 on a Samsung Galaxy Z Fold5 (SM-F946W, Snapdragon 8 Gen 2, Hexagon V73), plugged in, thermal
status 0 before and after every run. For #795.[^story] The code predictor's pass lost on the NPU because the NPU's
fixed cost outweighed a small graph.[^npu] A talker step is about 23 times as large (28 layers at hidden 2048), so the
fixed cost matters less. The question here is whether the NPU then streams the weights faster than ggml does on the
CPU. ggml's talker step runs close to the phone's memory bandwidth.[^profile]

## What ran

* **The step.** `scripts/litert/talker_step_export.py` builds one row through the talker's decoder layers against a
  320-slot KV cache, then the final norm and the codec head. It uses the code predictor's layer code, with
  grouped-query attention written as a reshape (#756). It returns the codec logits, the hidden row and the new row's k
  and v, so the cache input stays in place between steps.
* **Partial layers.** A flatbuffer holds at most 2 GB, and 28 fp32 layers are 5.6 GB. So 4 layers (831 MB) and 8
  layers (1.64 GB) were exported, and 28 is extended along the line through them.
* **Weights.** Taken from the 1.7B base checkpoint. ggml ran the published 1.7B v0.0.5 q8_0 talker, which has the same
  shapes.
* **Rounds.** Three rounds, each with:
  * the NPU at 4 layers, 8 layers and 4 layers int8, 30 runs each after 3 warm-up runs (LiteRT 2.4.1,
    `disableAutoFallbackToCpu`, HTP burst);
  * a full render of the profile line with ggml (timed build, 4 threads, `android_armv8.6_1`, seed 20261129, 129
    frames), whose `talker_step_ns / talker_steps` is ggml's step.

## Parity first

The NPU's outputs were compared with torch on a real case. 48 cache slots were filled by stepping the same layers over
codec-embedding rows of random codes, and the step ran at position 48. `--compare` (`talker_parity.py`) correlates
each output and refuses a missing one, a wrong size, and an undefined correlation. An all-zero output gives NaN, which
a plain minimum passed until review caught it; `test_talker_parity.py` plants that case.

| Export | logits | hidden | new k | new v | gate (min 0.999) |
|---|---|---|---|---|---|
| 4 layers, fp32 export | 0.99933 | 0.99933 | 0.99995 | 0.99967 | pass |
| 8 layers, fp32 export | 0.99945 | 0.99925 | 0.99974 | 0.99904 | pass |
| 4 layers, int8 weights | 0.99856 | 0.99872 | 0.99990 | 0.99929 | **refused** |

LiteRT's CPU matched torch to within 4.6e-4 on values up to 179 at both layer counts.

## Timing

| | round 1 | round 2 | round 3 | median |
|---|---|---|---|---|
| NPU, 4 layers | 12.08 | 12.08 | 12.39 | 12.08 ms |
| NPU, 8 layers | 24.69 | 24.96 | 24.62 | 24.69 ms |
| NPU, 4 layers, int8 | 11.85 | 11.80 | 11.79 | 11.80 ms |
| per layer (8 − 4) / 4 | 3.15 | 3.22 | 3.06 | 3.15 ms |
| **NPU, 28 layers (extended)** | 87.7 | 89.4 | 85.8 | **87.7 ms** |
| **ggml talker step, 4 threads** | 42.32 | 45.49 | 44.50 | **44.5 ms** |
| NPU against ggml, same round | +107% | +96% | +93% | **+97%** |

The intercept of the line is under 1 ms (−0.8 to +0.2), so a step is all layers. ggml's audio was byte-identical
across the three rounds (`51ee5f8e…`), as in the frame profile.[^profile]

## Verdict

* **The talker does not pay on the NPU. It takes about twice ggml's time.** The stop rule asked for at least 10% under
  ggml. The NPU is 97% over.
* **The NPU streams no faster than the CPU.** A layer is about 50M weights. 3.15 ms a layer is about 32 GB/s if the
  NPU holds them in fp16, the same rate ggml reaches on q8_0 (33 GB/s).[^profile] Here it moves twice the bytes, so it
  takes twice the time. That fp16 is what the NPU runs is inferred from the timing. It was not read from the compiled
  graph.
* **int8 weights do not help.** The int8 export ran in the same time (11.80 against 12.08 ms) and failed the parity
  gate. Through LiteRT's dynamic-range int8 the NPU appears to widen the weights. A statically quantized graph
  (w8a16 through Qualcomm's own tools) was not tried. It would need a calibration set and a second toolchain. If it
  halved the bytes, the step would still be about 44 ms: even with ggml, not 10% under.
* **Not checked:**
  * the cache write between steps (left in place here);
  * the KV cache at its real length per step;
  * the Tab S9.

  None of these could close a 2x gap.

## Reproduce

```bash
# Host (the litert-torch environment): exports, a case, and LiteRT CPU against torch
python3 scripts/litert/talker_step_export.py $SNAP talker_l4.tflite --layers 4 --case case4 --check
python3 scripts/litert/talker_step_export.py $SNAP talker_l8.tflite --layers 8 --case case8 --check
python3 scripts/litert/talker_step_export.py $SNAP talker_l4_int8.tflite --layers 4 --quant int8
# Phone: the NPU bench (ggtts.litertbench.npu, see the code predictor page), per model
#   ... ggtts.litertbench.Main libs=$L model=$F/talker_l4.tflite accel=npu signatures=step runs=30 warm=3 \
#       inputs=$O/case4 out=$O tag=n4
# Parity against torch, refusing a missing output
python3 scripts/litert/talker_step_export.py --compare case4 n4
```

[^story]: Measure one 1.7B talker step on a phone's NPU against ggml, issue 795.
[^npu]: The code predictor's k-row verify on the phone NPU.
[^profile]: Fold5 frame profile, 2026-11-29: talker step 45.18 ms at 33.3 GB/s.
