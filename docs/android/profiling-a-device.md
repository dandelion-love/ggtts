# Profiling ggtts on an Android device

How to measure what one generated Qwen3-TTS frame costs on a phone or tablet, and the memory bandwidth it runs against, and
how to resume or repeat that on another device. The driver is `scripts/android_on_device/profile-device.sh`; this page is its
manual. Results so far: `docs/android/data/frame-profile-2026-11-29/` (Galaxy Z Fold5) and
`docs/android/data/frame-profile-2026-11-29-tabs9/` (Galaxy Tab S9).

The driver was tested end to end on the Tab S9 (2026-11-30), against the run recorded in `frame-profile-2026-11-29-tabs9/`:
talker step 39.64 ms against 39.59, generation 104.66 ms per frame against 105.82, 38.0 GB/s for the talker in both, the same
audio hash (`51ee5f8e…`), no thermal rejects. Two runs of one device agreeing to about 1% is what this procedure repeats.

## What you need

| Input | What it is | Where it comes from |
|---|---|---|
| a device | USB debugging on, plugged in, cool (thermal status 0) | `adb devices -l` gives its serial |
| `BUILDS` | a folder with `ggtts-render-timed`, `ggtts-render-untimed` and the `libggml*.so` they ship with | `scripts/android_build.sh build` twice: once as is (timers in), once with `ggtts-qwen3-tts/untimed` (timers compiled out); rename the binaries. Build in WSL or Linux, not on the desktop that other work needs |
| `TALKER`, `CODEC` | the talker and 12 Hz codec GGUFs, as published | the Hugging Face release; the driver pushes them only when the device's hash differs |
| `NDK_CLANG` | `aarch64-linux-android24-clang` (NDK 27.2) | only to build `membw.c` once; skipped when `scripts/android_on_device/membw` exists |
| Python | any Python 3 | the analysis step |

Run the driver from **Git Bash or a Linux shell**, with adb for that host. `adb.exe` called from inside WSL fails with
"Invalid argument". The Windows `python3` is a store stub: set `PYTHON=python`.

## Run it

```bash
export SERIAL=<the one serial this run may touch>     # required; there is no default, other devices may be attached
export EXPECT_MODEL=SM-X710                           # optional second check that the serial is the device you mean
export BUILDS=/path/to/builds TALKER=/path/to/talker.gguf CODEC=/path/to/codec.gguf
export OUT=./profile-out TAG=mydevice                 # TAG names the files; OUT is where pull and analyze write
sh scripts/android_on_device/profile-device.sh all    # about 12 minutes
```

The driver accepts letters, digits, `_`, `-` and `.` in `TAG`, `VARIANT`, and the talker and codec basenames; these values must not begin with `-` or `.`. `SERIAL` also permits `:` for Wi-Fi adb. This keeps device-shell commands literal. When set, `EXPECT_MODEL` is checked for every device step, including a resumed standalone step.


`all` runs these steps in order; each also runs alone, so a run that stopped resumes at the step that failed.

| Step | What it does |
|---|---|
| `check` | prints model, SoC, ABI, thermal status, battery and free space; refuses a missing serial, a serial that is not attached, or a model that is not `EXPECT_MODEL`; lists the other attached devices as untouched |
| `push-build` | pushes the libraries, both binaries and the on-device scripts to `/data/local/tmp/ggtts` |
| `push-models` | pushes the two GGUFs only if the device's sha256 differs, and checks the hash after |
| `variant` | one short unforced render; the log line names the ggml CPU variant the chip picks by itself |
| `profile` | `frame-profile.sh` on the device: one line, seed 20261129, 4 threads, timed then untimed, three times each, 30 s apart, with the variant forced so both arms run the same kernels (`VARIANT` overrides the probe) |
| `bandwidth` | `membw` at 4 threads three times, then 1 and 8, thermal status before each |
| `pull` | copies the logs, timing JSON, memory timelines and `membw.txt` to `OUT`, hashes the FLACs into `sha256.txt` and drops them |
| `analyze` | `frame-profile-analyze.py` on `OUT`: per-component medians, effective GB/s, shares |

