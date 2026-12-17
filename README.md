# ggtts

A rendering tool dedicated to getting the data that improves text-to-speech training. It renders speech, lets a person hear it and mark what is wrong, and stores those marks where training can use them.

> **Status: stable, v1.0.x.** Qwen3-TTS and Kitten-TTS 2 render with ggml on CPU and, in the Linux CUDA build, on supported NVIDIA GPUs. Each [release](https://github.com/dandelion-love/ggtts/releases/latest) carries `ggtts-render`, `ggtts-measure` and the C library with `ggtts.h` for Linux and Windows, Python wheels, an Android AAR, and the app for Android (APK) and Windows (zip). Model files are separate and download on first use.

[Explore the user journeys](docs/journeys/README.md) · [Use ggtts as Android’s speech engine](docs/journeys/system.md) · [Compare Speak and Render](docs/journeys/reader.md)

## 簡介與狀態

專為取得可改善文字轉語音（TTS）訓練的資料而設的渲染工具。它負責生成語音，讓人聆聽並標記哪裡有問題，再把這些標記存放在訓練可以使用的地方。

> **狀態：穩定，v1.0.x。** Qwen3-TTS 及 Kitten-TTS 2 以 ggml 在 CPU 上渲染；Linux CUDA 版本亦支援在受支援的 NVIDIA GPU 上渲染。每個[發佈版本](https://github.com/dandelion-love/ggtts/releases/latest)均附有 `ggtts-render`、`ggtts-measure`，以及附 `ggtts.h` 的 C 函式庫（Linux 及 Windows）、Python wheel、Android AAR，以及 Android（APK）和 Windows（zip）應用程式。模型檔案另行提供，首次使用時下載。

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

[Galaxy Tab S9 adaptive RTF screenshot](docs/android/data/adaptive-story-2026-12-16-tabs9/tabs9-release859.png) · [Build and read receipt](docs/android/data/adaptive-story-2026-12-16-tabs9/README.md#release-mode-reader-capture)

## 速度

RTF 是生成時間除以音訊長度（不含模型載入時間）；低於 1 即快於即時。除另有註明外，均使用故事文字、預設設定及預設的 1.7B 模型（4 位元 talker）。

| 裝置 | 環境 | RTF | 自版本 |
|---|---|---|---|
| RTX 3080 Ti | Windows 應用程式，CUDA | 0.47 | [v1.0.1](CHANGELOG.md#v101-2026-12-05) |
| i9-12900K | Windows 應用程式，CPU | 0.61 | [v1.0.1](CHANGELOG.md#v101-2026-12-05) |
| Galaxy Z Fold5 | Android，1.7B | 0.98 | [v1.0.5](CHANGELOG.md#v105-2026-12-05) |
| Galaxy Z Fold5 | Android，0.6B（8 位元 talker） | 0.57 | [v1.0.3](CHANGELOG.md#v103-2026-12-05) |

各項數字的量度方法，載於其 CHANGELOG 條目。

上方兩張應用程式截圖的說明：

- Galaxy Z Fold5，1.7B（預設），朗讀故事：RTF 0.69，3.1 秒後出現首段音訊。
- Galaxy Tab S9，1.7B（預設），朗讀故事：RTF 1.08。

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

## 循環

（圖示見上方英文部分：渲染、聆聽、標記、儲存、回饋。）

1. **渲染。** 把文字或書本章節轉成語音，並使用固定種子，令渲染結果可以精確重現。
2. **聆聽。** 在桌面電腦或手機上均可。
3. **標記。** 指出哪裡出錯及出錯的位置：聲調錯誤、讀音錯誤、漏讀字詞。每個標記只需點一下，在你聆聽的位置即可完成。
4. **儲存。** 每段音訊的所有儀器讀數，都寫入同一條記錄。
5. **回饋。** 標記會回到訓練之中。

## Quick start

![One command to a first render](docs/images/quickstart.svg)

```bash
ggtts-render --text "我哋聽日一齊去海邊睇日落。" --out x.flac
```

The first such run downloads the default model files (1.59 GB in all) into a per-user cache, checks each against its pinned sha256, and renders; later runs download nothing. The default speaker is `hk_voice_343`. The full file table and the download rules are in [docs/options.md](docs/options.md).

## 快速開始

上方的指令可一步完成首次渲染。首次運行會把預設模型檔案（合共 1.59 GB）下載到每位使用者的快取目錄，逐一以固定的 sha256 核對後再渲染；之後的運行不會再下載。預設說話者是 `hk_voice_343`。完整的檔案表及下載規則見 [docs/options.md](docs/options.md)。

## Where to go next

- [Why labelling is the work](docs/why-labelling.md): the bottleneck, and why instruments are the answer.
- [The labelling loop](docs/labelling-loop.md): the five steps in full, and what a stored record holds.
- [Instruments](docs/instruments.md): the named hooks, the trace, and the rule that instruments never change output.
- [What is being built now](docs/roadmap.md): fast rendering on Android, ebooks mode, the mark UI in Flutter, and one central store.
- [What ggtts is today](docs/overview.md): the engines, the pipeline, and the binaries.
- [How parity is tested](docs/parity.md): the ladder from identical tokens to distributions.

## 接下來可看

- [為何標記才是真正的工作](docs/why-labelling.md)：瓶頸所在，以及為何答案是儀器。
- [標記循環](docs/labelling-loop.md)：五個步驟的完整說明，以及一條儲存記錄包含甚麼。
- [儀器](docs/instruments.md)：具名掛鉤、追蹤（trace），以及「儀器絕不改變輸出」的規則。
- [目前正在開發的項目](docs/roadmap.md)：Android 上的快速渲染、電子書模式、Flutter 中的標記介面，以及單一中央儲存庫。
- [ggtts 現況](docs/overview.md)：引擎、處理流程及執行檔。
- [如何測試一致性](docs/parity.md)：由相同 token 到分佈的測試階梯。

（以上文件均為英文。）

## Building

```sh
cargo build
cargo test
cargo run -p ggtts-cli --bin ggtts-render -- --version
```

`rust-toolchain.toml` pins the Rust toolchain. CI runs `cargo fmt`, `clippy -D warnings`, and the tests on Linux and Windows. What changed between releases is in [`CHANGELOG.md`](CHANGELOG.md).

## 建置

指令見上方英文部分。`rust-toolchain.toml` 固定了 Rust 工具鏈。CI 在 Linux 及 Windows 上運行 `cargo fmt`、`clippy -D warnings` 及測試。各版本之間的改動見 [`CHANGELOG.md`](CHANGELOG.md)。

## Contributing

Open an issue before a large change. The ground rules are in [`CONTRIBUTING.md`](CONTRIBUTING.md): parity is the contract, every test must be able to fail, instruments never change output, and audio output is FLAC.

## 參與貢獻

進行大型改動前，請先開 issue。基本規則載於 [`CONTRIBUTING.md`](CONTRIBUTING.md)：一致性（parity）就是合約、每個測試都必須有可能失敗、儀器絕不改變輸出，以及音訊輸出一律為 FLAC。

## Licence

MIT. Third-party sources and what is taken from each are listed in [`THIRD_PARTY.md`](THIRD_PARTY.md).

## 授權

MIT。第三方來源及從各來源取用的內容，列於 [`THIRD_PARTY.md`](THIRD_PARTY.md)。
