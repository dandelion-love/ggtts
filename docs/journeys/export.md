# Export an audiobook

Choose **Export audiobook** in the reader, then choose an EPUB. M4B includes chapter markers. FLAC creates one lossless audio file. The export uses the selected voice and seed, including a narrator already kept for that book. It is read in the model’s own language: if you chose another [reading language](reader.md), the reader says that such an export is not available yet and does not start one.

### Android

Pick the format and grant access to a destination folder. A notification shows progress while the app works in the background. Leave space on the device for the book, rendered chapters and finished file. The app copies the finished audiobook to your chosen folder.

If you stop the export or reach Android’s background limit, choose **Continue export** in the reader. Keep the same model, voice and settings to reuse completed chapters. The app keeps unfinished work in private storage, so clearing app data loses it.

### Windows

Choose a new filename ending in **.flac** or **.m4b**. The destination filesystem needs hard-link support and permission to create the output and its adjacent work directory. Choose **Stop export** to cancel. To resume, export again to the same path with the same book, voice, model and render settings. If the final file already exists, choose a new path.

[Render a single passage](reader.md) · [Book export and resume rules](../book.md)

<!-- journey:start -->

## Journey through Export an audiobook

```mermaid
flowchart TD
  step_choose["Choose the book and destination"]
  step_android["Choose a format and folder on Android"]
  step_continue["Continue an interrupted Android export"]
  step_publish["Publish FLAC or chaptered M4B"]
  step_stop["Stop and resume"]
  step_changed["Reject incompatible resume data"]
  step_protected["Protect the destination"]
  step_choose -->|Android| step_android
  step_android -->|Finish in background| step_publish
  step_android -->|Stop or reach background limit| step_continue
  step_continue -->|Finish| step_publish
  step_choose -->|Windows| step_publish
  step_choose -->|Stop in progress| step_stop
  step_stop -->|Resume with matching input| step_publish
  step_stop -->|Changed model| step_changed
  step_changed -->|Render again| step_publish
  step_choose -->|Destination already exists| step_protected
  step_protected -->|Choose a new file| step_choose
```

Evidence links identify sources and checks. A dash means no standalone preview or capture. See the limits in each row.

| Step | Widgetbook | Acceptance example | Evidence | Capture |
| --- | --- | --- | --- | --- |
| Choose the book and destination | — | [Choose the book and destination](export.feature#L4) | [Source](../book.md#L11) — Windows file chooser. Integration flows supply paths. | — |
| Choose a format and folder on Android | — | [Choose a format and folder on Android](export.feature#L10) | [Source](../../apps/flutter/lib/main.dart#L5037) — Reader flow only. A device provider must grant folder access. | — |
| Continue an interrupted Android export | — | [Continue an interrupted Android export](export.feature#L16) | [Source](../../apps/flutter/lib/main.dart#L5070) — Source entry point. Background limits and notification delivery depend on the device. | — |
| Publish FLAC or chaptered M4B | — | [Publish FLAC or chaptered M4B](export.feature#L22) | [Source](../../apps/flutter/integration_test/app_flows_test.dart#L2479) — Opt-in fixture checks a nonempty file. It does not verify M4B chapter metadata. | — |
| Stop and resume | — | [Stop and resume](export.feature#L28) | [Source](../../apps/flutter/integration_test/app_flows_test.dart#L2499) — Opt-in integration uses injected input and output paths. The fixture detects a completed FLAC chunk before stopping. | — |
| Reject incompatible resume data | — | [Reject incompatible resume data](export.feature#L34) | [Rust](../../crates/ggtts-book/tests/engine.rs#L125) — Native fixture checks model identity with a fake engine. | — |
| Protect the destination | — | [Protect the destination](export.feature#L40) | [Rust](../../crates/ggtts-book/tests/export.rs#L426) — Native no-clobber check. OS-protected or read-only folder handling was not directly observed. | — |

[Journey source](export.json) · [How to update](README.md)

<!-- journey:end -->
