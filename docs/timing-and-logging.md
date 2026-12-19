# Timing and logging

Both `ggtts-render` and `ggtts-measure` accept `--log-level error|warn|info|debug|trace` and `--log-format text|json`. The defaults are `info` and `text`; `GGTTS_LOG_LEVEL` and `GGTTS_LOG_FORMAT` set defaults, and command-line options override them. Errors remain visible at every level. Logs go to stderr, leaving audio and data on stdout intact. JSON logs use one `ggtts-log/1` object per line; the schema is in `schemas/ggtts-log-1.schema.json`. The instrument runner uses the same settings for its `run.log`. An instrument's own output is captured separately in its per-instrument log and is not converted to this format. Native ggml messages go through the CLI logger where the backend uses its callback; other native or child-process output may bypass it.

Logging configuration errors use the valid output format selected before the error; an invalid format falls back to text.

`ggtts-render --timing-report path.json` writes a new `ggtts-timing/2` report even at error level or without a trace. An engine whose parts are not a talker and a code predictor writes `ggtts-timing/3`, and `--timing-version 3` asks for it on any engine ([timing versions](#timing-versions-components-as-fields-and-as-the-engines-list)); its schema is `schemas/ggtts-timing-3.schema.json`. The path must not already exist. Its schema is `schemas/ggtts-timing-2.schema.json`. `/2` is `/1` plus `components`, the frame-level component times, and `scheduler`, the render variant that ran with its identity class (as the provenance record names it); readers of the report (`scripts/logging_overhead_probe.py`) accept both, and a `/1` report validates against `schemas/ggtts-timing-1.schema.json`. Its `models` list (also in the duration report, the instrument `report.json` and the trace header) names every model file the render used, with its role, path, sha256, whether it came from the cache or a given path, and a cached file's URL; a cached file's hash is the pinned one it was verified against, and a given file is hashed when the report is written. Reports written before `models` was added are still valid `ggtts-timing/1`. `--trace` enables the story event trace; `--trace-level 1` selects summary events and `--trace-level 2` adds detailed events. Traces can contain input text and should be handled as user data.

Instrumented renders automatically write `duration.json` and `duration.md` in the report directory. A render without instruments can request the same `ggtts-duration/1` data with `--duration-report path.json`, including when tracing is disabled. A story reports each **kept draw** at its decoder's rate: decoded sample count before edge trim and count retained after it. Discarded redraws are excluded; `kept_draw` is the zero-based draw index. No concatenated raw story is claimed. Join samples are the inserted pauses in the output-rate domain; output samples are after joining and whole-read levelling (which changes amplitudes, not length). Engines' rates are retained separately: the story pipeline does not resample or verify equal rates, so a differing rate changes its playback duration at the first chunk's output rate. Zero rate makes seconds unknown (`null`), not zero. A text render bypasses story trimming, joins and levelling: its decoded and output samples are the same, and story fields are null. These counts are taken at ggtts's own decode boundary; a duration measured by another tool at a different boundary need not match them. Reports are written only after successful rendering; they do not establish quality. On a rerun to the same output, the report directory's `duration.json` and `duration.md` are replaced, like the other files there; an explicit `--duration-report` path must be a new file whose directory exists, and is checked before rendering.

The report uses host wall clocks. `load_ms` is model loading; `render_ms` runs from the start of rendering through stream handoffs. Generation, decoding and judging are accumulated per draw; generated frames per second uses codec frames and generation wall time. Generation includes synchronous observers, including trace emission, and is not an isolated GPU kernel measurement. RTF is render wall seconds divided by audio seconds. Artifact writing and the instrument phase are separate. Stream preparation includes levelling; stream write time measures calls into the configured writer, including header-only calls. First audio is measured immediately before the first successful nonempty sample write, not playback at an audio device. It is absent if no audio samples are written. Trace sink time covers serialization and writes; flush is reported separately. Logging uses a `tracing` subscriber for each destination, with a formatter preserving `ggtts-log/1`. Logger counters cover dispatched records, subscriber lookup and time in the subscriber, including formatting, writing and destination lock wait. Lock wait covers the cache and destination mutexes and overlaps sink time; it cannot separately identify contention in the standard library's stderr lock. Caller preparation and child logs are excluded. A dispatched-record count does not prove the destination accepted the write; an instrument run fails if its run log cannot be written.

These intervals overlap and must not be summed or blindly subtracted. GPU work may be asynchronous or fall back to the CPU; these measurements do not prove exclusive GPU compute time. A missing stage is `null`, not zero. In particular, the legacy single-text trace is not measured by the story trace-sink counter. A planted slow destination checks the sink timer, but lock-contention timing has not been validated with a controlled concurrent test.

## A read's log in the bindings, and logcat on Android

A render through the bindings (the C ABI, Kotlin and Python, through `ggtts-load`'s `render_document`) emits three kinds of `tracing` event, target `ggtts`, in `ggtts-log/1`'s fields (`component` `render`, `event`, `message`, `fields_json`):

- `start`: the resolved settings (the options record, with the scheduler `auto` ran and the stream unit), the backend, and the chunk plan as characters per chunk;
- `piece`: each streamed piece as it is handed to the caller, with its audio seconds and `at_s`, the engine seconds since the start;
- `end`: the outcome, pieces, audio seconds, `total_s` (engine seconds), `wall_s`, the RTF and the first piece's engine time. The outcome is `done`; `stopped` when the caller's callback returned false; `cancelled` when the read's cancel signal ended it; or `failed`.

**Engine time, not wall time.** `at_s`, `total_s` and the RTF leave out the time spent inside the caller's callback, which on a player is playback backpressure, so a read that waits on its player does not show an RTF near 1. That is the app's RTF panel's definition. `wall_s` is the wall time from the start to the end, callbacks included. A whole read or a boundary read hands over no pieces; its `end` takes the audio from the samples it returns, so its RTF is still the read's. The RTF is `null` when there is no audio.

Nothing is built unless a subscriber takes target `ggtts` at `info`: the settings record and the chunk plan are skipped when none does.

A binding writes them only to a subscriber its host installed. On Android the C ABI and Kotlin install one on the first load: `tracing-android`'s layer to logcat, tag `ggtts`, at the load document's `observe.log_level` (`info` unset), unless the host already set a global subscriber. The filter matches targets by prefix, so the engine crates' own module targets (`ggtts_core::...`, `ggtts_qwen3_tts::...`) reach logcat as well. A Rust host that wants its own subscriber installs it before the first load; a global subscriber can be set only once per process. So `adb logcat -s ggtts` shows each read, for example (the numbers are illustrative):

```
I ggtts   : read start: scheduler overlapped, stream unit chunk, backend ggml-cpu+litert-gpu-fp16, 6 chunks of [44, 45, 41, 45, 43, 12] characters
I ggtts   : piece 1: 7.65 s of audio, handed over after 15.82 s of engine time (7.65 s of audio so far)
I ggtts   : read done: 6 pieces, 46.37 s of audio in 41.20 s of engine time (RTF 0.888; 53.86 s wall), first piece at 15.82 s
```

The times start when the render starts, after the load, and are the binding's hand-over, not playback.

## One log level for every front end

`observe.log_level` is one setting, carried by every front end ([#865](https://github.com/dandelion-love/ggtts/issues/865)). It decides which of the engine's events (target `ggtts` and the `ggtts_*` crates' module paths) reach the front end's log. Unset, it is `info`. Each front end installs one subscriber, filtered by `ggtts_load::log::filter`, which reads the level on every event:

| Front end | Where the level is set | Where the events go |
| --- | --- | --- |
| `ggtts-render` | `--log-level` or `GGTTS_LOG_LEVEL` | stderr, beside its own records, in `--log-format` (text, or `ggtts-log/1` JSON lines) |
| C ABI, Kotlin | the load document's `observe.log_level` | logcat on Android, tag `ggtts`; elsewhere a subscriber the host installs, filtered with `ggtts_load::log::filter` |
| Python | the load document's `observe.log_level` | Python's `logging`, logger `ggtts`, through `pyo3-log` |

- **A read logs the same three events everywhere.** `ggtts-render` logs a read's `start`, `piece` and `end` as the bindings do (`ggtts_load::log::ReadLog`), so `--log-level info` shows the scheduler, the chunk plan and each streamed piece's timing on stderr. A whole read, with no `--stream`, logs only `start` and `end`.
- **The engine's notices are events too.** They are at target `ggtts`, with no `eprintln!` left in the engine crates (`scripts/check_eprintln.py`, run in CI):
  - the CPU variant ggml loaded (`cpu_variant`, info);
  - a thread count the CPUs allowed lowered (`threads_capped`, warn);
  - the ARM weight repack (`cpu_repack`, info).
- **The level belongs to the process, not to an engine.** `tracing` has one global subscriber per process, so the last load document that names a level sets it for every engine in the process. A render document cannot set it: the bindings refuse `observe.log_level` there, naming the load document.
- **`observe.log_format` is refused by the bindings.** The platform's log owns the format: logcat's lines, Python's `logging` formatters, or the host's subscriber. Only `ggtts-render` takes it.
- **Python's own levels still apply.** An event reaches a handler only when both `observe.log_level` and the `ggtts` logger's level let it through. For example, `logging.getLogger("ggtts").setLevel(logging.INFO)` with `logging.basicConfig()` shows each read. pyo3-log caches the logger objects, not their levels, so a level set later takes effect at the next event.
- **A host that already set a global subscriber keeps it.** The C ABI on Android, the Python module and `ggtts-render` each install theirs only when none is set. A Rust host filters its own with `ggtts_load::log::filter` to honour the level.

## Named boundaries

Every field below is in the `ggtts-timing/2` report, and every field but `components` was in `/1`. `/2` also carries `scheduler` (`{"name": "sequential", "identity": "exact"}` by default), which is not a time. All are host wall clocks (`std::time::Instant`, monotonic) read by `ggtts-render` itself. "Render start" is the instant after the engine has loaded and the model files have been hashed, before the trace file is opened and its header written, and before the first chunk is generated.

| Field | Starts | Ends | Includes | Excludes | Overlaps |
| --- | --- | --- | --- | --- | --- |
| `load_ms` | just before the engine loader runs | when the engine is ready | reading and preparing model files, backend initialisation | model download and cache verification, hashing given model files, argument and input checks | nothing; it ends before render start |
| `render_ms` | render start | after the last stream write and the codes flush | generation, decoding, judging, redraws, story joins and levelling, every stream write, and trace events emitted in that span | loading, artifact writing, instruments, the trace's final events and flush, the CLI's own log records | contains every `stages` and `stream.write_ns` interval and the trace sink time for events emitted up to the end of rendering. The trace's final `timing`/`end` events, the trace flush and the CLI's own log records come after it |
| `stages.generate_ns` | each generation call, summed over every draw of every chunk, kept or discarded | its return | the engine's token generation and any synchronous observer it calls, including trace emission | decoding | inside `render_ms`; overlaps `trace_sink.sink_ns` |
| `stages.decode_ns` | each decode call | its return | codes to PCM | edge trim, levelling | inside `render_ms` |
| `stages.judge_ns` | each judge call | its return | the redraw judge | | inside `render_ms`; `null` for a `--text` render, which has no judge |
| `stages.generated_frames_per_second` | | | codec frames generated divided by `generate_ns` | decode and handoff time | a rate, not an interval; `null` when generation time is zero |
| `components.talker_prefill_ns` | each talker prompt prefill, one per draw, summed over every draw | its return | the talker graph over the prompt, and its first logits and hidden row | sampling codebook 0, the code predictor | inside `stages.generate_ns`; measured by the engine at the talker's interface (`Talker`, `crates/ggtts-qwen3-tts/src/talker.rs`) |
| `components.talker_step_ns`, `talker_steps` | each `TalkerStep::step` call: one per spoken frame, after its code-predictor call, feeding that frame in for the next frame's logits (where the stop is sampled), so `talker_steps` equals `code_predictor_calls` except at the frame cap, one fewer | its return | one talker graph over the frame's codes | sampling, the code predictor, hooks and trace events | inside `stages.generate_ns`; a per-frame figure is the total over `talker_steps` |
| `components.code_predictor_ns`, `code_predictor_calls` | each `CodePredictor::predict` call (one per spoken frame) | its return | the predictor's prefill and its 14 steps, with their 15 draws from the shared stream | the talker | inside `stages.generate_ns`; a per-frame figure is the total over `code_predictor_calls` |
| `components.code_predictor_prefill_ns` | the default predictor's prefill graph | its first logits | the prefill over the hidden row and codebook 0 | the predictor's steps | inside `code_predictor_ns`, so the steps are the difference; `null` when a predictor in use does not report it |
| `stream.preparation_ns` | | | whole-read levelling before stream writes | the writes themselves | inside `render_ms` |
| `stream.write_ns` | each call into the configured stream writer | its return | container headers and PCM writes, including header-only and empty calls | playback by any device | inside `render_ms` |
| `stream.first_audio_ms` | render start | immediately before the first successful write that carries at least one sample | everything before that write | playback latency at an audio device | a point in time, not a cost; `null` when no sample was written |
| `trace_sink.sink_ns`, `flush_ns` | each trace event's serialisation, then the final flush | | serialisation and file writes | | mostly inside `render_ms`; `flush_ns` and the final events are after it; step events are also inside `generate_ns` |
| `logging.sink_ns`, `lock_wait_ns`, `records` | each record dispatched to a log subscriber | | subscriber lookup, formatting, writing and destination lock wait | caller preparation of the record, child-process logs | process-wide counters from start-up until the report is written: they include records before loading, between loading and render start, and after `render_ms`; `lock_wait_ns` overlaps `sink_ns` |
| `artifact_write_ns` | after `render_ms` ends | the output file is written | encoding and writing `--out` | | after the render; `null` when no file was written |
| `instrument_phase_ms` | after the artifact is written | the instrument runner returns | every instrument and its child processes | | after the render; `null` when no instrument ran |
| `audio_seconds`, `render_rtf` | | | generated audio duration at the output rate; `render_ms` divided by it | | a duration and a ratio, not wall time; `audio_seconds` is `null` when no sample rate is known (a render with no samples reports 0); `render_rtf` is `null` when the audio duration is zero |

`stream` is `null` when no `--stream` was given, and `trace_sink` is `null` without `--trace`. Every `components` field is present, and `null` where it was not measured: on an engine without that component (Kitten and fake have no talker or code predictor), or in a build with the timers compiled out. With `--trace`, each draw also writes one `timing` line per measured component (`ggtts-trace/3`), whose `ms` sums `calls` calls. Decoding is not split further: it is `stages.decode_ns`, measured at the decoder half.

A padded batch measures each talker or predictor graph pass once, in nanoseconds, with one call per pass. Divide a top-level elapsed time by its count for a per-pass mean. Older reports counted live rows even though they measured one elapsed interval per pass. The end-event log still uses per-frame figures. The predictor counts rows after EOS sampling. The talker counts rows that will use its output, after applying the frame cap. Rows can refill between passes, and the two graphs can have different live-row counts on the same iteration.

`components.batch_by_live_rows` groups batch passes by occupancy, starting at one live row. It lists at least the first four bins, including zero-count bins, and extends to the highest occupancy used. Each graph contributes its full elapsed time to one bin. Summing the bins gives the batch portion of each pass count and time. Scalar draws, such as a first chunk generated alone or a retry, contribute the remainder in the top-level totals. Prompt prefill is measured separately. The field is `null` when no timed batch ran and is absent in older reports.

Three different quantities appear here and are not interchangeable. **Audio duration** (`audio_seconds`) is how long the result plays. **Wall time** (`load_ms`, `render_ms` and the `_ns` fields) is how long the host took. **Throughput** (`generated_frames_per_second`) is codec frames per second of generation wall time; it is not tokens per second of model compute.

**Backend synchronisation.** On `--device cuda` a ggml graph call returns when ggml returns, and ggml may queue work or fall back to the CPU for some operations. These host clocks therefore measure when the host saw the work finish, not exclusive GPU kernel time, and the split between `generate_ns` and `decode_ns` can move work across the boundary when a backend completes it lazily. Compare CPU and GPU results only as separate tables.

**Logging off.** There is no level that turns logging off, by design: errors and incomplete required measurements must stay visible at every level. `--log-level error` is the quiet baseline. On a successful render it dispatches no records (`logging.records` is 0 and stderr is empty, checked by `json_logs_are_consistent_and_do_not_contaminate_audio_stdout` in `crates/ggtts-cli/tests/logging_cli.rs`), so it is the closest measurable state to logging off. The stage timers cannot be switched off; the probe compares levels against that baseline. The component timers can: the `ggtts-qwen3-tts` feature `untimed` compiles them out (their `Stopwatch` reads no clock), so a build with them and one without can be compared. The audio, codes and seeds are byte-identical either way.

## Timing versions: components as fields, and as the engine's list

The timing report has two current versions, and they differ only in how they write `components`.

| Version | `components` | Written |
| --- | --- | --- |
| `ggtts-timing/2` | An object with a field for each part of a talker with a code predictor (the table above), and `batch_by_live_rows` inside it. | By default, for an engine whose declared components it has a field for: Qwen3-TTS, and the engines that declare none (Kitten-TTS 2, the token test engine), which write every field `null`. |
| `ggtts-timing/3` | A list, one entry for each component the engine declares, in its order: `{"name", "ns", "calls"}`, with `null` for a time or a count that was not measured. The batch groups are beside it in `component_batches`, each with its own list. | By default, for an engine with other parts. On any engine with `--timing-version 3` (the option `observe.timing_version`). |

An engine declares its components by name (`Engine::component_names`). Qwen3-TTS declares `talker_prefill`,
`talker_step`, `code_predictor` and `code_predictor_prefill`, and reports the same values in both versions:
`talker_step` has `ns` = `talker_step_ns` and `calls` = `talker_steps`, `code_predictor` likewise, and the two
prefills have a time and `calls: null`, since `/2` has no count for them. An engine that times no part of its
generation writes an empty list in `/3`. `--timing-version 2` on an engine whose components `/2` has no field for
is refused before the render, naming them.

Both versions also carry `units`: what the engine's generator hands its decoder, and the unit of every frame count
in the report.

| `units` field | Meaning |
| --- | --- |
| `kind` | `codes` (codec tokens) or `latents` (continuous latent frames) |
| `width` | values per frame: codebooks, or the latent dimension |
| `frames_per_step` | frames one generation step makes |
| `frame_s` | seconds of audio one frame is: `frames_generated` times this is the audio generated |
| `step_audio_s` | seconds of audio one generation step makes |
| `sample_rate` | the rate of the audio the decoder returns |

The trace header carries the same `units`, and its component `timing` lines use the same component names.

### Readers, and the version each reads

`/2` stays the default for Qwen3-TTS until every reader below reads `/3`. A reader that does not read `components`
reads fields the two versions share, so either version serves it.

| Reader | Reads | Version |
| --- | --- | --- |
| `scripts/android_on_device/frame-profile-analyze.py` | `components` fields, `stages` | `/2` |
| `scripts/logging_overhead_probe.py` | `components` fields by name, `render_ms`, `stages`, `logging` | `/2` and `/1` |
| `scripts/compare_stop_overhead.py` | `render_ms`, `stages`, `trace_sink` | either (no `components`) |
| `scripts/android_on_device/frame-profile.sh`, `armfeat-measure.sh`, `head-measure.sh`, `tq1-measure.sh`, `threads.sh`, `threads_rev.sh`, `dist.sh`, `parity.sh`, `run-budget.sh` | write a report and read `render_ms`, `load_ms`, `audio_seconds` or `stages` | either (no `components`) |
| The committed reports under `docs/android/data/` | recorded as written | `/2`, and `/1` for the oldest |
| The release gate (`scripts/rc_gate.sh`) | no timing report | none |
| The Flutter app's benchmark and read chart | `ggtts-read-timing/1`, a different record ([app-benchmark.md](app-benchmark.md)) | none |

## Measuring the overhead

For a repeatable comparison, run `scripts/logging_overhead_probe.py --help`. It warms up, rotates the order of logging and trace settings, records individual timings and ranges, and checks output identity. Supply a fresh scratch directory outside the checkout: it will contain generated audio and potentially text-bearing traces. Compare runs on an otherwise idle machine with the same input, models, seed, thread count and backend, and report the distribution and any fallback or synchronization limits. The probe itself requests timing instrumentation in every mode; it does not measure an entirely uninstrumented build. Its summary gives, per mode, the median, range and every sample of render time, process time, load time, first audio, stream-write time, log records, log-sink time and trace-sink time. A value a run's report left out is never counted as zero: the statistics use the runs that have it, `missing` counts the runs that do not, and a value no run has is `null`.

For example, replace the paths with local assets and choose `cpu` or `cuda`:

```sh
python3 scripts/logging_overhead_probe.py --render /path/to/ggtts-render \
  --engine qwen3-tts --device cpu --threads 4 --story /path/to/story.txt \
  --model /path/to/talker.gguf --codec /path/to/codec.gguf \
  --work /tmp/ggtts-probe-cpu --repeats 3
```

## Current CPU comparison

Measured on 2026-12-05 on the branch that gave every front end one log level (ggtts `7755fa8`, over `rc` `770b6f4`), built with `cargo build --locked --release -p ggtts-cli --features bindgen` against ggml `af97976`. The host was an i9-12900K on Windows 11, natively rather than under WSL, **idle** (about 5% CPU and 0% GPU before the runs), with four render threads, `--device cpu`, and the Qwen3-TTS engine with exact parity. The probe ran a warmup, then three repeats of each mode in rotated order, on one synthetic three-line story (140 generated frames, 10.02 s of audio). The default level is `info`. Input SHA-256: executable `b4c71d1c609d8238e5900865efb0bf2bdf7d31959b7382c0a64588d3e4a4d114`, story `f4c400eea2a6b31ac07712788268103ae775560db5c28754ed0a8180b8f14aba`, model (q8_0 talker) `4eb27e5a3434d15ca818814b8e4f0f1941716654afb8543866732b62f9227041`, codec `7771c653aea5d26cdbf461cf00279b78e6c97af5f313da3a8cb3d2b61b837824`.

| Setting | `render_ms` | Difference | Log records | `logging.sink_ns` median | `trace_sink.sink_ns` median | `stream.write_ns` median |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| error, no trace | 13,867 (13,139–14,056) | baseline | 0 | 0 ms | not traced | 10.1 ms |
| info, no trace (the default) | 13,286 (13,252–14,467) | −581 ms (−4.2%) | 6 | 0.19 ms | not traced | 0.83 ms |
| debug, no trace | 13,138 (12,915–13,270) | −729 ms (−5.3%) | 6 | 0.17 ms | not traced | 9.87 ms |
| info, trace 1 | 13,100 (13,035–13,206) | −767 ms (−5.5%) | 7 | 0.19 ms | 17.8 ms | 1.04 ms |
| info, trace 2 | 13,710 (13,136–13,973) | −157 ms (−1.1%) | 7 | 0.18 ms | 18.5 ms | 1.15 ms |

**What this shows.** Logging at the default level costs nothing measurable in a render. Every mode's median lies inside or beside the baseline's own 0.9 s range, and the logged modes came out faster, not slower, so the differences are run-to-run spread. The directly timed costs are small: the log subscriber spent under 0.2 ms per render (0.0015% of render time) and the trace sink under 27 ms at level 2 (0.2%). Stream writes varied from 0.7 to 10.6 ms across modes, independently of the log level.

**The read events.** A story render goes through the story pipeline and does not emit the read's `start`, `piece` and `end` events, so the probe above does not include them. They were timed separately on a text render (`--text`, one line, `--seed 7`, 6.64 s of audio, same binary, models and threads), after a warmup, three runs per level alternating `error` and `info`. At `error`: `render_ms` median 8,845 (8,824–9,817), no records. At `info`: median 8,870 (8,809–8,948), with six records on stderr, including the read's `start` and `end`. Without `--stream` the read hands over no pieces, so no `piece` events were logged. The difference is +25 ms (+0.3%), inside `error`'s own range. All six runs wrote the same FLAC.

**Identity.** All 15 probe runs produced the same audio (`64b5a4617cfee8605d7eb25560ba024a1b8e39a95a75a70d40f6023ee44da0b6`) and 140 frames, and the traced runs had identical codebook-0 tokens.

**Limits.** One story, one line, one host and three repeats each: enough to bound the sink costs and to show no effect larger than run-to-run spread (about 7% here), not to resolve a smaller one. Windows native, not the WSL build of 2026-11-29, so the two tables' absolute times are not comparable. Per-run samples are in the probe's `summary.json`, kept out of the repository because it sits beside generated audio. **The phone is not measured yet**, and neither is CUDA (#605).

## Earlier CPU comparison, on a loaded host

Measured on 2026-11-29 on ggtts `769f6c4` (the `rc` head), built CPU-only with `cargo build --locked --release -p ggtts-cli --features ggml` against ggml `af97976`. The host was an i9-12900K under WSL, with four render threads, `--device cpu`, and the Qwen3-TTS engine with exact parity. The probe ran a warmup, then three repeats of each mode in rotated order, on one short synthetic three-line story (190 generated frames, 14.78 s of audio). **The host was not idle:** another job was using the machine throughout, so whole-render times carry that load. The GPU was busy with that job and was not used; CUDA was not measured (see below).

The command was the CPU example above with `--repeats 3`, using the qwen talker q8_0 model and the 12 Hz tokenizer from the default model cache. Input SHA-256: executable `e4ea21f1ce385e1292a12fcef51abb37ea8763e669941bf01ceb5deb1b8a7a5d`, story `98cd2a2a677ee294537680fa6f727090f1f9e61520ccba94e02fdbcef524664a`, model `4eb27e5a3434d15ca818814b8e4f0f1941716654afb8543866732b62f9227041`, codec `7771c653aea5d26cdbf461cf00279b78e6c97af5f313da3a8cb3d2b61b837824`.

Whole render, median (minimum–maximum) of three runs, and the median's difference from `error, no trace`:

| Setting | `render_ms` | Difference | Log records | `logging.sink_ns` median | `trace_sink.sink_ns` median | `stream.write_ns` median |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| error, no trace | 39,693 (37,252–49,441) | baseline | 0 | 0 ms | not traced | 3.26 ms |
| info, no trace | 39,594 (37,176–47,379) | −99 ms (−0.25%) | 6 | 0.37 ms | not traced | 3.38 ms |
| debug, no trace | 45,802 (36,942–50,347) | +6,109 ms (+15.4%) | 6 | 0.38 ms | not traced | 3.30 ms |
| info, trace 1 | 44,228 (40,079–49,404) | +4,535 ms (+11.4%) | 7 | 0.40 ms | 16.9 ms | 2.80 ms |
| info, trace 2 | 48,676 (41,496–49,400) | +8,983 ms (+22.6%) | 7 | 0.41 ms | 18.3 ms | 2.91 ms |

**What this shows.** The whole-render differences are not logging cost. Every mode's range overlaps the baseline's, and the baseline alone spread by 12 s (33%) across its three runs, because of the other job. The directly timed costs are small. The log subscriber spent at most 0.43 ms per render, about 0.001% of render time. The trace sink spent at most 26 ms at level 2, under 0.07%. The stream writes took 2.6–4.1 ms. On this path every log record falls outside `render_ms` (inside process time), and the trace cost falls mostly inside it (see the table of boundaries). Together they bound what logging and tracing add to a render's wall time. `debug` dispatched the same six records as `info` here, because the CPU Qwen path emits no debug-only records.

**Identity.** All 15 measured runs produced the same FLAC (`b4986cb07146da257a5688a2e3eb7e17ed35421bca617b0829c771e768144321`) and 190 generated frames. The six traced runs had identical codebook-0 tokens and draw seeds.

**Limits.** One story, one host, three repeats, and a loaded machine: enough to bound the sink costs, not to resolve a whole-render difference smaller than about 15%. `error` is the quiet baseline, not logging off (see above). Timing instrumentation was on in every mode. Per-run samples are in the probe's `summary.json`, which stays in the scratch directory because it sits beside generated audio and traces.

**CUDA was not measured.** The GPU was busy with another job, and a comparison on a shared card would measure that job. The CUDA figures in the historical table below predate the `tracing` logger. A current-build CUDA comparison is #605.

## Historical comparison, before the `tracing` logger

These measurements predate the move to `tracing` and do not measure the current implementation.

On an i9-12900K with four threads and an RTX 3080 Ti, the probe rendered one synthetic Qwen story three times per setting after a warmup. Times below are median render milliseconds (minimum–maximum). CPU and CUDA used separately built executables linked against existing ggml libraries. The recorded binaries predate the subsequent startup-error formatting change; their hashes are given below. All settings on each backend produced identical FLAC hashes and frame counts; traced modes also had identical emitted codebook-0 tokens and draw seeds.

| Setting | CPU ms | CUDA-requested ms |
| --- | ---: | ---: |
| error, no trace | 10,965 (10,945–11,215) | 4,570 (4,540–4,578) |
| info, no trace | 10,902 (10,776–11,049) | 4,507 (4,299–4,548) |
| debug, no trace | 10,908 (10,750–11,026) | 4,551 (4,520–4,562) |
| info, trace 1 | 10,854 (10,761–11,115) | 4,610 (4,597–4,721) |
| info, trace 2 | 10,738 (10,727–11,169) | 4,525 (4,419–4,557) |

For example, trace 1 on CUDA had a 40 ms (+0.88%) median difference from the error-level baseline. Three runs on one input are insufficient to establish a general overhead; the variations and backend caveats above apply. In the CPU info/no-trace runs, median stream-write and logger-sink times were 0.454 ms and 0.122 ms; on CUDA they were 0.386 ms and 0.170 ms. These costs are included in or overlap other intervals. Error-level is the quiet baseline, not a switch that suppresses errors.

The story SHA-256 was `90e57e18382c982034cf5da44230689c89634576cb2daef2fb1d54b7679e5e3a`; model and codec hashes were `33502b2035f97d7f458248d91e965a6800026549d382c5e8e300176027c70b67` and `7771c653aea5d26cdbf461cf00279b78e6c97af5f313da3a8cb3d2b61b837824`. CPU and CUDA executable hashes were `ebd7b68fba8ba1ad01c937d71eb82e1f9e9d46b5124dcb9c88759e13411176b3` and `f3cb0a5a36b36e08e49a3f11a70a229660f3badd1a6bf495287a29f3727cd3e9`. The probe's summary retains every individual sample and input hash in its scratch directory; no model, voice, story, audio or trace is included here.

The same CUDA-requested comparison with Kitten produced median (minimum–maximum) render times of 2,893 (2,836–2,914) ms at error/no trace, 2,908 (2,874–2,992) ms at info/no trace, 2,903 (2,862–2,941) ms at debug/no trace, 2,875 (2,861–2,883) ms at info/trace 1, and 2,929 (2,831–2,938) ms at info/trace 2. Audio hashes and generated frame counts matched across modes. This engine did not emit per-step token events, so the comparison does not claim token identity. Its model, codec and voice SHA-256 hashes were `263b8e69682a4b312fed4144aa29d9d3a49bb466f61381f5e73d61ac7707a431`, `54ad2c36c0b322788a55f79dcd0207e3d9114bb6370b6e3f2800ac9b8e362321`, and `42a961894afcb667c1787e338a2097521f315e82934ede7a7fa3ed6c13aaa46d` respectively.
