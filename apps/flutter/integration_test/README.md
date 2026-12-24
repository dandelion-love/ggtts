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
| `story-adaptive` | The same story plays to the end with 10 s adaptive buffering and automatic scheduling. A numeric recent generation RTF is observed during the read, and the completed reader is captured. |
| `long-chunks` | The story as one paragraph with `render.chunk_ceiling` 120: every chunk is about 20 s, longer than the default LiteRT decoder file's 192-frame (16 s) signature, and the read plays to the end |
| `size-ladder` | Every text of the clip-size fixture (`crates/ggtts-qwen3-tts/fixtures/sizes/hk-sizes.json`, three at each of 15, 20, 25, 30, 60, 100, 150 and 240 characters) at the default settings, in an order shuffled per run, each read labelled by size and item ("size 60 hk-060-b"). Every read plays to the end, each size's median must read under its RTF bar, and the silence after first audio is measured (see "Speed" below) |
| `every-engine` | Every release in the engine's model catalog in turn, so a new engine is covered without editing the flow: chosen in Settings, downloaded into the picker-chosen model folder when it is not there, loaded from it (the page reports that release's engine), a short line read, read again from the saved audio, and saved (Save read leaves a FLAC). Kitten-TTS 2 reads with a prepared voice the runner pushes (`--kitten-voice`, or `GGTTS_FLOW_KITTEN_VOICE`; make one with `ggtts-kitten prepare`); without it the flow fails on that release, saying so. Its reads mix engines, so the speed check leaves them out |
| `clip-import` | The first catalog engine that clones from a clip (VoxCPM) reads and saves a short line; that read becomes a WAV clip and a FLAC clip whose header leaves the frame sizes unknown, as many encoders write it and as Android's MediaPlayer refuses. Each is written to the model folder, imported on the voice references page through the system audio picker, used, and read with to the end. Then Qwen3-TTS is chosen in Settings with the clip voice still chosen: the clip voice is set aside, the page says why, the voice menu lists both saved clips and lets you choose them (a model that declares references can use any saved clip), and back on VoxCPM the clip voice is chosen again |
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
python apps/flutter/tool/device_flows.py --serial SERIAL --out DIR --fresh --cool-to 33
```

* `--cool-to C` measures every flow cold ([#1013](https://github.com/dandelion-love/ggtts/issues/1013)). Before each
  flow the test names it in `ui-flows/cool-wait.txt` and waits. The runner rests the phone at least `--cool-min-s`
  (120 s), then until the battery and the processor's `AP` sensor (where the phone has one) read C or below, and then
  writes `ui-flows/cool-go.txt`. After `--cool-max-s` (40 min) the flow starts anyway and the wait is recorded as
  timed out. The report's `cool_downs` lists each wait: the flow, the seconds, the temperatures at its start and end,
  and whether it timed out. Without the option nothing waits. All flows still run in one report, as the release gate
  needs.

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
* **Speed.** The report's `ladder` lists each size and its character count, and `speed_check` gives the verdict, the
  bars applied, each size's RTF (from the timing panel's RTF line) and first audio, and each read compared with the
  baseline. The bars live in one place, `device_flows.py`:
  * `RTF_BAR` (1.0): a `size-ladder` size of `SHORT_READ_CHARS` (60) or more characters fails when the median of its
    three reads is at or above it. Each shorter gated size, from `MIN_GATED_CHARS` (15) characters, has its own bar in
    `SHORT_RTF_BARS` (1.44 at 15, 1.32 at 20, 1.22 at 25, 1.46 at 30): the median of three cold runs' reads plus the
    spread between those runs' medians ([#971](https://github.com/dandelion-love/ggtts/issues/971),
    [#991](https://github.com/dandelion-love/ggtts/issues/991)). A ladder whose sizes all come from one
    source text is refused ([#991](https://github.com/dandelion-love/ggtts/issues/991)).
  * `GAP_BAR_S` (1.0 s): the silence after first audio, summed over every gap in a read, from the engine's log
    (`adb logcat`, tag `ggtts`, captured during the run as `engine-log.txt` beside the report). A size whose median is
    over it is a gap problem, reported under `gaps` and failing the run only when `GAPS_BLOCK` is `True`. It is
    `False` until a default plan passes it ([#991](https://github.com/dandelion-love/ggtts/issues/991)). Each read's
    `engine` record also carries its chunk plan, its pieces and the step times per spoken frame (talker step, code
    predictor, decode, in ms), so a speed change can be told apart as per step or per plan. The report also gives the
    rank correlation between a read's place in the shuffled order and its speed, to show that order does not matter.
  * Against the phone's stored baseline, every read of every flow, keyed by flow and read label (the `ui-benchmark`
    flow counts as one read, `benchmark median`, the median of its measured runs): a read fails when its RTF rises
    by more than `RTF_RISE_ABS` (0.10) or `RTF_RISE_REL` (15%) of the baseline, whichever is larger, or its first
    audio by more than `FIRST_AUDIO_SLACK_S` (1.5 s). A stopped read or a replay is compared only with its own
    baseline, and a read that ended another way than its baseline is listed as not compared. A stopped read is
    judged on first audio only (`UNJUDGED_RTF`): its RTF depends on when the stop lands, so it is reported and not
    judged. A baselined number the read does not give, such as an RTF line that does not parse, is listed as not
    compared rather than skipped. `size-ladder` reads are listed but not judged one by one, since a single shuffled
    read varies by more than 15% between cold runs: each size is judged by the median of its reads against the median
    of the same texts' baseline reads, with the same allowances (`ladder_sizes` in the verdict,
    [#991](https://github.com/dandelion-love/ggtts/issues/991)).
  * Each failure names the flow, the read, the baseline number and the new one, for example
    `story-46s / whole story: RTF 0.64 -> 0.75 (+0.11, allowed +0.10) against the SM-F946W v1.0.7 baseline`.

  Baselines are `apps/flutter/tool/device_baselines.json`, keyed by the report's `phone.model`, and hold only the
  release, its commit and the numbers. A phone with no entry is held to the RTF bar only. A failed check fails the run
  (exit 1). Check a report with `device_flows.py --check-speed REPORT`; store a release's report, every flow passed and
  from a clean checkout, as its phone's baseline with `device_flows.py --record-baseline REPORT --release vX.Y.Z`.
  The stored Fold5 baseline is v1.0.8's (it has no `fresh-install` read; that stage was not run for v1.0.8): the
  baseline is the floor the next release must not fall below, and the RTF bar is the absolute one. The gate's tests use
  a frozen v1.0.7 copy (`scripts/tests/fixtures/device_baselines_v1.0.7.json`), so re-recording never touches them.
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
