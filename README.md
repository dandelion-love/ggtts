# ggtts

A rendering tool dedicated to getting the data that improves text-to-speech training. It renders speech, lets a person hear it and mark what is wrong, and stores those marks where training can use them.

> **Status: release candidate.** Qwen3-TTS and Kitten-TTS 2 render with ggml on CPU and, in the Linux CUDA build, on supported NVIDIA GPUs. Release archives include `ggtts-render`, `ggtts-measure` and the C library with `ggtts.h`; model files are separate.

## Why this exists

A speech model only gets better when training can see what is wrong with what it said. The rendering pipeline runs through many components and passes, so understanding it takes instruments. This is where ggtts comes in, it provides named hooks to measure and to experiment. Along that line, human feedback is one of the most valuable instruments, and a major focus for ggtts.

Labels are the bottleneck, so ggtts exists to make labelling easy and fun. Render fast, listen anywhere, mark in one tap, and every mark lands in one shared store. The marks then go back into training, as better training data and as pairs of a wrong reading against a right one that teach the model to prefer the right one.

## The loop

1. **Render.** Text or a book chapter into speech, with a fixed seed so the render can be reproduced exactly.
2. **Listen.** On desktop or on a phone.
3. **Mark.** Say what is wrong and where: a wrong tone, a wrong reading, a skipped word. This is the human-feedback instrument: one tap per mark, where you are listening.
4. **Store.** Every instrument reading for a clip lands in one record: the audio, the text, the classifier's result, a language model's assessment of the Jyutping, and the human marks. Jyutping is the romanization that spells out Cantonese sounds, syllable by syllable.
5. **Feed back.** Marks go back into training: better training data, and pairs of a wrong reading against a right one that teach the model to prefer the right one.

## Instruments

ggtts provides named hooks to measure and to experiment. For a story or a `--text` render, `--trace FILE` writes the complete event stream, and `ggtts-render --instrument NAME` runs instruments on the finished render, each in its own process with its own log, a timeout, and a crash boundary. Instruments are opt in and never change output: with tracing off nothing is computed for it, and an instrument never draws from the sampler's random stream. The hook points and the stream's schema are in [docs/instruments/hooks.md](docs/instruments/hooks.md).

## What is being built now

Four pieces of work, each serving an instrument in the loop above.

**Fast on Android.** Render on the phone at a usable speed. The decode work is being moved to LiteRT, the runtime for running models on phones. The known ceiling is the per-frame structure of the decoder: each 80 ms frame is one talker step plus 15 small code-predictor steps, and at these sizes the time goes into overhead, not arithmetic. The point is that the renderer, and the marking that goes with it, works where people actually listen.

**Ebooks mode.** Read an EPUB, render it chapter by chapter, listen and mark as you go. A whole book is listening material at scale. `ggtts-book` already reads a book into chapters and plans every chunk with its seed; rendering chapters with a real engine and exporting a chaptered audiobook are the steps being finished. See [docs/book.md](docs/book.md).

**Mark UI in the Flutter app.** The human-feedback instrument, native in the app where you listen, not on a separate web page. Listening pages exist on the web today; the work is to bring that UI into the Flutter app so a mark is one tap in the same place as the listen. See [apps/flutter/README.md](apps/flutter/README.md).

**One central store.** Where every instrument reading lands: every clip's audio, text, classifier result, language-model Jyutping assessment, and human marks in one place, keyed so a clip can be found again by its content, its model, and its seed. This is the part being defined now; until it exists, marks live on listening pages and in per-render reports.

## What it is today

A text-to-speech engine on ggml, written in Rust: one engine per model architecture, a pluggable compute stack, and token-exact parity tests. Qwen3-TTS first, Kitten-TTS 2 second. Long text is split into chunks with a deterministic rule, each chunk gets its own seed, and the read is levelled and written as FLAC with a provenance manifest. A render can be reproduced from its command line and its manifest.

The design rule that governs new work is in [docs/architecture-direction.md](docs/architecture-direction.md): a capability is defined once, as data with a schema, on one shared surface, and front ends pass it through.

| Binary | Job |
| --- | --- |
| `ggtts-render` | Render text or a story to FLAC and/or a live stream |
| `ggtts-book` | Render an EPUB chapter by chapter |
| `ggtts-measure` | Run instruments on existing audio |
| `ggtts-kitten-convert` | Convert the published Kitten-TTS 2 model and its decoder to GGUFs |
| `ggtts-kitten` | Prepare a Kitten reference voice from a short clip and its transcript |

ggtts can also be called from your own code: the C library (`include/ggtts.h`), a Kotlin class for Android over JNI, and a Python package, `import ggtts`. Start at [docs/bindings](docs/bindings/README.md).

## Quick start

With no `--model`, `ggtts-render` renders with the Qwen3-TTS engine on its default files, so text is all a render needs:

```bash
ggtts-render --text "我哋聽日一齊去海邊睇日落。" --out x.flac
```

The first such run downloads the default model files (2.33 GB in all) into a per-user cache, checks each against its pinned sha256, and renders; later runs download nothing. The default speaker is `hk_voice_343`; the model's other speaker is `hk_voice_777`. Both files come from [jmtl/hk-cantonese-cc0-qwen3-tts-GGUF](https://huggingface.co/jmtl/hk-cantonese-cc0-qwen3-tts-GGUF) at its `v0.0.5` tag. The full file table, with sizes and hashes, is `ggtts_models::QWEN3_TTS` in `crates/ggtts-models`, and the download, cache, and verification rules are in [docs/options.md](docs/options.md).

Render a story and listen while it renders:

```bash
ggtts-render --story story.txt --out story.flac --stream - --stream-format wav | ffplay -nodisp -autoexit -i -
```

Each release has three archives, named `ggtts-<tag>-<platform>-ggml-<ggml pin>`: Linux CPU, Linux CUDA, and Windows CPU. All three need an x86-64 CPU with AVX2, FMA, F16C and BMI2. Which archive, what it needs, and how parity is tested across platforms are in the release notes and [docs/options.md](docs/options.md).

## How parity is tested

The tests compare outputs, not impressions. Codec tokens must be identical to the reference runtime for the same model, text, seed, and platform; decoder audio must be identical for identical tokens; the pipeline is checked case by case against recorded cases. Across platforms, or on a backend other than ggml, the bar is distributions, not identity, because compilers order floating-point sums differently. The reference runtime is [qwen3-tts.cpp](https://github.com/Danmoreng/qwen3-tts.cpp), and ggtts pins the same ggml commit.

## Building

```sh
cargo build
cargo test
cargo run -p ggtts-cli --bin ggtts-render -- --version
```

`rust-toolchain.toml` pins the Rust toolchain. CI runs `cargo fmt`, `clippy -D warnings`, and the tests on Linux and Windows. What changed between releases is in [`CHANGELOG.md`](CHANGELOG.md).

## Contributing

Open an issue before a large change. The ground rules are in [`CONTRIBUTING.md`](CONTRIBUTING.md): parity is the contract, every test must be able to fail, instruments never change output, and audio output is FLAC.

## Licence

MIT. Third-party sources and what is taken from each are listed in [`THIRD_PARTY.md`](THIRD_PARTY.md).