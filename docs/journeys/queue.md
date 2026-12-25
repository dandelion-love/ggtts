# Saved reads and queue

In the native demo, select a voice and enter the text. Tap **Render for later** to queue a silent FLAC render. The queue processes one item at a time and waits for a live read to release the engine. If the process is cut off, reopen the app to resume the waiting item. A failed entry shows its reason, saves nothing and lets the next entry proceed.

Open **Saved reads** from the overflow menu. Use **Play**, **Share** or **Delete** for recordings in `Music/ggtts/`. If recordings predate a reinstall, grant access to that folder from the list when prompted.

For a verified private read with completed playback evidence, open **Feedback** from the private reads list, review the audio and save the matching result in the offline WebView. Then choose **Export audio and feedback** and pick a writable folder. **Open exported feedback** is available for a verified matching export. Music exports and legacy recordings remain playable. Feedback requires exact audio, saved completion and matching annotation evidence. Missing or mismatched evidence leaves the recording ineligible.

[Rendering for later](../../android/README.md#rendering-for-later) · [Saved reads](../../android/README.md#saved-reads)

<!-- journey:start -->

## Journey through Saved reads and queue

```mermaid
flowchart TD
  step_queue["Queue a silent FLAC render"]
  step_resume["Resume a cut-off item"]
  step_failed["Continue after an item fails"]
  step_saved["Play, share or delete saved audio"]
  step_private["Open feedback for a verified private read"]
  step_export["Export audio and matching feedback"]
  step_legacy["Keep legacy or mismatched audio feedback-ineligible"]
  step_queue -->|Process interrupted| step_resume
  step_resume -->|Continue render| step_queue
  step_queue -->|Item fails| step_failed
  step_failed -->|Process next item| step_queue
  step_queue -->|Open Music recording| step_saved
  step_saved -->|Missing feedback evidence| step_legacy
  step_private -->|Save valid feedback| step_export
  step_private -->|Evidence missing or wrong| step_legacy
  step_legacy -->|Return to saved audio| step_saved
  step_saved -->|Open private reads in the list| step_private
```

Evidence links identify sources and checks. A dash means no standalone preview or capture. See the limits in each row.

| Step | Widgetbook | Acceptance example | Evidence | Capture |
| --- | --- | --- | --- | --- |
| Queue a silent FLAC render | — | [Queue a silent FLAC render](queue.feature#L4) | [Kotlin](../../android/demo/src/test/kotlin/ggtts/demo/RenderQueueTest.kt#L96) — Worker fixture checks the saved output. No device audio observation. | — |
| Resume a cut-off item | — | [Resume a cut-off item](queue.feature#L10) | [Kotlin](../../android/demo/src/test/kotlin/ggtts/demo/RenderQueueTest.kt#L30) — Queue reload fixture. No Android process was killed by the test. | — |
| Continue after an item fails | — | [Continue after an item fails](queue.feature#L16) | [Kotlin](../../android/demo/src/test/kotlin/ggtts/demo/RenderQueueTest.kt#L115) — Fake engine checks the failing entry and the next entry. | — |
| Play, share or delete saved audio | — | [Play, share or delete saved audio](queue.feature#L22) | [Source](../../android/README.md#L234) — Documented controls. SavedReadsTest exercises metadata and listing only. | — |
| Open feedback for a verified private read | — | [Open feedback for a verified private read](queue.feature#L28) | [Kotlin](../../android/demo/src/test/kotlin/ggtts/demo/FeedbackHostBrowserTest.kt#L15) — Chromium fixture exercises the hosted page. Android WebView is not driven. | — |
| Export audio and matching feedback | — | [Export audio and matching feedback](queue.feature#L34) | [Kotlin](../../android/demo/src/test/kotlin/ggtts/demo/FeedbackSidecarExportTest.kt#L66) — Fake document provider checks export and validation. | — |
| Keep legacy or mismatched audio feedback-ineligible | — | [Keep legacy or mismatched audio feedback-ineligible](queue.feature#L40) | [Kotlin](../../android/demo/src/test/kotlin/ggtts/demo/FeedbackSidecarExportTest.kt#L112) — Export fixture checks missing evidence. Legacy playback is documented on the Saved reads route. | — |

[Journey source](queue.json) · [How to update](README.md)

<!-- journey:end -->
