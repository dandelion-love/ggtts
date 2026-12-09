# Device and desktop integration drivers

## The app's common reads on a phone (`app_flows_test.dart`)

The release gate's device stage. Each flow runs the real app with the real engine, the published models and the
app's default settings on a connected Android phone:

| Flow | What must happen |
|---|---|
| `fresh-install` | No model yet: Download model, choose the folder in the system picker, the model installs, a short line plays to the end |
| `short-line` | The app's default line plays to the end |
| `story-154` | Paragraphs 1 to 3 of the story fixture (154 characters), whose read failed v1.0.0's release build, play to the end |
| `ui-benchmark` | Launches the fixed-passage benchmark from the reader, checks all four runs and report provenance |
| `story-46s` | The whole story, about 46 s of audio, plays to the end |
| `long-chunks` | The story as one paragraph with `render.chunk_ceiling` 120: every chunk is about 20 s, longer than the default LiteRT decoder file's 192-frame (16 s) signature, and the read plays to the end |
| `size-ladder` | One read per clip size, at the default settings: the short line (15 characters), the story's opening cut at the punctuation mark nearest 30, 60 and 100 characters, `story-154`'s text and the whole story (about 243). Every read plays to the end, and every size of 15 or more characters must read under RTF 1.0 (below) |
| `stop-and-speak-again` | Stop mid-story: the status says the read stopped and the RTF line says "so far"; then a new read plays to the end |
| `voice-and-decoder` | Another voice on the page and the ggml decoder in Settings: the page shows `Decoder: ggml`, and the next read's options carry both |
| `epub-chapter` | Open a two-chapter EPUB made from the story fixture in the system picker; the first chapter starts playing |

The texts are the repository's public story fixture, `crates/ggtts-qwen3-tts/fixtures/story/outing.txt`; the runner
reads them from there and passes them in, so the test holds no copy.

Run it from the repository on a host with `adb`, Flutter and the app's Android native libraries
(`apps/flutter/tool/build_native.sh android`):

```sh
python apps/flutter/tool/device_flows.py --serial SERIAL --out DIR --fresh
python apps/flutter/tool/device_flows.py --serial SERIAL --out DIR --flows story-154,long-chunks
```

* It installs the app as `dev.ggtts.ggtts_app.uiflows` (`GGTTS_UI_FLOWS=1` adds the suffix to the debug build), so a
  run never replaces or uninstalls the installed app, and `flutter test` runs with `--no-uninstall`, so later runs
  reuse the model the first one installed. `--fresh` uninstalls that test app and empties its folder,
  `Documents/ggtts-uiflows` on the phone, first.
* `flutter test` cannot tap the system pickers, so the runner answers them through `adb` and `uiautomator` while the
  test runs: it opens `ggtts-uiflows`, taps "Use this folder" and "Allow", or picks the EPUB. Each step is in the
  report's `picker_steps`.
* `DIR/report.json` (`ggtts-device-flows/1`) holds the phone, the commit (and whether the checkout had changes), the SHA-256 of each native library the app
  packed (`native`: they are built outside git), and per
  flow: passed or not, the error, and per read how it ended, the timing panel's RTF line, the first-audio time
  ("First audio handed to output after X s"), and how many times the output buffer showed "Buffer empty" after the
  first audio. This is a UI observation, not an audio underrun or a measurement of audible gaps; it may miss an empty
  output track. A failed flow adds an app-only PNG, and a failed run
  a whole-screen capture. `DIR/flutter-test.log` is the test's own log.
* **Clip sizes.** The report's `ladder` lists each size and its character count, and `size_check` gives, per size,
  the read's RTF (from the timing panel's RTF line) and first audio, the bars applied and any problem. The bars live
  in one place, `device_flows.py`: `RTF_BAR` (1.0; a read of `MIN_GATED_CHARS`, 15, or more characters fails at or
  above it) and `FIRST_AUDIO_SLACK_S` (1.5 s; a size fails when its first audio is later than the phone model's
  stored baseline by more than this). Baselines are `apps/flutter/tool/device_baselines.json`, keyed by the report's
  `phone.model`; a phone with no entry is held to the RTF bar only. A failed size fails the run (exit 1). Check a
  report with `device_flows.py --check-sizes REPORT`; store a passing release report as its phone's baseline with
  `device_flows.py --record-baseline REPORT --release vX.Y.Z`.
* `scripts/rc_gate.py` takes this report (`--device-report`), runs it on an attached phone (`--device-serial`), or
  records a waiver (`--device-waiver`): see CONTRIBUTING.md, "The app on a phone".
* On Windows the runner compiles Kotlin without incremental caches
  (`GRADLE_OPTS=-Dorg.gradle.project.kotlin.incremental=false`): they fail to close when the pub cache and the
  project are on different drives.

What it does not show: `flutter test` builds a debug app, so the Dart side runs JIT. Timing and buffer-empty counts
are a debug build's, not the release APK's. "Plays to the end" means every piece reached the software output and the
read completed; nothing here listens to the speaker. One phone and one run are one draw, and output depends on the
seed.

## Windows visible-controls driver (`visible_controls_test.dart`)

`visible_controls_test.dart` uses Flutter's integration-test binding to tap the
actual read and saved-read widgets. It uses real app services and writes only to
an explicitly supplied isolated saved-read library. It does not use desktop-wide
input automation. Run from the Flutter app directory on Windows:

```powershell
flutter pub get
flutter test integration_test/visible_controls_test.dart -d windows --no-pub
```

Provide the following environment variables before launching the test:

- `VISIBLE_RUN_DIR`: an empty, unique directory for test events and app-only PNGs.
- `VISIBLE_LIBRARY`: an isolated saved-read library directory.
- `VISIBLE_OPTIONS`: a settings JSON file loaded by the app's settings store.
- `VISIBLE_MODE`: `read`, `replay`, or `replay-only`.
- `VISIBLE_READ_ID_FILE`: the file to write on `read`, or read on replay.
- `VISIBLE_REPLAY_SECONDS`: duration of the saved FLAC for replay modes.
- `GGTTS_LIB` and `GGTTS_CACHE_DIR`: the intended engine and model cache paths.

The driver writes `process-pid.txt` at startup. Immediately before speaking or
replaying, it writes `app-pid.txt` and waits for a `capture-ready` file. An
external process-only audio recorder may attach to that PID and create the
marker after it is ready. The driver then taps the visible control and records
timestamped events, screenshots and the read ID. Supply a saved ID and library
for `replay-only`; a deliberately unavailable engine library proves that opening
Saved reads and playing the file do not require model preparation. In `read`
mode the test prepares offline, enters the fixed passage, speaks and saves.
Launch a fresh test process in `replay` mode to exercise the saved-read controls.

CUDA renders require the host's GPU reservation procedure. A process-output
capture can establish audio leaving this process; it cannot establish physical
speaker audibility or that anyone understood the final words. Test-created PNGs,
read text and audio can contain private material and are not repository fixtures.
