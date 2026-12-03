---
type: Research Finding
title: The Qwen3-TTS talker on LiteRT, on a phone
description: "On a Galaxy Tab S9, no LiteRT export of the 0.6B talker steps faster than ggml's q8_0 (16.4 ms): channelwise int8 on the CPU is 24.8 ms and fails parity, Google's blockwise int4 is 20.1 ms and fails it worse, and fp16, the one format that matches torch, is 56 ms on the CPU and 33.7 ms on the GPU, where 8 rows cost what 1 does."
tags: [android, qwen3-tts, litert, talker, speed, quantization]
status: draft
generated: { by: claude-code/opus-5.5, at: 2026-12-02T23:55:00-07:00 }
sources:
  - { id: story, resource: "https://github.com/dandelion-love/ggtts/issues/585", title: "Run the Qwen3-TTS talker and code predictor on LiteRT (issue 585)" }
  - { id: epic, resource: "https://github.com/dandelion-love/ggtts/issues/581", title: "Run Qwen3-TTS stages on LiteRT on Android (issue 581)" }
  - { id: verify, resource: "/research/litert-verify-on-the-phone.md", title: "The code predictor's k-row verify on LiteRT, on a phone" }
  - { id: recipe, resource: "https://github.com/google-ai-edge/litert-samples/tree/18bd7743e24e7c72ba89f7f4c39e5fd3b3b3400a/models/qwen/qwen3_tts/converted", title: "Google's Qwen3-TTS LiteRT recipe, at the pin codec_export.sh uses" }
---
# The Qwen3-TTS talker on LiteRT, on a phone

Measured 2026-12-02 on a Samsung Galaxy Tab S9 (SM-X710, Snapdragon 8 Gen 2), plugged in, 4 threads, for #585.[^story]
The question: with the code predictor's speculation closed,[^verify] does the other half of a frame, the talker's step,
run faster on LiteRT than on ggml, and is its cost per row flat enough to reopen speculation?

## What was compared

* **LiteRT:** `scripts/litert/talker_export.py` turns the 0.6B talker into a standard Qwen3 checkpoint with Google's
  recipe[^recipe] (its multimodal RoPE reduces to standard RoPE; the recipe verifies that bit-exact) and exports it
  with litert-torch's stock LLM exporter: a 512-slot cache, a `decode` signature (one row) and `prefill_2`,
  `prefill_4`, `prefill_8` (k rows at once with a mask over the cache, the talker's k-row pass; they return the cache
  and no logits). Four weight formats: fp32, fp16 (float casting), channelwise int8 (`dynamic_wi8_afp32`) and the
  recipe's own `BOCTAV4` (int4 in blocks of 32 with OCTAV scales). Timed with the `android/litert-bench` app:
  the signatures round-robin after 20 warm-up rounds, 30 runs each, 3 launches 20 s apart; the figure is the median of
  the launches' medians of LiteRT's native time.
* **ggml:** `ggtts-render` with a 0.6B q8_0 talker on the same device in the same session, one line of 93 frames, 4
  renders, `--timing-report`'s talker step time divided by its steps. The two are not the same measurement: ggml's is
  each step of a real render, LiteRT's a step from a zeroed cache with zero inputs. A step's cost does not depend on
  the values, and LiteRT's cache is the full 512 slots either way.

## Parity against torch

`talker_export.py --check` feeds 32 frame-shaped rows (each the sum of a frame's 16 codebook embeddings, for random
codes) through torch and through the file's `decode` with the cache carried, then each `prefill_<k>` followed by one
`decode` row. Correlation of the codec logits after an 8-row warm-up, and top-1 agreement:

| Format | File | `decode` codec corr | hidden corr | top-1 | after `prefill_2/4/8` |
|---|---|---|---|---|---|
| fp16 | 897 MB | **1.000000** | 1.000000 | 100% | 1.000000 |
| int8, channelwise | 468 MB | 0.943 | 0.970 | 58% | 0.947 / 0.952 / 0.956 |
| int4, blockwise 32 (`BOCTAV4`) | 258 MB | 0.657 | 0.755 | 25% | 0.705 / 0.697 / 0.702 |

