# ggtts from C

The C library is `libggtts_ffi` with the header `ggtts.h`. It loads a text-to-speech engine, turns UTF-8 text into
mono 32-bit float samples, and hands them to you. Any language that can call C can use it.

This page covers the C ABI, including the cancellation functions added in version 6. [All bindings](README.md) compares it with
Kotlin and Python.

## Cancellation

ABI 6 adds one-shot cancellation tokens to the C API. Create a token, pass it to
`ggtts_render_opts_cancellable`, signal it from another thread, and free it when no longer needed. See
`ggtts.h` for lifetime, backend support, and callback timing. A token is a live control handle, not a render
option. The Python and Kotlin bindings do not currently expose this cancellation API; their render calls
cannot be stopped through these bindings.

## Raw stream boundaries

ABI 9 adds `ggtts_render_opts_boundaries_cancellable`: check `ggtts_abi_version()` or the optional symbol before use.

ABI 10 adds a separately activated bounded software-output controller. It
accepts caller-chosen sample rate, capacity, startup and rate-estimation bounds;
creating a controller does not select or start a device. `ggtts_adaptive_available`
reports the software controller, not whether a platform output supports it.
A producer reports active generation time excluding model load, callbacks and
backpressure; a consumer takes frames and acknowledges only verified cumulative
downstream software progress. A sentence marker uses its committed absolute
sample end. The caller fences the actual sink on Stop, joins all users before
releasing their resources, and surfaces sink/monitor errors. Empty successful
take is EOF; Stop is `GGTTS_ERR_STOPPED`. Metrics are software estimates, not
audible playback. Finite buffering cannot ensure continuity when generation
is slower than playback. The header documents ownership and blocking calls.

It requires a cancellation token, a callback, and raw streaming; a levelled stream is refused before generation.
It uses the same backend capability checks as the cancellable render; an engine without cancellation or the requested
frame mode refuses it. Python and Kotlin do not yet expose the event stream.

Each PCM event gives the actual planned chunk index, its borrowed UTF-8 text and the sample offset and count; the
text is the planner's rendered text, not an offset into the original source. A separate completion event gives the
exclusive sample end, including any gap, and independent flags for a profile-recognized sentence end, paragraph end
and end of input. Since ABI 22 a completion also carries flag 16 when the chunk's kept draw was judged silent, so its
text was not spoken: a chunk heard as it was generated (the first under `frame`, every one under `frame_all`) is drawn
once and kept whatever the judge says, and any chunk can still be silent once its redraws are spent. Ignore completion flags you do not know, as a later ABI may add one: a caller that refuses unknown flags, as the Flutter binding before ABI 22 did, fails on the first chunk not spoken. An unset sentence flag means the plan did not recognize one; it does not prove there was no natural
break or that the chunk was forcibly cut. The exact-seed one-chunk path does not classify sentence punctuation.
Qwen 1.7B's default planner may merge several sentences into one chunk; use the shared
`render.split_at_sentence_end` option when sentence-end splitting is required. The planner can still split long
sentences before their end, and the exact-seed path remains a single unclassified chunk. Book planning and resume
semantics are unchanged. The stream reports no total or percentage. Callback pointers expire on return.

First-chunk frame PCM can arrive before judgment and is marked provisional. All output and completion events are
provisional until the render succeeds; neither completion nor a queued sample proves audible playback. A nonzero
callback result or a signalled token stops the render cooperatively. An active callback is not preempted: a consumer
that blocks in the callback must wake it on Stop, and the consumer must fence any result that arrives after its own
operation ended. The API supplies boundaries; it does not itself buffer complete sentences or guarantee continuity.

## Render timing events

ABI 21 adds `ggtts_render_opts_progress_cancellable` for raw chunk streams. Progress kind 0 runs before generation and carries the planned chunk count and predicted generation end in milliseconds from read start. A zero prediction means the live playback model is unavailable. Kind 1 runs before the corresponding PCM callback and carries the zero-based chunk index, the planned trailing hold already embedded in the PCM in samples, and the sample rate in Hz. The hold excludes the punctuation pause and any leading hold. The progress callback observes only. A null timing callback skips the timing trace, and cancellation and PCM refusal use the same return codes as other raw streams.

