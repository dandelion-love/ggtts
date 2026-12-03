---
type: Research Finding
title: Where a 1.7B frame's time goes on the phone, and the code predictor's step
description: On a Tab S9 and a Z Fold5 the 1.7B q8_0 spends per second of audio about 0.5 s in the talker, 0.8 to 1.0 s in the code predictor and 1.0 to 1.2 s in the decoder; the predictor's step is not bound by weight reads, building its graphs costs nothing, and on q8_0 one thread runs it faster than four.
tags: [android, qwen3-tts, code-predictor, speed, quantization, threads]
status: draft
generated: { by: claude-code/opus-5.5, at: 2026-12-03T10:30:00-07:00 }
sources:
  - { id: story, resource: "https://github.com/dandelion-love/ggtts/issues/585", title: "Run the Qwen3-TTS talker and code predictor on LiteRT (issue 585)" }
---
# Where a 1.7B frame's time goes on the phone

Measured 2026-12-02 and 2026-12-03 on a Galaxy Tab S9 (SM-X710) and a Galaxy Z Fold5, both Snapdragon 8 Gen 2,
plugged in, for #585.[^story] The question: with speculation closed on mobile, which stage of a frame is the lever,
and what does one code-predictor (CP) frame spend its time on?

## Per second of audio, 1.7B q8_0

`ggtts-render --offline --threads 4 --timing-report`, one line, seconds of each stage per second of audio. The
talker is `talker_step_ns`, the CP is `code_predictor_ns` (its prefill included), the decoder is `decode_ns`.

| | Talker | CP (15 steps) | Decoder (ggml) | Prefill and glue | RTF |
|---|---|---|---|---|---|
| Tab S9 (runs 2 and 3) | 0.50 | 0.76 | ~1.0 | ~0.015 | ~2.27 |
| Z Fold5 (3 runs) | 0.48 to 0.52 | 0.86 to 1.04 | 1.04 to 1.20 | ~0.015 | 2.40 to 2.72 |

A frame is 80 ms of audio, so on the S9 that is about 40 ms of talker and 61 ms of CP a frame. The Fold5 ran warmer
and slower. The CP is the same size in the 0.6B and the 1.7B, so it is the floor under both.

## One CP frame

`examples/cp_profile.rs` renders a line to frame 12, then times that frame's CP three ways on the engine's own
graphs: the replayed graphs a render uses, the same 15 steps through the scheduler with a graph built per step, and
the scheduled steps with every node observed.

| S9, 4 threads | q8_0 | q4_K | q4_0 |
|---|---|---|---|
| Replayed frame | 61 to 66 ms (4.1 to 4.4 a step) | 51.5 ms (3.4) | 60.4 ms |
| Scheduled, a graph per step | about the replayed time | | |
| Inside a render (`code_predictor_ns`, per frame) | 60.9 ms | ~57.4 ms | ~66.0 ms |

* **Building and dispatching graphs costs nothing measurable.** Scheduled equals replayed within run noise.
* **The prefill step is about 6.3 ms, the other 14 are 3.7 to 4.2 ms.** No growth across the steps shows, so the
  cache's growth is not a cost at 15 rows.
* **Observing every node is not usable here.** The eval callback adds about 0.3 ms a node on the phone, about ten
  times a step's real node time, so the groups' shares (layers, heads, embeddings) are what the observer costs, not
  what the step costs. The profiler keeps the mode for a desktop, where the overhead is small.
* **q4_K saves 6 to 16%, q4_0 saves nothing.** `scripts/cp_requant.py` requantized the CP's 51 matrices from the
  q8_0 file, so these files are for timing, not listening.

## Threads

Replayed frame, alternating 1 and 4 threads, 3 rounds, both phones in parallel:

| | q8_0, 1 thread | q8_0, 4 threads | q4_K, 1 thread | q4_K, 4 threads |
|---|---|---|---|---|
| Tab S9 | **46.2 / 46.5 / 48.8** | 61.9 / 61.8 / 62.3 | 57.1 / 57.1 / 57.5 | **50.6 / 51.5 / 52.0** |
| Z Fold5 (round 1 cold) | (92.8) / **53.4 / 53.5** | (86.5) / 58.2 / 58.0 | (105.2) / 61.9 / 63.7 | (74.0) / 79.6 / 54.0 |

On q8_0 one thread is 25% faster on the S9 and 8% on the Fold5. On q4_K four threads win on the S9, and the Fold5 is
noisy.

## Reading

* **The CP step is not bound by reading its weights.** A step reads about 84 MB at q8_0 (79M parameters: five layers
  of 15.4M and a 2.1M head). On one thread it takes 3.1 ms, which is 27 GB/s. On four threads it is slower. So the
  cost is in synchronising threads over about 190 small nodes a step, across cores of different speeds, not in
  memory bandwidth.
* **The lever is the CP's threading, not its weight type.** One thread on q8_0 beats four threads on q4_K, and it
  leaves three cores free to run the talker or the decoder beside it. That overlap has not been built or timed. A
  full render with the CP on one thread is the next measurement.
* **A GPU decoder alone does not reach RTF 1.** With the decoder at zero, the S9 is still at about 1.26 s per second
  of audio (talker 0.50, CP 0.76).

## Reproduce

```sh
# Requantize the CP (host, x86 libggml-base.so from any ggtts build)
python3 crates/ggtts-qwen3-tts/scripts/cp_requant.py talker-1.7b-q8_0.gguf talker-cp-q4_K.gguf --type q4_K --libggml PATH
# Build for the phone and time a frame
cargo ndk -t arm64-v8a build --release -p ggtts-qwen3-tts --example cp_profile
adb shell 'cd /data/local/tmp/p && LD_LIBRARY_PATH=. ./cp_profile talker.gguf --threads 1 --iters 20 --observed 0'
```

[^story]: Run the Qwen3-TTS talker and code predictor on LiteRT, issue 585.
