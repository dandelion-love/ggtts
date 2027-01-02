# Open and follow an EPUB

Use **Open book** in Reader, or **Change book** in the menu (⋮) beside the current title, and choose an EPUB. Select a chapter from the list or search by title. Clearing the search brings the current chapter back into view. By default **Speak** and **Render** use only the selected chapter. Turn on **Read to end of book** to go on by itself: when a chapter ends, the next one starts, also while another app is open. **Stop** ends the whole reading. The character count then covers the rest of the book. Opening another book resets this switch.

A book opens at the chapter where it says its text starts, after any cover and contents. Where it says nothing, it opens at its first chapter.

Choose another chapter while you listen, from the list or with previous and next, and the reading moves there. The current read stops and cleans up before the next one starts. If cleanup fails, the app keeps the restart from starting. If a finished recording is playing, the chapter you choose plays its own recording, or is read when it has none. When nothing plays, choosing a chapter only shows it. If the read is paused, it ends, and the chapter waits for **Speak**.

Each chapter keeps its own recording, and the player shows the one for the chapter on screen. The list marks the chapters that have audio, also when you open the book again. A chapter that has a recording plays it when its turn comes. The app keeps up to 1 GB of unsaved recordings of the open book, about ten hours, and removes the oldest first. Of everything else you have not saved, it keeps the 20 newest. Save the ones you want to keep.

While **Render** runs you can look at other chapters. The render stays at its own chapter. Use **Read from this chapter** to move it. Where a read cannot be stopped, the reading also stays, and **Follow reading** goes back to it.

On Android, supported text following uses validated presentation-head evidence. On Windows, supported output handoff shows the text associated with audio sent to output and warns that sound may lag. Older audio libraries can show generated-text following. Invalid timing evidence stops highlighting. These positions are approximate and provide no validated character-level acoustic alignment. The EPUB controls in this guide cover Windows and Android. Linux controls remain unverified. [Reader design and Windows run notes](../flutter-reader-design.md)

Use the full-screen button for [focus mode](../images/reader-focus.png). It has the chapter's name, which opens the list, and previous and next. Once a chapter has audio, its player takes the place of **Speak** and **Render**. With VoxCPM2 and no selected voice, the reader can use the first suitable chunk as a reference for later chunks. The book keeps its narrator across chapters and resumes. For a separate recording, see [audiobook export](export.md).

<!-- journey:start -->

## Journey through Open and follow an EPUB

```mermaid
flowchart TD
  step_open["Select an EPUB"]
  step_search["Search or choose a chapter"]
  step_scope["Read one chapter or continue to the end"]
  step_onward["Go on to the next chapter"]
  step_follow["Follow the playback position"]
  step_browse["Browse and return to following"]
  step_invalid["Stop highlighting on invalid timing"]
  step_restart["Read from the selected chapter"]
  step_audio["Play the audio a chapter has"]
  step_fullScreen["Read in full screen"]
  step_rendering["Look around while a chapter renders"]
  step_cleanup["Keep a failed restart stopped"]
  step_storybook["Listen to a book from start to end"]
  step_linux["Check Linux control availability"]
  step_open -->|Open chapter list| step_search
  step_open -->|Linux evidence boundary| step_linux
  step_search -->|Check reading scope| step_scope
  step_scope -->|The chapter ends| step_onward
  step_onward -->|A chapter has audio| step_audio
  step_scope -->|Speak| step_follow
  step_follow -->|Browse and return| step_browse
  step_browse -->|Follow current position| step_follow
  step_follow -->|Invalid evidence| step_invalid
  step_invalid -->|Choose another chapter| step_search
  step_browse -->|Choose another chapter| step_restart
  step_restart -->|Cleanup succeeds| step_follow
  step_restart -->|The chapter has audio| step_audio
  step_audio -->|Choose another chapter| step_restart
  step_audio -->|Full screen| step_fullScreen
  step_fullScreen -->|Leave full screen| step_audio
  step_scope -->|Render| step_rendering
  step_rendering -->|Recording ready| step_audio
  step_audio -->|Listen to the end| step_storybook
  step_restart -->|Cleanup fails| step_cleanup
  step_cleanup -->|Choose chapter again| step_search
```

