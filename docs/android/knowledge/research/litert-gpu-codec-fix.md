---
type: Research Finding
title: Why LiteRT's GPU decoded the codec wrong, and the export that fixes it
description: Two ops LiteRT 2.4.1's GPU delegate computes wrong on an Adreno 740, found by bisecting the decoder graph; with both rewritten in the export, the GPU at fp32 matches ggml in every window and decodes 2.5 to 2.9x faster than LiteRT's CPU.
tags: [android, qwen3-tts, litert, codec, decoder, gpu]
status: draft
generated: { by: claude-code/opus-5.5, at: 2026-12-02T23:55:00-07:00 }
sources:
  - { id: phone, resource: "/research/litert-codec-on-the-phone.md", title: "The LiteRT codec decoder on a phone" }
  - { id: export, resource: "/research/litert-codec.md", title: "The Qwen3-TTS codec decoder on LiteRT (the exported file)" }
  - { id: issue, resource: "https://github.com/dandelion-love/ggtts/issues/747", title: "Find why the LiteRT GPU codec decoder gives wrong audio (issue 747)" }
  - { id: option, resource: "https://github.com/dandelion-love/ggtts/issues/758", title: "Let callers decode Qwen3-TTS audio on the phone GPU through LiteRT (issue 758)" }
  - { id: fp16, resource: "https://github.com/dandelion-love/ggtts/issues/759", title: "Decide whether LiteRT's GPU fp16 codec decode sounds right (issue 759)" }
---
# Why LiteRT's GPU decoded the codec wrong, and the export that fixes it

