# ggtts reader Widgetbook

[Explore the journey map and acceptance examples](../../docs/journeys/reader.md)

## The stories

These pictures are drawn by the tests from the stories themselves. A story that looks different from its picture fails the tests.

### Books

| Open a storybook | Choose from the list | Change chapter while it reads |
| --- | --- | --- |
| <img src="../../docs/images/stories/books-open.png" width="240" alt="Open a storybook"> | <img src="../../docs/images/stories/books-search.png" width="240" alt="Choose from the list"> | <img src="../../docs/images/stories/books-restart.png" width="240" alt="Change chapter while it reads"> |

| Chapters with audio | Full screen | Look around while it renders |
| --- | --- | --- |
| <img src="../../docs/images/stories/books-audio.png" width="240" alt="Chapters with audio"> | <img src="../../docs/images/stories/books-fullScreen.png" width="240" alt="Full screen"> | <img src="../../docs/images/stories/books-rendering.png" width="240" alt="Look around while it renders"> |

### Reader

| Enter text | Speak live | Render silently |
| --- | --- | --- |
| <img src="../../docs/images/stories/reader-input.png" width="240" alt="Enter text"> | <img src="../../docs/images/stories/reader-speak.png" width="240" alt="Speak live"> | <img src="../../docs/images/stories/reader-render.png" width="240" alt="Render silently"> |

| Completed Speak | Completed Render | Stop and recover |
| --- | --- | --- |
| <img src="../../docs/images/stories/reader-completedSpeak.png" width="240" alt="Completed Speak"> | <img src="../../docs/images/stories/reader-completedRender.png" width="240" alt="Completed Render"> | <img src="../../docs/images/stories/reader-stop.png" width="240" alt="Stop and recover"> |

| Playback error and retry |
| --- |
| <img src="../../docs/images/stories/reader-playbackError.png" width="240" alt="Playback error and retry"> |

### Cloning

| Open the Voice menu | Choose a recording method | Read a guided prompt |
| --- | --- | --- |
| <img src="../../docs/images/stories/cloning-picker.png" width="240" alt="Open the Voice menu"> | <img src="../../docs/images/stories/cloning-library.png" width="240" alt="Choose a recording method"> | <img src="../../docs/images/stories/cloning-guided.png" width="240" alt="Read a guided prompt"> |

| Pair audio with text | Recover from denied access | Review the words and consent |
| --- | --- | --- |
| <img src="../../docs/images/stories/cloning-importClip.png" width="240" alt="Pair audio with text"> | <img src="../../docs/images/stories/cloning-denied.png" width="240" alt="Recover from denied access"> | <img src="../../docs/images/stories/cloning-review.png" width="240" alt="Review the words and consent"> |

| Select a saved reference | Keep a reference after failure | Return to a model voice |
| --- | --- | --- |
| <img src="../../docs/images/stories/cloning-saved.png" width="240" alt="Select a saved reference"> | <img src="../../docs/images/stories/cloning-missing.png" width="240" alt="Keep a reference after failure"> | <img src="../../docs/images/stories/cloning-reset.png" width="240" alt="Return to a model voice"> |

### Phone

| Text from another app | A queue that waits | A queue that runs |
| --- | --- | --- |
| <img src="../../docs/images/stories/phone-shared.png" width="240" alt="Text from another app"> | <img src="../../docs/images/stories/phone-queue.png" width="240" alt="A queue that waits"> | <img src="../../docs/images/stories/phone-running.png" width="240" alt="A queue that runs"> |

| A passage that failed | Read options |
| --- | --- |
| <img src="../../docs/images/stories/phone-failed.png" width="240" alt="A passage that failed"> | <img src="../../docs/images/stories/phone-options.png" width="240" alt="Read options"> |

After a change to a story, write its picture again from this folder. `HK_FONT` is the [Noto Sans CJK HK 2.004](https://github.com/notofonts/noto-cjk/blob/523d033d6cb47f4a80c58a35753646f5c3608a78/Sans/OTF/TraditionalChineseHK/NotoSansCJKhk-Regular.otf) file that CI uses:

```sh
flutter test --dart-define=HK_FONT=/path/to/NotoSansHK-Regular.otf --dart-define=UPDATE_STORIES=true test/story_pictures_test.dart
```

## Run the stories

[Open them in a browser](https://dandelion-love.github.io/ggtts/), on a phone too. The [pages workflow](../../.github/workflows/pages.yml) publishes the stories of `main`.
Or run them on Windows:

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

Open **Journeys → Reader**, [**Journeys → Books**](../../docs/journeys/books.md), [**Journeys → Phone**](../../docs/journeys/phone.md) or [**Journeys → Cloning**](../../docs/journeys/cloning.md). In the Widgetbook **Addons** panel, select English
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

The **Phone** stories show what the Android reader does with other apps and while it is away, on the app's own widgets:

| Use case | What to try |
| --- | --- |
| **Text from another app** | Choose **Use shared text** or **Discard shared text**. The page keeps its own text until then. |
| **A queue that waits** | Type a passage and press **Render later**. Tap the queue to remove one, or press **Start**. |
| **A queue that runs** | Press **Stop**. The passage in hand stays in the queue. |
| **A passage that failed** | Tap the queue to see why. **Start** tries it again. One passage waits for another model. |
| **Read options** | Open the menu (⋮) of a read. After **Give feedback** it also has **Share feedback**. |

The reader screen uses a simulated session. It shows delivery states and
advances a silent 20-second playback clock through the production player's
audio interface. A temporary, non-audio file satisfies the player's file check.
The catalog covers text through completed transport. Model setup, audible output,
save and discard, and the reader's Android integrations are outside its scope.

`tool/check_site.py build/web` opens the built site in Chrome with every other host out of reach, and waits for its
first frame. CI does so too, since some hosts are blocked for some readers (#1565).

The real player verifies its file with `dart:io`, so use the Windows runner for
interactive playback. To verify the catalog from this directory:

```powershell
flutter analyze
flutter test
```
