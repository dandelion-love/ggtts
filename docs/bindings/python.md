# ggtts from Python

`import ggtts` loads a text-to-speech engine, renders text to audio, and writes FLAC. It is the same engine as the C
library, with the same settings and error codes, in a Pythonic shape. [All bindings](README.md) compares it with C
and Kotlin.

## Get it

ggtts is not on PyPI. Each release from the first after v0.1.0-rc.10 ships its wheels on the
[releases page](https://github.com/dandelion-love/ggtts/releases), beside the archives:

| Wheel | For |
|---|---|
| `ggtts-<version>-cp39-abi3-manylinux_2_35_x86_64.whl` | Linux x86-64 with glibc 2.35 or newer (Ubuntu 22.04 or later) |
| `ggtts-<version>-cp39-abi3-win_amd64.whl` | Windows x86-64 |
| `ggtts-<version>-cp39-abi3-macosx_14_0_arm64.whl` | Apple Silicon Macs with macOS 14 or newer (tested on macOS 15) |

One wheel serves every Python from 3.9. numpy is optional. Check a wheel, then install it:

```sh
gh attestation verify ggtts-<version>-cp39-abi3-manylinux_2_35_x86_64.whl -R dandelion-love/ggtts
pip install ggtts-<version>-cp39-abi3-manylinux_2_35_x86_64.whl
```

The wheels carry the Qwen3-TTS, Kitten-TTS 2 and VoxCPM engines and render on the CPU. The Linux wheel bundles the GNU OpenMP
runtime (libgomp), so a minimal system needs nothing added. The wheels' ggml is built portable, as the archives' is,
so on Linux and Windows they need the archives' CPU: x86-64 with AVX2, FMA, F16C and BMI2. The macOS wheel needs nothing
added. The Windows wheel is built with MSVC like the
Windows archive; if `import ggtts` fails for a missing DLL, install the Microsoft Visual C++ Redistributable for x64,
which the archive needs too.

**From source**, with the Rust toolchain that `rust-toolchain.toml` names, Python 3.9 or later, CMake and a C++
compiler:

```sh
git clone https://github.com/dandelion-love/ggtts && cd ggtts
git submodule update --init crates/ggtts-ggml-sys/ggml
pip install maturin
cd crates/ggtts-py
maturin build --release --features python,pyo3/extension-module,ggml   # Windows and macOS: bindgen in place of ggml (needs libclang)
pip install target/wheels/ggtts-*.whl
```

`--features` replaces the crate's default list, so name all of them. Without `ggml` (or `bindgen`) only the `fake`
test engine loads. Add `cuda` for `device="cuda"` (see [CUDA](#cuda)).

## A first render

This script loads Qwen3-TTS, renders one line, and writes `first_render.flac`. Run it with no arguments. The first run
downloads the default model (1.59 GB) into the cache, checks its sha256, and prints its progress to stderr. Later runs
download nothing.

<!-- example: examples/python/first_render.py -->
```python
"""first_render.py: load an engine, render one line, write it to a FLAC file.

    python first_render.py                                   Qwen3-TTS with its default model (downloaded once, 1.59 GB)
    python first_render.py qwen3-tts talker.gguf codec.gguf  Qwen3-TTS with model files you already have
    python first_render.py kitten-tts-2 lm.gguf s3gen.gguf voice.json
    python first_render.py fake                              the test engine: no files, a tone instead of speech
"""
import sys

import ggtts

engine, model, codec, voice = (sys.argv[1:] + [None] * 4)[:4]
engine = engine or "qwen3-tts"

with ggtts.load(engine, model=model, codec=codec, voice=voice) as tts:
    audio = tts.render("今日天氣好好。")       # one paragraph per line; seed=20260905 unless you pass one
    path = audio.write_flac("first_render.flac")
    print(f"{len(audio)} samples at {audio.sample_rate} Hz ({audio.duration:.2f} s), written to {path}")
```

## Loading

```text
ggtts.load(engine=None, model=None, codec=None, voice=None, speaker=None, instruction=None,
           device=None, threads=None, offline=None, progress=None, options=None) -> ggtts.TTS
```

An argument left None is not given: the [options document's](#options) value, else the default the table names.

| Argument | Meaning |
|---|---|
| `engine` | `"qwen3-tts"` (the default), `"kitten-tts-2"`, or `"fake"` (a test engine that needs no files). `ggtts.ENGINES` lists what this build has. |
| `model` | The model GGUF: Qwen3-TTS's talker, or Kitten-TTS 2's LM. A `str` or a path. None for Qwen3-TTS means the default model (below). |
| `codec` | The audio decoder GGUF: Qwen3-TTS's 12 Hz codec, or Kitten-TTS 2's S3Gen GGUF. None for Qwen3-TTS means the default codec. |
| `voice` | Kitten-TTS 2's prepared reference voice (a JSON file). |
| `speaker` | A Qwen3-TTS speaker the model has, such as `"hk_voice_777"`. Case is ignored. |
| `instruction` | A Qwen3-TTS style instruction for every chunk, such as `"Speak slowly and softly."` |
| `device` | `"cpu"` (the default) or `"cuda"`. See [CUDA](#cuda). |
| `threads` | CPU threads. None means 4. Before each graph, ggtts lowers the count to the CPUs the process may use at that moment, re-read at most every 100 ms, and says so once on stderr. On Windows only the processor count is seen, not affinity or job objects. |
| `offline` | True: never download. A default model file missing from the cache is then an error naming it and its URL. |
| `progress` | A function called with each download message. By default they go to stderr. |
| `options` | A load document, a dict or a JSON string: every option a load takes, and render defaults. See [Options](#options). |

A setting the engine does not take is refused (`ERR_ARG`), never ignored. For `speaker` and `instruction`, an empty
string is the same as None: no setting. That is not true of `model`, `codec` and `voice`: an empty one is taken as a
path and fails with `ERR_ENGINE`, so pass None, not `""`, to get the default model. A file that is missing or is not a GGUF is refused before any engine loads. The settings hold for the engine's life.

What was loaded is on the `TTS`: `tts.engine`, `tts.speaker` (None for the model's own), `tts.instruction`,
`tts.device`, `tts.info` (the engine's family, backend and parity level) and `tts.model_files` (each file's role,
path, and source: `path` if you gave it, `cache` for a default file).

`GGTTS_KITTEN_FULL_HEAD=1` (exactly `1`) makes Kitten-TTS 2 compute its whole output head instead of the rows a step can
keep (see the crate README). It is a diagnostic switch read from the process environment only; no binding setting
carries it.

### The default model (Qwen3-TTS)

With engine `"qwen3-tts"` and no `model` or no `codec`, ggtts uses the same default files as `ggtts-render`: the
v0.0.6 talker and codec of
[jmtl/hk-cantonese-cc0-qwen3-tts-GGUF](https://huggingface.co/jmtl/hk-cantonese-cc0-qwen3-tts-GGUF), 1.59 GB in all,
each checked against a pinned sha256. A path you give is used as it is, and you may give one and not the other. Read
the model's card before you use its voice; its licence is the model's, not this repository's.

* **Python downloads by default.** A default file missing from the cache is downloaded inside `ggtts.load`, which
  blocks until it is verified. `offline=True` turns that off. (The C and Kotlin bindings are the other way round:
  they download only when asked.)
* **After an update of ggtts.** The default was v0.0.5 before, so the first load downloads the new talker, 1.30 GB. To
  stay on v0.0.5, load `model="hk-cantonese-1.7b-v0.0.5"`
  ([what changed](../model-downloads.md#moving-from-v005-to-v006)).
* **The cache.** `$XDG_CACHE_HOME/ggtts` (else `~/.cache/ggtts`) on Linux, `~/Library/Caches/ggtts` on macOS, and
  `%LOCALAPPDATA%\ggtts\cache` on Windows. Set the environment variable `GGTTS_CACHE_DIR` to move it; `load` has no
  argument for it. The [model download guide](../model-downloads.md) lists the files,
  their hashes and how a download is checked.
* **The speaker.** The default model's speakers are `hk_voice_343` (used when you give none) and `hk_voice_777`. A
  model you give by path uses its own default when you give none: `hk_cantonese_speaker` if it has one, otherwise
  the first of its speakers in alphabetical order (`hk_voice_343` for the v0.0.5 and v0.0.6 talkers). An unknown speaker is `ERR_ENGINE`, and the message lists the model's speakers.

### Kitten-TTS 2

Kitten-TTS 2 needs `model` (the LM GGUF), `codec` (the S3Gen GGUF) and `voice` (a reference voice made by
`ggtts-kitten prepare`). See [the Kitten README](../../crates/ggtts-kitten/README.md) for the published
Cantonese GGUFs, conversion from source and the separate voice preparation step. It takes no speaker and no instruction (`ERR_ARG`). Its licence is the model's: audio rendered with it must not
be used to train other models.

```sh
python first_render.py kitten-tts-2 kitten-lm.gguf kitten-s3gen.gguf prepared-voice.json
```

### CUDA

`device="cuda"` renders on an NVIDIA GPU, but only in a build with the `cuda` feature
(`--features python,pyo3/extension-module,cuda`). **The release wheels are CPU builds**: they refuse `"cuda"` with
`ERR_ENGINE` before reading any file. Any other device name is `ERR_ARG`, and the fake engine takes `"cpu"` only.

## Rendering

`tts.render(text, seed=None, options=None)` renders the whole text and returns an `ggtts.Audio`.

* **Text** is one paragraph per line. Empty lines are skipped. Text with nothing to say (empty, or only punctuation)
  is `ERR_ARG`, refused before any rendering.
* **The render** splits the text into chunks, renders each, checks it, trims it, joins them and levels the whole read,
  as `ggtts-render --story` does. It is the C library's render: the same text and seed give the same samples.
* **The seed** fixes the random draws. It is the **seed salt**: each chunk's sampler seed is derived from the text, a
  fixed story id and this salt, so it is not the sampler seed of `ggtts-render --text --seed`. In an options document
  its key is `render.seed_salt` (a string). With no `seed` and no `options`, the salt is `ggtts.DEFAULT_SEED`,
  20260905. With `options` and no salt given (by `seed`, the document or the load's defaults), the salt is empty, as
  the C library's `ggtts_render_opts` leaves it, so the same document renders the same samples in both. Pass `seed`
  to keep a render the same with and without a document.
* **`options`** is a render document, laid over the load's render defaults. See [Options](#options).

An `Audio` holds mono float32 samples:

| Member | What it is |
|---|---|
| `audio.samples` | The samples: a float32 numpy array when numpy is installed, else an `array.array('f')`. |
| `audio.numpy()` | The samples as a numpy array (needs numpy). |
| `audio.pcm`, `audio.to_bytes()` | The samples as native-endian float32 bytes. |
| `audio.sample_rate` | Samples per second (24000 for the models above). |
| `len(audio)`, `audio.duration` | The number of samples, and seconds. |
| `audio.write_flac(path)` | Write 16-bit mono FLAC. The suffix is forced to `.flac`; returns the path written. |

`ggtts.write_flac(path, samples, sample_rate=None)` writes any float32 samples (an `Audio`, a numpy array, an
`array.array`, float32 bytes or a list of floats) the same way.

## Streaming and stopping

Two ways to get each chunk as soon as it is ready, so playback can start before the render ends:

* **`tts.stream(text, seed=..., options=...)`** is a generator of `Audio` chunks, in order. `break` stops the render after the
  chunk in progress. It renders on a background thread, and at most one finished chunk waits for you.
* **`tts.render_stream(text, on_chunk, seed=..., options=...)`** calls `on_chunk(audio)` with each chunk, on the calling thread.
  Return `False` to stop. An exception in `on_chunk` stops the render and is raised from `render_stream`. It returns
  True when the whole text was rendered, False when stopped.

Stopping is not an error in Python: neither raises `ERR_STOPPED`. Without `options`, the chunks are the render's
samples *before* its final level step: joined, they have the render's length, but not its exact values. With
`options`, a stream is levelled by default, as `ggtts-render --stream` levels it, so it plays at the loudness a
listener expects: use that for listening ([Options](#options)).

This script streams, stops early both ways, tries a render from inside the callback, and shows three errors:

<!-- example: examples/python/stream.py -->
```python
"""stream.py: render piece by piece, stop early, and see the threading rules and error codes at work.

    python stream.py                                   Qwen3-TTS with its default model, offline (it must be in the cache)
    python stream.py fake                              the test engine
    python stream.py qwen3-tts talker.gguf codec.gguf
"""
import sys

import ggtts

engine, model, codec = (sys.argv[1:] + [None] * 3)[:3]
engine = engine or "qwen3-tts"
TEXT = "今日天氣好好。\n我哋去海邊行下。\n行完之後，去食飯。"

try:
    tts = ggtts.load(engine, model=model, codec=codec, offline=True)  # offline: never download
except ggtts.GgttsError as e:
    # e.code is one of ggtts.ERR_*; an ERR_ENGINE here names a missing default file and its URL.
    sys.exit(f"load failed: {e.message} (code {e.code})")

with tts:
    # 1. A generator: each chunk as soon as it is ready. `break` stops the render after the chunk in progress.
    for n, chunk in enumerate(tts.stream(TEXT), start=1):
        print(f"chunk {n}: {len(chunk)} samples at {chunk.sample_rate} Hz")
        if n == 2:
            break

    # 2. A callback: return False to stop. render_stream returns False when stopped, True when the text was done.
    busy = []

    def on_chunk(chunk):
        try:
            tts.render("x")                    # one render at a time per engine: this is refused
        except ggtts.GgttsError as e:
            busy.append(e.code)
        return False                           # stop after the first chunk

    finished = tts.render_stream(TEXT, on_chunk)
    print(f"render_stream finished: {finished}; a render from the callback raised code {busy[0]} (ERR_BUSY)")
    assert finished is False and busy == [ggtts.ERR_BUSY]

    # 3. Text with nothing to say is refused before rendering.
    try:
        tts.render("？！")
    except ggtts.GgttsError as e:
        print(f"punctuation only: code {e.code} (ERR_ARG): {e.message}")
        assert e.code == ggtts.ERR_ARG

# 4. After close (here, the end of the with block) every call raises ERR_HANDLE.
try:
    tts.render(TEXT)
except ggtts.GgttsError as e:
    print(f"after close: code {e.code} (ERR_HANDLE)")
    assert e.code == ggtts.ERR_HANDLE
```

## Options

Every option of ggtts's options table reaches Python through one argument, `options`, so an option added to the table
needs no new keyword. A document is a dict, or the same as a JSON string. It is the C library's options document
([C: options documents](c.md#options-documents)), checked by the same code: the schema is
`schemas/ggtts-options-1.schema.json`, and [docs/options.md](../options.md) describes the sections.

* **`ggtts.load(options=...)`** takes the `load` section (every argument of `load` has its key there, and
  `cache_dir`, the cache a default model file is looked up in), and `render` defaults that every render on the engine
  starts from. `"engine"` may be `"auto"`, the document's default: the model's architecture, read from its GGUF, and
  with no model `"qwen3-tts"`. The whole document is checked against the engine before any file is read.
* **`tts.render(text, options=...)`**, **`tts.render_stream(..., options=...)`** and **`tts.stream(..., options=...)`**
  take a render document, laid over the load's defaults: `render` `seed_salt`, `instruction`, `steer` with
  `steer_scale` and `steer_layers`, `redraw` and `edge_s`, and `observe` `trace` with `trace_level` (a trace file as
  `ggtts-render --trace` writes it). A stream through a document is levelled as `ggtts-render --stream` levels it: held until the first `output.stream_level_seconds` of audio (5 s unless given) set one gain, then each piece at that gain.
  `{"output": {"stream": "raw"}}` (or `"stream_raw": true`) hands the pieces over before the level step instead,
  as a stream with no `options` does. `render` refuses `output.stream`: stream with `render_stream` or `stream`.
* **One chunk at an exact seed:** `{"render": {"seed": S}}`. `render.seed` renders the text as one chunk at exactly that seed, drawn once and kept whole (no planning, judge, redraw, trim or level), as `ggtts-render --text TEXT --seed S` renders it: the same model, speaker, device and threads give the same samples, without a process, a model load or a hash per chunk. It cannot be given with `seed_salt` (the render call's own seed argument is one), `redraw` or `edge_s`, and an empty text is refused under `render.text`. For example,
  `tts.render("多謝晒", options={"render": {"seed": 20260905}})`.
* **Refused:** a `load` key in a render document, `render.text` and `render.story`,
  `render.judge`, `render.measure_timings`, the reports and logging, `output.out` and `output.stream_format`,
  instruments, and the book options.
* **Given twice:** a value given both as an argument (`speaker=`, `instruction=`, `device=`, `threads=`, `offline=`,
  `engine=`, `model=`, `codec=`, `voice=`, or a render's `seed=`) and under its key in the document is refused,
  naming both. Neither wins, so say which you meant.

**What the library states.** `ggtts.options_schema()` is the options schema as a dict: every option a document may
give, with its type, default and phase, from the library (the C library's `ggtts_options_schema`), so no schema file
ships with the package. `tts.capabilities()` is what a loaded engine supports, as a dict (`ggtts-capabilities/1`, the
C library's `ggtts_capabilities`): `family`, `instruction` and `no_instruction_why`, `steering`, `speakers` and
`speaker_names` (the model's speakers), `languages` and the three keys beside it
([what each language value means](../options.md#what-each-language-value-means)), `devices`, `hooks` and
`step_events`. Read them to offer only what the engine takes.

A refused option is a `ggtts.OptionError`: a `GgttsError` with `ERR_ARG` and a `ValueError`. Its `key` is the option's
schema key, read from the library and never parsed from the message: `render.steer` for steering on an engine that has
none, `render.nonesuch` for an unknown key. A document that is not JSON is refused whole, with `key` None.

This script loads with a document, renders and streams with render documents, and catches a refusal:

<!-- example: examples/python/options.py -->
```python
"""options.py: every option through one argument, `options`, at load and per render; a refused option names its key.

    python options.py                                   Qwen3-TTS with its default model (downloaded once, 1.59 GB)
    python options.py qwen3-tts talker.gguf codec.gguf  Qwen3-TTS with model files you already have
    python options.py fake                              the test engine: no files, a tone instead of speech
"""
import sys

import ggtts

engine, model, codec = (sys.argv[1:] + [None] * 3)[:3]
load = {"engine": engine or "qwen3-tts"}
if model:
    load.update(model=model, codec=codec)

# The load document: the load section, and render defaults every render on this engine starts from.
with ggtts.load(options={"load": load, "render": {"edge_s": 0.25}}) as tts:
    # A render document, laid over those defaults. seed= is the same value as "render": {"seed_salt": "7"}.
    audio = tts.render("今日天氣好好。", seed=7, options={"render": {"redraw": 1}})
    print(f"{audio.duration:.2f} s at {audio.sample_rate} Hz")

    # A stream through a document is levelled as ggtts-render --stream levels it: one gain from the first 5 s.
    pieces = list(tts.stream("今日天氣好好。\n我哋去海邊行下。", options={}))
    # "raw" asks for the pieces before the level step, as a stream with no document hands them.
    raw = list(tts.stream("今日天氣好好。\n我哋去海邊行下。", options={"output": {"stream": "raw"}}))
    print(f"{len(pieces)} levelled pieces, {len(raw)} raw")

    # A refused option is an OptionError: a ValueError and a GgttsError, whose key is the option's schema key.
    try:
        tts.render("今日天氣好好。", options={"render": {"nonesuch": 1}})
    except ValueError as e:
        print(f"refused {e.key}: {e.message}")
        assert e.key == "render.nonesuch"
```

## Logging

The engine logs each read to Python's `logging`, logger `ggtts`. Each read logs its settings and chunk plan, each
streamed piece's timing, and the totals with the RTF; the engine's notices go there too
([timing and logging](../timing-and-logging.md#one-log-level-for-every-front-end)). Two levels apply:

* **The engine's**, from the load document's `observe.log_level` (unset is `info`), for example
  `ggtts.load(options={"load": {"engine": "fake"}, "observe": {"log_level": "debug"}})`. It belongs to the process:
  the last load that names one sets it.
* **Python's**, on the `ggtts` logger and its handlers. With no logging configured, Python prints warnings and
  errors only. `logging.basicConfig(level=logging.INFO)` shows each read.

A render document cannot set the level, and `observe.log_format` is refused: Python's formatters own the format.

## Errors

Every failure is a `ggtts.GgttsError` with `code` (one of the constants below, the C library's codes), `message`, and
`key`: the schema key of the one option refused, or None. A refused option is a `ggtts.OptionError`, which is also a
`ValueError` ([Options](#options)).

| Code | Value | What happened | What to do |
|---|---|---|---|
| `ggtts.ERR_ARG` | -1 | An argument is wrong: empty or punctuation-only text, a missing `model`, `codec` or `voice` the engine needs, a speaker or instruction for an engine that takes none, or an unknown device. | Fix the argument the message names. |
| `ggtts.ERR_HANDLE` | -2 | The engine was closed, or dropped after a panic. | Load again. Do not use a `TTS` after `close()`. |
| `ggtts.ERR_ENGINE` | -3 | The engine refused: an unknown engine name, a missing file or one that is not a GGUF, an unknown speaker, an instruction the checkpoint takes none of, a default model file missing while `offline`, a failed or mismatched download, `"cuda"` in a build without CUDA, an engine this build does not have, or a failed render. | Read the message. For a missing default file, allow the download, put the file in the cache, or pass paths. For an unknown speaker, pick one the message lists. For `"cuda"`, use `"cpu"` or a CUDA build. |
| `ggtts.ERR_PANIC` | -4 | A bug inside ggtts, caught before it reached Python. The engine is dropped. | Load again. Please report it as an issue, with the message. |
| `ggtts.ERR_STOPPED` | -5 | Never raised in Python: a stopped stream returns instead. It exists so the codes match C. | Nothing. |
| `ggtts.ERR_BUSY` | -6 | The engine is already rendering, on another thread or in its own stream callback. | Wait for that render, or load a second engine. |

## Threads and the GIL

* **The GIL is released while an engine loads (and downloads) and while it renders**, so your other Python threads
  keep running. `render_stream` takes the GIL back only to call your callback.
* **One render at a time per engine.** A second call on an engine that is rendering raises `ERR_BUSY` at once. It
  never waits and never deadlocks, including a call from the engine's own callback.
* **Different engines render at the same time**, on different threads. A second engine is a second loaded model, with
  its own memory.
* **`close()` never waits.** Called while another thread renders, it returns at once; that render finishes, and the
  engine goes when it returns.

## Lifetime

* Use the `TTS` as a context manager (`with ggtts.load() as tts:`), or call `tts.close()`. After that, every call
  raises `ERR_HANDLE`. `tts.closed` says which.
* An `Audio` holds its own copy of the samples. It stays valid after the engine is closed.

## What it does not do

* Per-render speakers: the speaker is per engine. Load another engine to change it. (An instruction may be given
  per render, as `render.instruction` in a render document.)
* A cache directory argument: use `GGTTS_CACHE_DIR`, or `load.cache_dir` in a load document.
* Play audio. Pass `audio.samples` and `audio.sample_rate` to the audio library you use.

## Direct a chapter

Use [chapter.py](examples/python/chapter.py) to render a short chapter to FLAC with a WebVTT sidecar. Pass `fake` to check file creation or `qwen3-tts` to use the default Cantonese model and its two voices. Run in an empty output directory. The example writes fixed filenames.

```python
from ggtts.audiobook import Cue, render_chapter

chapter = render_chapter(
    [Cue("雨停咗。"), Cue("「3日？」", "guest", reading="「三日？」", pause_before_ms=350)],
    {"narrator": narrator, "guest": actor},
)
```

- Supply open ggtts engines as the cast. A role uses the same engine on every appearance. The caller manages engine lifetime. For one voice, map several roles to the same engine. Several open models can require substantial memory.
- Use one complete line or paragraph per cue. A reading replaces the entire spoken passage and leaves the displayed passage intact. It is ordinary text in the voice's language. There is no SSML parser or automatic casting.
- A pause specifies a minimum of 0 to 60,000 milliseconds before the cue. Exact zero samples on either side count toward the request. Low-level sound is preserved, so perceived pauses can be longer. Different sample rates raise an error. No resampling or loudness matching is performed.
- The helper uses each engine's normal render path. Qwen3-TTS can use a supported named speaker, Kitten-TTS 2 uses its prepared reference and VoxCPM uses the loaded configuration. Verify the language and model permissions for every voice. Mixing engines requires matching sample rates.
- Render one chapter at a time. The result holds the whole chapter in memory. Each span covers the cue's original rendered audio in samples, excluding added padding. WebVTT uses these boundaries for passage-level captions. Only the original display text goes into captions. Store the captions privately if they contain book text.

## Remember characters and scenes across chapters

The experimental `ggtts.memory.BookMemory` API stores one SQLite checkpoint per book edition. Use it when preparing a Cantonese chapter script before rendering. A checkpoint holds alias links, the previous character, the current location, its age, the latest suggestion and ordering fingerprints. Provide the same ordered roster and an opaque, edition-specific key each time. Use a private directory. SQLite is unencrypted. Names and aliases can identify a book even though the checkpoint omits dialogue and narration.

The optional `ggtts.d1.Native` adapter runs two choices per turn against a trusted local `eval_choice` executable and the mixed d1-omni-600M Q8 scorer. It verifies the GGUF digest before starting. Neither executable nor weights are included in the Python wheel. The [public research recipe](https://github.com/dandelion-love/d1-cantonese-recipe) describes building the evaluator and producing the matching GGUF. Do not use the stock checkpoint with this adapter. You can supply a separate local predictor with the same callback contract.

```python
from ggtts.d1 import Native
from ggtts.memory import BookMemory

names = ("小雲", "阿海")
turn = {"chapter": 1, "context": "原來過客就係小雲。過客入到茶樓問：", "target": "仲有冇位？"}
with Native(executable_path, model_path) as d1, BookMemory(database_path) as memory:
    suggestion = memory.advance("edition-1", 1, names, turn, d1.predict)
    cue = suggestion.cue(turn["target"])  # neutral narrator until reviewed
```

Pass a complete dialogue turn and its preceding narration. The context is evidence only. Include a separate narrator cue for any narration that should be read. Model history is never sent to the synthesizer. Inspect `speaker`, `scene`, `speaker_source`, `scene_source` and `changed` before calling `suggestion.cue(text, approve_voice=True, approve_change=True, pause_ms=350)`. This selects the canonical role and a requested pause at scene entry. Map each canonical name to its chosen engine in `render_chapter`. An unknown role stays with the narrator. No sound effects or automatic voice changes are enabled.

- Number turns from one across the book. A retry of the latest identical turn returns its stored result. Gaps, rewinds, a different cast or a changed latest turn fail. Use a new key for a changed edition or predictor. `memory.forget(key)` deletes the checkpoint. Replay from the beginning if seeking backwards.
- Use `memory.correct(key, seq, names, speaker="阿海", scene="hall")` on the latest turn before continuing. Either field may be omitted. Use `"unknown"` to clear an uncertain inference. Corrections affect the next turn. A corrected scene does not request a pause.
- Identity links learned from explicit reveals survive chapter boundaries. A conflicting alias becomes unknown. A chapter boundary resets the recent speaker and place. The continuation rule is conservative and scene carry expires after four turns. These heuristics can mistake references for arrivals or miss indirect attributions.
- The callback receives a dictionary with chapter, context and target plus two to four candidate names. Return a mapping from `speaker` and `scene` to pairs of label and probability. Supported scenes are `tavern`, `outdoors`, `hall`, `chamber` and `unknown`. For larger casts, mentioned characters and a recent speaker take priority over roster order. A speaker outside the shortlist may be missed.
- The model supplies fallback choices at 0.75 confidence. Explicit cues and carried context have priority. Optional `contextual=True` prepends relevant history to model input. Keep the setting fixed for a book and pass it to corrections too. No automatic transition is safe to assume from a remembered location alone.
