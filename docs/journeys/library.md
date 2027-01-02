# Keep or replay a recording

After [Speak or Render](reader.md), play the finished recording, **Save read** to keep it in Saved reads, or **Discard read**. If you leave it pending, the recovery list can still find it after restart. [Automatic replay](../../apps/flutter/lib/replay.dart) considers the newest valid matching recording across **pending and saved** reads. The original completion time decides which take plays, even if you save an older take later. A pending take wins a tie. The default pruning policy keeps 20 completed unsaved reads and protects the current selection. Save anything you want to keep.

| Same text and settings | Speak | Render |
| --- | --- | --- |
| Eligible pending match | Reuse the file | Generate silently |
| Eligible saved match | Reuse the file | Generate silently |
| No eligible match | Generate and play | Generate silently |

On Android, **Read options** (⋮) beside a saved read has **Share**, which sends its FLAC audio file to another app, and **Save to Music**, which puts a copy in the phone’s `Music/ggtts` folder, where a music player finds it. The file is named after the start of the text. Android 9 and earlier have only **Share**. The copy is the other app’s, or yours: deleting the read in ggtts does not delete it.

**Give feedback**, in the same menu, opens a page with the read’s text and audio. Tap the Chinese characters that sound wrong, choose a rating and add notes, then press **Submit feedback**. Submitting saves the feedback beside the recording on your phone, and sends nothing. To send it, choose **Share feedback** in the same menu. Open the page again to change what you marked. If you close the page without submitting, it keeps a draft. Deleting the read deletes its feedback and the draft. The page takes a read of up to about four minutes, and its own words are in English only.

| Read options | The feedback page |
| --- | --- |
| <img src="walk-read-options.png" width="240" alt="The menu of a saved read: Share, Save to Music and Give feedback"> | <img src="walk-feedback-page.png" width="240" alt="The feedback page with one character marked"> |

[Every step, with previews to try](phone.md)

To hear a particular take, open Saved reads and press Play on its card. The card then has the player, where you pause, skip and see the position. One take plays at a time, and it plays on while you scroll. Each card shows how long the take is and names the language it was made in. If the file is missing, empty or damaged, the card says so, and you can still delete it. A take from a model that takes no language, or one made before the app recorded it, names none. Automatic replay requires the same text, model files, voice and render settings, including the seed. Missing files and invalid records are skipped. If playback fails, the reader generates a new take and keeps the saved copy. Active book following and evidence collection can bypass automatic replay. These checks use staged audio and a test player. They establish the file and worker chosen, without measuring the sound from a speaker.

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
  step_savedReplay["Speak after saving"]
  step_empty["Open Saved reads with nothing in them"]
  step_play["Play from Saved reads"]
  step_language["See its language"]
  step_missing["Remove a missing entry"]
  step_remove["Delete a saved recording"]
  step_savedFinish["Finish a saved replay"]
  step_newest["Compare saved and pending takes"]
  step_stopOpening["Stop while opening a saved file"]
  step_pending -->|Speak again| step_match
  step_pending -->|Render| step_render
  step_match -->|Stop then Render| step_render
  step_render -->|Complete| step_pending
  step_pending -->|Look at its player| step_language
  step_language -->|Render again| step_render
  step_match -->|Cannot play| step_fallback
  step_fallback -->|Complete| step_pending
  step_pending -->|Reopen| step_recover
  step_recover -->|Recover| step_save
  step_pending -->|Save| step_save
  step_pending -->|Discard| step_discard
  step_save -->|Open library| step_play
  step_play -->|File missing| step_missing
  step_play -->|Delete| step_remove
  step_save -->|Speak with one match| step_savedReplay
  step_save -->|Several matches| step_newest
  step_newest -->|Saved take wins| step_savedReplay
  step_newest -->|Pending take wins| step_match
  step_savedReplay -->|Finish| step_savedFinish
  step_savedReplay -->|Cannot play| step_fallback
  step_savedReplay -->|Stop then Render| step_render
  step_savedReplay -->|Stop during open| step_stopOpening
  step_stopOpening -->|Try Speak again| step_savedReplay
  step_pending -->|Discard it and open library| step_empty
  step_empty -->|Finish a read| step_pending
```

Open **Journeys → Library** in [Widgetbook](../../apps/widgetbook/README.md). Story links show the generated Dart entries. A dash means no standalone story or capture. Device captures come from instrumented builds. Test links identify checks, not run results.

| Step | Widgetbook | Acceptance example | Evidence | Capture |
| --- | --- | --- | --- | --- |
| Finish a recording | — | [Finish a recording](library.feature#L4) | [Flutter](../../apps/flutter/test/saved_reads_test.dart#L19) | — |
| Speak the same text | — | [Speak the same text](library.feature#L10) | [Flutter](../../apps/flutter/test/read_control_integration_test.dart#L2878) | — |
| Render a fresh copy | — | [Render a fresh copy](library.feature#L16) | [Flutter](../../apps/flutter/test/read_control_integration_test.dart#L2878) | — |
| Recover from player failure | — | [Recover from player failure](library.feature#L22) | [Flutter](../../apps/flutter/test/read_control_integration_test.dart#L2850) | — |
| Reopen pending reads | — | [Reopen pending reads](library.feature#L28) | [Flutter](../../apps/flutter/test/saved_reads_test.dart#L117) | — |
| Discard pending audio | — | [Discard pending audio](library.feature#L34) | [Flutter](../../apps/flutter/test/saved_reads_test.dart#L70) | — |
| Save to the library | — | [Save to the library](library.feature#L40) | [Flutter](../../apps/flutter/test/read_control_integration_test.dart#L3098) | — |
| Speak after saving | — | [Speak after saving](library.feature#L46) | [Flutter](../../apps/flutter/test/read_control_integration_test.dart#L2915) | — |
| Open Saved reads with nothing in them | [Nothing saved yet](../../apps/widgetbook/lib/library.g.dart#L7) | [Open Saved reads with nothing in them](library.feature#L97) | [Source](../../apps/flutter/test/saved_reads_page_test.dart#L283) — Widget test with an empty library. | — |
| Play from Saved reads | [Play a saved read](../../apps/widgetbook/lib/library.g.dart#L8) | [Play from Saved reads](library.feature#L65) | [Flutter](../../apps/flutter/test/saved_reads_page_test.dart#L313) — A test player. The emulator walk plays a saved read with another app open. Nobody listened. | [Emulator](walk-saved-read-playing.png) [origin](../../apps/flutter/tool/happy_path.py) |
| See its language | — | [See which language a take was made in](library.feature#L71) | [Flutter](../../apps/flutter/test/read_language_label_test.dart#L298) — The app test uses a stand-in engine and player. | — |
| Remove a missing entry | — | [Remove a missing entry](library.feature#L78) | [Flutter](../../apps/flutter/test/saved_reads_page_test.dart#L25) | — |
| Delete a saved recording | — | [Delete a saved recording](library.feature#L84) | [Source](../../apps/flutter/lib/saved_reads_page.dart#L580) — Control visibility only. No deletion observation here. | — |
| Finish a saved replay | — | [Finish a saved replay](library.feature#L53) | [Flutter](../../apps/flutter/test/read_control_integration_test.dart#L2964) | — |
| Compare saved and pending takes | — | [Compare saved and pending takes](library.feature#L59) | [Flutter](../../apps/flutter/test/replay_test.dart#L266) | — |
| Stop while opening a saved file | — | [Stop while opening a saved file](library.feature#L90) | [Flutter](../../apps/flutter/test/read_control_integration_test.dart#L3020) | — |

[Journey source](library.json) · [How to update](README.md)

<!-- journey:end -->
