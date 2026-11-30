# One generated Qwen3-TTS frame on a Galaxy Z Fold5 (2026-11-29)

What one generated frame of the 1.7B Qwen3-TTS spends its time on, on one phone at 4 threads. Measured for #600.

- **Phone:** Samsung Galaxy Z Fold5 (SM-F946W), Snapdragon 8 Gen 2, Android, plugged in, thermal status 0 (none) before and after every run.
- **Model:** the published 1.7B v0.0.5 talker, `qwen-talker-hk-cantonese-cc0-v0.0.5-q8_0.gguf` (sha256 `4eb27e5a3434d15c…`, speaker `hk_voice_343`), with the 12 Hz codec `qwen-tokenizer-12hz-q8_0.gguf` (sha256 `7771c653aea5d26c…`).
  **The 0.6B is not measured:** its GGUF is not public yet (#578 AC5), so there is nothing a reader could reproduce. AC2 and AC6 stay open for it.
- **Builds:** ggtts `rc` at `c2f3e94` (which has #610's `ggtts-timing/2` timers), built with `scripts/android_build.sh build`, aarch64-linux-android, API 24, NDK 27.2, ggml `af97976`.
  `ggtts-render-timed` sha256 `cf6721647bdc367b…`; `ggtts-render-untimed` sha256 `d033c773746088ed…` (the same commit with `ggtts-qwen3-tts/untimed`, the timers compiled out). Full hashes in `sha256.txt`.
- **ggml CPU variant:** `android_armv8.6_1`, forced on every run by `GGTTS_CPU_VARIANT` (the log line `ggml CPU variant android_armv8.6_1 (forced by GGTTS_CPU_VARIANT; …)` is in all six logs), so both arms ran the same kernels. #614 has not landed; the variant is stated by hand and forced, not inferred. 250 weights (1,632 MB) are repacked for the ARM kernels at load.
- **Run:** `scripts/android_on_device/frame-profile.sh android_armv8.6_1 <talker> <codec> fp`. One `--text` line (`今日天氣好好，我哋一齊去海邊行下，順便食個午餐，然後返屋企休息一陣先。`), seed 20261129, `--threads 4`, `--offline`; timed, untimed, three times, alternating, 30 s apart. 129 generated frames (10.32 s of audio), stop `Eos`.
- **Rejection (AC5):** the script refuses to start a run with the thermal status above 0 and waits 120 s (at most twice); it flags a run that ends hot. **No run was rejected**: every `thermal before=0 after=0` in `frame-profile.stdout`. The variant cannot differ between arms, because it is forced.

## Per component (AC2)

The three timed runs (`fp-timed-N.timing.json`), per generated frame, 129 frames each:

| | run 1 | run 2 | run 3 | median | share of a frame's generation |
|---|---:|---:|---:|---:|---:|
| talker step (ms) | 45.36 | 44.67 | 45.18 | **45.18** | 38.6% |
| code-predictor prefill (ms) | 10.98 | 11.81 | 11.05 | **11.05** | 9.4% |
| code-predictor 14 steps (ms, 4.2 each) | 60.64 | 57.49 | 59.43 | **59.43** | 50.8% |
| code predictor in all (ms) | 71.62 | 69.31 | 70.48 | **70.48** | 60.2% |
| host side: sampling, hooks, the rest of generation (ms) | 0.39 | 0.42 | 0.35 | **0.39** | 0.3% |
| generation per frame (ms) | 118.27 | 115.22 | 117.00 | **117.00** | 100% |
| talker prefill, once per draw (ms) | 116.1 | 105.0 | 127.6 | 116.1 | |
| decode, whole line (ms) | 10,517 | 10,805 | 11,036 | 10,805 | |
| **decode, s per 10 s of audio** | 10.19 | 10.47 | 10.69 | **10.47** | |
| generated frames per second | 8.45 | 8.68 | 8.55 | 8.55 | |
| `render_ms` (whole line) | 25,776 | 25,669 | 26,132 | 25,776 | |

`host` is `stages.generate_ns` minus the three component timers; it is not a timer of its own. The render's host work outside generation and decode (`render_ms` − generate − decode) is under 0.1 s. Peak memory (`VmHWM`) was 3.16 to 3.21 GB.

**Frame plus decode:** per frame, talker 45.2 ms (22.5%), code predictor 70.5 ms (35.1%), decoder 83.8 ms (41.7%) (decode time over 129 frames). The decoder, not the talker, is the largest single cost on this phone at 4 threads, at about the real-time rate (10.5 s of decode per 10 s of audio, run alone, not overlapped with generation).

**What the timers cost (AC4's side question):** timed generation was 15,257 / 14,863 / 15,093 ms, untimed 14,774 / 14,902 / 15,076 ms, a spread inside run-to-run noise (the timed median is 0.1% above the untimed one).

## Effective GB/s and bound (AC3)

Bytes come from the GGUF header (`gguf-tensor-bytes.py` on the first 6 MB of the file; `gguf-tensor-bytes.txt`), q8_0 as stored:

| Component | Bytes read per call | Time | Effective GB/s |
|---|---:|---:|---:|
| talker step | `talker.blk` 1,497.9 MB + `talker.codec_head` 6.7 MB = 1,504.6 MB | 45.18 ms | **33.3** |
| code predictor, per frame | 15 passes of `code_pred.blk` (83.6 MB each) + 15 `lm_head` matrices (2.2 MB each) + `mtp_proj` 2.2 MB = 1,289.6 MB | 70.48 ms | **18.3** |
| one predictor step | 83.6 MB + 2.2 MB | 4.24 ms | 20.2 |

The embeddings (`talker.text_embd`, 330.6 MB; `code_pred.codec_embd`, 66.8 MB) are looked up, not streamed, and are left out. The count assumes each pass reads every weight once; a step also moves activations and the KV cache, which are small beside the weights.

The phone's measured memory bandwidth, `membw.c` (`membw.txt`, 256 MB per thread, cache-defeating, best of 5 per thread, summed over threads, threads not pinned): **4 threads read 52.0 to 55.9 GB/s** (copy traffic 54 to 56 GB/s); 1 thread 29.6; 8 threads 79.4.

**Reading.**
- The **talker step** reaches 33.3 GB/s, **60 to 64%** of what 4 threads read at best. It is **close to bandwidth-bound**: the weight stream is nearly all of its time, and what is left is within what a real graph (not a straight read loop) loses.
- The **code predictor** reaches 18.3 GB/s, **33 to 35%** of the same ceiling, and a step reads 85.8 MB in 4.24 ms. Its matrices are small (1,024 wide, five layers per pass), so each step is many short ggml operations over a small weight set, and the per-operation and thread-synchronisation cost, not the memory stream, sets the time. It is **not bandwidth-bound**: it leaves two thirds of the bandwidth unused. Whether it is compute-bound or overhead-bound is **not separated** by this run; the instruction count and a thread sweep would, and are not done.
- So a smaller (q4) model should speed the talker nearly in proportion to its bytes, and speed the predictor much less.

Limits: one phone, one 129-frame line, 3 runs per arm, 4 threads only, the thermal state read from Android's status (0) and not from temperatures. The memory bench's per-thread bests are summed, so the ceiling is an upper estimate; the percentages above use it for both bounds.

## Files

`fp-timed-N.{log,timing.json,mem,rss}` and `fp-untimed-N.…` (N = 1 to 3; `.rss` is the memory timeline, `.mem` the peak `VmHWM`), `frame-profile.stdout` (the script's output: both binaries' hashes, each run's thermal status, the audio hash), `sha256.txt` (full hashes of all six FLACs and both binaries; the FLACs themselves are not committed), `membw.txt`, `gguf-tensor-bytes.txt`, `analysis.txt` (the output of `scripts/android_on_device/frame-profile-analyze.py` on these files). **No-op control (AC4):** the six audio files, timers in and timers out, are the same bytes: sha256 `51ee5f8ec63d1c4fe6e3a81c4b0091ce318577f8abca423391b27649057282a8`.

## The carried-stream A/B on the same phone (for #597 AC4)

`carried-stream-ab-arm64-fold5.log` (run 2; also in `crates/ggtts-qwen3-tts/records/`, with run 1 beside it as `-run1`): the decoder-only prefix against carried stream A/B on the 8 CPU fixtures, 3 alternating repeats, medians. **Run 2, all fixtures: prefix 63,709 ms per 10 s of audio, carried 14,695 ms, 4.34 times less decoder work; first samples after 2.8 to 4.5 s (prefix) against 1.0 to 1.6 s (carried).** Run 1 read 63,139 and 14,786 ms, 4.27 times.

**Heat.** Run 2 started cool (thermal status 0, battery 28 C) and went to status 1 (light) 7 minutes in, in both runs at the same point, and stayed there (`thermal-ab-run2.log`). A 22-minute decoder loop does not stay cool on this phone, so only the first fixture is a cool-phone figure (carried 10.3 s per 10 s of audio, 3.53 times); the rest run at the sustained, throttled rate (carried about 15 s per 10 s). The ratio inside each row is fair, because the arms alternate; the 4.3 times total mixes one cool row with seven throttled ones. The decoder's rate in the full render above (10.5 s of decode per 10 s of audio, whole line, cool, status 0) is the batch decode, not either stream.
