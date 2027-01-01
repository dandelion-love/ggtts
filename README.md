# ggtts

Read text and EPUBs aloud on your device, or export a chaptered audiobook. ggtts includes a Flutter reader for Android and Windows, command-line tools, and a Rust engine you can call from C, Kotlin or Python.

**[Download ggtts](https://github.com/dandelion-love/ggtts/releases/latest)** · [Set up a voice](docs/journeys/setup.md) · [User guides](docs/journeys/README.md) · [Release notes](CHANGELOG.md) · [繁體中文](#繁體中文)

| Read a passage | Follow a book in focus mode |
| :---: | :---: |
| <img src="docs/images/reader.png" alt="English reader with a Cantonese passage and the Speak and Render buttons" width="330"> | <img src="docs/images/reader-focus.png" alt="Dark focus mode with Hong Kong Chinese controls, the current paragraph highlighted and a chapter indicator" width="330"> |

[Flutter previews](apps/flutter/README.md#refresh-the-reader-screenshots) use an original sample story and a simulated reading position. The app can display English or [Hong Kong Traditional Chinese](docs/journeys/preferences.md).

## Install

Choose a file from the [latest release](https://github.com/dandelion-love/ggtts/releases/latest). Model files download separately.

| I want to… | Choose |
| --- | --- |
| Read on Android | `flutter-android.apk` for the reader and system speech. The separate `android-sample-debug.apk` is a [small sample](android/sample/README.md) for developers who use the AAR. |
| Read on Windows | `flutter-windows-x64.zip`. Extract the whole folder before launching the app. |
| Render or measure from a terminal | The Linux x86-64 CPU or CUDA archive, Windows x86-64 CPU archive, macOS arm64 CPU archive for Apple Silicon Macs, or [Android arm64 command line](android/README.md) archive. |
| Build an app | [C library and header](docs/bindings/c.md) in the desktop archives, [Android arm64 AAR](docs/bindings/kotlin-android.md), or [Python wheel](docs/bindings/python.md) for Linux, Windows or macOS. |

On Linux and Windows, the archives, the wheels and the Windows reader need an x86-64 processor with AVX2, FMA, F16C and BMI2. On Windows they also need the Microsoft Visual C++ Redistributable for x64. On Linux they need glibc 2.35 or newer (Ubuntu 22.04 or later), and the archives need libgomp. The CUDA archive also needs the NVIDIA driver and the CUDA 12.6 runtime and cuBLAS libraries, even to run with `--device cpu`. On a Mac they need Apple Silicon and macOS 14 or newer (tested on macOS 15), and render on the CPU only. The macOS files are not notarized by Apple, so [allow them once](docs/bindings/c.md#open-a-download-on-a-mac) after a browser download. See the [full requirements](docs/bindings/c.md#requirements).

## Quick start

1. Open **Settings** and select a model. For Cantonese or Mandarin, start with **Qwen3-TTS 1.7B v0.0.6**, the **4-bit · Multilingual** model marked **Recommended**. Choose **Download model**, or **Use existing folder** on Android to reuse verified files.
2. Paste a passage or choose **Open book** and pick a chapter. Expand the model row to change the voice or the **Reading language**. Cantonese is the default. Use the full-screen button to focus on the text.
3. Choose **Speak** to hear the passage as it’s made. A matching saved read can play immediately. **Render** makes a new recording silently. Press **Play** when it finishes.

For a whole book, choose [**Export audiobook**](docs/journeys/export.md). Pick M4B for chapter markers or FLAC for a single audio file. Android shows progress in a notification and offers **Continue export** after an interruption.

| Model family | Voice options |
| --- | --- |
| Qwen3-TTS | Choose a built-in speaker or [prepare a voice reference](apps/flutter/tool/icl/README.md) on Android. |
| Kitten-TTS 2 | Supply a [prepared voice JSON](crates/ggtts-kitten/README.md#convert-prepare-render) with the model and decoder. |
| VoxCPM | VoxCPM2 can generate a narrator, take a reference clip or use a voice description. [Keep a narrator across chapters](docs/journeys/books.md). |

Only use recordings you have permission to use. See [model downloads](docs/model-downloads.md) for file locations and checks.

## Android's text-to-speech engine

After loading a voice in the Flutter reader, select **ggtts** in Android’s text-to-speech settings. The service uses the last prepared voice for the requested language. Startup can take tens of seconds, which makes it unsuitable for screen readers. See [setup screenshots and troubleshooting](docs/journeys/system.md).

## From the terminal

With the extracted tools on your `PATH`, list the available models and make a Cantonese FLAC.

```sh
ggtts-render --models
ggtts-render --text "我哋聽日一齊去海邊睇日落。" --out sunset.flac
```

The default desktop render uses `hk-cantonese-1.7b` and speaker `hk_voice_343`. The first run downloads about 1.59 GB and checks the files against their pinned hashes. Use `--offline` to require cached files. See [terminal rendering](docs/journeys/terminal.md), [options](docs/options.md) and [existing audio measurements](docs/journeys/measure.md). To measure your computer, run `ggtts-render --benchmark`, and [share the result](docs/share-a-benchmark.md) if you like.

## 繁體中文

ggtts 可以喺裝置上朗讀文字同 EPUB，亦可以匯出有章節標記嘅有聲書。[下載最新版本](https://github.com/dandelion-love/ggtts/releases/latest)後，Android 用戶請安裝 `flutter-android.apk`，Windows 用戶請解壓 `flutter-windows-x64.zip`。模型需要另行下載。

1. 喺設定揀模型。想聽香港粵語或者普通話，可以先試標示「推薦」嘅 **Qwen3-TTS 1.7B v0.0.6**（**4 位元 · 多語言**）。Android 可以重用已有嘅模型資料夾。Kitten-TTS 2 需要預先準備好嘅聲音 JSON 檔。VoxCPM2 可以用文字描述聲音，亦可以用獲授權嘅錄音做參考。
2. 貼上文字，或者開啟 EPUB 揀章節。展開模型嗰行可以轉聲線同**朗讀語言**，預設係粵語。撳 **朗讀** 可以邊生成邊聽，已有相符錄音時會重播。撳 **生成錄音** 會靜靜生成新錄音，完成後再撳 **播放**。想專心睇書，可以用全螢幕模式。
3. 匯出整本書時，揀 **M4B** 可以保留章節標記，亦可以揀 **FLAC**。Android 可以喺背景匯出，中斷後可以繼續。

[切換顯示語言](docs/journeys/preferences.md) · [設定 Android 系統朗讀](docs/journeys/system.md) · [使用指南](docs/journeys/README.md) · [版本紀錄](CHANGELOG.md)

## Building

The [Rust toolchain](rust-toolchain.toml) is pinned. For a CPU renderer on Linux x86-64, install CMake and a C++ toolchain, then run the following commands from the repository root.

```sh
git submodule update --init crates/ggtts-ggml-sys/ggml
cargo build --locked --release -p ggtts-cli --features ggml
./target/release/ggtts-render --models
```

On Windows x64 use the MSVC toolchain, libclang and `--features bindgen`. The `cuda` feature enables NVIDIA acceleration with a compatible CUDA toolkit. See the [Flutter build](apps/flutter/README.md#build), [Android library](android/README.md), [bindings](docs/bindings/README.md) and [architecture](docs/overview.md).

## Contributing

Read [CONTRIBUTING.md](CONTRIBUTING.md) before a large change. Pull requests target `rc`. For evaluation work, start with [instruments](docs/instruments.md), [feedback](docs/journeys/feedback.md) and [parity tests](docs/parity.md). [Release benchmarks](benchmarks/releases/README.md) describe the devices, settings and limits behind performance figures.

## Licence

[MIT](LICENSE). See [third-party notices](THIRD_PARTY.md) and the licence for your chosen model.
