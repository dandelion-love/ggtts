# ggtts reader for Android and Windows

[Download the reader](https://github.com/dandelion-love/ggtts/releases/latest) · [Prepare a model](../../docs/journeys/setup.md) · [Open an EPUB](../../docs/journeys/books.md) · [Export an audiobook](../../docs/journeys/export.md)

Install the Flutter APK on Android or extract the Flutter x64 ZIP on Windows. Model files are separate.
In **Settings**, choose a model and press **Apply and reload**. Download its files or, on Android, select a folder that already contains them.
Once the model is ready, expand the model row to see the voice controls and the reading language.

| Read a passage | Focus on a chapter |
| --- | --- |
| <img src="../../docs/images/reader.png" width="300" alt="Reader with Speak and Render available"> | <img src="../../docs/images/reader-focus.png" width="300" alt="A highlighted paragraph in focus mode with the Hong Kong Chinese interface"> |

**Speak** plays audio as it becomes available and can replay a matching take. **Render** makes a fresh recording
silently. [Save a read](../../docs/journeys/library.md) to keep it. For an EPUB, select a chapter or turn on
**Read to end of book**. **Export audiobook** creates a FLAC or a chaptered M4B. Android can continue exporting
in the background. The [Android system speech service](../../docs/journeys/system.md) lets other apps use a prepared voice.

Flutter calls the [C API](../../crates/ggtts-ffi/include/ggtts.h) through `dart:ffi`. The reader sends load and
render options as [documents](../../docs/options.md). The [original prototype](../../docs/app/flutter-spike.md)
records the choice of framework.

## Voice references

Once the first model is downloaded, open **Voice → Add or manage voices…** on the reader.
Read a Cantonese prompt or choose an existing WAV, M4A, FLAC or MP3 recording
(up to 32 MB, subject to device playback support). Listen back, correct the
transcript and name the voice. Only use recordings you have permission to use.

The app stores the pair locally. Select a saved voice to replay or delete
the app's copy. The original imported file stays in place. Saving leaves the reader voice unchanged.
For Qwen3-TTS, tap **Use** to prepare and select a reference. The [Android release recipe](../../scripts/release_android.sh)
uses [android-icl](tool/icl/README.md) to include the encoder. A plain local `android` build omits that step.
Kitten-TTS 2 requires a [prepared JSON voice](../../crates/ggtts-kitten/README.md#convert-prepare-render).
VoxCPM2 can use a clip or a generated voice. Expand the model row to describe the voice, try another one or keep the one you like.

## Build

Flutter stable (tested with 3.50.0; the Windows build with 3.50.1) and the toolchains below. The native library is built first and is never
committed (`.gitignore`).

Initialize the native dependency from the repository root with `git submodule update --init crates/ggtts-ggml-sys/ggml`.
For Linux x86_64 or Android arm64-v8a and x86_64, choose the matching command.

```bash
apps/flutter/tool/build_app.sh linux
apps/flutter/tool/build_app.sh android
```

Linux needs Rust (the pinned toolchain), clang, ninja-build, pkg-config, GTK 3 and GStreamer development
packages, liblzma-dev, and the GStreamer good and PulseAudio runtime plugins. Android additionally needs NDK
27.2.12479018 (`ANDROID_NDK_HOME`), cargo-ndk, both Rust targets, a host libclang for bindgen, and JDK 21 or newer. Android lint uses Java 21 APIs, so Gradle checks its actual runtime and fails early on older JDKs. Set JAVA_HOME, the Flutter configured JDK, or org.gradle.java.home to JDK 21. JDK 21 is verified; newer versions are untested.
The APK includes both native ABIs.

For a Windows-hosted Android arm64 native build with NDK 27.2 and cargo-ndk
4.1.2, bindgen may otherwise fail to find standard headers: cargo-ndk sets
its own underscored target-specific arguments, which take precedence over
the generic bindgen variable. The following uses the higher-priority target
spelling and the NDK's headers. It builds the native libraries only; packaging
and device verification are separate steps. Install the Rust Android target,
host libclang, CMake, Ninja and cargo-ndk first.

```powershell
$env:ANDROID_NDK_HOME = Join-Path $env:ANDROID_HOME 'ndk\27.2.12479018'
$env:ANDROID_NDK_ROOT = $env:ANDROID_NDK_HOME
$ndk = (Join-Path $env:ANDROID_NDK_HOME 'toolchains\llvm\prebuilt\windows-x86_64').Replace('\', '/')
$argsForBindgen = "--target=aarch64-linux-android24 -nostdinc -isystem $ndk/lib/clang/18/include -isystem $ndk/sysroot/usr/include/aarch64-linux-android -isystem $ndk/sysroot/usr/include"
[Environment]::SetEnvironmentVariable('BINDGEN_EXTRA_CLANG_ARGS_aarch64-linux-android', $argsForBindgen, 'Process')
$env:CMAKE_GENERATOR = 'Ninja'
cargo ndk -t arm64-v8a --platform 24 build --release --locked -p ggtts-ffi -p ggtts-ggml-sys --features ggtts-ffi/ggml,ggtts-ggml-sys/bindgen --target-dir target/flutter-android-windows
```

On Windows x86_64, install Flutter's Windows desktop prerequisites, Rust's MSVC target, CMake and libclang, then:

```powershell
./apps/flutter/tool/build_windows.ps1
```

This builds the C library and bundles it beside the app executable. Set `LIBCLANG_PATH` if bindgen cannot find it.
For an experimental CUDA bundle, use a Visual C++ x64 developer environment with Ninja and CUDA 12 installed,
set `CUDA_PATH` to that toolkit, and run `./apps/flutter/tool/build_windows.ps1 -Cuda`. This builds a separate
native target and copies the CUDA runtime and cuBLAS DLLs beside the app. The default remains CPU-only. The local
CUDA build uses `GGML_CUDA_ARCH` (default 86); a build is not evidence of working device inference. Pass
`-Diagnostics` only for the authenticated local developer harness described below. `-TargetDir` can select an
existing native build directory.
If MSBuild reports a path-length or FTK1011 error, build from a short checkout path; the native build was verified
from a short drive mapping after a longer checkout failed.

**Windows setup without administrator rights** (verified 2026-11-29 on Windows 11):

- **Flutter:** unzip the official stable SDK into the user profile (for example `%USERPROFILE%\flutter`) and add its
  `bin` folder to the *user* `PATH`. The zip comes from `storage.googleapis.com/flutter_infra_release`, and its
  sha256 is listed in `releases/releases_windows.json`.
  - `flutter doctor` then passes for Windows desktop with Visual Studio 2022 Community 17.7 (Desktop development with
    C++).
  - It flags the Android toolchain (`cmdline-tools`, licences), which matters only for building Android from
    Windows.
- **Rust:** install with `winget install Rustlang.Rustup`. The pinned toolchain installs itself on the first `cargo`
  run.
- **libclang:** install with `winget install LLVM.LLVM`, then set `LIBCLANG_PATH=C:\Program Files\LLVM\bin`.

Two pitfalls when scripting a build or a test run:

- **Redirecting the build script's output fails the build.** cargo writes its progress to stderr, and the script's
  `$ErrorActionPreference = 'Stop'` turns that into a failure. Run it in its own process instead:
  `powershell -NoProfile -File apps/flutter/tool/build_windows.ps1 > build.log 2>&1`.
- **Do not start the app from the Microsoft Store build of Python.** Processes it starts see a virtualized
  `%LOCALAPPDATA%`, so the app looks for its model cache in the wrong place and reports the cached model as missing.
  Start the app from PowerShell or cmd, and use Python only for the diagnostics requests.
See [the CI workflow](../../.github/workflows/ci.yml) for the checks selected for each change.

## Playback

Android uses the controlled AudioTrack output by default, allowing the reader to follow verified speech chunks.
Following pauses when the route becomes uncertain and resumes only after fenced, advancing presentation timestamps.
An instrumented two-chapter real-model read exercised repeated same-device route notifications; physical output-device
changes, acoustic timing and release-mode behavior need further verification. Other platforms use miniaudio, whose
software-drain wait reports handoff rather than confirmed presentation. Where supported, the book reader follows source
frames supplied to its output callback and labels that sound may lag; older audio libraries follow generated text.
Neither path establishes what has been heard. The Android transport and route recovery can
be disabled at build time with `GGTTS_EXPERIMENTAL_ANDROID_AUDIO=false` and `GGTTS_EXPERIMENTAL_ROUTE_RECOVERY=false`.

## Share text on Android

Share plain text to ggtts, then choose **Use shared text** to replace the current
draft or **Discard shared text** to keep it. Receiving text never starts
playback. Shares are held in memory (up to eight waiting, plus the one displayed; each at most 100,000 UTF-16
code units) and can be lost if the app process ends; empty, malformed or oversized
shares are ignored. A share arriving while a read or preparation is running waits
until the app is idle.

The native playback ring targets 20 seconds of mono audio, capped at 960,000
float samples (3.84 MB); sample rates above 192 kHz are refused. This lets
generation overlap playback of longer pieces, but it cannot prevent pauses
when generation is slower than playback. Stop still clears queued audio.

## Read timing diagnostics

The app logs bounded `ggtts-read event=...` records without text or paths.
`load` measures the model reload for a read. Each `piece` records callback
wait, audio setup, FLAC append, PCM handoff, and the piece's audio duration in
milliseconds. Callback wait includes engine work and scheduling; handoff may
include backpressure or a pause. Neither measures silence heard by a listener
or confirms hardware playback. At most 128 piece lines are emitted per read,
followed by a limit marker. `drain` includes the existing output grace period.

## Model files

Settings offers the published models from the engine catalog and a manual file override. A missing published model
can be downloaded explicitly; rebuild the packaged engine with the app so its catalog includes the pinned file metadata.
Stop requests cooperative cancellation; a blocked provider or model load may delay stopping. A fully verified file may
remain if publication wins a cancellation race.
When a release name moves to a newer release, the reader goes on with the installed one, and Settings offers the update
([how](../../docs/flutter-reader-design.md#model-selection), [what a person sees](../../docs/journeys/setup.md#when-a-model-has-a-newer-version)).
On Linux and Windows the picker returns a filesystem path. On Android the system picker retains read access to the
selected document; the engine opens a seekable descriptor without copying it into private storage. The engine validates
the file when preparing the model. Picker cancellation leaves the previous setting unchanged.
On desktop the engine uses its standard per-user cache (or `GGTTS_CACHE_DIR`). Android asks for a shared folder for
published files and verifies each against the catalog before use; complete files are retained across interrupted
downloads. A matching old private-cache file can be copied instead of fetched again. Other engine assets may remain
private. The shared-folder and manual-document flows still need end-to-end testing with a real document provider.

Settings' **Decoder runtime** sets `load.codec_runtime`. It offers **Fastest available** (the default, which leaves
the option unset), `ggml`, and the runtimes the loaded engine lists in `capabilities.codec_runtimes`, so it shows the
full list once a model has been prepared. The default and a LiteRT runtime take the LiteRT decoder file
(`load.codec_litert`) as an app-readable path; the system picker does not offer it. With a file and the default, the
engine decodes on the fastest LiteRT runtime that loads, the GPU at fp16 first; without one, on ggml. Saving a new runtime prepares the model again. If the engine refuses the runtime, the app shows the engine's
error, which names the option, and offers **Use the default decoder**. The model summary shows the decoder in use, as the
engine's `backend` names it.

## Refresh the reader screenshots

The two previews above use the production `ReadApp` and `ReadPage` widgets with an original passage, simulated
model preparation and an in-memory EPUB. The highlight is a simulated position. They demonstrate layout
and controls. They provide no playback or timing measurements.

Run the [capture test](test/support/capture_reader.dart) from `apps/flutter` with a local Noto Sans HK font.
Replace the example paths with yours. `GGTTS_LIB` is the library from the current desktop archive, which supplies the
model names. The test stops without it. It writes both PNGs directly to `docs/images`.

```sh
flutter pub get
flutter gen-l10n
GGTTS_LIB=/path/to/lib/libggtts_ffi.so \
  flutter test --no-pub --dart-define=HK_FONT=/path/to/NotoSansHK-VF.ttf test/support/capture_reader.dart
```

Inspect both images for missing glyphs and clipped controls. Update the two SHA-256 values in
[the capture register](../../docs/journeys/captures.json) and [check the generated journeys](../../docs/journeys/README.md#edit-and-verify).
Keep instrumented device captures with their original build records.

## Checks

```bash
cd apps/flutter && flutter analyze && flutter test
# The bindings on the host, without a GUI: load, capabilities, one render, the error path.
GGTTS_LIB=native/linux-x64/libggtts_ffi.so dart run tool/smoke.dart /tmp/spike.wav
```

## Test the app's own update on an Android emulator

This runs **Settings → App version** on real Android, through the app's screens and Android's. It uninstalls the reader
and its data, so the script accepts only an emulator.

CI runs it on Android 11, 14 and 16 for each pull request that touches the updater, in the **App update on Android** jobs.
Each job prints its checks and keeps `report.json` and the screenshots for 14 days, under **Artifacts** on the run's page.

To run it on a Linux computer with KVM:

```bash
export ANDROID_HOME=/path/to/android-sdk   # with cmdline-tools/latest and NDK 27.2.12479018
export PATH="$ANDROID_HOME/platform-tools:$PATH"
apps/flutter/tool/build_update_test.sh /tmp/apks              # three test APKs; needs Flutter and JDK 21
apps/flutter/tool/start_emulator.sh 36                        # the Android API level: 30, 34 or 36
python3 apps/flutter/tool/update_flow.py --apks /tmp/apks --out /tmp/update-flow
adb -s emulator-5554 emu kill
```

| APK | What it is for |
| --- | --- |
| `real.apk` | This checkout, numbered v1.1.4. It finds and downloads the published release from GitHub. Android must refuse it, because the test build has another signing key |
| `old.apk` | Numbered v20.0.1. It asks this computer for updates instead of GitHub |
| `new.apk` | Numbered v20.0.2. `old.apk` updates to it |

`build_update_test.sh` changes the update address in the source while it builds the last two, and puts it back. The
shipped app has no option for it. The engine libraries come from the published v1.1.6 APK, so an engine change is not
tested, unless `ENGINE=checkout` builds them from this checkout. The walk needs that, and CI does it.

The run checks the refusal of another key, the permission page, an altered download, a cancelled prompt, a prompt that
was left and asked for again, and a complete update that keeps the app's files and settings. It does not cover Samsung's
installer screens, foldable layouts or arm64.

- **Android 11 closes the app** when it is allowed to install others. The update is still offered when it opens again.
- **"Could not check for updates"** can be GitHub's limit for one address. The script tries again for about nine minutes.

## Walk the main paths on an Android emulator

This opens the built app as a new person would: it downloads the default model into a folder it picks, speaks, renders,
saves, opens an EPUB, starts an export and opens every page. It then repeats the main screens in Hong Kong Chinese and
with larger text. A person reads the result: it checks that each step can be reached, not that the wording is good.

After the setup in the section above, with 8 GB for the emulator:

```bash
apps/flutter/tool/start_emulator.sh 36 8192
python3 apps/flutter/tool/happy_path.py --apk /tmp/apks/real.apk --out /tmp/happy-path
```

It takes about 80 minutes and downloads 1.8 GB. `--print-images` also prints the screens that the [guides](../../docs/journeys/README.md) show, at the size they use. `/tmp/happy-path` gets a screenshot per screen and `walk.json`: the labels a
screen reader would hear, steps whose control was not found, and touch targets under 48 dp. In CI it runs only when
`happy_path.py` changes, and keeps the same files under **Artifacts** for 14 days.

### The storybooks

The walk listens to two small books from [`storybooks.json`](tool/storybooks.json), one in English and one in Hong Kong
Cantonese ([#1523](https://github.com/dandelion-love/ggtts/issues/1523)). In the English one it skips the contents page
while it is being read, hears the story, goes on to the next chapter, looks around in full screen, and opens the book
again later. A wrong state is a missing step, and fails the walk.

`/tmp/happy-path/recordings` gets each chapter that was heard. A speech recogniser then reads the chapters back:

```bash
pip install faster-whisper==1.2.1 av==16.1.0
python3 apps/flutter/tool/storybook_audio.py /tmp/happy-path/recordings
```

It prints the text beside the words that it heard, and fails when it hears under 80% of the words of the English
chapters together, or under 60% of one. It does not say whether the reading sounds good. That takes a person.

## Offline live read timing replay

An opt-in `device_flows.py --flows live-benchmark` output can be packaged and replayed
without the phone. `build_read_timing_bundle.py` verifies the profile's public fixture
source hash and exact text before it writes the separate `catalog.json`; the catalog
contains the public fixture passage, while the manifest contains its hash and traces
remain text-free. The replay verifies the catalog
digest, each text digest and Unicode-scalar length. It shows the complete public passage
and offers per-piece highlighting only when native end-exclusive spans cover the passage
in order with no gaps or overlap. Otherwise it displays the passage with an explicit
unavailable context state.

The report keeps run gate verdicts separate from individual read completion, and carries
attempt, device model, app/native revisions, native library digests, model, voice and
decoder where reported. Missing fields remain `unknown`. A piece shortage from native
delivery timing is a different quantity from a legacy callback summary's longest gap:
the Fold5 gate read's 475 ms shortage is not the v1.0.9 callback reference's 195 ms
longest-gap summary, and no individual reference arrivals can be reconstructed from that
summary.
Failed or interrupted attempts stay indexed as incomplete runs with missing reads and
unavailable traces; the packager does not invent partial measurements.

Exported run metadata, read rows, native events and snapshots use explicit field
allowlists, including nested structures. The bundle excludes device serials, user-entered
read text, audio and device-side paths; the catalog includes only the pinned public fixture
and its public source reference. Replay resolves every catalog passage against the pinned
profile and the public `hk-sizes.json` source included with the runtime, so refreshing a
catalog hash cannot authorize replacement text. Payload inventory is limited to that catalog
and indexed JSONL traces. Unrecognized fields or out-of-range values fail packaging or replay. Saved app clock
origin and millisecond values are fed back into the shared reducer and must match the
saved snapshot. Per-read files use `reads/<device>/<attempt>/<fixture>.*` paths, so
distinct run identities cannot collide through concatenated names.

The native library was built outside git, so its `libggtts_ffi.so` SHA-256 is the primary
identity recorded in the bundle. By default the builder records `host.commit` as
`native_revision` with `native_revision_source: host_commit_assumption`; use
`--native-revision <40-character-sha>` when the native source revision was independently
recorded and differs from the device-flow host commit. The manifest also records the host
commit and the native revision relationship explicitly.

When native generation attribution is shared across batched pieces, the replay uses the
optional `read_end.generation_ms` aggregate. It leaves per-piece generation unsupported
and does not sum or invent piece durations. If the aggregate is absent, generation time
stays unknown. Replay hashing is implemented locally with Dart and does not need pub get;
the CLI imports the same `lib/read_timing.dart` reducer as the app through a relative
source import. Keep that exact reducer beside the CLI in any runtime distribution. Use
the standalone Python verifier replays from the hashed input bundle in a fresh temporary
directory and byte-compares every output, so changing a plotted boundary and refreshing
its output hash still fails. Pass `--dart PATH` when Dart is not named `dart` on PATH.

```bash
python3 tool/device_flows.py --serial <device> --out /tmp/read-gate --flows live-benchmark
python3 tool/build_read_timing_bundle.py --out /tmp/read-bundle --run fold5 gate-2 /tmp/read-gate
dart tool/replay_read_timing.dart --bundle /tmp/read-bundle --out /tmp/read-replay
python3 tool/verify_read_timing_replay.py --bundle /tmp/read-bundle --out /tmp/read-replay
python3 tool/test_build_read_timing_bundle.py
dart tool/test_replay_read_timing.dart
```

When the native revision is independently recorded, add
`--native-revision <40-character-sha>` to the bundle command.

`--dart-define=GGTTS_AUTOSPEAK=true` makes a build speak on launch and log to `flutter` in logcat, so a device
check needs no tap. The app must be in the foreground: Android freezes it behind the lock screen.


The Android build runs the APK native gate tests, builds the native libraries,
and checks the packaged ARM64 and x86-64 ELF libraries for 16 KB LOAD alignment,
the Dart binding's required C exports, and equality with the current build after
stripping. The gate confirms that ggtts_abi_version is exported; it cannot
execute the cross-architecture library to verify its returned version. The app
checks that value at runtime when it loads the library.

## Developer read diagnostics

A Linux or Windows build can opt into a local diagnostics channel. Normal builds do not
start a listener. The desktop opt-in build also requires
\`GGTTS_DIAGNOSTICS_TOKEN\` at launch: exactly 64 lowercase hexadecimal digits
generated with a cryptographically secure random source. Treat this value as a
password and pass it through the process environment, not a URL or a log.
The app prints only the ephemeral port as \`ggtts-diagnostics port=...\`.
If the token is absent or malformed the channel remains unavailable.

Build with \`flutter build linux --dart-define=GGTTS_DIAGNOSTICS=true\` or \`flutter build windows --dart-define=GGTTS_DIAGNOSTICS=true\`.
Android debug builds can opt in with `--dart-define=GGTTS_DIAGNOSTICS=true`.
Before launch, write a securely generated 64-digit lowercase hexadecimal token
to the app-private `files/ggtts-diagnostics-token` using `adb shell run-as`;
do not put it in an intent or command line. Setting
`GGTTS_ISOLATED_ANDROID_DIAGNOSTICS=1` in the build environment gives the debug
app the separate application ID `dev.ggtts.ggtts_app.designprobe`, with its own
data. The Android channel is unavailable in release builds. Forward the printed
device port with `adb forward` and send the device-side port in the HTTP Host
header, since the host forwarding port can differ.
The server binds IPv4 loopback only. Requests are POSTs to
\`http://127.0.0.1:<port>/<operation>\` with the header
\`Authorization: Bearer <token>\` and a UTF-8 JSON object body. It rejects
browser Origin headers, unexpected Host headers, unknown operations, bodies
over 64 KiB, and more than eight concurrent requests. The token permits the
holder to control the running app and access its rendered text and audio; use a
private process environment and a separate application data directory for
private test runs.
Set `GGTTS_DIAGNOSTICS_DATA_DIR` to an isolated directory for the read screen's
settings and saved reads; this override is compiled out of ordinary builds.
Set `GGTTS_CACHE_DIR` separately to isolate the model cache.

Operations are deliberately fixed:

- \`text\`: \`{"text":"..."}\` sets the read editor, with a 16,000 UTF-16-unit limit.
- `epub`: `{"path":"..."}` imports a local EPUB through the platform book helper.
- `chapter`: `{"index":0}` selects a zero-based chapter in the open book; it may be used while reading, but does not seek playback. `status` exposes the current chapter index and count.
- `follow`: returns to following the current reading position after manual browsing, when the on-screen action is available.
- `preset`: `{"name":"sad"}` selects a compatible published emotion preset (`angry`, `fear`, or `sad`); an empty name clears it. The same model compatibility checks as the on-screen control apply.
- `preset_probe`: on Android debug builds, checks a published preset's online fetch, hash, and offline reuse in a temporary app-private cache, then removes that cache.
- \`prepare\`: prepares using cached or selected model files only, with no download.
- `download`: prepares the configured model with downloads enabled, through the same verified resolver as the on-screen download action.
- \`speak\`: performs the normal read path and completes when that read ends.
  \`status\`, \`stop\` and \`screenshot\` remain available while it runs.
- \`stop\`: requests the existing cooperative stop; \`ok: false\` means it was unavailable.
- `pause` and `resume`: request the corresponding reader control; `ok: false` means it was unavailable or failed.
- `error_details`: expands the app's technical error details for a diagnostic screenshot when a read has failed.
- \`save\`: publishes the pending completed read and returns its opaque saved-read ID.
- \`reopen\`: \`{"id":"..."}\` selects that ID from the app's saved-read
  library after a restart. It accepts no paths.
- \`replay\`: requests playback through the same audio player as Saved reads.
- \`audio\`: returns the selected saved read's FLAC (maximum 64 MiB).
- \`screenshot\`: returns a PNG of the read page's own Flutter render boundary,
  not a desktop or another application (maximum 16 MiB).
- \`status\`: returns fixed state flags and bounded text-free software timing events.

All other operations take \`{}\`. The channel does not capture system audio.
The FLAC is generated PCM, and a successful replay request does not establish
that hardware presented it or that anyone heard it. Timing events describe
software work, not audible silence. The channel is intended for trusted local
developer sessions and should be disabled in ordinary builds.