#584 found that LiteRT's GPU delegate decoded the Qwen3-TTS codec about 5.5x faster than its CPU, with wrong audio.[^phone]
At 64 frames the output was uncorrelated with the CPU's; at 128 and 192 frames every sample was -1.0. fp32 precision
gave the same output. This note finds the two ops responsible and fixes both in the export (#747).[^issue]

Measured 2026-12-02 on a Samsung Galaxy Z Fold5 (Snapdragon 8 Gen 2, Adreno 740), LiteRT 2.4.1, through the
`android/litert-bench` app, with ggml's own codes for one 127-frame line (`g1.i32`, as in #584).

## How it was found

`scripts/litert/codec_bisect_export.py` exports the decoder cut after each stage, one signature per cut (`c00` to
`c11`): codebook lookup, `pre_conv`, the transformer, two upsampling blocks, then the seven decoder blocks. The bench
app runs every cut on the CPU and on the GPU (`--ei frames N`). `scripts/litert/codec_bisect_report.py` prints, per
stage, the GPU output's correlation and relative RMS error against the CPU's. The first stage that departs holds the
op. The phone's CPU output is the reference: at 64 frames it matches PyTorch's at correlation 1.000000.

## Fault 1: a broadcast multiply in the ConvNeXt blocks

At 64 frames and fp32 precision, every stage up to the transformer matches the CPU to about 1e-6. The first
upsampling block falls to correlation 0.475. Cutting inside that block (`--fine`):

| Cut inside the first upsampling block | GPU fp32 against CPU |
|---|---|
| transposed conv | 1.00000 |
| ConvNeXt depthwise conv, LayerNorm, `pwconv1` and GELU | 1.00000 at each |
| `pwconv2` alone, `[1, T, C]` | 1.00000 |
| `gamma * pwconv2(x)`, `gamma` of shape `[C]` | **0.066** |

The GPU computes the layer-scale multiply of a `[1, T, C]` tensor by a `[C]` vector wrong. The fix
(`apply_convnext_fix` in `scripts/litert/codec_export_shared.py`) runs the block's pointwise layers channel-first as
1x1 convolutions, with `gamma` folded into the second one's weights and bias. No such multiply reaches the delegate.

## Fault 2: the attention masks, once the sliding window bites

With fault 1 fixed, 64 frames decoded right but 128 and 192 still gave -1.0 everywhere. At 128 frames the transformer
already returns NaN in every element on the GPU, while `pre_conv` before it still matches. Every transformer layer is
a sliding-window layer with a window of 72 frames. Below 73 frames the window masks nothing beyond the causal mask,
which is why 64 frames escaped. transformers builds the masks with the float minimum (-3.4e38). The fix
(`apply_attention_mask_fix`) passes the transformer explicit additive masks with -1e4 instead. Those masks allow the
same keys, `exp(-1e4)` is still 0, and float16 can hold the value.

## Both fixes are the same function

In PyTorch, through the whole decoder on the same codes, the rewritten decoder differs from the original by at most
1.3e-6 (outputs up to 0.52) at 64, 128 and 192 frames. On the phone's CPU, the fixed fp16 file decodes at the same
parity against ggml as before (below).

## Result

The shared fp16 file exported by `codec_export_shared.py` with both fixes (now its default; `--no-gpu-fix` exports
the original graph), sha256 `f51b330d1ad8741a79211a87dbc3e02b3072773e35d8e97bc1b5f28fdf839cf2`.[^export] Three rounds
alternate the arms, with 20 s between arms, 4 threads, 5 runs per signature per round. Each output is checked against
ggml's decode of the same codes, and `scripts/litert/codec_bench_report.py` refuses a speed whose output fails
(correlation below 0.999 or RMS above 0.0024).

| Arm | Parity against ggml | ms per s of audio, `t64` / `t128` / `t192` (median of 3 rounds) | Peak RSS |
|---|---|---|---|
| LiteRT CPU | corr 0.99981, RMS 0.00110 to 0.00117 | 709 / 753 / 869 | 3.3 to 3.4 GB |
| **LiteRT GPU, fp32 precision** | corr 0.99981, RMS 0.00110 to 0.00117 | **262 / 301 / 304** | 2.4 GB |
| LiteRT GPU, fp16 precision | corr 0.974, RMS 0.012: **refused** | (not reported) | 1.6 to 1.7 GB |
| LiteRT GPU fp32, #582's file (no fixes) | corr 0.00001 at `t64`; -1.0 at `t128`, `t192`: **refused** | (not reported) | 2.3 GB |

* **The GPU at fp32 is correct and 2.5 to 2.9x faster than LiteRT's CPU,** with less peak memory, on every window.
  Against #584's ggml decoder on this line (median 1,152 ms per s) that is about 3.8x at `t128`.[^phone]
* **The GPU at fp16 is faster again** (119 ms per s at 64 frames, one run, before this table) **but drifts.** The
  drift starts at `pre_conv` (correlation 0.9989) and the transformer (0.97), and ends at 0.974. A correlation does
  not say whether that is audible. That question is #759, with ASR, spectral checks and a blind listen.[^fp16]
* **Create time is longer on the GPU** (6.0 to 6.4 s against 1.4 to 1.6 s on the CPU), paid once per load.

## What this does not establish

* One phone, one GPU (Adreno 740) and one LiteRT version. Another GPU or delegate version may fail elsewhere. The
  bench refuses wrong output, so run it before trusting a speed on a new device.
* One line of 127 frames. The fixes are exact rewrites, so other codes should behave the same. That is checked in
  PyTorch, not on the phone.
* This is the decoder alone. ggtts decodes on the GPU with `load.codec_runtime litert-gpu` since #758; whole renders,
  and the GPU memory each window costs, are in [ggtts renders with the LiteRT codec decoder on the phone
  GPU](/research/litert-gpu-in-ggtts.md).[^option]

## Reproduce

```sh
# The bisect: cut signatures, CPU against GPU (add --convnext-fix / --mask-fix to see each fix; --fine for the cuts
# inside the first upsampling block)
python3 scripts/litert/codec_bisect_export.py RECIPE_DIR SNAPSHOT_DIR bisect.tflite --fp16 --frames 128
adb shell am start -W -n ggtts.litertbench/.LiteRtBench --es model .../bisect.tflite --es accel gpu --es precision fp32 \
    --ei threads 4 --ei runs 1 --es signatures c00,c01,c02,c03,c04,c05,c06,c07,c08,c09,c10,c11 \
    --es codes .../g1.i32 --ei frames 128 --es tag b747gpu32      # and --es accel cpu --es tag b747cpu
python3 scripts/litert/codec_bisect_report.py DIR b747cpu b747gpu32

# The timing: the fixed shared file, then the report (exits 1 if any output was refused)
python3 scripts/litert/codec_export_shared.py RECIPE_DIR SNAPSHOT_DIR codec_decode_shared_fp16.tflite --fp16
# run the bench with --es accel gpu --es precision fp32 and --es accel cpu as in litert-codec-on-the-phone.md
python3 scripts/litert/codec_bench_report.py DIR
```

[^phone]: [The LiteRT codec decoder on a phone](/research/litert-codec-on-the-phone.md)
[^export]: [The Qwen3-TTS codec decoder on LiteRT](/research/litert-codec.md)
[^issue]: [Issue 747](https://github.com/dandelion-love/ggtts/issues/747)
[^option]: [Issue 758](https://github.com/dandelion-love/ggtts/issues/758)
[^fp16]: [Issue 759](https://github.com/dandelion-love/ggtts/issues/759)
