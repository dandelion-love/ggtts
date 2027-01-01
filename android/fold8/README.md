# ggtts Fold Lab 0.1.0

Android pilot for [#1504](https://github.com/dandelion-love/ggtts/issues/1504) and [#1505](https://github.com/dandelion-love/ggtts/issues/1505).
The app tests the fixture pipeline and file management. It does not load a learned model, synthesize audio, measure playback or post reports. See [the scoring protocol](test/interpretation.md).

## Try on a Fold8

1. Check the APK digest against the supplied SHA-256. Open the APK in My Files, review the installer and install **ggtts Fold Lab**. Leave the regular ggtts reader installed. The test package is `dev.ggtts.fold8`.
2. With no model download, run **Quick check**. Expect 4/4 completed. Run **Full comparison**. Expect 24/24, a rules macro F1 of 71.9% and a neutral macro F1 of 10.0%. These fixed control scores check the software. They say nothing about how fast the phone runs.
3. Use **Inspect case results**. Fold and unfold the phone, rotate it and reopen the app. Confirm the same result persists. The next run replaces that result. A stopped run must never claim completion.
4. Choose **Review & save JSON**, read the fields and choose **Save JSON**. Pick a destination you control. The report uses the provisional `ggtts-fold-controls/1` format. It is a control run, separate from the v1.1.8 desktop and live TTS measurements. You can attach this file manually when reporting a problem.
5. Optionally test **Manage files** on Wi-Fi. Check the pinned licence and size first. Start one transfer, leave the app, check notification progress, cancel, retry and verify offline. Allow notification permission to see progress. Check low space, no network and denied notifications separately. The 407 MB and 1.10 GB assets only test transfer and verification. They have no effect on scores. No reader folder grant is used.
6. Delete test files in **Manage files** or uninstall Fold Lab. Exported JSON remains in your chosen location. Updates require the same test signer and a nondecreasing version code. If a later test uses a new signer, save reports and uninstall only Fold Lab first.

## Build and test

This isolated Java SDK app keeps the production Flutter build, signing configuration, system TTS service, updater and reader data untouched. It has no native libraries and runs on arm64-v8a and other Android architectures supported by Android 10 or later. Native interpreter integration will need an arm64 build. No Flutter SDK or NDK is needed at this stage.

Use a JDK with Java 8 source support, Android SDK platform 35, build tools 35.0.0, Bash and GNU coreutils. Run from android/fold8 with ANDROID_HOME set. Optionally set ECJ to an Eclipse compiler jar (tested 3.39.0), BUILD_TOOLS to the tools directory and ANDROID_JAR to the platform jar. For host tests set JSON_JAR to org.json 20240303 from Maven Central. No external JSON library is packaged in the app.

```sh
./test.sh
# Use a dedicated test keystore outside the repository with a single key.
export LAB_KEYSTORE="$HOME/fold-lab.p12"
# For a new signer only, use the same key and store password.
keytool -genkeypair -keystore "$LAB_KEYSTORE" -alias lab -keyalg RSA -keysize 3072 -validity 3650 -dname 'CN=Fold Lab Local Test'
read -rsp 'Test store password ' LAB_PASS
export LAB_PASS
./build.sh
unset LAB_PASS
```

The build compiles release DEX, aligns and signs the APK, verifies the signer and writes build/manifest.txt and build/apk.sha256. The APK contains the Git revision and checksums of source inputs. Keep the key private. Signer and source revision affect the digest.

## Verification scope

The host tests exercise decisions, scoring, malformed input, simulated file transfers and interrupted checkpoints. The SDK manifest dump should show one exported launcher and a private data-sync service. Record emulator observations separately from physical Fold8 results. No host or virtual-device result establishes physical phone performance.