Only fp16 clears 0.999. Channelwise int8 is the default the recipe warns against for Qwen3 decoders. ai-edge-quantizer
0.7.0 accepts a blockwise int8 recipe and leaves the weights float (the file comes out at fp32's size), so ggml's
q8_0 layout has no LiteRT counterpart here. With Gaussian rows instead of frame-shaped ones every quantized format
reads worse (int8 0.88, int4 0.30), because the logits are flat; the unquantized fp32 file (1.79 GB) reads 1.000000
on those.

## Cost of a step

| Path | 1 row | 2 rows | 4 rows | 8 rows | Peak memory |
|---|---|---|---|---|---|
| ggml q8_0 CPU | **16.4 ms** (16.35 / 16.40 / 16.01 / 16.54) | | | | |
| LiteRT int8 CPU | 24.8 ms (24.87 / 24.79 / 24.29) | 24.6 | 25.8 | 34.1 | 3.2 GB |
| LiteRT int4 CPU | 20.1 ms (20.18 / 20.04 / 20.14) | 22.3 | 23.8 | 36.7 | 2.3 GB |
| LiteRT fp16 CPU | 56.3 ms (one launch, `decode` only) | | | | 7.7 GB |
| LiteRT fp16 GPU | 33.7 ms (33.51 / 33.65 / 33.84) | 36.8 | 30.9 | 31.7 | 7.2 GB |
| LiteRT int8 GPU | 26.1 ms (one launch) | 30.8 | 23.7 | 25.1 | 3.6 GB |

A full fp16 CPU launch with the prefill signatures did not finish. The bench app was gone after several minutes
with no result, most likely killed for memory, since `decode` alone peaked at 7.7 GB. The GPU
creates in 15 to 20 s, and its output was not checked on the device.

## Reading

* **No LiteRT talker beats ggml.** The fastest, int4 on the CPU, is 1.2x ggml's step and does not match torch. The
  one format that matches, fp16, is 3.4x on the CPU and 2.1x on the GPU. A frame on this tablet is about 16 ms of
  talker and 56 ms of code predictor on ggml, so moving the talker to LiteRT would make frames slower in every
  format measured.
* **The GPU's cost is flat in rows, the CPU's is not.** On the GPU, 8 rows cost what 1 does (31.7 against 33.7 ms,
  fp16). On the CPU it is flat to 4 rows and then grows by 1.4 to 1.8x at 8. But flat on the GPU means 8 rows in
  about two ggml steps. That pays only if one pass accepts more than about 2 frames, and the talker has no drafter
  for whole frames.
* **It does not reopen the code predictor's speculation.** That was closed on the code predictor's own per-row cost,
  and the talker runs on a different graph.[^verify] Nothing here changes that cost.
* **Nothing is captured to follow.** The paths that would make the talker pay on LiteRT are a blockwise int8 that
  ai-edge-quantizer cannot write today, or a GPU step under 16 ms, which fp16 misses by 2x. Neither is a story to
  build now. Reopen if a LiteRT or ai-edge-quantizer release writes blockwise int8 that XNNPACK runs, or if the GPU
  step at fp16 halves.

## Reproduce

```sh
# Export and check (the convert environment of codec_export.sh; Python 3.10 works, the script shims typing.Self)
python3 scripts/litert/talker_export.py RECIPE_DIR SNAPSHOT_DIR OUT_DIR --quant fp16 --check   # also int8, int4b32
# Time on the phone: OUT_DIR/talker-fp16/model_quantized.tflite pushed as talker_fp16.tflite
adb shell am start -W -n ggtts.litertbench/.LiteRtBench --es model /sdcard/Android/data/ggtts.litertbench/files/talker_fp16.tflite \
    --es accel gpu --ei threads 4 --ei runs 30 --es signatures decode,prefill_2,prefill_4,prefill_8 --ez cycle true --ei warm 20 --es tag tf16-gpu-R1
# ggml: the talker step time is components.talker_step_ns / components.talker_steps in the timing report
ggtts-render --model talker-0.6b-q8_0.gguf --codec codec-q8_0.gguf --offline --threads 4 --text "$LINE" --seed 20261129 \
    --timing-report t.json --out t.flac
```

[^story]: Run the Qwen3-TTS talker and code predictor on LiteRT, issue 585.
[^verify]: [The code predictor's k-row verify on LiteRT, on a phone](/research/litert-verify-on-the-phone.md).
[^recipe]: Google's Qwen3-TTS LiteRT recipe (litert-samples `models/qwen/qwen3_tts/converted`).
