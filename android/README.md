# ggtts on Android

For everyday reading or [Android system speech](#androids-text-to-speech-engine), install the **Flutter Android APK**
from the [latest release](https://github.com/dandelion-love/ggtts/releases/latest).
[Set up the reader](../docs/journeys/setup.md) to download a model, reuse a folder or load local files.
The reader can [open EPUBs](../docs/journeys/books.md) and [export audiobooks](../docs/journeys/export.md).

For development, the same release includes an arm64 AAR, a command-line archive and a separate debug APK
for the native Kotlin demo. The instructions below cover the library and demo unless they specify the Flutter reader.

To run the command-line archive on a phone (arm64, API 24 or newer), unpack it on your computer and run this from the
unpacked folder. The `chmod` is for a push from Windows, which may not keep the permission to run; the archive's own
README.txt leaves it out.

```sh
adb push . /data/local/tmp/ggtts
adb shell "cd /data/local/tmp/ggtts && chmod 755 ggtts-render && LD_LIBRARY_PATH=. ./ggtts-render --help"
```

It carries no models. Push the files you want to use into the same folder and name them with `--model`, and with
`--codec` or `--voice` where the engine needs them.

Three Gradle modules:

* **`ggtts`**, the Android library (AAR): the Kotlin binding [`Ggtts.kt`](ggtts/src/main/kotlin/ggtts/Ggtts.kt) and
  `libggtts_ffi.so` for `arm64-v8a` (the C-ABI with its JNI entry points, over ggml), with the NDK's
  `libc++_shared.so` beside it. How to call it: [ggtts from Kotlin and Android](../docs/bindings/kotlin-android.md).
* **`demo`**, the app "ggtts Text-to-Speech": a one-screen app (package `ggtts.demo`) that loads the model files you pick and speaks one line with
  Qwen3-TTS or Kitten-TTS 2, through the library.
* **`system`**, the library behind Android's system text-to-speech engine (`ggtts.system`), which the Flutter app
  hosts ([below](#androids-text-to-speech-engine)). The demo uses only its binding and engine cache.

**To add ggtts to your own app, start from [`sample`](sample/README.md).** It is a separate, small Gradle project that
uses the AAR file as your app would. It will replace the larger `demo`
([#446](https://github.com/dandelion-love/ggtts/issues/446)).

The demo, the sample and the Flutter reader share the 粵 launcher artwork in [launcher/res](launcher/res).
To regenerate it from the repository root, set `ICON_FONT` to the Noto Sans HK font file
and run `python scripts/android_icon.py android/launcher/res`. Both the generator and
the APK check require Pillow. With the SDK's `aapt2` on PATH, check the packaged
images and manifest with `python scripts/check_launcher.py path/to/app-release.apk`.
Use `--demo` for the demo APK. The check follows the compiled resource table even
when the release build shortens filenames.

**No model ships with the app.** The APK holds code only; you bring the model files. The build refuses an APK that
carries a weights file, by name (`.gguf`, `.safetensors`, `.bin`, `.pt`, `.onnx`) or by content (any entry starting
with GGUF's magic bytes), and checks both refusals on planted APKs every time it runs.

## What the app is for

These instructions apply to the **Kotlin demo** (`ggtts.demo`).

**Reads text aloud in Cantonese or English, entirely on this phone.** You type or paste a passage and listen to it
in a neural voice; nothing you type leaves the phone, because the app has no permission to use the internet. It is
slow: on a Galaxy Z Fold5 the first sound takes 30 to 50 seconds with a Cantonese voice and 45 to 60 with an English
one, so it suits listening to a passage you have chosen, not reading the screen as you go, and it is not for screen
readers. Other apps can send it text to read, by sharing it or with Read aloud in the selection menu. The demo is not
Android's text-to-speech engine: the Flutter app is (see [below](#androids-text-to-speech-engine)).

The reading screen opens with the first line as its subtitle, the wait on the player ("First sound in about…"), and,
while the text box is empty, a hint that other apps can send it text; the rest is under ⋮ › About this app, with the steps
still ahead when no model files are present yet. They live in `About.kt`, and `AboutTest` holds them to the app:
adding the `INTERNET` permission, or a measured wait in `EngineCosts` that About does not state, fails the test until
the words change too.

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
16 KB), then runs Gradle (8.11.1, downloaded once and checked against its sha256) to build the AAR and the demo's
debug APK and to run the demo's JVM tests. `scripts/android_build.sh build`, which also builds `ggtts-render` for
Android, ends by running `app`, so it needs the same JDK and SDK. Both write into `dist/android-arm64/`:

| File | What it is |
|---|---|
| `ggtts.aar` | The library: `Ggtts.kt`'s classes, `jni/arm64-v8a/libggtts_ffi.so` and `libc++_shared.so`, and `META-INF/ggtts/` (below). |
| `ggtts-demo-debug.apk` | The demo app, debug-signed so it installs with `adb install`. |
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

## Bring your own model

The app asks for no storage permission. It reads model files from two places, and lists the voices both make:

* **A folder you choose once** (the easiest to fill): "Choose a models folder…" in the ⋮ menu opens the system's
  folder picker; pick or create one such as `Download/ggtts`, and copy model files into it with a file manager or
  over USB from a computer. The app keeps read access to that folder across restarts, lists the voices its files
  make, and loads them where they are, never copying them. Choosing another folder replaces the first.

  How: Android hands the app a picked file as an open descriptor, which reaches the engine as `/proc/self/fd/<n>`.
  Reopening that path would check access to the file underneath, which an app without a storage permission may not
  read ("Permission denied"). So the engine reads a path of exactly that form through the descriptor itself, without
  reopening it (`ggtts_core::fdpath`). On a Galaxy Z Fold5 (Android 17), the Qwen3-TTS talker and codec loaded from a
  picked folder in 1.94 to 1.96 s when cached (2.82 s the first time), against 2.04 to 2.14 s from the app's
  directory. A Kitten-TTS 2 voice (language model, decoder and voice JSON) loaded and spoke from the folder too.
  A provider that hands back a descriptor that cannot seek (some stream a document from elsewhere, as a pipe) gets
  the fallback: the app copies that one file into its cache once and loads the copy. A local folder never needs it.
* **Its own directory**, which Android 11 and later hide from file managers and USB, so it is filled from the app or
  with adb:

  ```
  /sdcard/Android/data/ggtts.demo/files/models/
  ```

A file of the same name in both places is the app directory's.

Put files in the app's own directory in either of two ways:

* **In the app:** "Import a voice file…" in the ⋮ menu (or "Add a voice from a file" in the voice sheet) opens the
  system file picker, and copies the file you choose into that
  directory. Copy each file once; a 2 GB file takes a while. The import takes only a `.gguf` that starts with GGUF's
  magic bytes or a `.json` voice; it refuses an empty file, and it never replaces a file of the same name. It copies
  to `NAME.part` and renames the file when the copy is complete, so a cancelled or failed copy never shows in the lists.
  The files of the released 1.7B Qwen3-TTS models are checked against their published sha256 while they copy, and a file
  with other bytes is refused.
* **With adb**, from a computer, after the app has been opened once (opening it creates the directory):

  ```sh
  adb push qwen-talker-hk-cantonese-cc0-v0.0.6-q4_0.gguf /sdcard/Android/data/ggtts.demo/files/models/
  ```

Then tap the voice card to choose a voice, and press Read aloud. The app reads what each file is from the file itself, not from its name: a
GGUF's `general.architecture`, a Qwen3-TTS talker's speaker names, and a voice JSON's fields. It lists one voice for
each speaker a talker names (with a codec), and one for each prepared voice JSON (with a Kitten-TTS 2 language model
and decoder), and selects the first. Files that make no voice yet are named on the screen with what they lack. A
voice's sample is `<voice name>.sample.wav` beside the files, and the Sample button on its card in the voice sheet
plays it. `scripts/android_voice_samples.sh` makes one for each voice with the app itself, over adb, so a sample is
what that voice sounds like from those files on that phone.

A voice's language is the one its engine reads (Cantonese for Qwen3-TTS, English for Kitten-TTS 2): no model file here declares a language, so a Kitten-TTS 2 voice made for Cantonese is still listed
as English.

"Advanced" (in the ⋮ menu, closed by default) holds what a voice sets: the engine, the three file lists, the speaker and the CPU
threads. A choice there is what Speak uses until another voice is chosen.

| Engine | Model | Codec | Voice | Speaker |
|---|---|---|---|---|
| Qwen3-TTS | the talker GGUF | the 12 Hz codec GGUF | (none) | one the talker has |
| Kitten-TTS 2 | the LM GGUF | the S3Gen GGUF | the prepared voice JSON | (none) |

A Qwen3-TTS talker picked as a file uses its default speaker when the Speaker box is empty: `hk_cantonese_speaker` if
it has one, otherwise the first of its speakers in alphabetical order (`hk_voice_343` for the released talkers, which
also have `hk_voice_777`). With an unknown speaker the screen shows the library's error, which lists the talker's
speakers.

* **Qwen3-TTS.** The default model's two files are
  [`qwen-talker-hk-cantonese-cc0-v0.0.6-q4_0.gguf` and `qwen-tokenizer-12hz-q8_0.gguf`](https://huggingface.co/jmtl/hk-cantonese-cc0-qwen3-tts-GGUF)
  (1.59 GB together; the 8-bit `qwen-talker-hk-cantonese-cc0-v0.0.6-q8_0.gguf` and the two v0.0.5 talkers also work and are checked too; see [default model files](../docs/model-downloads.md) for the pinned hashes). Any Qwen3-TTS talker and codec that `ggtts-render` takes will do. The demo never downloads a
  model: with no model picked, the library looks for the default files in the app's cache, and says which file is
  missing and where it comes from.
* **Kitten-TTS 2.** Get the [Cantonese model and S3Gen decoder](https://huggingface.co/jmtl/hk-cantonese-cc0-kitten-tts-2-qat-GGUF)
  and prepare a voice JSON, or [convert the files from source](../crates/ggtts-kitten/README.md#convert-prepare-render).
  Copy all three files to the device. Its licence is the model's: audio rendered with it must not be used to train other
  models.

Read each model's card before you use its voice; its licence is the model's, not this repository's.

**When a file is missing or wrong** (a path that does not exist, a file that is not a GGUF, a voice JSON picked as
the model), the screen shows the library's error, for example `ggtts error -3: ...`, and stays usable: pick again and
press Speak. A model the phone cannot hold in memory may still stop the app; Kitten-TTS 2 at Q4_0 is the smaller of
the two.

**What each engine costs is on the screen before you press Speak:**
- the model files' size and the memory it peaked at;
- how long the first audio and each second of speech took, on the phone it was measured on;
- that it is not suitable for screen readers.

Before loading, the app checks free memory. Below the engine's measured peak, or when Android reports low memory,
the first press of Speak only shows a warning; pressing Speak again loads anyway. It warns rather than refuses
because the peak is a spike of a few seconds while the model loads (its files are read whole and copied); a render
then holds less, about 2.9 GB for Kitten-TTS 2, which rendered with 3.2 GB available against a 3.8 GB peak. If memory
runs out, it is during the load that Android stops the app.

**Speaking streams.** The line plays chunk by chunk: each chunk starts playing as soon as it is rendered, while the
next renders. On a phone, a chunk takes tens of seconds (the engines run at 7 to 13 times slower than real time on
a Snapdragon 8 Gen 2), so the first sound comes after the first chunk, not after the whole line. Stop silences
playback at once and ends the render after the chunk in progress. The status line shows which chunk is ready and
when the first audio came.

**CPU threads** can be 2, 4, 6 or 8 (default 4). On the phone this was measured on, 4 to 8 threads rendered at
about the same speed within thermal drift, 2 was slower, and the audio was bit-identical at every count.

When the line is done, the whole read is saved to `/sdcard/Android/data/ggtts.demo/files/out/<engine>.wav`
(16-bit). The streamed pieces are the render's samples before its final level step, so the saved file and what was
heard can differ slightly in loudness. That folder is hidden from file managers and USB on Android 11 and later, so a
finished read has **Save to Music** and **Share** under the player: Save adds it to `Music/ggtts/` as
`ggtts-<engine>-<date>-<time>.wav`, and Share sends that copy to the app you choose. Each voice's sample is copied to
`Music/ggtts/` too, once. Both go through Android's media store, which needs no permission on Android 10 and later;
on Android 7 to 9 the two buttons are hidden. The app logs to logcat under the tag `ggtts-demo`: what it loaded, the time
to first audio, how long the render took, and its real-time factor.

## Rendering for later

"Render for later", under Read aloud, queues the passage with the chosen voice and renders it in the background
without playing it. Each finished read is saved to `Music/ggtts/` as FLAC, titled with the passage's first words (in
the file's TITLE tag and in Android's media library), where the Files app, a music player and USB see it. The queue
is kept in the app's storage: it goes on with the screen left, and a render cut off by the app being closed starts
again the next time the app opens. One entry renders at a time, sharing the one loaded engine with Read aloud, and
waits while Read aloud reads. An entry that cannot render (a model file gone, storage full) is marked
failed with the reason, saves nothing, and the queue moves on.

It runs as a foreground service of type `mediaProcessing` on Android 15 and later (`dataSync` below). Android 15
allows either 6 hours a day per app: at 7 to 13 s of rendering per second of speech, that is about 28 to 50 minutes of
speech a day. When that time runs out the render in progress stops cleanly and waits, and the queue resumes when the
app is next opened. Both service types are permissions Android grants at install; nothing is asked.

## Saved reads

"Saved reads" in the ⋮ menu lists the reads in `Music/ggtts/`, newest first: each with its title, length and date,
and Play, Share and Delete. The title and length come from the file itself (a FLAC's TITLE tag and STREAMINFO, a
WAV's header), so the list is right after a restart. It lists this install's reads with no permission. Reads saved
before the app was reinstalled are no longer the app's to Android's media library; choosing the `Music/ggtts` folder
once with the system's folder picker (the list offers it) lists and deletes those too, still with no permission.

## Audio-bound read manifest (v1)

AudioBoundReadManifest is a pure Kotlin/JVM validation model for evidence attached to one final saved audio file.
This slice does not decode audio or publish MediaStore metadata. A caller must create and persist the record only
after rendering completed successfully and the final audio write succeeded. The record does not prove playback or
that callback PCM matches the saved audio, and is not by itself feedback-readiness evidence.

The JSON record has format ggtts-audio-read-manifest and integer version 1. It contains a stable opaque read_id, an
audio object with sha256, byte_length, sample_rate and sample_count, and a nonempty ordered chunks array. Every chunk
has index, exact delivered text, kept draw number, seed_u64, stop, delivered and speech. seed_u64 is the original
64-bit seed as a canonical unsigned decimal string, preserving all seed bits even when the JVM Long value is negative.
stop is eos or cap. delivered and speech each contain absolute half-open start/end sample offsets. delivered covers
every sample appended to the final audio, including any trailing delivery-only gap; speech begins at the same sample
and ends at the last speech sample. The next chunk begins exactly at the previous delivered end. The spans cover the
entire saved sample range without overlap or unaccounted gaps. Text is not trimmed or reconstructed.

read_id is an opaque 1-to-128-character ASCII token beginning with a letter or digit and containing only letters,
digits, period, underscore, colon or hyphen. audio.sha256 is lowercase SHA-256 over the exact stored file bytes.
When creating a record, audioBytes must be those exact bytes. sample_rate and sample_count passed to create or
validateAudio must come from an independent trusted decoder of those saved bytes. The model checks the supplied facts
against the manifest and recomputes the byte hash; it does not parse FLAC/WAV headers or verify that the supplied rate
and count describe the encoded audio. It also does not inspect mono PCM, verify trailing gap samples are zero, or
compare each delivered callback's PCM with decoded saved samples. Integration must independently decode the saved
file and verify those audio-to-span/sample claims before calling a read feedback-ready; playback completion is a
separate fact. decodeJson rejects missing/unknown fields, duplicate JSON keys, malformed IDs or hashes, unsupported
versions/stops, missing chunk evidence, invalid Unicode, noncontiguous or out-of-range spans, and noncanonical or
overflowing seeds.

Legacy audio remains playable and listable without this sidecar. Missing or invalid manifest evidence means
feedback-ineligible; the app must not infer text, draw, seed, stop, or chunk boundaries from a title, filename,
duration, or current render settings.

## Leaving the screen during a read

A read belongs to the app, not its screen. Leave the screen and the read goes on, in a foreground service. Its
notification is a media notification, with Pause or Play and Stop, and reopening the app shows where the read is.
The read publishes a media session, so the lock screen, a headset or Bluetooth play/pause button, and
`adb shell cmd media_session dispatch pause` (or `play`) control it too. Pause holds what is still to play:
rendering goes on while paused, and Play plays on from where it stopped, nothing skipped. Stop ends the read as
before. No permission is added for this. The loaded model stays
loaded between reads and is released when Android asks for memory back while
nothing is being read.

- **Off screen it is much slower.** On the phone this was measured on, Android moved the app to its `moderate`
  cpuset once the screen was left: the four render threads ran only on the three Cortex-A510 little cores. An app
  cannot change that. So the screen stays on while a read runs and the app is open.
- **The notification needs permission.** On Android 13 and later the app asks for it the first time you press
  Speak. If you refuse, the read still runs, but the notification and its Stop are hidden until you allow
  notifications for the app in its settings. A Speak driven by adb extras never asks; grant it there with
  `adb shell pm grant ggtts.demo android.permission.POST_NOTIFICATIONS`.
- **One read at a time.** Read aloud and the render queue share one loaded engine, and one of them reads with it at a
  time: the other waits, or is refused with a message, rather than load a second model beside it. Android's memory
  trims never release the engine during a read.

## Text from other apps

Text can reach the app three ways, and none of them needs a permission:

- **Share:** share plain text to "ggtts Text-to-Speech" from another app's share sheet (`ACTION_SEND`, `text/plain`).
- **Selection menu:** select text in another app and pick **Read aloud** from the menu (`ACTION_PROCESS_TEXT`).
- **Open a file:** open a `.txt` file with the app, or share one to it. It must be UTF-8 and at most 256 KB.

Each fills the text card, keeps the voice as it is, and says where the text came from and whether it replaced what
the card held. **Nothing starts a read by itself**: you press Read aloud. Another app chooses what it sends, so a read
it could start would be that app speaking through this one. Text over 20,000 characters (counted as a reader counts
them: an emoji is one) is refused with that limit named, not cut short. A file that is not UTF-8 is refused too, and so
is anything that is not plain text. The text is taken once: if the screen is re-created later (dark mode or the
language changed), or the app is opened again from Recents, it keeps what you have in the card rather than taking the
shared text again.

## Android's text-to-speech engine

**The Flutter app ([`apps/flutter`](../apps/flutter/README.md)) is Android's system text-to-speech engine; this demo is
not.** The app registers a `TextToSpeechService` listed in the phone's text-to-speech settings as "ggtts". Any app that
speaks through Android's `TextToSpeech` API can use it, either by naming the engine (`dev.ggtts.ggtts_app`) or after
the user picks it as the preferred engine in the phone's text-to-speech settings. The app does not change that setting
itself. It is slow: its voices declare very high latency, and the first audio takes tens of seconds.

The engine's logic lives in the library `android/system` (`ggtts.system`): which engine speaks which language, the saved
voice, synthesis into the platform callback, the settings sample sentence and the voice-data check, with their
activities, which the library's manifest merges into the app. The app's `AppTtsService` adapts it to Android and opens
the model files from the app's shared model folder. The demo links the same library for the binding and the shared
engine cache, but registers no engine: its manifest removes the library's two activities, and `AboutTest` holds it to
that.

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

## Driving the demo from adb

For a scripted check, a **debug build** of the activity takes its settings as extras; `speak` presses Speak. The
`model`, `codec` and `voice` extras are file names in the models directory (put the files there first, with Import or
`adb push`); a path, or a name with `/` or `..`, is refused with a message. The activity is exported (it is the
launcher), so any app on the phone could send it these extras: limiting them to files already in the models
directory means another app cannot point the demo at a file of its own. One refused name refuses the whole intent, `speak` included. A release build ignores the extras. One gap remains
on Android 7 to 10: an app holding the legacy storage permission can write into the demo's models directory
(`Android/data/ggtts.demo/files/models`) and then name the file it planted, in a debug build only.

Pass `--activity-single-top`. Without it, when the app is in the background, Android may only bring its task to the
front ("its current task has been brought to the front") and drop the extras.

```sh
adb install -r dist/android-arm64/ggtts-demo-debug.apk
adb shell am start --activity-single-top -n ggtts.demo/.MainActivity --es engine qwen3-tts \
    --es model qwen-talker-hk-cantonese-cc0-v0.0.6-q4_0.gguf --es codec qwen-tokenizer-12hz-q8_0.gguf \
    --es speaker hk_voice_343 --ei threads 4 --ez speak true
adb shell am start --activity-single-top -n ggtts.demo/.MainActivity --ez stop true   # presses Stop
adb logcat -s ggtts-demo
adb pull /sdcard/Android/data/ggtts.demo/files/out/qwen3-tts.wav
```

## Remove it

```sh
adb uninstall ggtts.demo
```

This removes the app and everything in its directory, the model files included.

## What the tests cover

`scripts/android_build.sh app` runs the demo's JVM tests (`android/demo/src/test`). `DemoControllerTest` replaces the
native library with a fake binding that throws the library's `GgttsException`, and checks that a missing model, a file
that is not a GGUF, a failed render and an unexpected exception each show a message and leave the screen usable.
`VoicesTest` checks how files make voices: one per talker speaker or voice JSON, in order, the first complete one
selected, and each incomplete bundle named with what it lacks; and it reads a GGUF header built in the test.
`ModelImportTest` gives the import each file it must refuse (the wrong type, empty, a `.gguf` name on other bytes, a
default model file with other bytes, a name already taken, a copy cut short) and checks that nothing is listed after.
Both test the
app's error path, not the native library: a JVM on the build machine cannot load an `arm64-v8a` library, and CI has
no arm64 device. The native library's errors on a phone are checked by hand on a device.
