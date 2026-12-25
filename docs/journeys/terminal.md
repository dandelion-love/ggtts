# Terminal rendering

Use `ggtts-render` from the [release archive](https://github.com/dandelion-love/ggtts/releases). Run `ggtts-render --models` to see the release names your binary knows, the licence and the cache state. Omit the model to use the default Qwen3-TTS release, or select one by name. To use private local files, pass `--model ./talker.gguf --codec ./codec.gguf`. Kitten also takes a prepared `--voice` JSON. [Kitten preparation](../../crates/ggtts-kitten/README.md#convert-prepare-render)

```sh
ggtts-render --model hk-cantonese-1.7b --text "你好。" --out hello.flac --timing-report timing.json
ggtts-render --model hk-cantonese-1.7b --story story.txt --stream listening.wav --out story.flac
```

Set `--offline` to disable downloads and `GGTTS_CACHE_DIR` to select a cache. If resolution fails, use the diagnostics to identify missing files. Populate the cache while online or supply local paths, then rerun. Use a fresh report path for each timing report.

For live playback use `--stream -` to send WAV to stdout. Omit `--out` for stream-only delivery. Use `--stream-format s16le` for raw PCM framing and `--stream-raw` to bypass leveling. The default levelled stream sets its gain from the opening audio. Choose either raw mode or a leveling window. A render that stops after streaming begins can have already delivered audio. Check the exit result before treating the destination as complete. [Stream contract](../../crates/ggtts-cli/src/bin/ggtts-render.rs)

Pair model-file provenance from `--timing-report` with `--seed` for text or `--seed-salt` for a story. Use `--trace` to keep chunk decisions for replay. For supported Qwen models see [steering](../steering.md). For story redraws see [judge options and refusal checks](../../crates/ggtts-cli/tests/judge_cli.rs).

<!-- journey:start -->

## Journey through Terminal rendering

```mermaid
flowchart TD
  step_catalog["List published models"]
  step_select["Choose model files"]
  step_offline["Recover from missing model files"]
  step_flac["Save a FLAC"]
  step_stream["Stream audio as it renders"]
  step_flags["Correct conflicting stream options"]
  step_input["Correct empty or punctuation-only input"]
  step_provenance["Record the model files"]
  step_judge["Check and redraw story chunks"]
  step_catalog -->|Pick name or path| step_select
  step_select -->|Missing offline| step_offline
  step_offline -->|Populate cache or correct paths| step_select
  step_select -->|Write recording| step_flac
  step_select -->|Stream| step_stream
  step_select -->|Input rejected| step_input
  step_input -->|Fix text and retry| step_select
  step_select -->|Output options rejected| step_flags
  step_flags -->|Choose one mode and retry| step_select
  step_flac -->|Keep timing report| step_provenance
  step_stream -->|Keep timing report| step_provenance
  step_select -->|Enable judge for a story| step_judge
  step_judge -->|Save the accepted read| step_flac
```

Evidence links identify sources and checks. A dash means no standalone preview or capture. See the limits in each row.

| Step | Widgetbook | Acceptance example | Evidence | Capture |
| --- | --- | --- | --- | --- |
| List published models | — | [List published models](terminal.feature#L4) | [Rust](../../crates/ggtts-cli/tests/default_models_cli.rs#L138) — Catalog listing with an empty cache. | — |
| Choose model files | — | [Choose model files](terminal.feature#L10) | [Source](../bindings/README.md#L27) — Shared model selection documentation. | — |
| Recover from missing model files | — | [Recover from missing model files](terminal.feature#L16) | [Rust](../../crates/ggtts-cli/tests/default_models_cli.rs#L169) — An offline refusal preserves the destination FLAC. Missing file diagnostics require a ggml build. Later engine initialization failures are outside this check. | — |
| Save a FLAC | — | [Save a FLAC](terminal.feature#L23) | [Rust](../../crates/ggtts-cli/tests/measure_cli.rs#L267) — Fake engine. Checks documented audio state for both inputs. | — |
| Stream audio as it renders | — | [Stream audio as it renders](terminal.feature#L29) | [Rust](../../crates/ggtts-cli/tests/stream_cli.rs#L90) — Fake engine. WAV stdout plus a separate FLAC. | — |
| Correct conflicting stream options | — | [Correct conflicting stream options](terminal.feature#L35) | [Rust](../../crates/ggtts-cli/tests/stream_cli.rs#L449) — Story input reaches the conflicting flags check. Existing stream bytes are preserved. | — |
| Correct empty or punctuation-only input | — | [Correct empty or punctuation-only input](terminal.feature#L41) | [Rust](../../crates/ggtts-cli/tests/stream_cli.rs#L346) — The fixture has a missing model, but input validation fails first. | — |
| Record the model files | — | [Record the model files](terminal.feature#L47) | [Rust](../../crates/ggtts-cli/tests/default_models_cli.rs#L241) — Fake engine fixtures. Checks report structure and file identity, rather than repeatability across platforms. | — |
| Check and redraw story chunks | — | [Check and redraw story chunks](terminal.feature#L53) | [Rust](../../crates/ggtts-cli/tests/judge_cli.rs#L57) — Planted result from a fake judge worker. | — |

[Journey source](terminal.json) · [How to update](README.md)

<!-- journey:end -->
