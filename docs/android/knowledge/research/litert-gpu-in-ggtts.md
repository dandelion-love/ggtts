---
type: Research Finding
title: ggtts renders with the LiteRT codec decoder on the phone GPU
description: With load.codec_runtime litert-gpu (fp32), a Galaxy Z Fold5 renders a 10 s line in 1.77 to 1.81 s per second of audio against ggml's 2.44 and LiteRT CPU's 2.15, with LiteRT CPU's parity; a three-window decoder file takes 3.1 GB of GPU memory, a single-window one 1.35 GB.
tags: [android, qwen3-tts, litert, codec, decoder, gpu, speed, memory]
status: draft
generated: { by: claude-code/opus-5.5, at: 2026-12-03T01:10:00-07:00 }
sources:
  - { id: fix, resource: "/research/litert-gpu-codec-fix.md", title: "Why LiteRT's GPU decoded the codec wrong, and the export that fixes it" }
  - { id: cpu, resource: "/research/litert-codec-in-ggtts.md", title: "ggtts renders with the LiteRT codec decoder" }
  - { id: issue, resource: "https://github.com/dandelion-love/ggtts/issues/758", title: "Let callers decode Qwen3-TTS audio on the phone GPU through LiteRT (issue 758)" }
  - { id: fp16, resource: "https://github.com/dandelion-love/ggtts/issues/759", title: "Decide whether LiteRT's GPU fp16 codec decode sounds right (issue 759)" }
---
# ggtts renders with the LiteRT codec decoder on the phone GPU

`load.codec_runtime litert-gpu` (#758) decodes Qwen3-TTS codes with LiteRT 2.4.1 on the GPU at fp32 precision.[^issue]
This note measures whole renders with it against `ggml` and `litert-cpu`, as #583 measured `litert-cpu`.[^cpu]

Measured 2026-12-03 on a Samsung Galaxy Z Fold5 (Snapdragon 8 Gen 2, Adreno 740), plugged in, screen on, from
`adb shell`. `ggtts-render` was built from the #758 branch, with the released 1.7B v0.0.5 q8_0 talker, the q8_0 12 Hz
codec, speaker `hk_voice_343`, seed 7, 4 threads, and one 37-character line (127 frames, 10.16 s, one chunk). Each
run had 60 s of cool-down first. The arms rotated over 3 rounds after one warm-up run each of the LiteRT files.

## The engine's GPU path

* **GPU and CPU together.** LiteRT's GPU delegate takes 989 of each window's 1,156 ops. It cannot run the other 167
  (the codebook `EMBEDDING_LOOKUP` and the fp16 weights' `DEQUANTIZE`), so the engine asks for the GPU and the CPU,
  as LiteRT's own GPU examples do. With the GPU alone, compiling fails with status 504.
* **The GPU library.** LiteRT opens `libLiteRtClGlAccelerator.so` (from the `litert-gpu` AAR) itself. The engine
  points LiteRT's runtime library directory at `libLiteRt.so`'s own directory, where the Android builds now ship it.
  It refuses to load when no GPU accelerator registers, rather than decoding on the CPU in its place.
* **Only a fixed decoder file.** The GPU decodes the codec as first exported wrong, with no error.[^fix] The exporter
  marks a file that has the fixes with a `gpufix1` signature, and the engine refuses a file without it.
* **A front end can fall back.** Every LiteRT load failure is a refusal of `load.codec_runtime`, with that key, so an
  app can offer the ggml decoder instead.

## Result

Medians of 3 rounds. Render and decode are wall time per second of audio: the timing report's `render_rtf`, and
`stages.decode_ns` over 10.16 s. "GPU memory" is the rise in `/proc/meminfo`'s `GpuTotal`, polled every 0.5 s during
the render; VmHWM does not count it. Parity is against the first ggml run's audio. The codes were
identical in all 14 runs, so only the decoder differs.

| Arm | Render, s per s | Decode, s (s per s) | Load | GPU memory | VmHWM | Parity against ggml |
|---|---|---|---|---|---|---|
| `ggml` | 2.44 | 10.82 (1.07) | 3.1 s | none | 3.06 GB | identical |
| `litert-cpu`, 3 windows | 2.15 | 7.68 (0.76) | 3.3 s | none | 3.57 GB | corr 0.99981, RMS 0.00117 |
| **`litert-gpu`, 3 windows** | **1.77** | **2.96 (0.29)** | 9.5 s | **+3.08 GB** | 3.82 GB | corr 0.99981, RMS 0.00117 |
| **`litert-gpu`, `t192` only** | **1.81** | 4.35 (0.43) | 5.9 s | **+1.35 GB** | 3.06 GB | corr 0.99981, RMS 0.00117 |

* **The GPU cuts the decoder 3.7x against ggml and 2.6x against LiteRT's CPU.** The whole render is 27% faster than
  ggml and 18% faster than LiteRT's CPU, because generation (14 s of the 18) is unchanged.
* **The GPU's parity is LiteRT CPU's.** The same file gives the same audio to five decimal places on both.
* **Each window costs about 1 GB of GPU memory at fp32,** and the three windows do not share it. That memory is outside
  the process's VmHWM. One window (`codec_export_shared.py --frames 192`) holds 1.35 GB; a 127-frame chunk then pads
  to 192 frames, and decoding takes 4.35 s instead of 2.96.
* **Under memory pressure, the three-window file slows generation badly.** In two earlier runs with less memory free
  (another process held 2 GB; MemAvailable fell to 0.9 GB, with 4.5 GB in swap), generation took 69.5 s and 188 s
  instead of 14, with ggml's main thread waiting on disk. Those runs are void as timings, but they show the risk: a
  3 GB GPU allocation beside a 3 GB talker on a 12 GB phone. The single-window file did not show this.
* **Load is longer on the GPU** (5.9 to 9.5 s against 3.3 s): the delegate compiles each window's OpenCL kernels.

## What this does not establish

* One phone, one GPU and one line. Chunks longer than 128 frames, streaming, and the app are not measured.
* fp16 GPU precision would roughly halve the GPU memory but drifts from ggml (correlation 0.974). Whether that is
  audible is #759.[^fp16]
* Whether the three-window file's memory is safe in the app depends on what else the phone holds. The single-window
  file is the safer default for the GPU until that is measured.

## Reproduce

```sh
python3 scripts/litert/codec_export_shared.py RECIPE_DIR SNAPSHOT_DIR codec_t192.tflite --fp16 --frames 192
# on the phone, beside libLiteRt.so and libLiteRtClGlAccelerator.so (scripts/litert_runtime.sh dir):
LD_LIBRARY_PATH=. ./ggtts-render --model TALKER --codec CODEC --speaker hk_voice_343 --threads 4 --seed 7 \
    --text "..." --codec-runtime litert-gpu --codec-litert codec_t192.tflite --timing-report t.json --out t.flac
```

[^fix]: [Why LiteRT's GPU decoded the codec wrong](/research/litert-gpu-codec-fix.md)
[^cpu]: [ggtts renders with the LiteRT codec decoder](/research/litert-codec-in-ggtts.md)
[^issue]: [Issue 758](https://github.com/dandelion-love/ggtts/issues/758)
[^fp16]: [Issue 759](https://github.com/dandelion-love/ggtts/issues/759)
