# Export an audiobook

In Windows Reader, open an EPUB and choose **Export audiobook**. Choose a new destination ending in **.flac** for FLAC or **.m4b** for an audiobook with chapter markers. The destination filesystem needs hard-link support and must allow the app to create the output and its adjacent work directory.

Choose **Stop export** to cancel. Finished work stays in the work directory and the app does not publish a completed file for an interrupted render. To resume, choose **Export audiobook** again with the same destination and matching book, voice/model and render settings. Incompatible saved chunks are not reused. If the destination already exists, select a new path to protect that file.

Use Windows for this workflow. Android has no book export control. [Render a single passage](reader.md) · [Book export and resume rules](../book.md)

<!-- journey:start -->

## Journey through Export an audiobook

```mermaid
flowchart TD
  step_choose["Choose the book and destination"]
  step_publish["Publish FLAC or chaptered M4B"]
  step_stop["Stop and resume"]
  step_changed["Reject incompatible resume data"]
  step_protected["Protect the destination"]
  step_choose -->|Export| step_publish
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
| Choose the book and destination | — | [Choose the book and destination](export.feature#L4) | [Source](../book.md#L7) — Documented chooser. Integration flows supply paths. | — |
| Publish FLAC or chaptered M4B | — | [Publish FLAC or chaptered M4B](export.feature#L10) | [Source](../../apps/flutter/integration_test/app_flows_test.dart#L1781) — Opt-in fixture checks a nonempty file. It does not verify M4B chapter metadata. | — |
| Stop and resume | — | [Stop and resume](export.feature#L16) | [Source](../../apps/flutter/integration_test/app_flows_test.dart#L1801) — Opt-in integration uses injected input and output paths. The fixture detects a completed FLAC chunk before stopping. | — |
| Reject incompatible resume data | — | [Reject incompatible resume data](export.feature#L22) | [Rust](../../crates/ggtts-book/tests/engine.rs#L125) — Native fixture checks model identity with a fake engine. | — |
| Protect the destination | — | [Protect the destination](export.feature#L28) | [Rust](../../crates/ggtts-book/tests/export.rs#L426) — Native no-clobber check. OS-protected or read-only folder handling was not directly observed. | — |

[Journey source](export.json) · [How to update](README.md)

<!-- journey:end -->
