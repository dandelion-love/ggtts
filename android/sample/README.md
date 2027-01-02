# The ggtts AAR in a small app

One screen: choose the model files, load them, type a line, speak it, stop it. It uses the released AAR and no other
library, in three Kotlin files:

| File | What to take from it |
|---|---|
| [`Speaker.kt`](src/main/kotlin/ggtts/sample/Speaker.kt) | Every call to ggtts: load, speak, release |
| [`Reading.kt`](src/main/kotlin/ggtts/sample/Reading.kt) | Playing the speech while the rest is still being made, and stopping it |
| [`MainActivity.kt`](src/main/kotlin/ggtts/sample/MainActivity.kt) | The screen, one worker thread for ggtts, and errors shown to the person |

## Build it

You need Android Studio, or a JDK 17 and the Android SDK with Gradle 8.11.1.

1. Clone this repository.
2. Download the file ending in `-android-arm64.aar` from the
   [latest release](https://github.com/dandelion-love/ggtts/releases/latest) and save it as `android/sample/libs/ggtts.aar`.
3. Open `android/sample` in Android Studio and run it, or run `gradle assembleDebug` in that folder.

If the AAR is elsewhere, name it with `-Pggtts.aar=/path/to/ggtts.aar`.

## Try it

It needs a phone with a 64-bit ARM processor and Android 7 or newer. An emulator on an Intel or AMD computer will not do:
the AAR holds arm64 code only.

1. Download the [default talker and codec](../../docs/model-downloads.md) to the phone, about 1.6 GB. The app keeps its
   own copy, so allow twice that; you can delete the downloads afterwards.
2. In the app, choose each file, then press **Load the model** and **Speak**.

The first sound can take a while. On phones slower than real time, there are silences between pieces.

## In your own app

* Copy the `dependencies` line from [`build.gradle.kts`](build.gradle.kts), `Speaker.kt` and `Reading.kt`.
* This sample stops when you leave the screen. To go on in the background, use a foreground service.
* It does not ask other apps to be quiet. A real player should request audio focus.
* **Stop** is silent at once, but ggtts finishes the piece it is making before the next read can start.
* Show the licences: ggtts's are in the AAR under `META-INF/ggtts/`, and each model has its own.

All the calls and options are in [ggtts from Kotlin and Android](../../docs/bindings/kotlin-android.md).
