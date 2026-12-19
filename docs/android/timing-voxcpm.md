# Timing VoxCPM on an Android device

How to measure what each part of VoxCPM costs on a phone or tablet, before ggtts has a VoxCPM engine. The numbers
come from an existing port, [VoxCPM.cpp](https://github.com/bluryar/VoxCPM.cpp) (Apache-2.0, built on ggml), not from
ggtts. The driver is `scripts/android_on_device/voxcpm-timing.sh`; this page is its manual.

**Status: not yet run on a device.** The driver's steps are checked against a stand-in adb
(`scripts/android_on_device/test_voxcpm_timing.py`). The build below was made and linked; the first real run may
still find a fault in the device half (`voxcpm-bench.sh`).

## What it measures

For each model file and each flow setting, at 4 threads:

| Measurement | Program | How |
|---|---|---|
| Each part alone: the two LM steps, the local encoder, the flow head, the VAE decode, the prefill | `voxcpm_benchmark` | 5 runs after 2 warm-ups, written as JSON |
| Three whole reads of 15, 60 and 150 characters: wall time and peak resident memory | `voxcpm_tts` | `VmHWM` sampled every 0.25 s |

The whole reads run **without** the prompt clip: `voxcpm_tts` is given only the text, so they time plain reads in
the model's own voice, with no clip to encode and no prompt prefilled. Only `voxcpm_benchmark` uses `PROMPT_WAV` and
`PROMPT_TEXT`, for its prefill and encoder cases. A read in a cloned voice costs those two parts on top, once per
read: add the benchmark's `audio_vae.encode` and `voxcpm.prefill` times to a whole read to estimate it. The driver
does not time a cloned whole read directly.

Every run waits for thermal status 0 and records the status before and after. A model that cannot load, or is killed
for memory, is recorded as that and the run goes on to the next.

The default matrix is four files (VoxCPM 1.5 and VoxCPM2, each at `q4_k` and `q8_0`) by four settings (10, 7 and 5
flow steps at guidance 2.0, and 10 steps at guidance 1.0): 16 runs.

Two limits of the port:

- It runs one request at a time. Two or four requests in one batch cannot be timed with it.
- The benchmark's own whole-read case (`tts.e2e_total`) ends in a segmentation fault at the commit below, on a
  desktop build. The driver leaves it out and times whole reads with `voxcpm_tts`.

## What you need

| Input | What it is | Where it comes from |
|---|---|---|
| a device | USB debugging on, plugged in, cool; a chip with the int8-matrix instructions (`i8mm`) | `adb devices -l` gives its serial; `check` refuses a chip without `i8mm` |
| `BIN` | a folder with `voxcpm_tts` and `voxcpm_benchmark` for arm64 Android | the build below |
| `MODELS` | a folder with the four GGUF files | [bluryar/VoxCPM-GGUF](https://huggingface.co/bluryar/VoxCPM-GGUF): `voxcpm1.5-q4_k.gguf` (0.61 GB), `voxcpm1.5-q8_0.gguf` (0.99 GB), `voxcpm2-q4_k.gguf` (1.52 GB), `voxcpm2-q8_0.gguf` (2.59 GB) |
| `PROMPT_WAV`, `PROMPT_TEXT` | a short clip and its text | any clip you may use; the benchmark needs a prompt to encode |
| Python | any Python 3 | writes the texts from the size fixture |

Run the driver from **Git Bash or a Linux shell**, with adb for that host. `adb.exe` called from inside WSL fails.
The Windows `python3` is a store stub: set `PYTHON=python`.

## Build the port

On Linux with NDK 27.2, in a VoxCPM.cpp checkout (written for commit `e5b89534e379c79b923c9969b79c3858d140bedb`):

```
cmake -B build-android -DCMAKE_TOOLCHAIN_FILE=$NDK/build/cmake/android.toolchain.cmake \
  -DANDROID_ABI=arm64-v8a -DANDROID_PLATFORM=android-24 -DCMAKE_BUILD_TYPE=Release \
  -DVOXCPM_NATIVE=OFF -DVOXCPM_BUILD_TESTS=OFF -DVOXCPM_ENABLE_OPUS=OFF -DGGML_OPENMP=OFF \
  -DGGML_CPU_ARM_ARCH=armv8.2-a+dotprod+i8mm -DBUILD_SHARED_LIBS=OFF
cmake --build build-android --target voxcpm_tts voxcpm_benchmark
```

Copy `build-android/examples/voxcpm_tts` and `build-android/benchmark/voxcpm_benchmark` into one folder: that is
`BIN`. Both need only the device's own libc, libm and libdl.

## Run it

```
export SERIAL=<the one serial this run may touch>     # required; there is no default, other devices may be attached
export EXPECT_MODEL=SM-X710                           # optional second check that the serial is the device you mean
export BIN=/path/to/bin MODELS=/path/to/gguf PROMPT_WAV=/path/to/clip.wav PROMPT_TEXT='the text of the clip'
sh scripts/android_on_device/voxcpm-timing.sh all
```

`all` is `check`, `push-build`, `push-models`, `run`, `pull`. Each step also runs alone. `run` skips a model and
setting whose status file on the device ends in `complete exit=N`, the line written after every one of its runs, so a
stopped run resumes. A status file without that line is a run that stopped partway (the app killed, the phone asleep,
the cable pulled): `run` says so and runs it again from the start. Delete `/data/local/tmp/voxcpm/<tag>.status` to
repeat a finished one.

Do not run it while another benchmark uses the same device: both would read wrong.

## What comes back

`pull` writes into `OUT` (default `./voxcpm-out-SERIAL`), per model and setting, with the tag
`<file>-s<steps>-g<guidance>`:

| File | Holds |
|---|---|
| `<tag>-parts-l2.json`, `<tag>-parts-l1.json` | the benchmark's per-part timings |
| `<tag>-read-015.log`, `-060`, `-150` | the whole reads' own timing lines |
| `<tag>-read-015.mem`, `-060`, `-150` | exit code, peak resident memory (kB), wall seconds, bytes of audio written |
| `<tag>.status` | each run's exit code and the thermal status before and after, or why it was skipped; last, `complete exit=N` |
| `device.txt` | hashes of the two programs and the model files, the device model, chip and Android version |

The audio is not kept on the device or pulled.
