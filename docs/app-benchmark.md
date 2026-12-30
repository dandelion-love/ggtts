# App model and device benchmark

The benchmark measures the normal Flutter reader and its software output. From
an installed app, prepare the model, tap **More → Benchmark current model**, then
choose three or ten measured runs. It plays a fixed Cantonese passage once as
a warm-up, then the requested repetitions. The report is saved in the app's
private support directory under `benchmarks/`; **Copy report** copies its JSON. To copy an earlier report, open the benchmark
dialog and choose **Previous reports**.
A stopped or failed read remains in the report. Previously completed pending
reads are not pruned by the benchmark.

To compare models, run once with each selected model. To compare phones, use
the same application and native build, model files and hashes, voice, passage,
streaming, scheduler, thread count, decoder and playback settings. Compare
versions of the report with the same passage ID and SHA-256. The engine may
select different model-specific chunking profiles; record and account for that
before calling the result a controlled model-size comparison. Warm up each
configuration, alternate ordering between comparison rounds where practical,
and note temperature, charging and thermal throttling separately. The app does
not currently monitor thermals. Run a release build for performance claims:
Flutter integration tests use debug builds.

Reports use `ggtts-app-benchmark/1`. The `device` object identifies Android
model, SoC where available, app version and debug status. `app_revision` is
`not supplied` unless built with `--dart-define=GGTTS_GIT_REV=<commit>`; a
version string or commit does not identify locally built native libraries.
Record the library hashes separately for reproducible research. Shared-folder
installs report their inventory pins. A manually selected local LiteRT decoder
is hashed separately when readable; a manual model or content URI may lack
hashes, which must be recorded separately. Inventory pins do not prove which
decoder a manual override selected. A missing field is not proof of a default. Reports allowlist typed rendering
controls and omit free-text instructions, paths and detailed errors;
`other_options_omitted` signals that the exported settings are incomplete.

Each run includes model readiness, first software output after starting the
read, stream render wall time, delivered audio duration, read-through-drain
time, model reuse, status and any failure. The render-wall RTF divides render
wall time by delivered audio duration. Render wall includes callback work and
output backpressure; it is not exclusive model inference time. Delivered audio
is accumulated from per-piece milliseconds and marked truncated at the
128-piece observation limit. Incomplete or truncated reads have no RTF.
First output is the first accepted software handoff, not measured sound at the
ear. Read-through-drain includes output drain and cleanup; it is not the time
to last sample at the speaker. Medians exclude warm-ups and incomplete runs.
Neither throughput nor a matching duration establishes speech quality.

The fixed passage is original to this benchmark; `cantonese-story-1` and its
SHA-256 identify its exact text. It is not asserted to be VoiceBag's test
passage. VoiceBag's [published benchmark](https://github.com/Renakoni/VoiceBag#performance-and-quality)
describes short and long Chinese passages but does not give their text in the
benchmark description. Their 0.6B measurement also uses a reference voice,
which this app benchmark does not reproduce merely by selecting a model.

## The live-read profile

**Live-read profile** in the same dialog runs a named, versioned benchmark profile instead of the fixed passage:
[`apps/flutter/assets/benchmark/live-read-1.json`](../apps/flutter/assets/benchmark/live-read-1.json)
(`ggtts-benchmark-profile/1`). The release APK carries it, so a phone that has never run ggtts can run it once the
default model has downloaded. It names:

* the texts: the 24 texts of the clip-size fixture
  (`crates/ggtts-qwen3-tts/fixtures/sizes/hk-sizes.json`, three at each of 15, 20, 25, 30, 60, 100, 150 and 240
  characters), with the fixture's SHA-256;
* the model (the catalog default, `hk-cantonese-1.7b`) and voice (the model's default);
* the render settings: none, meaning the release defaults;
* one warm-up read (`hk-060-a`), then every text once, in the profile's fixed order.

Each text is read through the normal live read with the current settings. Results are comparable only under the
same profile id, with the default model, voice and settings; the report records the render settings it ran with.
A report names the release it ran on. The default was v0.0.5 before it was v0.0.6 (#1428), and a reader that still uses
the v0.0.5 files after an update of the app is reported as `hk-cantonese-1.7b-v0.0.5`. An older report names v0.0.5 as
`hk-cantonese-1.7b`; on Android the hashes in its `shared_install_pins` tell the two apart.
Changing anything in the profile needs a new id. `apps/flutter/tool/device_flows.py` reads the same file and
refuses one whose texts differ from the fixture (`load_profile`); the app's test
(`apps/flutter/test/live_benchmark_test.dart`) checks it against the same fixture.

Each read is measured from its delivery timings, as the read chart draws them:

* **silence**: the unplanned wait after first audio, every gap counted, with the longest single gap beside it.
  Playback is estimated by playing each piece once it has arrived and the one before it has ended. A planned hold at
  punctuation is not silence.
* **RTF**: generation time over audio length.
* **first piece** (`first_audio_ms` in the report): the wait from stream start to the first piece. It leaves out the
  model load, so it is not the size ladder's `first_audio_s` in `device_flows.py`, which is the app's software-output
  handoff timed from the start of the read.

A read that does not complete is kept as incomplete with no numbers. The details view shows the profile name, the
device, the battery temperature and Android thermal status at the start and end, whether the thermal status reached
*moderate* (throttling) or worse at any point, per size the median and worst longest gap and silence and the median
RTF and first audio, then every read. **Copy report** copies the `ggtts-live-benchmark/1` JSON. Reports are kept under
`benchmarks/` beside the passage benchmark's and listed under **Previous reports**.

To compare a phone with the reference phones, run the profile and set its details view beside the release's
reference results: `benchmarks/releases/<version>/` in this repository, and the same files attached to the GitHub
release.

`device_flows.py --flows live-benchmark` runs the profile on a connected phone as an opt-in flow, outside the release
gate. It writes the report to `live-benchmark.json` and the details view, a page at a time, to `live-details-N.png`.

## Choosing settings for Speak

For device tuning, run the size ladder and read `speed_check.live_tuning` before comparing RTF.
The 24 reads must cover the same fixture, on one engine, with complete delivery logs.
This check replays piece arrival times against queued audio. Punctuation already in a piece
counts as playable time. It cannot detect a silence encoded inside the audio.

A candidate must meet all three playback targets.

- No individual unplanned gap exceeds 0.8 seconds, even on one text.
- Median total unplanned silence stays within 1 second at each size.
- First audio arrives within 10 seconds on every read.

A missing or truncated trace cannot qualify a setting. Among passing candidates on the
same phone, engine, voice and inputs, compare RTF, breaking ties within 5% by earlier
first audio as in the live planner. Check the existing speed and baseline verdicts too.
The tuning screen leaves the release bars unchanged. Offline Render timing alone cannot
qualify Speak settings.