ABI 20 adds `ggtts_render_opts_timing_cancellable`, which keeps the raw PCM
piece callback and adds a callback for `ggtts-read-timing/1` JSON events. Check
`ggtts_abi_version()` before calling it. The timing callback receives one
NUL-terminated JSON object at a time; its pointer is borrowed until the callback
returns. Timing callbacks are buffered until the render attempt finishes, so
they cannot delay live PCM callbacks or affect adaptive holds. Return zero to
continue. A nonzero return refuses further trace reporting and returns stopped
after audio delivery has ended. Pass cancellation token `0` to disable cooperative
cancellation; a nonzero token must be created and freed as in [Cancellation](#cancellation).

The timing callback receives `read_start`, observed piece delivery offsets,
planned estimates, available stage durations, exact sample ranges and the
terminal `read_end` after the render attempt. On failure or
stop, it ends with `read_end` and the number of samples already handed to the
piece callback. No text, paths or audio are included. The timing call requires
raw chunk streaming and refuses frame streaming before generating audio.
Unsupported measurements are named as such. The trace reports software
callbacks and does not measure device presentation or audibility.

## Get it

**From a release.** Releases after v0.1.0-rc.10 carry the library and the header in every archive on the
[releases page](https://github.com/dandelion-love/ggtts/releases). (v0.1.0-rc.10 and earlier have no `lib/`.)

| Archive | Library, in `lib/` | Header |
|---|---|---|
| `ggtts-<tag>-x86_64-linux-cpu-ggml-<pin>.tar.gz` | `libggtts_ffi.so` | `include/ggtts.h` |
| `ggtts-<tag>-x86_64-linux-cuda-ggml-<pin>.tar.gz` | `libggtts_ffi.so` (the CPU build: see [CUDA](#cuda)) | `include/ggtts.h` |
| `ggtts-<tag>-x86_64-windows-cpu-ggml-<pin>.zip` | `ggtts_ffi.dll`, and `ggtts_ffi.dll.lib`, the import library you link against | `include/ggtts.h` |
| `ggtts-<tag>-aarch64-macos-cpu-ggml-<pin>.tar.gz` | `libggtts_ffi.dylib` | `include/ggtts.h` |

Each archive's `BUILDINFO.json` lists the library under `"libraries"`. Check an archive before you use it:
`gh attestation verify <file> -R dandelion-love/ggtts`.

**From source.** You need the Rust toolchain that `rust-toolchain.toml` names, CMake and a C++ compiler.

```sh
git clone https://github.com/dandelion-love/ggtts && cd ggtts
git submodule update --init crates/ggtts-ggml-sys/ggml
cargo build --release --locked -p ggtts-ffi --features ggml     # target/release/libggtts_ffi.so
```

The header is `crates/ggtts-ffi/include/ggtts.h`. Without `--features ggml` the library has only the `fake` test
engine. On Windows and macOS, build as the release does, which generates the ggml bindings and needs libclang
(`LIBCLANG_PATH`): `cargo build --release --locked -p ggtts-cli -p ggtts-kitten -p ggtts-ffi --features
ggtts-cli/bindgen,ggtts-ffi/ggml`.

## Requirements

* **Linux:** x86-64 with AVX2, FMA, F16C and BMI2. glibc 2.35 or newer (Ubuntu 22.04 or later), libstdc++,
  libgcc_s and libgomp. A minimal system, such as a slim container image, may lack libgomp: install `libgomp1`
  (`apt-get install libgomp1` on Debian and Ubuntu).
* **Windows:** x86-64 with the same CPU features, and the Microsoft Visual C++ Redistributable for x64, which the
  archive does not include. Read from the imports of `ggtts_ffi.dll` as CI's release build makes it (the release's
  build command, by `scripts/check_pe_imports.py`): beyond Windows' own libraries, it needs `VCRUNTIME140.dll`,
  `VCRUNTIME140_1.dll`, `MSVCP140.dll` and `VCOMP140.dll` (OpenMP), all from that redistributable. MinGW is not
  tested.
* **macOS:** Apple Silicon (arm64) and macOS 14 or newer. CI builds and tests on macOS 15. It renders on the CPU, not on
  the Mac's GPU, and can be slower than real time: CI's shared 3-core machine took 2.7 to 4.2 s
  for each second of speech.
  The files need only libraries that macOS ships (`scripts/check_macho.py`). Intel Macs are not supported.
* **Disk and network**, for Qwen3-TTS's default model: 1.59 GB, downloaded once, only if you allow it (below).

### Open a download on a Mac

The macOS files are not signed with an Apple developer certificate or notarized, so macOS blocks them after a browser
download. Check the archive first, then unpack it and remove the mark that the browser put on it:

```sh
gh attestation verify ggtts-<tag>-aarch64-macos-cpu-ggml-<pin>.tar.gz -R dandelion-love/ggtts
tar xzf ggtts-<tag>-aarch64-macos-cpu-ggml-<pin>.tar.gz
xattr -dr com.apple.quarantine ggtts-<tag>-aarch64-macos-cpu-ggml-<pin>
```

A file downloaded with `curl` or `gh release download`, and a wheel installed with `pip`, carries no such mark.

## Build your program

Linux and macOS. On macOS the library is `libggtts_ffi.dylib`, named by rpath: keep an rpath as below, or copy it beside
your program and link with `-Wl,-rpath,@loader_path`. On Linux the library has no soname, so keep an rpath to `lib/`, or copy `libggtts_ffi.so` beside your program and link
with `-Wl,-rpath,'$ORIGIN'`:

```sh
GGTTS=/path/to/the/unpacked/archive
cc -I"$GGTTS/include" first_render.c -L"$GGTTS/lib" -lggtts_ffi -Wl,-rpath,"$GGTTS/lib" -o first_render
```

Windows. Link the import library, and put `ggtts_ffi.dll` beside your `.exe` (or `lib\` on `PATH`) when it runs:

```bat
cl /I %GGTTS%\include first_render.c %GGTTS%\lib\ggtts_ffi.dll.lib
rem or, with LLVM: clang -I %GGTTS%\include first_render.c %GGTTS%\lib\ggtts_ffi.dll.lib -o first_render.exe
```

## A first render

This program loads Qwen3-TTS, renders one line and writes `first_render.wav`. Run it with no arguments. The first run
downloads the default model (1.59 GB) into the cache and checks its sha256; later runs download nothing.

<!-- example: examples/c/first_render.c -->
```c
/* first_render.c: load an engine, render one line, write it to a WAV file.
 *
 *   ./first_render                                  Qwen3-TTS with its default model (downloaded once, 1.59 GB)
 *   ./first_render qwen3-tts talker.gguf codec.gguf  Qwen3-TTS with model files you already have
 *   ./first_render kitten-tts-2 lm.gguf s3gen.gguf voice.json
 *   ./first_render fake                             the test engine: no files, a tone instead of speech
 *
 * It writes first_render.wav. */
#include <stdio.h>
#include <stdlib.h>

#include "ggtts.h"

/* Write mono float samples as a 16-bit PCM WAV file. Returns 0 on success. */
static int write_wav(const char *path, const float *samples, size_t len, uint32_t rate) {
    FILE *f = fopen(path, "wb");
    if (!f) return -1;
    uint32_t data = (uint32_t)(len * 2);
    unsigned char h[44] = {'R', 'I', 'F', 'F', 0, 0, 0, 0, 'W', 'A', 'V', 'E', 'f', 'm', 't', ' ',
                           16, 0, 0, 0, 1, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 2, 0, 16, 0,
                           'd', 'a', 't', 'a', 0, 0, 0, 0};
    uint32_t fields[4][2] = {{4, 36 + data}, {24, rate}, {28, rate * 2}, {40, data}};
    for (int i = 0; i < 4; i++)
        for (int b = 0; b < 4; b++) h[fields[i][0] + b] = (unsigned char)(fields[i][1] >> (8 * b));
    fwrite(h, 1, sizeof h, f);
    for (size_t i = 0; i < len; i++) {
        float x = samples[i] > 1.0f ? 1.0f : samples[i] < -1.0f ? -1.0f : samples[i];
        int16_t s = (int16_t)(x * 32767.0f);
        unsigned char le[2] = {(unsigned char)(s & 0xff), (unsigned char)((s >> 8) & 0xff)};
        fwrite(le, 1, 2, f);
    }
    return fclose(f) == 0 ? 0 : -1;
}

int main(int argc, char **argv) {
    const char *engine = argc > 1 ? argv[1] : "qwen3-tts";
    const char *model = argc > 2 ? argv[2] : NULL; /* NULL: the default model (qwen3-tts only) */
    const char *codec = argc > 3 ? argv[3] : NULL;
    const char *voice = argc > 4 ? argv[4] : NULL; /* kitten-tts-2's prepared reference voice */

    /* The settings below are ABI version 3. A library older than this header refuses them, so say so plainly. */
    if (ggtts_abi_version() < 3) {
        fprintf(stderr, "this libggtts_ffi is ABI version %u; this program needs 3\n", (unsigned)ggtts_abi_version());
        return 1;
    }

    ggtts_settings settings = GGTTS_SETTINGS_INIT; /* every field unset: CPU, no speaker, no download */
    settings.allow_download = 1;                   /* fetch the default model files if the cache lacks them */

    uint64_t tts = 0;
    if (ggtts_load_with(engine, model, codec, voice, 4, &settings, &tts) != GGTTS_OK) {
        fprintf(stderr, "load failed: %s\n", ggtts_last_error());
        return 1;
    }

    float *pcm = NULL;
    size_t len = 0;
    uint32_t rate = 0;
    /* UTF-8 text; one paragraph per line. 20260905 is the seed the other bindings use by default. */
    const char *text = "\xe4\xbb\x8a\xe6\x97\xa5\xe5\xa4\xa9\xe6\xb0\xa3\xe5\xa5\xbd\xe5\xa5\xbd\xe3\x80\x82"; /* 今日天氣好好。 */
    if (ggtts_render(tts, text, 20260905, &pcm, &len, &rate) != GGTTS_OK) {
        fprintf(stderr, "render failed: %s\n", ggtts_last_error());
        ggtts_free(tts);
        return 1;
    }

    int written = write_wav("first_render.wav", pcm, len, rate);
    printf("%lu samples at %u Hz (%.2f s)%s\n", (unsigned long)len, (unsigned)rate, (double)len / rate,
           written == 0 ? ", written to first_render.wav" : "; could not write first_render.wav");

    ggtts_pcm_free(pcm, len); /* the buffer is the library's: free it with ggtts_pcm_free, never free() */
    ggtts_free(tts);
    return written == 0 ? 0 : 1;
}
```

The text is written as escaped UTF-8 bytes so any compiler reads it the same way. If you write Chinese text directly
in your source, save the file as UTF-8 (and compile with `/utf-8` under MSVC).

## The functions

Every `int32_t` function returns `GGTTS_OK` (0) or a negative [error code](#errors). The message for the last error on
the calling thread is `ggtts_last_error()`.

| Function | What it does |
|---|---|
| `ggtts_load_with(engine, model, codec, voice, threads, &settings, &handle)` | Load an engine and write its handle. Use this one. |
| `ggtts_load(engine, model, codec, voice, threads, &handle)` | Version 1: `ggtts_load_with` with no settings. It never uses the default model, so it needs paths. |
| `ggtts_abi_version()` | The ABI version of the library actually loaded. |
| `ggtts_model_catalog()` | ABI 10: static UTF-8 JSON describing verified named releases available to this build; do not free it. Newer catalogs also include a `files` array per release with the resolver's pinned role, filename, URL, size, SHA-256 and licence, plus `default_speaker` when applicable. Each release also lists its languages under the four keys `ggtts_capabilities` uses. A release that is a newer version of another one has `updates`: the older one's `id`, what the newer one `adds`, and the `files` (by `filename`) that the update downloads with their `size_bytes`. Offer the update from it, and ask before you download. Check for these fields: earlier ABI 10 libraries omit them. Clients must verify downloads before use. No model load or network access is needed. |
| `ggtts_prefetch_steer(url, cache_dir, offline, &path)` | ABI 11: fetch or find a steering URL in the engine cache without loading a model. `cache_dir` may be NULL for the default cache; `offline` is 0 or 1. On success free `path` with `ggtts_string_free`. Network fetching is synchronous and not cancellable. |
| `ggtts_render(handle, text, seed, &pcm, &len, &rate)` | Render the whole text. `pcm` gets `len` samples at `rate` Hz. |
| `ggtts_render_stream(handle, text, seed, on_piece, user)` | Render, handing each piece to `on_piece` as soon as it is ready. |
| `ggtts_pcm_free(pcm, len)` | Free a buffer `ggtts_render` returned. |
| `ggtts_free(handle)` | Release the engine. |
| `ggtts_last_error()` | This thread's last error message. Empty after a success. |
| `ggtts_load_opts(json, &handle)` | Version 4: load from an [options document](#options-documents). |
| `ggtts_render_opts(handle, text, json, on_piece, user, &pcm, &len, &rate)` | Version 4: render, whole or streamed, with an options document. |

## Loading

`ggtts_load_with(engine, model, codec, voice, threads, settings, &handle)`:

| Argument | Meaning |
|---|---|
| `engine` | `"qwen3-tts"`, `"kitten-tts-2"`, or `"fake"` (a test engine that needs no files). |
| `model` | The model GGUF: Qwen3-TTS's talker, or Kitten-TTS 2's LM. NULL for Qwen3-TTS means the default model (below). |
| `codec` | The audio decoder GGUF: Qwen3-TTS's 12 Hz codec, or Kitten-TTS 2's S3Gen GGUF. NULL for Qwen3-TTS means the default codec. |
| `voice` | Kitten-TTS 2's prepared reference voice (a JSON file). NULL for the other engines. |
| `threads` | CPU threads. 0 or less means 4. Before each graph, ggtts lowers the count to the CPUs the process may use at that moment, re-read at most every 100 ms, and says so once on stderr. On Windows only the processor count is seen, not affinity or job objects. |
| `settings` | A `ggtts_settings`, or NULL for none. |

A file that is missing or is not a GGUF is refused before any engine loads.

Start the settings from `GGTTS_SETTINGS_INIT`, so every field you do not set is NULL or 0. Strings are UTF-8, owned
by you, and read only during the call. A NULL or empty string is no setting.

| Field | Meaning |
|---|---|
| `size` | `sizeof(ggtts_settings)`. `GGTTS_SETTINGS_INIT` sets it. |
| `speaker` | A Qwen3-TTS speaker the model has, such as `"hk_voice_777"`. Case is ignored. |
| `instruction` | A Qwen3-TTS style instruction for every chunk, such as `"Speak slowly and softly."` |
| `device` | `"cpu"` (the default) or `"cuda"`. See [CUDA](#cuda). |
| `cache_dir` | Where the default model files are cached. NULL: the per-user cache (below). |
| `allow_download` | `1`: download a default model file the cache lacks. `0` (the default): never download. |

The settings hold for the engine's life: every render on the handle uses them.

`GGTTS_KITTEN_FULL_HEAD=1` (exactly `1`) makes Kitten-TTS 2 compute its whole output head instead of the rows a step can
keep (see the crate README). It is a diagnostic switch read from the process environment only; no binding setting
carries it.

### The default model (Qwen3-TTS)

With engine `"qwen3-tts"` and `model` or `codec` NULL, the library uses the same default files as `ggtts-render`:
the v0.0.6 talker and codec of
[jmtl/hk-cantonese-cc0-qwen3-tts-GGUF](https://huggingface.co/jmtl/hk-cantonese-cc0-qwen3-tts-GGUF), 1.59 GB in all,
each checked against a pinned sha256. A path you give is used as it is, and you may give one and not the other.
Read the model's card before you use its voice; its licence is the model's, not this repository's.

* **Downloading is off unless you turn it on.** With `allow_download = 0`, a default file missing from the cache is
  `GGTTS_ERR_ENGINE`, and the message names the file and its URL. With `allow_download = 1`, the missing files are
  downloaded over HTTPS inside the call. The call blocks until they are verified and reports no progress. Ask your
  user before a 1.59 GB download.
* **After an update of ggtts.** The default was v0.0.5 before. With downloading off, a cache that holds only v0.0.5 is
  `GGTTS_ERR_ENGINE`, and the message names `hk-cantonese-1.7b-v0.0.5`. Give that name as the model to go on with
  the files you have, or allow the 1.30 GB download
  ([what changed](../model-downloads.md#moving-from-v005-to-v006)).
* **The cache.** `$XDG_CACHE_HOME/ggtts` (else `~/.cache/ggtts`) on Linux, `~/Library/Caches/ggtts` on macOS, and
  `%LOCALAPPDATA%\ggtts\cache` on Windows. The environment variable `GGTTS_CACHE_DIR`, or the `cache_dir` setting,
  moves it. Each file is at `models/<sha256>/<file name>` under it. The [model download guide](../model-downloads.md) lists the files,
  their hashes and how a download is checked.
* **The speaker.** The default model's speakers are `hk_voice_343` (used when you give none) and `hk_voice_777`. A
  model you give by path uses its own default when you give none: `hk_cantonese_speaker` if it has one, otherwise
  the first of its speakers in alphabetical order (`hk_voice_343` for the v0.0.5 and v0.0.6 talkers). An unknown speaker is `GGTTS_ERR_ENGINE`, and the message lists the model's speakers.

`ggtts_load`, NULL settings and a version-2 struct never use the default model: with no model they are
`GGTTS_ERR_ARG`.

### Kitten-TTS 2

Kitten-TTS 2 needs all three files: `model` (the LM GGUF), `codec` (the S3Gen GGUF) and `voice` (a reference voice
made by `ggtts-kitten prepare`). See [the Kitten README](../../crates/ggtts-kitten/README.md) for the published
Cantonese GGUFs, conversion from source and the separate voice preparation step. It takes no speaker and no instruction: either one is
`GGTTS_ERR_ARG`. Its licence is the model's: audio rendered with it must not be used to train other models.

```sh
./first_render kitten-tts-2 kitten-lm.gguf kitten-s3gen.gguf prepared-voice.json
```

### CUDA

`device = "cuda"` renders on an NVIDIA GPU, but only in a library built with the `cuda` feature:

```sh
cargo build --release --locked -p ggtts-ffi --features cuda
```

**The library in the release archives is the CPU build, the CUDA archive's included.** It loads without the NVIDIA
driver, and it refuses `"cuda"` with `GGTTS_ERR_ENGINE` before reading any file. A CUDA build on a machine with no
usable GPU refuses `"cuda"` with `GGTTS_ERR_ENGINE` while loading. Any other device name is `GGTTS_ERR_ARG`, and the
fake engine takes `"cpu"` only. Kitten-TTS 2 takes the setting too, but its CUDA path through this library is not yet
tested. Building it needs the CUDA toolkit, and running it needs the NVIDIA driver and the CUDA runtime and cuBLAS
libraries it was built against. See [Building](../../README.md#building) for the source build options.

## Rendering

`ggtts_render(handle, text, seed, &pcm, &len, &rate)` renders the whole text before it returns.

* **Text** is UTF-8, one paragraph per line. Empty lines are skipped. Text with nothing to say (empty, or only
  punctuation) is `GGTTS_ERR_ARG`, refused before any rendering.
* **The render** splits the text into chunks, renders each, checks it, trims it, joins them and levels the whole read,
  as `ggtts-render --story` does.
* **The seed** fixes the random draws. The same engine, model, text and seed give the same samples on the same
  platform. Kotlin and Python default to 20260905; in C you always pass one.
* **The result** is `len` mono float samples at `rate` Hz (24000 for the models above). Free it with
  `ggtts_pcm_free(pcm, len)`, never with `free()`. It stays valid after `ggtts_free(handle)`.

## Streaming and stopping

`ggtts_render_stream(handle, text, seed, on_piece, user)` renders the same text and calls
`on_piece(user, samples, len, rate)` once for each kept chunk, in order, so playback can start before the render ends.

* The callback runs on the thread that called `ggtts_render_stream`.
* `samples` belongs to the library and is valid only during the call. Copy it, or hand it to your audio device,
  before you return.
* Return 0 to go on. Return anything else to stop: the render stops and `ggtts_render_stream` returns
  `GGTTS_ERR_STOPPED`.
* The pieces are the render's samples *before* its final level step. Joined, they have the render's length, but not
  its exact values.

This program streams, stops after two pieces, tries a render from inside the callback, and shows three errors:

<!-- example: examples/c/stream.c -->
```c
/* stream.c: render piece by piece, stop early, and see the threading rules and error codes at work.
 *
 *   ./stream            Qwen3-TTS with its default model (it must already be in the cache: this never downloads)
 *   ./stream fake       the test engine
 *   ./stream qwen3-tts talker.gguf codec.gguf
 */
#include <stdio.h>

#include "ggtts.h"

struct listener {
    uint64_t tts;      /* the engine, so the callback can try to call back into it */
    int pieces;        /* pieces received so far */
    int stop_after;    /* ask to stop after this many pieces */
    int32_t reentered; /* what a render from inside the callback returned */
};

/* Called once per kept chunk, in order, on the thread that called ggtts_render_stream. The samples belong to the
 * library and are valid only during this call: copy them (or hand them to an audio device) before returning. */
static int32_t on_piece(void *user, const float *samples, size_t len, uint32_t rate) {
    struct listener *l = user;
    (void)samples;
    l->pieces++;
    printf("piece %d: %lu samples at %u Hz\n", l->pieces, (unsigned long)len, (unsigned)rate);

    /* One render at a time per engine: calling back into it from here is refused, never a deadlock. */
    float *pcm = NULL;
    size_t n = 0;
    uint32_t r = 0;
    l->reentered = ggtts_render(l->tts, "x", 1, &pcm, &n, &r);

    return l->pieces >= l->stop_after; /* 0: go on; anything else: stop */
}

int main(int argc, char **argv) {
    const char *engine = argc > 1 ? argv[1] : "qwen3-tts";
    const char *model = argc > 2 ? argv[2] : NULL;
    const char *codec = argc > 3 ? argv[3] : NULL;

    ggtts_settings settings = GGTTS_SETTINGS_INIT; /* allow_download stays 0: a missing default file is an error */
    uint64_t tts = 0;
    int32_t code = ggtts_load_with(engine, model, codec, NULL, 4, &settings, &tts);
    if (code != GGTTS_OK) {
        /* GGTTS_ERR_ENGINE here names a missing default file and its URL: run first_render once, or pass paths. */
        fprintf(stderr, "load failed (%d): %s\n", (int)code, ggtts_last_error());
        return 1;
    }

    /* Three paragraphs, so three or more pieces: 今日天氣好好。 / 我哋去海邊行下。 / 行完之後，去食飯。 */
    const char *text = "\xe4\xbb\x8a\xe6\x97\xa5\xe5\xa4\xa9\xe6\xb0\xa3\xe5\xa5\xbd\xe5\xa5\xbd\xe3\x80\x82\n"
                       "\xe6\x88\x91\xe5\x93\x8b\xe5\x8e\xbb\xe6\xb5\xb7\xe9\x82\x8a\xe8\xa1\x8c\xe4\xb8\x8b\xe3\x80\x82\n"
                       "\xe8\xa1\x8c\xe5\xae\x8c\xe4\xb9\x8b\xe5\xbe\x8c\xef\xbc\x8c\xe5\x8e\xbb\xe9\xa3\x9f\xe9\xa3\xaf"
                       "\xe3\x80\x82";
    struct listener l = {tts, 0, 2, GGTTS_OK};
    code = ggtts_render_stream(tts, text, 20260905, on_piece, &l);
    int ok = 1;
    if (code != GGTTS_ERR_STOPPED) {
        fprintf(stderr, "expected GGTTS_ERR_STOPPED after %d pieces, got %d: %s\n", l.stop_after, (int)code,
                ggtts_last_error());
        ok = 0;
    }
    if (l.reentered != GGTTS_ERR_BUSY) {
        fprintf(stderr, "expected GGTTS_ERR_BUSY from the callback, got %d\n", (int)l.reentered);
        ok = 0;
    }
    printf("stopped after %d pieces (code %d); a render from the callback returned %d (GGTTS_ERR_BUSY)\n", l.pieces,
           (int)code, (int)l.reentered);

    /* Text with nothing to say is an argument error, refused before rendering. */
    code = ggtts_render_stream(tts, "\xef\xbc\x9f\xef\xbc\x81", 1, on_piece, &l); /* "？！" */
    printf("punctuation only: %d (GGTTS_ERR_ARG): %s\n", (int)code, ggtts_last_error());
    ok &= code == GGTTS_ERR_ARG;

    /* A freed handle is never reused: every later call with it is GGTTS_ERR_HANDLE, not a crash. */
    ggtts_free(tts);
    code = ggtts_render_stream(tts, text, 1, on_piece, &l);
    printf("after ggtts_free: %d (GGTTS_ERR_HANDLE): %s\n", (int)code, ggtts_last_error());
    ok &= code == GGTTS_ERR_HANDLE;
    return ok ? 0 : 1;
}
```

## Options documents

Version 4 takes every option of the shared options table as a JSON document, so an option added to the table reaches C
with no new field, function or ABI version. The schema is `schemas/ggtts-options-1.schema.json`, and
[docs/options.md](../options.md) describes the sections. **`ggtts_settings` is frozen at version 3**: no field is ever
added to it, and the struct functions keep working unchanged. A document and a struct never meet in one call.

`ggtts_load_opts(json, &handle)` takes the `load` section, and `render` defaults that every render on the handle
starts from:

```json
{"load": {"engine": "qwen3-tts", "speaker": "hk_voice_777", "offline": true},
 "render": {"instruction": "Speak slowly and softly."}}
```

`"engine"` may be `"auto"`, the default: the model's architecture, read from its GGUF, and with no model
`"qwen3-tts"`. The struct loads take no `"auto"`. A document with no `model` loads the engine's default files, as
`ggtts-render` does. A missing one is downloaded
unless `"offline": true`, which is the struct's `allow_download = 0`.

`ggtts_render_opts(handle, text, json, on_piece, user, &pcm, &len, &rate)` renders `text` with a render document,
laid over the load's defaults. NULL is the empty document.

* **A whole read** has `on_piece` NULL and no `output.stream`: `pcm`, `len` and `rate` get the samples, as
  `ggtts_render` gives them.
* **A stream** has `on_piece` set. Each kept chunk goes to it, levelled as `ggtts-render --stream` levels it: held until the first `output.stream_level_seconds` of audio (5 s unless given) set one gain, then each piece at that gain. Use it for listening.
  `{"output": {"stream": "raw"}}` (or `"stream_raw": true`) hands each piece over before the level step instead, as
  `ggtts_render_stream` does; `"levelled"` names the default. `stream_raw: true` makes any stream raw,
  `"levelled"` included, as `ggtts-render --stream FILE --stream-raw` does: `output.stream` says that the call
  streams, `stream_raw` how. `stream_raw` and `stream_level_seconds` need `output.stream`, so a whole read refuses
  them. `pcm`, `len` and `rate` are all NULL or all set (then
  they also get the whole read). **`ggtts_render_stream` itself is unchanged**: it streams the pieces before the
  level step, as it always has, because an exported function never changes its behaviour.
* **What a render document takes:**
  * `render`: `seed_salt` (`ggtts_render`'s seed, as a string), `instruction`, `steer` with `steer_scale` and
    `steer_layers`, `redraw` and `edge_s`; or `seed`: `render.seed` renders the text as one chunk at exactly that seed, drawn once and kept whole (no planning, judge, redraw, trim or level), as `ggtts-render --text TEXT --seed S` renders it: the same model, speaker, device and threads give the same samples, without a process, a model load or a hash per chunk. It cannot be given with `seed_salt` (the render call's own seed argument is one), `redraw` or `edge_s`, and an empty text is refused under `render.text`.
  * `observe`: `trace` with `trace_level`, a trace file as `ggtts-render --trace` writes it.
* **What it refuses:**
  * any `load` key (they are fixed when the engine loads);
  * `render.text` and `render.story`: the text is the argument;
  * `render.measure_timings`, the reports and logging: the C ABI returns PCM, not timings or files;
  * `output.out` and `output.stream_format`;
  * the book options;
  * `output.stream_level_seconds` on a raw stream, which has no level step to hold.

An unknown key, a value of the wrong type, a malformed document, `output.stream` with no `on_piece`, and an option the engine does not support (steering on Kitten-TTS 2, say) are each `GGTTS_ERR_ARG`, refused before
anything is rendered, and the message names the option.

<!-- example: examples/c/options.c -->
```c
/* options.c: load and render with options documents, the JSON form of every option (C-ABI version 4).
 *
 *   ./options           the test engine
 *   ./options fake      the same
 */
#include <stdio.h>

#include "ggtts.h"

struct counter {
    int pieces;
};

static int32_t count(void *user, const float *samples, size_t len, uint32_t rate) {
    struct counter *c = user;
    (void)samples;
    (void)len;
    (void)rate;
    c->pieces++;
    return 0;
}

int main(int argc, char **argv) {
    (void)argv;
    if (argc > 1 && argv[1][0] != 'f') {
        fprintf(stderr, "this example runs on the fake engine only\n");
        return 1;
    }
    if (ggtts_abi_version() < 4) {
        fprintf(stderr, "this library is C-ABI version %u: the options documents need 4\n", ggtts_abi_version());
        return 1;
    }
    /* The load document: the load section, and render defaults every render on the handle starts from. */
    uint64_t tts = 0;
    int32_t code = ggtts_load_opts("{\"load\": {\"engine\": \"fake\"}, \"render\": {\"seed_salt\": \"7\"}}", &tts);
    if (code != GGTTS_OK) {
        fprintf(stderr, "load failed (%d): %s\n", (int)code, ggtts_last_error());
        return 1;
    }
    const char *text = "\xe4\xbb\x8a\xe6\x97\xa5\xe5\xa4\xa9\xe6\xb0\xa3\xe5\xa5\xbd\xe5\xa5\xbd\xe3\x80\x82"; /* 今日天氣好好。 */
    int ok = 1;

    /* A whole read: no output.stream, so on_piece is NULL and the samples come back in pcm. NULL is the empty
     * document: the load's defaults as they are. */
    float *pcm = NULL;
    size_t len = 0;
    uint32_t rate = 0;
    code = ggtts_render_opts(tts, text, "{\"render\": {\"edge_s\": 0.2}}", NULL, NULL, &pcm, &len, &rate);
    printf("whole read: %d, %lu samples at %u Hz\n", (int)code, (unsigned long)len, (unsigned)rate);
    ok &= code == GGTTS_OK && len > 0;
    ggtts_pcm_free(pcm, len);

    /* A stream: on_piece gets each kept chunk, levelled as ggtts-render --stream levels it (one gain from the first
     * 5 s); pcm may be NULL. This is the one to play. */
    struct counter c = {0};
    code = ggtts_render_opts(tts, text, NULL, count, &c, NULL, NULL, NULL);
    printf("levelled stream: %d, %d pieces\n", (int)code, c.pieces);
    ok &= code == GGTTS_OK && c.pieces > 0;

    /* output.stream "raw" hands each piece over before the level step instead, as ggtts_render_stream does. */
    struct counter raw = {0};
    code = ggtts_render_opts(tts, text, "{\"output\": {\"stream\": \"raw\"}}", count, &raw, NULL, NULL, NULL);
    printf("raw stream: %d, %d pieces\n", (int)code, raw.pieces);
    ok &= code == GGTTS_OK && raw.pieces == c.pieces;

    /* Refused before anything is rendered, each GGTTS_ERR_ARG, the message naming the option. */
    const char *refused[] = {
        "{\"render\": {\"no_such_option\": 1}}",                 /* not an option */
        "{\"load\": {\"threads\": 2}}",                         /* a load option, in a render document */
        "{\"render\": {\"steer\": \"steer.safetensors\"}}",     /* the fake engine cannot steer */
        "{\"render\": ",                                        /* not JSON */
    };
    for (size_t i = 0; i < sizeof refused / sizeof refused[0]; i++) {
        code = ggtts_render_opts(tts, text, refused[i], NULL, NULL, &pcm, &len, &rate);
        printf("refused: %d: %s\n", (int)code, ggtts_last_error());
        ok &= code == GGTTS_ERR_ARG;
    }
    ggtts_free(tts);
    return ok ? 0 : 1;
}
```

## What the library and an engine take

Version 5 lets a binding read these from the library, so it ships no schema file and parses no message.

* **`ggtts_options_schema()`** is the JSON schema of the options documents, as built into the library: the text of
  [`schemas/ggtts-options-1.schema.json`](../../schemas/ggtts-options-1.schema.json). The string is static: never free it.
* **`ggtts_capabilities(handle, &json)`** states what a loaded engine supports, as JSON. Free the string with
  `ggtts_string_free`:

  ```json
  {"format": "ggtts-capabilities/1", "family": "qwen3-tts", "instruction": true, "no_instruction_why": null,
   "steering": true, "speakers": true, "speaker_names": ["..."], "devices": ["cpu", "cuda"],
   "hooks": {"p_stop": true, "logits": true}, "step_events": true, "full_head": false, "sampler": true,
   "schedulers": ["sequential"]}
  ```

  `speaker_names` lists the loaded model's speakers, and is empty for an engine without them. A checkpoint that takes
  no instruction says why in `no_instruction_why`. `languages`, `languages_missing`, `languages_unchecked` and
  `languages_defect` say what the loaded model speaks and why it lacks the rest
  ([what each language value means](../options.md#what-each-language-value-means)). `full_head` is true for an engine that can compute its whole output
  head (Kitten-TTS 2, `load.kitten_full_head`), and `sampler` for one that takes the sampler settings, frame cap and
  language (Qwen3-TTS, `load.temperature` and the rest). `schedulers` lists the `render.scheduler` values the engine
  runs; a render document naming another is refused under that key. `chunk_reference` is true for an engine that can
  clone a chunk's voice from audio handed with that chunk's request rather than only from a voice fixed at load:
  a VoxCPM2 loaded with no voice, not one loaded with a voice, not VoxCPM 1.5 and no other engine. `render.anchor`
  reads it. The fields are the engine's own capabilities, the ones an options
  document is checked against. A freed or unknown handle is `GGTTS_ERR_HANDLE`, and `json` is NULL on any error.
* **`ggtts_last_error_key()`** is the schema key of the option the thread's last call refused, when that call returned
  `GGTTS_ERR_ARG` for one option. Steering on an engine that cannot steer gives `"render.steer"`, and an unknown key
  gives the key itself. It is the key that `ggtts_last_error()`'s message starts with. It is NULL after a success and
  after any other error: a missing file, a NULL argument, or a document that is not JSON.

<!-- example: examples/c/capabilities.c -->
```c
/* capabilities.c: what the library and a loaded engine take, read from the library (C-ABI version 5).
 *
 *   ./capabilities           the test engine
 *   ./capabilities fake      the same
 */
#include <stdio.h>
#include <string.h>

#include "ggtts.h"

int main(int argc, char **argv) {
    (void)argv;
    if (argc > 1 && argv[1][0] != 'f') {
        fprintf(stderr, "this example runs on the fake engine only\n");
        return 1;
    }
    if (ggtts_abi_version() < 5) {
        fprintf(stderr, "this library is C-ABI version %u: introspection needs 5\n", ggtts_abi_version());
        return 1;
    }
    int ok = 1;

    /* The options schema, as built into the library: static, never freed. */
    const char *schema = ggtts_options_schema();
    printf("options schema: %lu bytes\n", (unsigned long)strlen(schema));
    ok &= strstr(schema, "\"$schema\"") != NULL;

    uint64_t tts = 0;
    if (ggtts_load_opts("{\"load\": {\"engine\": \"fake\"}}", &tts) != GGTTS_OK) {
        fprintf(stderr, "load failed: %s\n", ggtts_last_error());
        return 1;
    }

    /* The loaded engine's capability statement, as JSON: free it with ggtts_string_free. */
    char *caps = NULL;
    int32_t code = ggtts_capabilities(tts, &caps);
    printf("capabilities: %d: %s\n", (int)code, caps ? caps : "(none)");
    ok &= code == GGTTS_OK && caps != NULL && strstr(caps, "\"family\":\"fake\"") != NULL;
    ggtts_string_free(caps);

    /* A refused option names its key, so a binding needs no message parsing; another error leaves it NULL. */
    float *pcm = NULL;
    size_t len = 0;
    uint32_t rate = 0;
    const char *text = "\xe4\xbb\x8a\xe6\x97\xa5\xe5\xa4\xa9\xe6\xb0\xa3\xe5\xa5\xbd\xe5\xa5\xbd\xe3\x80\x82"; /* 今日天氣好好。 */
    code = ggtts_render_opts(tts, text, "{\"render\": {\"steer\": \"steer.safetensors\"}}", NULL, NULL, &pcm, &len,
                             &rate);
    const char *key = ggtts_last_error_key();
    printf("refused: %d, key %s\n", (int)code, key ? key : "(none)");
    ok &= code == GGTTS_ERR_ARG && key != NULL && strcmp(key, "render.steer") == 0;
    code = ggtts_render_opts(tts, NULL, NULL, NULL, NULL, &pcm, &len, &rate);
    key = ggtts_last_error_key();
    printf("no text: %d, key %s\n", (int)code, key ? key : "(none)");
    ok &= code == GGTTS_ERR_ARG && key == NULL;

    ggtts_free(tts);
    /* A freed handle has no capabilities. */
    caps = NULL;
    ok &= ggtts_capabilities(tts, &caps) == GGTTS_ERR_HANDLE && caps == NULL;
    return ok ? 0 : 1;
}
```

## Errors

Every status is one of these. `ggtts_last_error()` says which case it is. A refused load writes no handle.

| Code | Value | What happened | What to do |
|---|---|---|---|
| `GGTTS_OK` | 0 | Success. | Nothing. |
| `GGTTS_ERR_ARG` | -1 | An argument is wrong: a NULL or non-UTF-8 string, a NULL output pointer, empty or punctuation-only text, a missing `model`, `codec` or `voice` the engine needs, a speaker or instruction for an engine that takes none, an unknown device, `allow_download` other than 0 or 1, or a `settings.size` this library does not know. | Fix the argument the message names. An unknown size means your header is newer than the library: check `ggtts_abi_version()`. |
| `GGTTS_ERR_HANDLE` | -2 | No engine has this handle: it is 0, was never loaded, was freed, or was dropped after a panic. | Load an engine again. Do not use a handle after `ggtts_free`. |
| `GGTTS_ERR_ENGINE` | -3 | The engine refused: an unknown engine name, a missing file or one that is not a GGUF, an unknown speaker, an instruction the checkpoint takes none of, a default model file missing with downloading off, a failed or mismatched download, `"cuda"` in a library without CUDA or on a machine without a GPU, an engine this build does not have, or a failed render. | Read the message. For a missing default file, set `allow_download = 1`, put the file in the cache, or pass paths. For an unknown speaker, pick one the message lists. For `"cuda"`, use `"cpu"` or a CUDA build. |
| `GGTTS_ERR_PANIC` | -4 | A bug inside ggtts, caught at the boundary. The engine is dropped, so its handle now gives `GGTTS_ERR_HANDLE`. | Load again. Please report it as an issue, with the message. |
| `GGTTS_ERR_STOPPED` | -5 | Your stream callback returned non-zero. | Nothing: you asked for it. |
| `GGTTS_ERR_BUSY` | -6 | The engine is already rendering, on another thread or in its own stream callback. | Wait for that render, or load a second engine. |

Only unwinding panics are caught. An abort, a stack overflow or a crash in C code still ends the process.

## Threads

* **One render at a time per engine.** A second call on an engine that is rendering returns `GGTTS_ERR_BUSY` at
  once. It never waits and never deadlocks, including a call from the engine's own stream callback.
* **Different engines render at the same time**, on different threads. A second handle is a second loaded model, with
  its own memory.
* **`ggtts_last_error()` and `ggtts_last_error_key()` are per thread.** Read them on the thread that got the error,
  before that thread's next call.
* **`ggtts_free` never waits.** Called during a render (from another thread, or from the render's own callback), it
  returns at once. The render runs to its end, and the engine is dropped when it returns.

## Lifetime

| You get | Valid until | Free it with |
|---|---|---|
| A handle from `ggtts_load_with` | `ggtts_free(handle)`. Ids are never reused. | `ggtts_free` |
| `pcm` from `ggtts_render` | You free it, even after `ggtts_free(handle)`. | `ggtts_pcm_free(pcm, len)`, once |
| `samples` in a stream callback | The callback returns. | Nothing: the library frees it. |
| The string from `ggtts_last_error()` or `ggtts_last_error_key()` | The calling thread's next ggtts call. | Nothing. |
| The string from `ggtts_options_schema()` | The process ends. | Nothing. |
| `json` from `ggtts_capabilities` | You free it, even after `ggtts_free(handle)`. | `ggtts_string_free(json)`, once |

Strings and the settings struct you pass are read only during the call; you may free them after it returns.

## Versions

`GGTTS_ABI_VERSION` in the header and `ggtts_abi_version()` in the library go up by one whenever a function, a
struct, a struct field or a code is added. A function never changes its signature or behaviour.

| Version | Added |
|---|---|
| 1 | `ggtts_load`, `ggtts_render`, `ggtts_render_stream`, `ggtts_pcm_free`, `ggtts_free`, `ggtts_last_error` |
| 2 | `ggtts_load_with`, `ggtts_settings` (speaker, instruction), `ggtts_abi_version` |
| 3 | `ggtts_settings.device`, `.cache_dir` and `.allow_download`: the device and the default model |
| 4 | `ggtts_load_opts` and `ggtts_render_opts`: [options documents](#options-documents). `ggtts_settings` is frozen at version 3. |
| 5 | `ggtts_options_schema`, `ggtts_capabilities` with `ggtts_string_free`, and `ggtts_last_error_key`: [what the library and an engine take](#what-the-library-and-an-engine-take) |
| 6 | One-shot cancellation tokens and `ggtts_render_opts_cancellable` |
| 7 | `ggtts_load_opts_with_progress` |
| 8 | `ggtts_load_opts_cancellable` |
| 9 | `ggtts_render_document_evidence_cancellable`: kept-chunk evidence with cooperative cancellation |
| 19 | Boundary speech-end offsets and shared adaptive playback defaults |
| 20 | `ggtts_render_opts_timing_cancellable`: versioned timing events alongside raw PCM |
| 21 | `ggtts_render_opts_progress_cancellable` sends live plan and piece progress alongside raw PCM |
| 22 | boundary stream completion flag 16: the chunk's kept draw was judged silent, so its text was not spoken |

The evidence callback's UTF-8 text and sample pointers are borrowed until the callback returns. Its `start` and `speech_end` are sample offsets in the generated stream, not a device playback position. A caller must copy anything it retains. Evidence is provisional until the render succeeds. Evidence streams refuse frame streaming because frames can arrive before a draw is kept.

A program built against the version-3 header checks `ggtts_abi_version() >= 3` before passing the longer struct. A
version-2 library refuses it with `GGTTS_ERR_ARG`, so the check gives a clearer message, not safety. A version-3
library loads a version-2 struct exactly as before.

## What it does not do

* Per-render speakers: the speaker is fixed when the engine loads. Load another engine to change it. (An instruction
  can change per render, in a render document.)
* Write audio files. You get PCM; write it as you like (the example writes WAV).
* The JNI entry points the Kotlin binding needs: the archive's library exports the C ABI only. See
  [Kotlin and Android](kotlin-android.md).
