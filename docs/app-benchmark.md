# App model and device benchmark

The benchmark measures the normal Flutter reader and its software output. From
an installed app, prepare the model, tap **Benchmark current model**, then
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
