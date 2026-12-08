# ggtts

A rendering tool dedicated to getting the data that improves text-to-speech training. It renders speech, lets a person hear it and mark what is wrong, and stores those marks where training can use them.

> **Status: stable, v1.0.x.** Qwen3-TTS and Kitten-TTS 2 render with ggml on CPU and, in the Linux CUDA build, on supported NVIDIA GPUs. Each [release](https://github.com/dandelion-love/ggtts/releases/latest) carries `ggtts-render`, `ggtts-measure` and the C library with `ggtts.h` for Linux and Windows, Python wheels, an Android AAR, and the app for Android (APK) and Windows (zip). Model files are separate and download on first use.

## Speed

RTF is generation time over audio length, model load excluded; below 1 is faster than real time. Story text, default settings, default 1.7B model (4-bit talker) unless named.

| Device | Where | RTF | Since |
|---|---|---|---|
| RTX 3080 Ti | Windows app, CUDA | 0.47 | [v1.0.1](CHANGELOG.md#v101-2026-12-05) |
| i9-12900K | Windows app, CPU | 0.61 | [v1.0.1](CHANGELOG.md#v101-2026-12-05) |
| Galaxy Z Fold5 | Android, 1.7B | 0.98 | [v1.0.5](CHANGELOG.md#v105-2026-12-05) |
| Galaxy Z Fold5 | Android, 0.6B (8-bit talker) | 0.57 | [v1.0.3](CHANGELOG.md#v103-2026-12-05) |

How each figure was measured is in its CHANGELOG entry.

<table>
<tr>
<td><img src="docs/images/app-fold5.png" alt="The ggtts Android app after a story read on a Galaxy Z Fold5, RTF 0.69" width="300"></td>
<td><img src="docs/images/app-s9.png" alt="The ggtts Android app after a story read on a Galaxy Tab S9, RTF 1.08" width="300"></td>
</tr>
<tr>
<td>Galaxy Z Fold5, 1.7B (default), story read: RTF 0.69, first audio after 3.1 s.</td>
<td>Galaxy Tab S9, 1.7B (default), story read: RTF 1.08.</td>
</tr>
</table>

## Android's text-to-speech engine

The Android app is also a system text-to-speech engine, so apps that speak through Android's `TextToSpeech` API (reading apps, Settings' "Listen to an example") can read Cantonese with it, without the app open. Load a voice in the app, then pick "ggtts" as the preferred engine in the phone's text-to-speech settings. It speaks with the voice the app last loaded. It is slow to start (the first audio takes several seconds), so it does not suit screen readers. [android/README.md](android/README.md#androids-text-to-speech-engine) has the details and the limits.

<table>
<tr>
<td><img src="docs/images/systts-engine.png" alt="Preferred engine list in Android's settings with ggtts selected" width="300"></td>
<td><img src="docs/images/systts-settings.png" alt="Text-to-speech settings with ggtts as the preferred engine and Cantonese (Hong Kong) as the language" width="300"></td>
</tr>
<tr>
<td>ggtts chosen as the preferred engine (Galaxy Z Fold5).</td>
<td>The engine set to Cantonese (Hong Kong).</td>
</tr>
</table>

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

The first such run downloads the default model files (1.59 GB in all) into a per-user cache, checks each against its pinned sha256, and renders; later runs download nothing. The default speaker is `hk_voice_343`. The full file table and the download rules are in [docs/options.md](docs/options.md).

## Where to go next

- [Why labelling is the work](docs/why-labelling.md): the bottleneck, and why instruments are the answer.
- [The labelling loop](docs/labelling-loop.md): the five steps in full, and what a stored record holds.
- [Instruments](docs/instruments.md): the named hooks, the trace, and the rule that instruments never change output.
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
