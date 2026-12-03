---
type: Research Finding
title: The Qwen3-TTS codec decoder on LiteRT
description: Exported with Google's recipe, the 12 Hz codec decoder matches ggtts's ggml decoder within 0.0024 RMS on 8 real fixtures when each chunk is decoded whole; Google's 25-frame windows do not (correlation 0.90); one 231 MB fp16 file holds 64-, 128- and 192-frame signatures sharing weights, with the same match.
tags: [android, qwen3-tts, litert, codec, decoder]
status: draft
generated: { by: claude-code/opus-5.5, at: 2026-12-02T02:10:00-07:00 }
sources:
  - { id: recipe, resource: "https://github.com/google-ai-edge/litert-samples/tree/18bd7743e24e7c72ba89f7f4c39e5fd3b3b3400a/models/qwen/qwen3_tts/converted", title: "Google's Qwen3-TTS conversion recipe (litert-samples)" }
  - { id: stream, resource: "/crates/ggtts-qwen3-tts/src/stream.rs", title: "ggtts's streaming decoder and why it decodes the whole prefix" }
  - { id: epic, resource: "https://github.com/dandelion-love/ggtts/issues/581", title: "Run Qwen3-TTS stages on LiteRT on Android (issue 581)" }
---
# The Qwen3-TTS codec decoder on LiteRT

Measured 2026-11-28 on x86_64 Linux (WSL), CPU, LiteRT's Python interpreter (`ai-edge-litert` 2.1.5, XNNPACK).
For #582 of epic #581.

## How it was exported

`scripts/litert/codec_export.sh` runs Google's published recipe, `export_codec.py` in
[google-ai-edge/litert-samples](https://github.com/google-ai-edge/litert-samples) at commit `18bd7743`
(`models/qwen/qwen3_tts/converted`), with the versions its README pins: litert-torch 0.9.1, torch 2.12,
transformers 5.12.1. The input is `speech_tokenizer/` of `Qwen/Qwen3-TTS-12Hz-0.6B-Base`, checked by sha256
(`836b7b35...`). Every Qwen3-TTS 12 Hz model carries this codec, including the 1.7B and fine-tunes, so one export
serves them all.

Each graph takes a fixed number of frames T: codes `[1, 16, T]` int32 in, samples `[1, 1, T * 1920]` float32 out.

| T | file (fp32) | sha256 |
|---|---|---|
| 64 | 456,844,748 B | `841692c8...` |
| 128 | 456,891,168 B | `26d39fa2...` |
| 192 | 456,945,952 B | `a456b9e6...` |

## A chunk is decoded whole, never in short windows

Google's sample decodes in 64-frame windows with 25 frames of left context. That does not reproduce the decoder:
on 200 frames of random codes it gave correlation 0.90 against ggtts's whole decode, where one window alone gave
0.9992. The pre-transformer attends 72 frames back and the stack's receptive field is about 45 s
(`crates/ggtts-qwen3-tts/src/stream.rs`), so a 25-frame context changes the samples.

The decoder is causal end to end, so a chunk right-padded to T decodes to its own samples exactly, followed by
samples to drop. So a chunk is decoded in one call by the smallest graph with T at least its frames. A story chunk
is at most about 150 frames at the 45-character ceiling, so graphs of 64, 128 and 192 frames cover it.

## Against ggtts's ggml decoder

`scripts/litert/codec_parity.py` on the 8 golden CPU fixtures (`crates/ggtts-qwen3-tts/fixtures/cpu/`, 38 to 144
frames of real codes), each through its smallest graph, against the decode example:

| ggml codec | correlation | RMS difference | max abs difference |
|---|---|---|---|
| f32 GGUF (converted from the same weights) | 0.99921 to 0.99993 | 0.00076 to 0.00224 | 0.029 to 0.127 |
| q8_0 GGUF (the one ggtts ships) | 0.99903 to 0.99983 | 0.00109 to 0.00241 | 0.028 to 0.128 |

Samples are in [-1, 1]. The thresholds the script holds them to: correlation at least 0.995 and RMS at most 0.01.

* **Right-padding is exact:** each chunk through the 192-frame graph equals its smallest graph's output, max
  difference 0.0.
* **The check can fail:** each chunk decoded as two halves, the second with no left context, is refused on all 8
  (correlation 0.921 to 0.984).

## One file, fp16

`scripts/litert/codec_export_shared.py` exports the three window sizes as signatures `t64`, `t128` and `t192` of
one file, which share one copy of the weights, and with `--fp16` stores the weights as float16
(litert-torch's `full_fp16_recipe`):

| File | Size |
|---|---|
| Three separate fp32 graphs | 1,370,681,868 B |
| One file, three signatures, fp32 | 458,438,420 B |
| One file, three signatures, fp16 weights | 230,702,944 B |

The fp16 file measured here has sha256 `2b7fd8fe76d22df3355899f3a9aceac3b1a7979b7965df33118f0084431faff9`.

Through the shared fp16 file, the 8 fixtures read the same as above against the f32 GGUF: correlation 0.99921 to
0.99993, RMS 0.00076 to 0.00223, right-padding exact, the planted seam refused on all 8.

## Where the GPU has to split it

The GPU delegate keeps a tensor in textures no wider than 16,384, so any op touching a longer sequence stays off the
GPU. `scripts/litert/codec_gpu_width.py` reads the 64-frame graph of the shared fp16 file:

* The decoder's lengths along its ladder are 64 frames, then 2,048, 10,240, 40,960 and 122,880 samples (64 x 1,920).
* 171 of the graph's 1,138 ops touch a tensor wider than 16,384: everything from the transposed convolution of the
  last-but-one upsampling block on (13 `CONV_2D`, 2 `TRANSPOSE_CONV`, and the activations, pads and reshapes between
  them), up to the output convolution.
* At 128 and 192 frames every length doubles or triples, so the block before also crosses the limit (20,480 and
  30,720 samples), and the GPU part ends one block earlier.

So a GPU arm runs the pre-transformer and the first upsampling blocks on GPU and either the last two (three at 128 and
192 frames) on CPU, or tiles those blocks in time with overlap, as the luweigen export does with three graphs. The
split is stated, not built: whether the GPU part is worth a hand-off is #584's measurement.

## Not yet done

* **Speed:** timed on a phone in [the LiteRT codec decoder on a phone](/research/litert-codec-on-the-phone.md) (#584).
