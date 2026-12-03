---
type: Research Finding
title: The LiteRT codec decoder on a phone
description: On a Galaxy Z Fold5, LiteRT's CPU (XNNPACK) decodes Qwen3-TTS codes about 1.7x faster than ggml's CPU decoder with matching audio; its GPU is about 5.5x faster still but gives wrong audio, at fp16 and at fp32.
tags: [android, qwen3-tts, litert, codec, decoder, speed]
status: draft
generated: { by: claude-code/opus-5.5, at: 2026-12-02T21:30:00-07:00 }
sources:
  - { id: export, resource: "/research/litert-codec.md", title: "The Qwen3-TTS codec decoder on LiteRT (the exported file)" }
  - { id: epic, resource: "https://github.com/dandelion-love/ggtts/issues/581", title: "Run Qwen3-TTS stages on LiteRT on Android (issue 581)" }
  - { id: gpu, resource: "https://github.com/dandelion-love/ggtts/issues/747", title: "Find why the LiteRT GPU codec decoder gives wrong audio (issue 747)" }
---
# The LiteRT codec decoder on a phone

Measured 2026-12-02 on a Samsung Galaxy Z Fold5 (SM-F946W, Snapdragon 8 Gen 2, Android 17), plugged in, screen on, 4
threads, 60 s of cool-down before each run. For #584 of epic #581.[^epic]

## What was compared

* **ggml:** `ggtts-render` (version 0.0.1, built from `rc`; the binary does not record its ggtts commit) with ggml
  af97976c (v0.16.0+7), the variant ggml chooses at run time, the released 1.7B v0.0.5 q8_0 talker and the q8_0 12 Hz
  codec. One line of 37 characters, `--text`, so the 127 frames (10.16 s) are one chunk decoded whole. The decoder's
  time is the timing report's `stages.decode_ns`.
* **LiteRT:** the `android/litert-bench` app (LiteRT 2.4.1 from Google Maven, `CompiledModel`) on the shared fp16 file
  of #582,[^export] sha256 `2b7fd8fe76d22df3355899f3a9aceac3b1a7979b7965df33118f0084431faff9`, fed ggml's own codes
  from the first run (`--codes`). Each signature runs once to warm up, then 5 times; the median is the run's figure.
  The 127-frame chunk goes through `t128`, the smallest signature that holds it, as ggtts would.

The comparison is the decoder alone: LiteRT was not wired into ggtts yet. The whole render, with end-to-end RTF and
peak memory, is in [ggtts renders with the LiteRT codec decoder](/research/litert-codec-in-ggtts.md) (#583).

## Decoder time per second of audio

| Runtime | Runs | Decoder, ms per s of audio | Model load / create |
|---|---|---|---|
| ggml CPU, q8_0 codec | 3 | 1,078, 1,416, 1,152 (median 1,152) | 3.0 to 3.8 s (whole render load) |
| LiteRT CPU (XNNPACK), `t128` | 3 clean | 687, 687, 743 (median 687) | 1.2 s |
| LiteRT GPU, fp16, `t128` | 3 | 124, 125, 125 — **output wrong** | 4.3 to 5.1 s |
| LiteRT GPU, fp32, `t128` | 1 | 276 — **output wrong** | 6.4 s |

By signature, LiteRT CPU read 651 to 680 ms per s at `t64` and 696 to 783 at `t192`; the GPU read 118 to 129 at
fp16 across all three. LiteRT CPU is about **1.7x** faster than ggml's decoder (1,152 against 687), and ggml's own
three runs spread more than LiteRT's.

Two CPU rounds are left out: in one the app's process went to the little cores mid-run (a `t64` median of 2,013 ms per s,
and one `t128` run of 905 s, 905,070 ms, against about 6.8 s for its other four), and the next never finished inside the script's wait. Both were rerun with the screen kept awake
(`input keyevent KEYCODE_WAKEUP`), and the reruns read as the first round did.

## The audio

| Runtime | Against ggml's decode of the same codes |
|---|---|
| LiteRT CPU, `t64`, `t128`, `t192` | correlation 0.99981, RMS 0.0011 to 0.0012 |
| LiteRT GPU, fp16 or fp32, `t64` | correlation 0.0001, about 10x quieter |
| LiteRT GPU, fp16 or fp32, `t128`, `t192` | every sample -1.0 |

The CPU figure includes the gap between the fp16 LiteRT weights and ggml's q8_0 codec, and is in line with #582's
desktop parity against the f32 codec. The GPU result is not a precision fault: fp32 gives the same wrong output. It is
filed as #747.[^gpu] No GPU speed in this note is usable. **Fixed since:** two ops the GPU computed wrong are
rewritten in the export, and the GPU at fp32 now matches ggml and decodes 2.5 to 2.9x faster than LiteRT's CPU
([the fix](/research/litert-gpu-codec-fix.md)).

## Memory

The app's peak RSS (`VmHWM`) read 3.3 GB after running all three signatures, and 2.2 GB after a lone `t64`, for a
231 MB file. The process stayed alive between runs, so this is the most any run reached, not each one's own. ggml's
render was not measured for RSS here. A decoder that needs 2 GB or more beside the talker does not fit the budget the
app works to, so the cost is worth finding (per-signature buffers, or XNNPACK unpacking fp16 weights) before #583
ships it.

## What this says

* **For the decoder, LiteRT's CPU is faster than ggml's,** with the same audio: about 1.7x per second of audio.
* **Its GPU would be faster again** (about 5.5x over its CPU) **but is broken** on this phone and runtime. (Since
  fixed in the export: [the fix](/research/litert-gpu-codec-fix.md).)
* **#585 (talker and code predictor on LiteRT) should start,** with a small per-stage timing of the code predictor on
  LiteRT's CPU as its first step. The decoder is convolution-heavy and ggml runs its talker at q8_0, so the decoder's
  1.7x does not carry over by itself; the code predictor (12.7 s of this line's 29.8 s render) is where a win would
  count most. A GPU arm for either waits on #747.

## Reproduce

```sh
# Build the bench app (fetches LiteRT 2.4.1 from Google Maven) and install it
gradle -p android -Pggtts.litertBench=true -Pggtts.jniLibs=<empty dir> -Pggtts.meta=<empty dir> :litert-bench:assembleDebug
adb install android/litert-bench/build/outputs/apk/debug/litert-bench-debug.apk
adb push codec_decode_shared_fp16.tflite g1.i32 /sdcard/Android/data/ggtts.litertbench/files/
adb shell am start -W -n ggtts.litertbench/.LiteRtBench --es model /sdcard/Android/data/ggtts.litertbench/files/codec_decode_shared_fp16.tflite \
    --es accel cpu --ei threads 4 --ei runs 5 --es signatures t64,t128,t192 \
    --es codes /sdcard/Android/data/ggtts.litertbench/files/g1.i32 --es tag cpu1
# Pull the json and f32 files with g1.flac into one directory, then
python3 scripts/litert/codec_bench_report.py DIR
```

`g1.i32` is ggtts-render's `--codes` output as raw little-endian int32, 16 per frame, frame by frame.
