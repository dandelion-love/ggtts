---
type: Research Finding
title: ggtts renders with the LiteRT codec decoder on a phone
description: On a Galaxy Z Fold5, ggtts with load.codec_runtime litert-cpu decodes about 1.5x faster than with ggml's decoder, with the same codes and matching audio, and renders at an RTF of 2.3 against 2.9; its peak memory is 3.80 GB against 3.28 GB once XNNPACK's weight cache is used, and 4.6 GB without it.
tags: [android, qwen3-tts, litert, codec, decoder, speed, memory]
status: draft
generated: { by: claude-code/opus-5.5, at: 2026-12-02T22:10:00-07:00 }
sources:
  - { id: bench, resource: "/research/litert-codec-on-the-phone.md", title: "The LiteRT codec decoder on a phone (the decoder alone, issue 584)" }
  - { id: budget, resource: "/research/on-device-parity-and-budget.md", title: "On-device parity and resource budget" }
  - { id: story, resource: "https://github.com/dandelion-love/ggtts/issues/583", title: "Decode Qwen3-TTS audio through LiteRT on Android when load asks for it (issue 583)" }
---
# ggtts renders with the LiteRT codec decoder on a phone

Measured 2026-12-02 on a Samsung Galaxy Z Fold5 (SM-F946W, Snapdragon 8 Gen 2), plugged in, screen kept awake, for
#583.[^story] #584 timed the decoder alone in a bench app;[^bench] this is the whole render in `ggtts-render`, with
the decoder chosen by `load.codec_runtime`.

## What was compared

* **Build:** `ggtts-render` cross-built from branch `gtd/issue-583` on `rc` at `01bada09` (`scripts/android_build.sh
  cargo-build`, features `ggml,litert`), ggml af97976c, LiteRT 2.4.1's `libLiteRt.so` from Google Maven's AAR beside it
  (`scripts/litert_runtime.sh`).
* **Models:** the released 1.7B v0.0.5 q8_0 talker and the q8_0 12 Hz codec; `hk_voice_343`, seed 7, 4 threads, one
  37-character line, so the 127 frames (10.16 s) are one chunk.
* **Decoder:** `ggml`, against `litert-cpu` on the shared fp16 file of #582 (sha256 `2b7fd8fe...4faff9`), which decodes
  the 127-frame chunk through its `t128` window.
* **Runs:** alternating, 60 s of cool-down before each, peak RSS from `VmHWM` polled through the run. Two sets: three
  rounds before the weight cache was added, and three rounds of the final code with the cache under
  `GGTTS_CACHE_DIR` (the first of them writes it). Two ggml runs in the second set refused to start because of
  output files a stopped run had left behind; ggml's path is unchanged between the sets, so the first set's ggml runs
  stand for both.

## Results

| Run | Decoder | Decoder, ms per s of audio | RTF | Load (s) | Peak RSS (GB) |
|---|---|---|---|---|---|
| 1 | ggml | 1,041 | 2.40 | 3.2 | 3.28 |
| 1 | litert-cpu, no cache | 746 | 2.20 | 4.0 | 4.65 |
| 2 | litert-cpu, no cache | 726 | 2.08 | 4.3 | 4.65 |
| 2 | ggml | 1,661 | 3.11 | 3.0 | 3.28 |
| 3 | ggml | 1,207 | 2.87 | 3.3 | 3.28 |
| 3 | litert-cpu, no cache | 1,178 | 2.68 | 4.4 | 4.52 |
| 4 | litert-cpu, cache written | 815 | 2.53 | 4.6 | 3.81 |
| 5 | litert-cpu, cache mapped | 923 | 2.28 | 3.1 | 3.80 |
| 6 | litert-cpu, cache mapped | 769 | 2.12 | 3.6 | 3.80 |
| 6 | ggml | 1,163 | 2.67 | 3.2 | 3.28 |

GB here are 10^9 bytes (`VmHWM` is in KiB). **The decoder:** litert-cpu was faster than ggml in every paired round,
with medians of about 790 ms per s against 1,185 (about 1.5x). Round 3 ran warm (the phone was at 41 to 44 °C before
it), and there the two were close. **End to end:** the median RTF was 2.28 against 2.87. The decoder is a third to two
fifths of this line's render, and generation (talker and code predictor, 13.7 to 17.4 s) is unchanged, so most of the render
does not move. The RTF is recorded for information; #583 does not speed up generation.

**Audio.** Every run produced the same codes as ggml's. Every litert-cpu render is bit-identical to every other
litert-cpu render, with or without the cache, and against ggml's audio reads correlation 0.99981, RMS 0.00117: the
same as #584's bench and in line with #582's desktop parity. The difference is the fp16 LiteRT weights against ggml's
q8_0 codec.

## Memory

Without a weight cache, litert-cpu's render peaked about 1.3 GB above ggml's (4.52 to 4.65 GB against 3.28 GB), with
3.92 GB of it anonymous memory. XNNPACK repacks the file's fp16 weights for each window it compiles, and the file has
three (`t64`, `t128`, `t192`). The ggml codec is not the cause: with litert-cpu, ggtts reads only the codec GGUF's
metadata (`no_alloc`), never its tensors.

With LiteRT's weight cache (`weight_cache_file_path` in the CPU options), XNNPACK packs each weight once, writes it
to a 423 MB file and maps it afterwards. The peak fell to 3.80 GB, 3.06 GB of it anonymous and 0.65 GB file-backed:
the mapped decoder file and the cache, which the system can drop and re-read under pressure. ggtts now keeps the
cache under the cache root (`load.cache_dir`, else the per-user cache) in `litert/`, keyed by the decoder file's path,
size and modification time. Loads with the cache in place took 3.1 to 3.6 s, against 4.0 to 4.4 s without it.

**Against the budget.** The app's budget is a peak of 3.0 GB.[^budget] ggml's render is already over it at 3.28 GB,
and litert-cpu with the cache is 0.52 GB further over. LiteRT is not yet within the budget. The next step is the int8
decoder file: half the weights, if its audio still matches.

## What this says

* **The decoder runs faster on LiteRT inside ggtts, as it did in the bench,** with the same codes and matching audio.
  The bench's 1.7x became about 1.5x here, inside a render with the talker resident.
* **The weight cache is needed:** without it the decoder costs 1.3 GB more than ggml's; with it, 0.5 GB.
* **A render's speed is still the talker and code predictor's.** That is #585.

## Reproduce

```sh
bash scripts/android_build.sh cargo-build ~/work/target-android   # features ggml,litert
dir=$(bash scripts/litert_runtime.sh dir)                         # libLiteRt.so 2.4.1, sha256-checked
adb push ~/work/target-android/aarch64-linux-android/release/ggtts-render "$dir/arm64-v8a/libLiteRt.so" \
    ~/work/target-android/aarch64-linux-android/release/ggml/*.so /data/local/tmp/ggtts/
adb shell 'cd /data/local/tmp/ggtts && GGTTS_CACHE_DIR=$PWD/cache LD_LIBRARY_PATH=. ./ggtts-render \
    --model TALKER.gguf --codec CODEC.gguf --speaker hk_voice_343 --threads 4 --seed 7 --text "LINE" \
    --codec-runtime litert-cpu --codec-litert codec_decode_shared_fp16.tflite \
    --out l.flac --codes l.codes --timing-report l.timing.json'
```

The decoder's time is the timing report's `stages.decode_ns` over `audio_seconds`; peak RSS is `VmHWM` from
`/proc/<pid>/status`, polled while the render runs.
