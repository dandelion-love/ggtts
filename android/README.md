# ggtts on Android

For everyday reading or [Android system speech](#androids-text-to-speech-engine), install the **Flutter Android APK**
from the [latest release](https://github.com/dandelion-love/ggtts/releases/latest).
[Set up the reader](../docs/journeys/setup.md) to download a model, reuse a folder or load local files.
The reader can [open EPUBs](../docs/journeys/books.md) and [export audiobooks](../docs/journeys/export.md).

For development, the same release includes an arm64 AAR, a command-line archive, and a debug APK of a small
[sample app](sample/README.md) built with the AAR. **To add ggtts to your own app, start from that sample.**

To run the command-line archive on a phone (arm64, API 24 or newer), unpack it on your computer and run this from the
unpacked folder. The `chmod` is for a push from Windows, which may not keep the permission to run; the archive's own
README.txt leaves it out.

```sh
adb push . /data/local/tmp/ggtts
adb shell "cd /data/local/tmp/ggtts && chmod 755 ggtts-render && LD_LIBRARY_PATH=. ./ggtts-render --help"
```

It carries no models. Push the files you want to use into the same folder and name them with `--model`, and with
`--codec` or `--voice` where the engine needs them.

Two Gradle modules, and the sample as a project of its own:

* **`ggtts`**, the Android library (AAR): the Kotlin binding [`Ggtts.kt`](ggtts/src/main/kotlin/ggtts/Ggtts.kt) and
  `libggtts_ffi.so` for `arm64-v8a` (the C-ABI with its JNI entry points, over ggml), with the NDK's
  `libc++_shared.so` beside it. How to call it: [ggtts from Kotlin and Android](../docs/bindings/kotlin-android.md).
* **`system`**, the library behind Android's system text-to-speech engine (`ggtts.system`), which the Flutter app
  hosts ([below](#androids-text-to-speech-engine)).
* **[`sample`](sample/README.md)**, one screen that loads the model files you pick and speaks one line. It uses the AAR
  file as your app would.

The sample and the Flutter reader share the 粵 launcher artwork in [launcher/res](launcher/res).
To regenerate it from the repository root, set `ICON_FONT` to the Noto Sans HK font file
and run `python scripts/android_icon.py android/launcher/res`. Both the generator and
the APK check require Pillow. With the SDK's `aapt2` on PATH, check the packaged
images and manifest with `python scripts/check_launcher.py path/to/app-release.apk`.
The check follows the compiled resource table even when the release build shortens filenames.

**No model ships with an app.** Each APK holds code only; you bring the model files. The build refuses an APK that
carries a weights file, by name (`.gguf`, `.safetensors`, `.bin`, `.pt`, `.onnx`) or by content (any entry starting
with GGUF's magic bytes), and checks both refusals on planted APKs every time it runs.

## Build

```sh
git submodule update --init crates/ggtts-ggml-sys/ggml
rustup target add aarch64-linux-android
cargo install cargo-ndk --version 3.5.4 --locked
export ANDROID_HOME=/path/to/android-sdk                # with platforms;android-35
export ANDROID_NDK_HOME=$ANDROID_HOME/ndk/27.2.12479018
export JAVA_HOME=/path/to/jdk-17                        # 17 to 23 (Gradle 8.11's range)
scripts/android_build.sh app dist/android-arm64
```

This builds `libggtts_ffi.so` with cargo-ndk (ggml at its pin, NEON checked in the kernels, LOAD segments aligned to
16 KB), then runs Gradle (8.11.1, downloaded once and checked against its sha256) to build the AAR, to run the
system engine's JVM tests, and to build the sample's debug APK against that AAR. `scripts/android_build.sh build`,
which also builds `ggtts-render` for Android, ends by running `app`, so it needs the same JDK and SDK. Both write into
`dist/android-arm64/`:

| File | What it is |
|---|---|
| `ggtts.aar` | The library: `Ggtts.kt`'s classes, `jni/arm64-v8a/libggtts_ffi.so` and `libc++_shared.so`, and `META-INF/ggtts/` (below). |
| `ggtts-sample-debug.apk` | The sample app, debug-signed so it installs with `adb install`. |
| `symbols/arm64-v8a/libggtts_ffi.so` | The same library with its symbols, for reading a native crash (`ndk-stack -sym symbols/arm64-v8a`). |

CI's `android-arm64` job runs it on every pull request that touches `android/` and uploads that directory as the job's
artifact.

The Android library is arm64-v8a only, API level 24 or later, and runs on the CPU.

### What the AAR carries

* **Its version and build record**, `META-INF/ggtts/BUILDINFO.json`: the ggtts version and commit, the ggml pin, the
  Rust toolchain, the target and ABI, the minimum SDK, the NDK, and the features built in (the engines, `jni`, and the
  CPU extensions found in the kernels). The AAR file itself is not versioned by name; read the record.
* **Licence notices**, under `META-INF/ggtts/`: ggtts's `LICENSE` and `THIRD_PARTY.md`, and in `licenses/` the
  licences of ggml (`ggml-LICENSE.txt`), of every Rust crate linked into the library (`android-crates.txt`, generated
  by `scripts/third_party_notices.py` and checked against `Cargo.lock` before every build), and of the NDK's libc++
  (`libc++-LICENSE.txt`, Apache-2.0 with LLVM exceptions, taken from the NDK that built it). They are Java resources,
  so they travel into every APK that uses the AAR. An app that shows its users open-source licences should include
  them. The build refuses an AAR or an APK without them.
* **Stripped libraries.** Gradle strips debug symbols from both `.so` files when it packs them (`libggtts_ffi.so`
  goes from about 6.2 MB to 4.7 MB). The library with its symbols is `symbols/arm64-v8a/libggtts_ffi.so` in the same
  output; `libc++_shared.so`'s symbols come from the NDK.

## Android's text-to-speech engine

**The Flutter app ([`apps/flutter`](../apps/flutter/README.md)) is Android's system text-to-speech engine; the sample is
not.** The app registers a `TextToSpeechService` listed in the phone's text-to-speech settings as "ggtts". Any app that
speaks through Android's `TextToSpeech` API can use it, either by naming the engine (`dev.ggtts.ggtts_app`) or after
the user picks it as the preferred engine in the phone's text-to-speech settings. The app does not change that setting
itself. It is slow: its voices declare very high latency, and the first audio takes tens of seconds.

The engine's logic lives in the library `android/system` (`ggtts.system`): which engine speaks which language, the saved
voice, synthesis into the platform callback, the settings sample sentence and the voice-data check, with their
activities, which the library's manifest merges into the app. The app's `AppTtsService` adapts it to Android and opens
the model files from the app's shared model folder.

- **Voices:** Cantonese (Hong Kong) from Qwen3-TTS, and English (US) from Kitten-TTS 2. The Cantonese voice is listed twice, as `yue-HK` and as `zh-HK`,
  both the same model: a reading app that offers only voices with a Chinese locale for Chinese text (ReadEra's
  multilingual mode) then offers it. No voice is listed for `zh-CN` or `zh-TW`, so Mandarin is not answered in
  Cantonese. Asked for a language's default voice, the engine names the one listed under
  that language: `zh-HK` for Chinese, `yue-HK` for Cantonese. Each language is spoken with the voice the app last loaded for it. Until it has loaded one, the engine reports the
  language as missing data, and a request gets `ERROR_NOT_INSTALLED_YET`; so does a request after the folder's access
  is revoked or a file has moved.
- **Chinese with no region** (`zho`, as a reading app asks for a Chinese book) is read with the Cantonese voice, so
  the reading app does not fall back to another engine. Chinese for a named region other than Hong Kong (`zho-CN`,
  `zho-TW`) asks for Mandarin and is refused.
- **ReadEra's multilingual mode** files every Chinese-script sentence under "Chinese" (`zh`), even in a book whose
  language is set to Cantonese, and reads it with the voice chosen for Chinese. With no voice chosen for Chinese it
  reads with Google's engine, whatever the system default is, and never asks ggtts. So choose ggtts under Chinese:
  in ReadEra's read-aloud voice settings for a book whose languages include Chinese, pick "ggtts", Chinese (Hong
  Kong). The voice chosen for Cantonese is used only with multilingual mode off.
- **"Listen to an example"** in the phone's text-to-speech settings plays a sample sentence the engine supplies
  (`android.speech.tts.engine.GET_SAMPLE_TEXT`): one in Cantonese, one in English.
- **One read at a time.** The app's own reads and the engine take turns: a system read is refused while the app reads,
  and the app says so while a system read runs.
- **Speech rate and pitch** are not available: ggtts has no option for either. A request at a rate or pitch other than
  normal is spoken at normal, and the engine logs one line naming what it ignored.
- **Latency:** every voice is declared `LATENCY_VERY_HIGH`, so a client that reads voice latency can see it before
  choosing it. The platform gets each chunk as it is rendered.
- **Not for screen readers.** The first audio takes tens of seconds.

## What the tests cover

`scripts/android_build.sh app` runs the system engine's JVM tests (`android/system/src/test`), with a fake binding in
place of the native library: the voices it offers, a synthesis from start to end, a stop, a missing model and the shared
engine cache. `scripts/kotlin_binding_test.sh` runs the real binding on the host, with the library's fake engine. CI has
no arm64 device, so the native library's behaviour on a phone is checked by hand.
