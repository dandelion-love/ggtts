# Open and follow an EPUB

Use **Open book** in Reader, or **Change book** beside the current title, and choose an EPUB. Select a chapter from the list or search by title. Clearing the search brings the current chapter back into view. By default **Speak** and **Render** use only the selected chapter. Turn on **Read to end of book** before starting to include later chapters. The character count reflects the selection. Opening another book resets this switch.

You can browse elsewhere while playback continues. Use **Follow reading** to go back to the current reading position. To begin from the browsed chapter, use **Read from this chapter**. The current read stops and cleans up before a new render starts. If cleanup fails, the app keeps the restart from starting.

On Android, supported text following uses validated presentation-head evidence. On Windows, supported output handoff shows the text associated with audio sent to output and warns that sound may lag. Older audio libraries can show generated-text following. Invalid timing evidence stops highlighting. These positions are approximate and provide no validated character-level acoustic alignment. The EPUB controls in this guide cover Windows and Android. Linux controls remain unverified. [Reader design and Windows run notes](../flutter-reader-design.md)

Use the full-screen button for [focus mode](../images/reader-focus.png). The compact bar shows the current chapter. With VoxCPM2 and no selected voice, the reader can use the first suitable chunk as a reference for later chunks. The book keeps its narrator across chapters and resumes. For a separate recording, see [audiobook export](export.md).

<!-- journey:start -->

## Journey through Open and follow an EPUB

```mermaid
flowchart TD
  step_open["Select an EPUB"]
  step_search["Search or choose a chapter"]
  step_scope["Read one chapter or continue to the end"]
  step_follow["Follow the playback position"]
  step_browse["Browse and return to following"]
  step_invalid["Stop highlighting on invalid timing"]
  step_restart["Read from the selected chapter"]
  step_cleanup["Keep a failed restart stopped"]
  step_linux["Check Linux control availability"]
  step_open -->|Open chapter list| step_search
  step_open -->|Linux evidence boundary| step_linux
  step_search -->|Check reading scope| step_scope
  step_scope -->|Speak| step_follow
  step_follow -->|Browse and return| step_browse
  step_browse -->|Follow current position| step_follow
  step_follow -->|Invalid evidence| step_invalid
  step_invalid -->|Choose another chapter| step_search
  step_browse -->|Read from selected chapter| step_restart
  step_restart -->|Cleanup succeeds| step_follow
  step_restart -->|Cleanup fails| step_cleanup
  step_cleanup -->|Choose chapter again| step_search
```

Evidence links identify sources and checks. A dash means no standalone preview or capture. See the limits in each row.

| Step | Widgetbook | Acceptance example | Evidence | Capture |
| --- | --- | --- | --- | --- |
| Select an EPUB | — | [Select an EPUB](books.feature#L4) | [Source](../../apps/flutter/integration_test/app_flows_test.dart#L2571) — The integration setup injects a picker or import fixture. It does not verify the native file chooser on each platform. | [Emulator](walk-book-open.png) [origin](../../apps/flutter/tool/happy_path.py) |
| Search or choose a chapter | — | [Search or choose a chapter](books.feature#L10) | [Flutter](../../apps/flutter/test/chapter_picker_test.dart#L53) — Widget fixture with synthetic chapters. | — |
| Read one chapter or continue to the end | — | [Read one chapter or continue to the end](books.feature#L16) | [Flutter](../../apps/flutter/test/read_control_integration_test.dart#L1175) — Worker payload test with a 200,000-character later chapter. No device latency measurement. | — |
| Follow the playback position | — | [Follow the playback position](books.feature#L23) | [Flutter](../../apps/flutter/test/read_control_integration_test.dart#L1365) — Injected playback evidence. No acoustic timing measurement. | [Simulation](../images/reader-focus.png) [origin](../../apps/flutter/test/support/capture_reader.dart) |
| Browse and return to following | — | [Browse and return to following](books.feature#L29) | [Flutter](../../apps/flutter/test/read_control_integration_test.dart#L1365) — Widget check uses a synthetic head. | — |
| Stop highlighting on invalid timing | — | [Stop highlighting on invalid timing](books.feature#L35) | [Flutter](../../apps/flutter/test/read_control_integration_test.dart#L1561) — Injected desktop output evidence. Sound can lag. | — |
| Read from the selected chapter | — | [Read from the selected chapter](books.feature#L41) | [Flutter](../../apps/flutter/test/read_control_integration_test.dart#L1638) — Widget flow with fake audio and engine controls. | — |
| Keep a failed restart stopped | — | [Keep a failed restart stopped](books.feature#L47) | [Flutter](../../apps/flutter/test/read_control_integration_test.dart#L1609) — Injected cleanup failure. | — |
| Check Linux control availability | — | [Check Linux control availability](books.feature#L53) | Unverified — No supported Linux EPUB controls are demonstrated by the Windows and Android evidence. | — |

[Journey source](books.json) · [How to update](README.md)

<!-- journey:end -->
