# Fold 8 immersive experiment

This is a private opt-in **arm64** test variant of the ggtts Flutter reader.
The normal reader builds omit the menu. The director is a local, modified
Liquid AI d1-omni-600M scorer subject to the LFM Open License v1.0.
Keep the scorer, APK, signing material, books and device files private.
Do not publish this build as a ggtts release.

## Try it

Open Fold8 and load a model whose capabilities include Cantonese (yue)
and either built-in speakers or a generated voice with seed support.
Use the existing background model setup. Leave voice cloning off.
Choose More → Immersive audiobook with a current EPUB chapter or pasted
text. Empty text opens a small original example. Use 「」 or “” for dialogue.
Enter two to four names separated by 、 and tap Ask director on a quote.
First use copies and verifies the bundled scorer in private app storage.
Allow another 407 MB for that copy in addition to the TTS model.

Each request scores two independent multiple-choice questions using up to
200 preceding characters and the selected quote. Scores below 0.75 abstain.
Explicit attribution and earlier alias reveals can resolve the speaker.
The previous reviewed quote can suggest a continuation or location. These
are review hints. Location does not add effects or trigger a transition.
The displayed timing includes model open and both decisions, excluding
initial extraction. A generated seed does not guarantee voice identity.

Speak draft previews the selection. Apply direction saves the speaker,
scene and pause locally by book text hash, chapter offset and cue position.
Changing a role's voice applies throughout that book. Render chapter uses
approved directions and the narrator elsewhere. It saves a FLAC in Saved
reads and starts playback. Keep the app open during synthesis. Cancellation
is cooperative between audio pieces. This mode does not enqueue background
jobs, clone voices, export a whole book, or upload text or diagnostics.
The Android host is from 1.1.10 and need not support newer queue features.

## Build from a clean Flutter checkout on Linux

Use Flutter 3.50.1, Android NDK r28c, Android build tools 35, CMake, Ninja,
Python 3 and a JDK. Run from apps/flutter. Use absolute paths outside the
checkout for private inputs, scratch space and output.

1. Run flutter pub get. Set FLUTTER_ROOT, ANDROID_NDK_HOME, BUILD_TOOLS
   (the directory with apksigner), WORK (an empty directory), LLAMA_DIR
   (ggml-org/llama.cpp at 6515fc4bd96fbd8631027319b1a6be75eb0bf7d9)
   and LLAMA_ARM_BUILD (a fresh CMake build directory).
2. Run `OUTPUT="$WORK/libggtts_director.so" bash tool/director/build.sh`.
3. Place the official ggtts-v1.1.10-flutter-android.apk in WORK as reader.apk.
   Extract android-arm64-release/artifacts.zip from the pinned Flutter
   engine's flutter_infra_release/flutter/<engine>/ storage path into
   WORK/artifacts. The packager checks the host and scorer SHA-256 hashes.
4. Set SCORER, MODEL_LICENSE, MODEL_NOTICE, LAB_KEYSTORE, PASS_FILE and APK.
   Run `bash tool/director/assemble.sh`. This reuses the host DEX, resources,
   plugins and native TTS. It replaces Flutter AOT and runtime, adds the
   director and licence files, drops x86 and optional ICL encoder assets,
   isolates the application ID and provider authorities, aligns and signs.
5. Run `flutter test test/immersive_test.dart test/read_language_test.dart test/saved_reads_test.dart`.
   Check installation, model setup, inference, playback and chapter export
   on a physical device before drawing conclusions about quality or speed.
