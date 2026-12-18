# Keep or replay a recording

After [Speak or Render](reader.md), play the finished recording, **Save read** to keep it in Saved reads, or **Discard read**. If you leave it pending, the recovery list can still find it after restart. [Automatic replay](../../apps/flutter/lib/replay.dart) considers the newest valid matching **pending** recording. The default pruning policy keeps 20 completed unsaved reads and protects the current selection. Save anything you want to keep.

| Same text and settings | Speak | Render |
| --- | --- | --- |
| Eligible pending match | Reuse the file | Generate silently |
| Only a library copy | Generate again | Generate silently |

To hear a library copy, open Saved reads and press Play there. Active book following and evidence collection can bypass automatic replay. These checks use staged audio and a test player. They establish the file and worker chosen, without measuring the sound from a speaker.

<!-- journey:start -->

## Journey through Keep or replay a recording

```mermaid
flowchart TD
  step_pending["Finish a recording"]
  step_match["Speak the same text"]
  step_render["Render a fresh copy"]
  step_fallback["Recover from player failure"]
  step_recover["Reopen pending reads"]
  step_discard["Discard pending audio"]
  step_save["Save to the library"]
  step_fresh["Speak after saving"]
  step_play["Play from Saved reads"]
  step_missing["Remove a missing entry"]
  step_remove["Delete a saved recording"]
  step_pending -->|Speak again| step_match
  step_pending -->|Render| step_render
  step_match -->|Stop then Render| step_render
  step_render -->|Complete| step_pending
  step_match -->|Cannot play| step_fallback
  step_fallback -->|Complete| step_pending
  step_pending -->|Reopen| step_recover
  step_recover -->|Recover| step_save
  step_pending -->|Save| step_save
  step_pending -->|Discard| step_discard
  step_save -->|Use Speak| step_fresh
  step_fresh -->|Complete| step_pending
  step_save -->|Open library| step_play
  step_play -->|File missing| step_missing
  step_play -->|Delete| step_remove
```

Evidence links identify sources and checks. A dash means no standalone preview or capture. See the limits in each row.

| Step | Widgetbook | Acceptance example | Evidence | Capture |
| --- | --- | --- | --- | --- |
| Finish a recording | — | [Finish a recording](library.feature#L4) | [Flutter](../../apps/flutter/test/saved_reads_test.dart#L19) | — |
| Speak the same text | — | [Speak the same text](library.feature#L10) | [Flutter](../../apps/flutter/test/read_control_integration_test.dart#L919) | — |
| Render a fresh copy | — | [Render a fresh copy](library.feature#L16) | [Flutter](../../apps/flutter/test/read_control_integration_test.dart#L919) | — |
| Recover from player failure | — | [Recover from player failure](library.feature#L22) | [Flutter](../../apps/flutter/test/read_control_integration_test.dart#L892) | — |
| Reopen pending reads | — | [Reopen pending reads](library.feature#L28) | [Flutter](../../apps/flutter/test/saved_reads_test.dart#L117) | — |
| Discard pending audio | — | [Discard pending audio](library.feature#L34) | [Flutter](../../apps/flutter/test/saved_reads_test.dart#L70) | — |
| Save to the library | — | [Save to the library](library.feature#L40) | [Flutter](../../apps/flutter/test/read_control_integration_test.dart#L1036) | — |
| Speak after saving | — | [Speak after saving](library.feature#L46) | [Flutter](../../apps/flutter/test/read_control_integration_test.dart#L957) | — |
| Play from Saved reads | — | [Play from Saved reads](library.feature#L52) | [Source](../../apps/flutter/lib/saved_reads_page.dart#L55) — Playback call only. Audible output unverified. | — |
| Remove a missing entry | — | [Remove a missing entry](library.feature#L58) | [Flutter](../../apps/flutter/test/saved_reads_page_test.dart#L9) | — |
| Delete a saved recording | — | [Delete a saved recording](library.feature#L64) | [Source](../../apps/flutter/lib/saved_reads_page.dart#L170) — Control visibility only. No deletion observation here. | — |

[Journey source](library.json) · [How to update](README.md)

<!-- journey:end -->
