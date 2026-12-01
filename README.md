# ggtts

A rendering tool dedicated to getting the data that improves text-to-speech training. It renders speech, lets a person hear it and mark what is wrong, and stores those marks where training can use them.

> **Status: release candidate.** Qwen3-TTS and Kitten-TTS 2 render with ggml on CPU and, in the Linux CUDA build, on supported NVIDIA GPUs. Release archives include `ggtts-render`, `ggtts-measure` and the C library with `ggtts.h`; model files are separate.

## The loop

![The loop: render, listen, mark, store, feed back](docs/images/loop.svg)

1. **Render.** Text or a book chapter into speech, with a fixed seed so the render can be reproduced exactly.
2. **Listen.** On desktop or on a phone.
3. **Mark.** Say what is wrong and where: a wrong tone, a wrong reading, a skipped word. One tap per mark, where you are listening.
4. **Store.** Every instrument reading for a clip lands in one record.
5. **Feed back.** Marks go back into training.

## Quick start

![One command to a first render](docs/images/quickstart.svg)

```bash
ggtts-render --text "我哋聽日一齊去海邊睇日落。" --out x.flac
```

The first such run downloads the default model files (2.33 GB in all) into a per-user cache, checks each against its pinned sha256, and renders; later runs download nothing. The default speaker is `hk_voice_343`. The full file table and the download rules are in [Model downloads](docs/model-downloads.md). Run `ggtts-render --models` to list available named models, or pass `--model hk-cantonese-1.7b` to select one; the model guide explains offline and cached use.

## Where to go next

- [Why labelling is the work](docs/why-labelling.md): the bottleneck, and why instruments are the answer.
- [The labelling loop](docs/labelling-loop.md): the five steps in full, and what a stored record holds.
- [Instruments](docs/instruments.md): the named hooks, the trace, and the rule that instruments never change output. Current traces use `ggtts-trace/3`; readers also accept `/2`, while `/1` is no longer read.
- [What is being built now](docs/roadmap.md): fast rendering on Android, ebooks mode, the mark UI in Flutter, and one central store.
- [What ggtts is today](docs/overview.md): the engines, the pipeline, and the binaries.
- [How parity is tested](docs/parity.md): the ladder from identical tokens to distributions.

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
