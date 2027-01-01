# Paste or share text

In [Reader](reader.md), paste the passage you want to read. With a book open, choose **Close book** first. **Undo** brings that book and its selected chapter back.

On Android, use another app’s **Share** menu and choose ggtts. Review the queued text in the app, then choose **Use shared text** to bring the passage into Reader or **Discard shared text** to keep your current draft or book. This works when opening the app from a share or when it is already running. While preparation or playback controls are busy, wait for them to become available before accepting the share. A share hands over text for review. Choose **Speak** yourself when ready. Clients invoking Android’s text-to-speech API follow a separate route. [Android system speech](system.md)

<!-- journey:start -->

## Journey through Paste or share text

```mermaid
flowchart TD
  step_paste["Paste into Reader"]
  step_undo["Undo a pasted replacement"]
  step_preview["Review cold and warm shares"]
  step_busy["Wait without overwriting"]
  step_discard["Discard a share"]
  step_use["Use the passage in Reader"]
  step_paste -->|Restore book| step_undo
  step_paste -->|Receive Android share| step_preview
  step_undo -->|Receive Android share| step_preview
  step_preview -->|Reader busy| step_busy
  step_busy -->|Reader ready| step_preview
  step_preview -->|Discard| step_discard
  step_preview -->|Use| step_use
  step_discard -->|Next share| step_preview
  step_use -->|Next share| step_preview
```

Evidence links identify sources and checks. A dash means no standalone preview or capture. See the limits in each row.

| Step | Widgetbook | Acceptance example | Evidence | Capture |
| --- | --- | --- | --- | --- |
| Paste into Reader | — | [Paste into Reader](text.feature#L4) | [Source](../flutter-reader-design.md#L65) — Design and linked widget coverage describe the book replacement. | — |
| Undo a pasted replacement | — | [Undo a pasted replacement](text.feature#L10) | [Flutter](../../apps/flutter/test/shared_book_label_test.dart#L97) — Composite widget check covering share decisions and paste Undo. | — |
| Review cold and warm shares | — | [Review cold and warm shares](text.feature#L16) | [Flutter](../../apps/flutter/test/shared_text_test.dart#L160) — Injected Android share path, without the OS share sheet. | — |
| Wait without overwriting | — | [Wait without overwriting](text.feature#L22) | [Flutter](../../apps/flutter/test/shared_text_test.dart#L200) — Widget checks preparation and the draft. Combined busy-book preservation on a real device remains unobserved. | — |
| Discard a share | — | [Discard a share](text.feature#L28) | [Flutter](../../apps/flutter/test/shared_book_label_test.dart#L97) — Injected book and share. | — |
| Use the passage in Reader | — | [Use the passage in Reader](text.feature#L34) | [Flutter](../../apps/flutter/test/shared_text_test.dart#L160) — Injected share and Flutter reader, without acoustic observation. | — |

[Journey source](text.json) · [How to update](README.md)

<!-- journey:end -->
