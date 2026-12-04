# One generated Qwen3-TTS frame on a Galaxy Tab S9 (2026-11-29)

What one generated frame of the 1.7B Qwen3-TTS spends its time on, on a Galaxy Tab S9 at 4 threads. Measured for #600 as the
Tab S9 column beside the Galaxy Z Fold5's (`../frame-profile-2026-11-29/`), with the same builds, models, line, seed and script,
so the two columns compare directly.

- **Tablet:** Samsung Galaxy Tab S9 (SM-X710), Snapdragon 8 Gen 2 (SM8550, the Fold5's chip), Android, on USB power, thermal status 0 (none) before and after every run and every bandwidth run.
- **Model:** the published 1.7B v0.0.5 talker `qwen-talker-hk-cantonese-cc0-v0.0.5-q8_0.gguf` (sha256 `4eb27e5a3434d15c…`, speaker `hk_voice_343`) with the 12 Hz codec `qwen-tokenizer-12hz-q8_0.gguf` (sha256 `7771c653aea5d26c…`), both hashed on the tablet. **The 0.6B is not measured**: its GGUF is not public yet (#578 AC5).
- **Builds:** the same two `ggtts-render` binaries as the Fold5 run, not rebuilt: ggtts `rc` at `c2f3e94`, ggml `af97976`, `ggtts-render-timed` sha256 `cf6721647bdc367b…` and `ggtts-render-untimed` sha256 `d033c773746088ed…` (`ggtts-qwen3-tts/untimed`, timers compiled out). Full hashes in `sha256.txt`.
- **ggml CPU variant: `android_armv8.6_1`, the same as the Fold5.** An unforced probe run on the tablet chose it itself ("the best this CPU can run; score 23"). The profile forces it with `GGTTS_CPU_VARIANT` on every run (the log line is in all six logs), so both arms use the same kernels. 250 weights (1,632 MB) are repacked for the ARM kernels at load.
- **Run:** `scripts/android_on_device/frame-profile.sh android_armv8.6_1 <talker> <codec> tabs9`, unchanged. One `--text` line, seed 20261129, `--threads 4`, `--offline`; timed, untimed, three times, alternating, 30 s apart. 129 generated frames (10.32 s of audio), stop `Eos`.
- **Rejection:** the script refuses to start a run with the thermal status above 0 and waits 120 s (at most twice). **No run was rejected**: every `thermal before=0 after=0` in `frame-profile.stdout`.

## Per component

The three timed runs, per generated frame, 129 frames each, with the Fold5's medians beside them
(`scripts/android_on_device/frame-profile-analyze.py`, output in `analysis.txt`):

| | run 1 | run 2 | run 3 | **Tab S9 median** | Fold5 median | Tab S9 vs Fold5 |
|---|---:|---:|---:|---:|---:|---:|
| talker step (ms) | 39.58 | 39.59 | 39.90 | **39.59** | 45.18 | 12% faster |
| code-predictor prefill (ms) | 8.93 | 9.04 | 9.38 | **9.04** | 11.05 | 18% faster |
| code-predictor 14 steps (ms, 3.97 each) | 56.11 | 54.87 | 55.55 | **55.55** | 59.43 | 7% faster |
| code predictor in all (ms) | 65.04 | 63.91 | 64.93 | **64.93** | 70.48 | 8% faster |
| host side: sampling, hooks, the rest of generation (ms) | 0.36 | 0.35 | 0.35 | **0.35** | 0.39 | |
| generation per frame (ms) | 105.82 | 104.73 | 106.02 | **105.82** | 117.00 | 10% faster |
| talker prefill, once per draw (ms) | 107.3 | 113.3 | 108.2 | 108.2 | 116.1 | |
| decode, whole line (ms) | 10,052 | 10,086 | 10,491 | 10,086 | 10,805 | 7% faster |
| **decode, s per 10 s of audio** | 9.74 | 9.77 | 10.17 | **9.77** | 10.47 | |
| generated frames per second | 9.45 | 9.55 | 9.43 | 9.45 | 8.55 | |
| `render_ms` (whole line) | 23,706 | 23,599 | 24,168 | 23,706 | 25,776 | |

Shares of one frame's generation (Tab S9): talker step 37.4%, predictor prefill 8.5%, predictor 14 steps 52.5%, host 0.3%.
**Frame plus decode:** talker 21.5%, code predictor 35.3%, decoder 42.5%, so as on the Fold5 the decoder is the largest single
cost, at about the real-time rate (9.8 s of decode per 10 s of audio, run alone, not overlapped with generation).
Peak memory (`VmHWM`) was 3.21 GB, the same as the Fold5's 3.16 to 3.21 GB.

**The tablet is 7 to 18% faster than the phone on the same chip, kernels and bytes.** The cause is not measured here. A larger chassis
sustaining higher clocks is the obvious candidate, but no clock or temperature was read, so it stays a hypothesis.

## What the timers cost, and the no-op control

- Timed generation 13,650 / 13,510 / 13,677 ms, untimed 13,675 / 13,567 / 13,833 ms: the medians are 13,650 and 13,675 ms, so the timers cost nothing measurable (the timed median is 0.2% below the untimed one, inside run-to-run noise).
- **The six audio files, timers in and timers out, are the same bytes**: sha256 `51ee5f8ec63d1c4fe6e3a81c4b0091ce318577f8abca423391b27649057282a8`.
- **That hash is also the Fold5's.** Two different devices produced the same audio from the same seed, so the render is repeatable across these two devices (one line, one seed; not a general claim).

## Effective GB/s and bound

Bytes per call are the Fold5 run's, from the GGUF header (`../frame-profile-2026-11-29/gguf-tensor-bytes.txt`, the same file): the
talker step streams 1,504.6 MB (`talker.blk` + `talker.codec_head`), the code predictor reads 1,289.6 MB per frame (15 passes of
`code_pred.blk` plus 15 `lm_head` matrices and `mtp_proj`). Embeddings are looked up, not streamed, and are left out.

| Component | Bytes per call | Time | Effective GB/s | Fold5 |
|---|---:|---:|---:|---:|
| talker step | 1,504.6 MB | 39.59 ms | **38.0** | 33.3 |
| code predictor, per frame | 1,289.6 MB | 64.93 ms | **19.9** | 18.3 |
| one predictor step | 85.8 MB | 3.97 ms | 21.6 | 20.2 |

The tablet's measured memory bandwidth (`membw.c`, `membw.txt`, built from the Fold5 session's source with NDK 27.2, 256 MB per
thread, best of 5 per thread, summed, threads not pinned): **4 threads read 53.2 to 58.2 GB/s** (copy traffic 55.8 to 56.6); 1
thread 30.0; 8 threads 67.6. The Fold5 read 52.0 to 55.9 GB/s at 4 threads, so the two memory systems measure about the same.

**Reading.**
- The **talker step** reaches 38.0 GB/s, **65 to 71%** of what 4 threads read. As on the Fold5 it is **close to bandwidth-bound**.
- The **code predictor** reaches 19.9 GB/s, **34 to 37%** of the same ceiling, so it is **not bandwidth-bound**: it leaves about two thirds of the bandwidth unused. Its time is set by many short operations and thread synchronisation over small matrices, but this run does not separate compute-bound from overhead-bound. That needs an instruction count or a thread sweep, and neither is done.
- Because the two memory ceilings match while the tablet's talker is 12% faster, the tablet's lead is not a memory-system advantage. Its talker is nearer the ceiling (65 to 71% against 60 to 64%).

Limits: one tablet, one 129-frame line, 3 runs per arm, 4 threads only, the thermal state read from Android's status (0), not from
temperatures or clocks. The memory bench's per-thread bests are summed, so the ceiling is an upper estimate. The 7 to 18% gaps to the
Fold5 come from one set of runs on each device.

To repeat this run or add a device, see [Profiling ggtts on an Android device](../../profiling-a-device.md).

## Files

`tabs9-timed-N.{log,timing.json,mem,rss}` and `tabs9-untimed-N.…` (N = 1 to 3), `frame-profile.stdout` (both binaries' hashes and each
run's thermal status), `sha256.txt` (the six FLAC hashes and both binaries; the FLACs are not committed), `membw.txt`, `analysis.txt`.
