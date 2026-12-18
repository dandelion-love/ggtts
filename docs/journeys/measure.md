# Measure an existing recording

Start with an existing FLAC. Choose an [instrument and its arguments](../../instruments/README.md) and a fresh report directory. Use `--audio-state raw` or `trimmed` when known, or leave the default `unknown`. Pass a matching event log with `--events` if the selected instrument needs it.

```sh
ggtts-measure --audio recording.flac --audio-state trimmed --report check --instrument asr-sensevoice,arg.model_dir=MODEL,arg.reference_file=REF --require asr-sensevoice
ggtts-report-export check/report.json share.json
```

Replace `MODEL` and `REF` with the instrument inputs. The report directory holds staged inputs, instrument envelopes and the merged `report.json`. Inspect `run.log` and the instrument envelope if a required check fails. Status 3 signals incomplete measurement. Resolve the instrument error and retry against the original recording in a new report directory.

Use the same audio bytes, audio state and instrument configuration when comparing with `ggtts-render` reports. This is an audio diagnostics workflow. To share results, use the separate report exporter and review the resulting JSON before publishing it. [Instrument configuration and report format](../../instruments/README.md)

<!-- journey:start -->

## Journey through Measure an existing recording

```mermaid
flowchart TD
  step_audio["Start with existing audio"]
  step_instrument["Select an instrument"]
  step_report["Read the report"]
  step_failed["Inspect an incomplete result"]
  step_preserve["Keep the source for retry"]
  step_export["Export a shareable copy"]
  step_audio -->|Choose checks and audio state| step_instrument
  step_instrument -->|Complete| step_report
  step_instrument -->|Required check failed| step_failed
  step_failed -->|Retain original input| step_preserve
  step_preserve -->|Fix check and use a new report directory| step_instrument
  step_report -->|Share filtered report| step_export
```

Evidence links identify sources and checks. A dash means no standalone preview or capture. See the limits in each row.

| Step | Widgetbook | Acceptance example | Evidence | Capture |
| --- | --- | --- | --- | --- |
| Start with existing audio | — | [Start with existing audio](measure.feature#L4) | [Rust](../../crates/ggtts-cli/tests/measure_cli.rs#L388) — Uses a FLAC from the fake engine. | — |
| Select an instrument | — | [Select an instrument](measure.feature#L10) | [Rust](../../crates/ggtts-cli/tests/measure_cli.rs#L224) — Small Python fixture. Provenance records the supplied audio state. | — |
| Read the report | — | [Read the report](measure.feature#L16) | [Rust](../../crates/ggtts-cli/tests/measure_cli.rs#L416) — Compares one synthetic instrument on the same FLAC and checks provenance and input hashes. Instrument coverage is limited to this fixture. | — |
| Inspect an incomplete result | — | [Inspect an incomplete result](measure.feature#L22) | [Rust](../../crates/ggtts-cli/tests/measure_cli.rs#L310) — Planted required failure checks exit status and completeness. Source-byte preservation is checked separately in the next row. | — |
| Keep the source for retry | — | [Keep the source for retry](measure.feature#L28) | [Rust](../../crates/ggtts-cli/tests/measure_cli.rs#L353) — Tampering fixture is optional. The runner detects a write to its staged copy and restores it. | — |
| Export a shareable copy | — | [Export a shareable copy](measure.feature#L34) | [Rust](../../crates/ggtts-instruments/tests/report_export.rs#L8) — Synthetic report. Checks removal of planted strings and preservation of the original report. | — |

[Journey source](measure.json) · [How to update](README.md)

<!-- journey:end -->