Open **Journeys → Books** in [Widgetbook](../../apps/widgetbook/README.md). Story links show the generated Dart entries. A dash means no standalone story or capture. Device captures come from instrumented builds. Test links identify checks, not run results.

| Step | Widgetbook | Acceptance example | Evidence | Capture |
| --- | --- | --- | --- | --- |
| Select an EPUB | [Open a storybook](../../apps/widgetbook/lib/books.g.dart#L7) | [Select an EPUB](books.feature#L4) | [Source](../../apps/flutter/integration_test/app_flows_test.dart#L2556) — The integration setup injects a picker or import fixture. It does not verify the native file chooser on each platform. | [Emulator](walk-book-open.png) [origin](../../apps/flutter/tool/happy_path.py) |
| Search or choose a chapter | [Choose from the list](../../apps/widgetbook/lib/books.g.dart#L8) | [Search or choose a chapter](books.feature#L11) | [Flutter](../../apps/flutter/test/chapter_picker_test.dart#L53) — Widget fixture with synthetic chapters. | — |
| Read one chapter or continue to the end | — | [Read one chapter or continue to the end](books.feature#L17) | [Flutter](../../apps/flutter/test/read_control_integration_test.dart#L1216) — Worker payload test with a 200,000-character later chapter. No device latency measurement. | — |
| Go on to the next chapter | — | [Go on to the next chapter](books.feature#L24) | [Flutter](../../apps/flutter/test/read_control_integration_test.dart#L2125) — Widget flow with a fake engine. The emulator walk reads a small book to its end with the app off screen. No phone was used. | — |
| Follow the playback position | — | [Follow the playback position](books.feature#L32) | [Flutter](../../apps/flutter/test/read_control_integration_test.dart#L1415) — Injected playback evidence. No acoustic timing measurement. | [Simulation](../images/reader-focus.png) [origin](../../apps/flutter/test/support/capture_reader.dart) |
| Browse and return to following | — | [Browse and return to following](books.feature#L38) | [Flutter](../../apps/flutter/test/read_control_integration_test.dart#L1415) — Widget check uses a synthetic head. | — |
| Stop highlighting on invalid timing | — | [Stop highlighting on invalid timing](books.feature#L44) | [Flutter](../../apps/flutter/test/read_control_integration_test.dart#L1610) — Injected desktop output evidence. Sound can lag. | — |
| Read from the selected chapter | [Change chapter while it reads](../../apps/widgetbook/lib/books.g.dart#L9) | [Read from the selected chapter](books.feature#L50) | [Flutter](../../apps/flutter/test/read_control_integration_test.dart#L1685) — Widget flow with fake audio and engine controls. | — |
| Play the audio a chapter has | [Chapters with audio](../../apps/widgetbook/lib/books.g.dart#L10) | [Play the audio a chapter has](books.feature#L56) | [Flutter](../../apps/flutter/test/read_control_integration_test.dart#L1783) — Widget flow with a fake player. | — |
| Read in full screen | [Full screen](../../apps/widgetbook/lib/books.g.dart#L11) | [Move between chapters in full screen](books.feature#L68) | [Flutter](../../apps/widgetbook/test/books_test.dart#L120) — The story simulates the read. The app test and the emulator walk use the reader itself. | — |
| Look around while a chapter renders | [Look around while it renders](../../apps/widgetbook/lib/books.g.dart#L12) | [Look at another chapter during a render](books.feature#L75) | [Flutter](../../apps/widgetbook/test/books_test.dart#L135) — The story simulates the render. The app test uses the reader with a fake engine. | — |
| Keep a failed restart stopped | — | [Keep a failed restart stopped](books.feature#L62) | [Flutter](../../apps/flutter/test/read_control_integration_test.dart#L1660) — Injected cleanup failure. | — |
| Listen to a book from start to end | — | [Listen to a book from start to end](books.feature#L82) | [Source](../../apps/flutter/tool/happy_path.py#L341) — An emulator with the real voice and two small storybooks. A speech recogniser reads the English back. Nobody listened, and no phone was used. | — |
| Check Linux control availability | — | [Check Linux control availability](books.feature#L89) | Unverified — No supported Linux EPUB controls are demonstrated by the Windows and Android evidence. | — |

[Journey source](books.json) · [How to update](README.md)

<!-- journey:end -->
