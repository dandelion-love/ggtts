# Using ggtts from your own code

ggtts turns text into speech. Besides the `ggtts-render` command, you can call it from your own program through one of
three bindings. All three run the same engine code, take the same settings and return the same error codes.

| Binding | Use it from | Page |
|---|---|---|
| **C** | C, C++, or any language that calls a C library (Rust, Go, C#, Swift, ...) | [ggtts from C](c.md) |
| **Kotlin** | An Android app, or a desktop JVM | [ggtts from Kotlin and Android](kotlin-android.md) |
| **Python** | Python 3.9 or later | [ggtts from Python](python.md) |

Each page shows how to get the binding, then a first render that works, then covers loading, streaming, errors,
threads and freeing. Every C, Kotlin and Python example on these pages is a real file in [`examples/`](examples/), and CI compiles and runs each
one on every change that could break it, so the examples match the code.

## The ideas they share

* **An engine** runs one model family. Use `qwen3-tts`, `kitten-tts-2` or `voxcpm` in builds with those engines. The
  `fake` test engine makes a tone. Load once and reuse the engine for successive reads.
* **Model files** are separate from the application. Qwen uses a talker and codec. Kitten uses an LM,
  S3Gen decoder and prepared JSON voice. A VoxCPM GGUF includes its audio decoder.
* **The default model** for Qwen is the Hong Kong Cantonese 1.7B release. The two desktop files total
  1.59 GB. [Download rules and file roles](../model-downloads.md) vary by engine and build.
* **A named model.** The model argument (`load.model` in an options document) also takes a released model's name,
  such as `hk-cantonese-1.7b`: the binding downloads, verifies and loads its files as it does the default's, unless
  downloads are off. `ggtts-render --models` lists the names this build knows; an unknown name is refused
  (`GGTTS_ERR_ARG`, key `load.model`), listing them. A file named like a model is given as `./NAME`.
* **Text** is UTF-8, one paragraph per line. A render splits it into chunks, renders, checks and trims each, joins
  them and levels the whole read, as `ggtts-render --story` does.
* **The seed** controls sampling. For comparisons record the engine, model files, settings and backend as well.
  See [parity](../parity.md) for the limits of reproducibility.
* **The result** includes mono floating-point PCM and a sample rate. Use the rate returned by the binding.
  For example, VoxCPM2 produces 48 kHz audio.
* **Streaming** hands you each chunk as soon as it is ready, so playback can start early. You can stop it at any
  chunk.
* **One render at a time per engine.** A second call on a busy engine fails at once with `ERR_BUSY`; it never waits
  or deadlocks. Different engines render at the same time.

## The bindings compared

| | C | Kotlin / Android | Python |
|---|---|---|---|
| [Release packages](https://github.com/dandelion-love/ggtts/releases/latest) | Desktop archive with `lib/` and `include/ggtts.h` | Android arm64 AAR with the Kotlin class and JNI libraries | Platform wheel |
| Platforms of the released files | Linux x86-64 (glibc 2.35+), Windows x86-64, macOS 14+ arm64 | Android arm64-v8a. Build JNI locally for desktop JVM tests. | Linux x86-64 (`manylinux_2_35`), Windows x86-64 (`win_amd64`), macOS arm64 (`macosx_14_0_arm64`) |
| Load | `ggtts_load_with(...)` | `Ggtts.load(...)` | `ggtts.load(...)` |
| Engines | `qwen3-tts`, `kitten-tts-2`, `voxcpm`, `fake` subject to build features | the same | the same |
| No model given (Qwen3-TTS) | The default model | The default model | The default model |
| Downloads a missing default file | **Only if asked**: `allow_download = 1` | **Only if asked**: `allowDownload = true` | **By default**; `offline=True` turns it off |
| Cache location | `cache_dir` setting, else `GGTTS_CACHE_DIR`, else the per-user cache | `cacheDir` (an app passes its own) | `GGTTS_CACHE_DIR`, else the per-user cache |
| Speaker, style instruction (Qwen3-TTS) | `settings.speaker`, `settings.instruction` | `speaker =`, `instruction =` | `speaker=`, `instruction=` |
| Device | `settings.device`: `"cpu"` (default) or `"cuda"`, in a library built with CUDA. The archives' library is CPU only. | No CUDA device selector. Android builds can use LiteRT for supported decoder work. | `device=`: `"cpu"` (default) or `"cuda"`, in a build with CUDA. The wheels are CPU only. |
| Threads | `threads` argument; 0 or less is 4 | `threads = 4` | `threads=None` is 4 |
| Seed | You pass one | Default 20260905 | Default 20260905 |
| Result | `float *` and its length and rate; free with `ggtts_pcm_free` | `Pcm(samples: FloatArray, sampleRate)` | `Audio`: numpy or `array` samples, `sample_rate`, `write_flac()` |
| Streaming | `ggtts_render_stream` with a callback | `renderStream` with a listener | `tts.stream()` generator, or `render_stream` with a callback |
| Stopping a stream | Callback returns non-zero; the call returns `GGTTS_ERR_STOPPED` | Listener returns false; the call returns false | `break`, or callback returns `False`; the call returns `False` |
| Errors | A negative code, and `ggtts_last_error()` on the same thread | `GgttsException(code, message)` | `ggtts.GgttsError(code, message)` |
| Releasing | `ggtts_free(handle)` | `close()` or `use { }` | `close()` or `with` |
| Concurrency | One render per handle; `GGTTS_ERR_BUSY` | One render per instance; `ERR_BUSY` | One render per engine; `ERR_BUSY`; the GIL is released while loading and rendering |
| Writes audio files | No (you get PCM) | No (you get PCM) | FLAC |

## The error codes

All three bindings use these codes. Each page says what causes each one in that binding and what to do.

| Code | Value | Meaning |
|---|---|---|
| `OK` | 0 | Success (C only; the others just return). |
| `ERR_ARG` | -1 | An argument is wrong: bad text, a missing file argument, a setting the engine does not take. |
| `ERR_HANDLE` | -2 | The engine is closed, freed, or was never loaded. |
| `ERR_ENGINE` | -3 | The engine refused: a missing or bad file, an unknown speaker, a default file not downloaded, no such engine or device in this build, a failed render. |
| `ERR_PANIC` | -4 | A bug inside ggtts, caught at the boundary; the engine is dropped. |
| `ERR_STOPPED` | -5 | The stream was stopped. Only C returns it. |
| `ERR_BUSY` | -6 | The engine is already rendering. |

## Where else to look

* [The README](../../README.md): the command-line tools, the release archives, and the default model files.
* [`crates/ggtts-ffi/include/ggtts.h`](../../crates/ggtts-ffi/include/ggtts.h): the C header, with comments.
* [The Kitten README](../../crates/ggtts-kitten/README.md): how to make Kitten-TTS 2's files.
* [`CHANGELOG.md`](../../CHANGELOG.md): what changed in each release.
