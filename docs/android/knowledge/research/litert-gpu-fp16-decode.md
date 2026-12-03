---
type: Research Finding
title: LiteRT's GPU at fp16 precision decodes the codec measurably differently, with no functional failure
description: On 24 lines on a Galaxy Z Fold5, the GPU's fp16 decode is 10.2x the no-op floor's largest log-mel distance from fp32 on every line, with ASR CER inside the spread between two equivalent decoders; whether anyone hears the difference is untested, so litert-gpu stays at fp32 until a blind listen decides.
tags: [android, qwen3-tts, litert, codec, decoder, gpu, fp16, quality]
status: draft
generated: { by: claude-code/opus-5.5, at: 2026-12-03T02:20:00-07:00 }
sources:
  - { id: gpu, resource: "/research/litert-gpu-in-ggtts.md", title: "ggtts renders with the LiteRT codec decoder on the phone GPU" }
  - { id: fix, resource: "/research/litert-gpu-codec-fix.md", title: "Why LiteRT's GPU decoded the codec wrong, and the export that fixes it" }
  - { id: issue, resource: "https://github.com/dandelion-love/ggtts/issues/759", title: "Decide whether LiteRT's GPU fp16 codec decode sounds right (issue 759)" }
  - { id: whisper, resource: "https://huggingface.co/openai/whisper-large-v3", title: "openai/whisper-large-v3" }
---
# LiteRT's GPU at fp16 precision decodes the codec measurably differently, with no functional failure

