# Inspect a benchmark read

Prepare the model. **Optimize for this device** in the voice card configures a device profile. **Model details** there shows the profile and the decoder in use. A benchmark profile separately defines the passages and order. Open **Settings → Benchmark current model**, at the end of the page, and choose a fixed passage with three or ten measured repetitions, or the [live-read profile](../../apps/flutter/assets/benchmark/live-read-1.json) for varied passages. [Benchmark instructions](../app-benchmark.md) explain warm-up and comparable settings.

Open **Previous reports**. For a live report, check the device, build and text source before selecting a passage ID and attempt. Inspect the timing chart and table to relate a piece to its source span. Missing spans cannot locate a character. This is piece-level timing. It does not establish character alignment or pronunciation.

Compare the [Fold5](../../benchmarks/releases/v1.0.12/benchmark-fold5.json) and [Tab S9](../../benchmarks/releases/v1.0.12/benchmark-tabs9.json) records with their [capture history and field definitions](../../benchmarks/releases/v1.0.12/README.md). Each has 24 scored passages. RTF divides render time by delivered audio duration. First renderer piece and first software handoff use different clocks. A delivery gap is estimated from supplied audio. Acoustic onset and hardware playback timing remain unknown without separate measurements. Leave missing device and thermal fields unknown.

<!-- journey:start -->

## Journey through Inspect a benchmark read

```mermaid
flowchart TD
  step_optimize["Optimize for the device"]
  step_failure["Handle configuration errors"]
  step_choose["Open Benchmark current model"]
  step_fixed["Compare fixed runs"]
  step_live["Run the live profile"]
  step_open["Check report identity"]
  step_select["Select passage and attempt"]
  step_inspect["Inspect piece timing"]
  step_mismatch["Reject stale timing"]
  step_unknown["Explain missing trace"]
  step_optimize -->|Setup failed| step_failure
  step_failure -->|Retry| step_optimize
  step_optimize -->|Ready| step_choose
  step_choose -->|Fixed passage| step_fixed
  step_choose -->|Live profile| step_live
  step_live -->|Previous reports| step_open
  step_open -->|Matching source| step_select
  step_open -->|Wrong source| step_choose
  step_select -->|Valid trace| step_inspect
  step_select -->|Conflict| step_mismatch
  step_mismatch -->|Choose another report| step_open
  step_select -->|No trace| step_unknown
  step_unknown -->|Choose another row| step_select
```

Evidence links identify sources and checks. A dash means no standalone preview or capture. See the limits in each row.

| Step | Widgetbook | Acceptance example | Evidence | Capture |
| --- | --- | --- | --- | --- |
| Optimize for the device | — | [Optimize for the device](diagnostics.feature#L4) | [Flutter](../../apps/flutter/test/device_profile_ui_test.dart#L93) | — |
| Handle configuration errors | — | [Handle configuration errors](diagnostics.feature#L10) | [Flutter](../../apps/flutter/test/device_profile_ui_test.dart#L119) | — |
| Open Benchmark current model | — | [Open Benchmark current model](diagnostics.feature#L16) | [Flutter](../../apps/flutter/test/benchmark_test.dart#L97) | [Emulator](walk-settings-tools.png) [origin](../../apps/flutter/tool/happy_path.py) |
| Compare fixed runs | — | [Compare fixed runs](diagnostics.feature#L22) | [Flutter](../../apps/flutter/test/benchmark_test.dart#L54) | — |
| Run the live profile | — | [Run the live profile](diagnostics.feature#L28) | [Flutter](../../apps/flutter/test/live_benchmark_test.dart#L44) — Fixture order only. See the linked device reports for measurements. | — |
| Check report identity | — | [Check report identity](diagnostics.feature#L34) | [Flutter](../../apps/flutter/test/live_benchmark_test.dart#L85) | — |
| Select passage and attempt | — | [Select passage and attempt](diagnostics.feature#L40) | [Flutter](../../apps/flutter/test/live_benchmark_view_test.dart#L9) | — |
| Inspect piece timing | — | [Inspect piece timing](diagnostics.feature#L46) | [Flutter](../../apps/flutter/test/read_timing_view_test.dart#L196) | — |
| Reject stale timing | — | [Reject stale timing](diagnostics.feature#L52) | [Flutter](../../apps/flutter/test/live_benchmark_test.dart#L157) | — |
| Explain missing trace | — | [Explain missing trace](diagnostics.feature#L58) | [Flutter](../../apps/flutter/test/live_benchmark_test.dart#L175) | — |

[Journey source](diagnostics.json) · [How to update](README.md)

<!-- journey:end -->