## What a result must show

- **The variant** that ran, from the log line, and that both arms forced the same one. Record it by hand; do not infer it.
- **The no-op control:** all six FLACs, timers in and timers out, have the same sha256 (`frame-profile.sh` says so, and exits non-zero if not). If they differ the timers changed the audio and the split is void.
- **Thermal:** a run that starts above status 0 is discarded and named, never averaged in (the script waits 120 s and retries twice). A run that ends hot is flagged. No run in either record was rejected; if one is, say so in the README.
- **Bytes per call** for the GB/s: `python3 scripts/android_on_device/gguf-tensor-bytes.py HEADER` on the first 6 MB of the talker. The talker step streams `talker.blk` plus `talker.codec_head`; one code-predictor frame is 15 passes of `code_pred.blk`, 15 `lm_head` matrices and `mtp_proj`. Embeddings are looked up, not streamed.
- **The bound:** compare effective GB/s to the 4-thread read figure from `membw`. The talker step sits at 60 to 71% of it (close to bandwidth-bound); the code predictor at 33 to 37% (not bandwidth-bound; compute against overhead is not separated).

## Adding a device column

1. Run `all` with a new `TAG` and `OUT`.
2. Put the output in `docs/android/data/frame-profile-<date>-<device>/` with a README laid out like the Tab S9's: setup, per-component table with the other devices' medians beside it, timer cost and no-op control, GB/s and bound, limits, files.
3. Open its own PR; do not edit another device's folder.

## Pitfalls this procedure already hit

- **Git Bash rewrites `/data/...`.** Any argument starting with `/` becomes `C:/Program Files/Git/data/...` before adb sees it, so a push goes to a wrong path or hangs. The driver sets `MSYS_NO_PATHCONV=1` on every adb call. Do the same by hand.
- **adb reads Windows paths.** Under Git Bash `/d/work/...` is not a path adb can open. The driver pushes by file name from inside the file's folder.
- **`adb pull` needs the full device path** (`/data/local/tmp/ggtts/NAME`); a bare name fails silently.
- **Two devices attached means every adb call needs `-s SERIAL`.** The driver passes it on all of them and never runs adb without it. The on-device scripts call `dumpsys` with no serial because they run on the device.
- **The talker push is slow once:** 2.0 GB over USB took 54 s here. Later runs skip it by hash.
- **The on-device scripts end up in `/data/local/tmp/ggtts`**; `run-mem.sh` and `run.sh` are what `frame-profile.sh` calls, so `push-build` sends all three.

## Not covered yet

- The 0.6B model: its GGUF is not published, so there is nothing a reader could reproduce.
- A thread sweep or an instruction count, which would separate compute-bound from overhead-bound for the code predictor.
- Clock and temperature readings during a run, which would say why two devices on the same chip differ.

## Other on-device runs in `scripts/android_on_device/`

| Script | What it measures |
|---|---|
| `parity.sh`, `dist.sh` | the phone half of the desktop-parity runs; `dist.sh` also repeats a title to see whether the phone repeats itself |
| `run-budget.sh`, `thermal.sh` | the resource budget: a long read while `thermal.sh` samples status and temperatures every 10 s |
| `threads.sh`, `threads_rev.sh` | real-time factor and time at 2 to 8 threads, and the sweep reversed to separate threads from warm-up |
| `tq1-measure.sh`, `head-measure.sh`, `armfeat-measure.sh` | Kitten-TTS 2 comparisons (TQ1_0 against Q4_0, restricted output head, ARM feature flags), interleaved so warming affects both |
| `run.sh`, `run-mem.sh` | run `ggtts-render` and record peak memory (`VmHWM`), and the memory timeline |

The scripts that need a model look in `/data/local/tmp/ggtts/models` on the phone. Set `GGTTS_MODELS` to use another folder.

They do not take a serial and are not pushed by the driver, which sends only `run.sh`, `run-mem.sh` and `frame-profile.sh`. Push them by hand with `adb -s SERIAL push` (a file name from inside its folder, as the driver does) and run them with `adb -s SERIAL shell`.