LiteRT's GPU decodes the Qwen3-TTS codec correctly at fp32 precision, and that is what `load.codec_runtime litert-gpu`
runs.[^gpu] At fp16 precision it is about 2.2x faster again (1.95 s against 4.3 s for a 192-frame window in this run;
#747 measured 119 against 262 ms per second of audio at 64 frames),
with about half the GPU memory, but its output correlates with fp32's at only 0.975.[^fix] This note measures whether
that difference is within what separates two decoders already accepted as equivalent (#759).[^issue]

## Method

* **Lines.** 24 everyday Hong Kong Cantonese lines (`scripts/litert/fp16_lines.txt`), 43 to 95 frames (3.4 to 7.6 s)
  each, all one chunk.
* **Codes once.** `ggtts-render` (ggml, CPU, Linux) rendered each line with the released 1.7B v0.0.5 q8_0 talker,
  speaker `hk_voice_343`, seed 7, and wrote its codes (`--codes`). Every arm decodes those same codes.
* **Arms.** `ggml`: the `decode` example on the q8_0 12 Hz codec, CPU. `fp32` and `fp16`: the litert-bench app on a
  Galaxy Z Fold5 (Adreno 740, LiteRT 2.4.1), the GPU with the CPU for the ops it cannot run, at each precision, on a
  single-window `t192` file exported with the GPU fixes. Each decode is cut to the line's frames.
* **Planted defects.** fp32 with white noise added at 30 dB and at 20 dB SNR (seeded).
* **Measures.** ASR round-trip CER with Whisper large-v3 (language Cantonese, CPU, fp32), against the line's text,
  over letters and digits.[^whisper] Log-mel L1 distance (80 mels, n_fft 1024, hop 256, log10 with a 1e-5 floor).
  The **no-op floor** is fp32 against ggml: two decoders that #758 measured equivalent at correlation 0.9998.
* **The rule, fixed in `scripts/litert/codec_fp16_check.py` before any fp16 number was read.** The check is VOID
  unless the 20 dB plant's median mel distance exceeds the floor's largest. fp16 is CLOSE if its median mel distance
  to fp32 is at most the floor's largest *and* its mean CER is at most fp32's plus the floor's CER spread. Otherwise
  it is APART: measurably different. Neither verdict says whether the difference is heard.

## Result

| | ggml (floor) | fp16 | noise 30 dB | noise 20 dB |
|---|---|---|---|---|
| Log-mel L1 against fp32, median (range) | 0.0126 (0.0089 to 0.0146) | **0.148 (0.114 to 0.163)** | 0.367 | 0.958 |
| Log-mel L1 against ggml, median | | 0.149 | | |
| ASR CER, mean (fp32: 0.148) | 0.186 | **0.191** | 1.253 | 0.223 |
| ASR CER, median (fp32: 0.114) | 0.143 | 0.150 | 0.177 | 0.167 |
| Lines with CER above fp32's / below | 3 / 0 | 5 / 2 | 6 / 0 | 7 / 3 |

Correlation of fp16 against fp32 runs from 0.961 to 0.985 (median 0.977).

* **The instrument sees the plants.** The 20 dB plant is 66x the floor's largest and the 30 dB plant 25x, so the
  check is not VOID.
* **fp16 is measurably different on the spectrum, on every line.** Its smallest distance from fp32 (0.114) is 7.8x the floor's
  largest (0.0146). The median is 10.2x. It is about 40% of the way to 30 dB of white noise (0.367). fp16 is as far from ggml as
  from fp32, so the difference is fp16's own.
* **On ASR it shows no functional failure.** fp16's mean CER (0.191) is next to ggml's (0.186), and ggml's audio is
  equivalent to fp32's. It is just above fp32's plus the floor spread (0.148 + 0.038 = 0.186), which is why the rule
  reads APART on CER too, by 0.005. The floor shows how noisy
  CER is here: ggml and fp32 differ in CER on 3 lines although their audio is equivalent. The 30 dB plant's mean is
  one Whisper hallucination (a 7-character line transcribed as a 25x repetition); its median is 0.177.

**Verdict: measurably different, audibly untested.** The distances rule nothing out: a spectral distance can veto
only on a functional failure (silence, garbage, a CER far outside the floor), and fp16 shows none. `litert-gpu` stays
at fp32 until a blind listen (fp16 against fp32, with the 20 dB plant as its positive control) says whether the
difference is heard. fp16 is not rejected: it is untested by ear.

## What this does not establish

* **Whether the difference is audible.** A log-mel distance 10x the floor says fp16's spectrum differs measurably. It
  does not say a listener would hear it or prefer either decode. That is the blind listen's question.
* One phone and GPU (Adreno 740), one LiteRT version, one voice and 24 short lines. Another GPU's fp16 path may drift
  more or less.
* Whisper CER on 3 to 8 s lines moves by a character at a time (one character is 0.05 to 0.3 on these lines), so the
  CER comparison is coarse.

## Reproduce

```sh
# codes and the ggml decode, per line (Linux, CPU)
ggtts-render --model TALKER --codec CODEC --speaker hk_voice_343 --seed 7 --threads 4 --text "LINE" \
    --out lNN.flac --codes lNN.codes.jsonl
sed -n 1p lNN.codes.jsonl > lNN.json
cargo run --release -p ggtts-qwen3-tts --features ggml --example decode -- CODEC lNN.json lNN.f32 4 none cpu
# the codes as int32 for the bench app, then on the phone, per line and precision (fp32, fp16):
python3 scripts/litert/codec_export_shared.py RECIPE_DIR SNAPSHOT_DIR codec_t192.tflite --fp16 --frames 192
adb shell am start -W -n ggtts.litertbench/.LiteRtBench --es model .../codec_t192.tflite --es accel gpu \
    --es precision fp16 --ei threads 4 --ei runs 1 --ei warm 0 --es signatures t192 --es codes .../lNN.i32 \
    --es tag gpu16-lNN
# score (needs torch, transformers, librosa)
python3 scripts/litert/codec_fp16_check.py DIR --json fp16_check.json
```

[^gpu]: [ggtts renders with the LiteRT codec decoder on the phone GPU](/research/litert-gpu-in-ggtts.md)
[^fix]: [Why LiteRT's GPU decoded the codec wrong](/research/litert-gpu-codec-fix.md)
[^issue]: [Issue 759](https://github.com/dandelion-love/ggtts/issues/759)
[^whisper]: [openai/whisper-large-v3](https://huggingface.co/openai/whisper-large-v3)
