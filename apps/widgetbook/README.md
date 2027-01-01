# ggtts reader Widgetbook

[Explore the journey map and acceptance examples](../../docs/journeys/reader.md)

The catalog previews the reader journey on Windows desktop. It depends on the
Flutter app in [`../flutter`](../flutter/) and uses its real
[`CompletedReadPlayer`](../flutter/lib/completed_read_player.dart) and strings
generated from the app ARBs.

From the repository root, with Flutter 3.50 or later and the Windows desktop
toolchain set up:

```powershell
cd apps/flutter
flutter gen-l10n
cd ../widgetbook
flutter pub get
flutter run -d windows
```

Open **Journeys → Reader**, [**Journeys → Books**](../../docs/journeys/books.md) or [**Journeys → Cloning**](../../docs/journeys/cloning.md). In the Widgetbook **Addons** panel, select English
or Hong Kong Traditional Chinese under **Locale** (`en` or `zh-Hant-HK`), and Light or Dark
under **Theme**. On a narrow window, use Widgetbook's bottom navigation to open
the catalog and addons.

| Use case | What to try |
| --- | --- |
| **Enter text** | Type a passage or choose **Use sample text**, then start **Speak** or **Render**. |
| **Speak live** | Follow the first-audio and reading states. Pause, resume or stop the simulation. A finished read exposes **Play**. |
| **Render silently** | Follow the render progress. **Play** becomes available when rendering completes. |
| **Completed Speak** | Play the finished clip, pause, drag the seek slider (to 0:00 to start over), skip back or forward 10 s, or wait until the end and play again. |
| **Completed Render** | Use the same transport on a completed silent render. |
| **Stop and recover** | Stop the active read, wait for the stopped status, then start a new Speak or Render with the same passage. |
| **Playback error and retry** | Select Play twice. The first attempt shows the localized playback error, and the second starts playback. |

The **Books** stories open "The Lantern Cat" (燈籠貓 in Hong Kong Chinese), on the app's own chapter bar, chapter list,
text and player:

| Use case | What to try |
| --- | --- |
| **Open a storybook** | Start **Speak** on the contents, then go to the next chapter. |
| **Choose from the list** | Open the list from the chapter's name. Two chapters have audio. |
| **Change chapter while it reads** | Use previous, next or the list. The reading goes along. |
| **Chapters with audio** | Press **Play**, then go to the next chapter. Its own recording plays. |
| **Full screen** | Go to a chapter without audio and back. The player and **Speak** take turns. |
| **Look around while it renders** | Choose another chapter. The render stays at its own. |

The reader screen uses a simulated session. It shows delivery states and
advances a silent 20-second playback clock through the production player's
audio interface. A temporary, non-audio file satisfies the player's file check.
The catalog covers text through completed transport. Model setup, audible output,
save and discard, and the reader's Android integrations are outside its scope.

The real player verifies its file with `dart:io`, so use the Windows runner for
interactive playback. To verify the catalog from this directory:

```powershell
flutter analyze
flutter test
```
