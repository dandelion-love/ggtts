# Listen now or prepare a recording

A Hong Kong Cantonese reader wants to check how a passage sounds. They can listen immediately, or prepare the recording quietly and listen later. Both routes end at the same player.

**Speak** starts audio as the reader generates it. With an eligible [saved or pending match](library.md), Speak replays the most recently completed take. Saving it keeps it eligible. **Render** always starts a new generation, runs without waiting for playback and stays silent until the listener presses Play.

One button leads at a time. Before a read it is **Speak**. Once the page has a finished read of the text it shows, saved or not, it is **Play**, and **Speak** steps back. Change the text, and **Speak** leads again. The earlier recording stays beside it until the next one is made. If a recording cannot be played because its file is gone, empty or no longer audio, the page says so and **Speak** leads again, to make a new one.

**On Android, other apps can send text to the reader.** Share text to ggtts, select a passage in any app and choose **Read aloud** in the menu that appears, or open or share a `.txt` file. Some phones put **Read aloud** behind the menu’s **More**. The text waits at the top of the page until you choose **Use shared text** or **Discard shared text**. A text file must be UTF-8. The limit is 100,000 characters at a time, and a longer text is refused, not cut.

**Render later** (the list button beside **Paste**) puts the text on the page in a queue, with the voice and settings it has now. Nothing is played. Add as many passages as you like, then press **Start**. They are rendered one after the other into [Saved reads](library.md). On Android this goes on with another app open or the screen off, and a notification shows the progress and has **Stop**. While the queue works you can write the next text, play, save or discard a finished read, and open **Saved reads**. Settings, the model, the voice and books wait until you press **Stop** or the queue ends. If you start a read, the passage in hand goes back into the queue, and the queue goes on after your read. The queue is kept when you close the app; press **Start** to go on. A passage that fails says why in the list, and **Start** tries it again. A passage added with another model waits until you choose that model again. An open book has **Export audiobook** instead.

| The queue at work | With another app open |
| --- | --- |
| <img src="walk-render-queue.png" width="240" alt="The reader page while the queue renders, with two passages and Stop"> | <img src="walk-render-queue-notification.png" width="240" alt="The notification of the render queue, at passage 1 of 2, with Stop"> |

[Every step, with previews to try](phone.md)

**On Android, a read plays on when you open another app or turn the screen off.** A notification names the book and has **Pause** and **Stop**. Use them from the lock screen too, or use the buttons on your headphones. A read that replays saved audio has only **Stop**. Speech may be made more slowly while the reader is not on screen, so there can be more pauses; this has not been measured. If another app starts to play sound, a live read stops, and **Continue reading** starts it again. A replay stops too, and a finished recording pauses. If you unplug the headphones, the read pauses, or stops where it cannot pause. A recording played from **Saved reads** plays on as a finished recording does. A benchmark and a voice preview do not play on in this way.

**Reading language**, beside the voice, lists the languages the model’s file declares. The short code after **Render**, such as YUE for Cantonese or CMN for Mandarin, shows the language in use and opens the same list. A file that declares none is listed with Chinese, and with a language you had already chosen or set that ggtts can still ask it for. ggtts has not checked how well a model reads each language. The choice stays when you change the model or restart the reader. If the model does not have the chosen language, the reader says so and makes no audio. If a [newer version of the model](setup.md#when-a-model-has-a-newer-version) has it, the message says that too. If you have chosen a language and the model takes none, the reader asks before it reads. **Roll** plays its preview in Cantonese, Mandarin, English, or the Chinese of a file that does not say which one it speaks. If you have chosen another language, it changes the voice and plays nothing. Where the model takes a language, the finished read’s player and [Saved reads](library.md) name the one it was made in, and an [exported audiobook](export.md) is read in the chosen language too. The [language table](../options.md#what-each-language-value-means) shows what the downloadable models take.

<!-- journey:start -->

## Journey through Reader

```mermaid
flowchart TD
  step_input["Choose how to listen"]
  step_speak["Hear speech as it arrives"]
  step_reuse["Replay matching saved audio"]
  step_render["Generate without sound"]
  step_completedSpeak["Live read finished"]
  step_completedRender["Recording ready"]
  step_stop["Discard partial audio"]
  step_playbackError["Retry opening the file"]
  step_play["Play, pause, seek or skip 10 s"]
  step_failure["Generation failed"]
  step_language["Switch language while paused"]
  step_readingLanguage["Choose the reading language"]
  step_lacksLanguage["Told that the model cannot read it"]
  step_readAnyway["Asked before reading"]
  step_away["Listen with another app open"]
  step_input -->|Speak without a match| step_speak
  step_input -->|Speak with saved match| step_reuse
  step_reuse -->|Finish| step_completedSpeak
  step_reuse -->|Cannot play| step_speak
  step_input -->|Render| step_render
  step_speak -->|Finish| step_completedSpeak
  step_render -->|Finish| step_completedRender
  step_completedSpeak -->|Play| step_play
  step_completedRender -->|Play| step_play
  step_speak -->|Stop| step_stop
  step_render -->|Stop| step_stop
  step_stop -->|Try again| step_input
  step_play -->|Open fails| step_playbackError
  step_playbackError -->|Retry| step_play
  step_render -->|Capture fails| step_failure
  step_failure -->|Try again| step_input
  step_play -->|Pause and switch language| step_language
  step_language -->|Resume| step_play
  step_input -->|Pick another language| step_readingLanguage
  step_readingLanguage -->|Speak| step_speak
  step_readingLanguage -->|Render| step_render
  step_readingLanguage -->|The model lacks it| step_lacksLanguage
  step_lacksLanguage -->|Choose another language or model| step_readingLanguage
  step_readingLanguage -->|The model takes no language| step_readAnyway
  step_readAnyway -->|Read anyway| step_speak
  step_readAnyway -->|Cancel| step_input
  step_speak -->|Leave the app| step_away
  step_away -->|Finish| step_completedSpeak
  step_away -->|Stop from the notification| step_stop
```

Open **Journeys → Reader** in [Widgetbook](../../apps/widgetbook/README.md). Story links show the generated Dart entries. A dash means no standalone story or capture. Device captures come from instrumented builds. Test links identify checks, not run results.

| Step | Widgetbook | Acceptance example | Evidence | Capture |
| --- | --- | --- | --- | --- |
| Choose how to listen | [Enter text](../../apps/widgetbook/lib/reader.g.dart#L7) | [Choose how to hear a passage](reader.feature#L10) | [Flutter](../../apps/widgetbook/test/reader_catalog_test.dart#L87) | [Simulation](../images/reader.png) [origin](../../apps/flutter/test/support/capture_reader.dart) |
| Hear speech as it arrives | [Speak live](../../apps/widgetbook/lib/reader.g.dart#L8) | [Listen to a new passage immediately](reader.feature#L15) | [Flutter](../../apps/widgetbook/test/reader_catalog_test.dart#L143) | [Simulation](reader-speak-live.png) [origin](../../apps/widgetbook/lib/reader_preview.dart) |
| Replay matching saved audio | — | [Speak again after saving](reader.feature#L21) | [Flutter](../../apps/flutter/test/read_control_integration_test.dart#L2915) | — |
| Generate without sound | [Render silently](../../apps/widgetbook/lib/reader.g.dart#L9) | [Prepare quietly even with a pending match](reader.feature#L28) | [Flutter](../../apps/flutter/test/read_control_integration_test.dart#L2878) — The app test seeds an exact pending match. The preview simulates generation. | [Simulation](reader-render-silently.png) [origin](../../apps/widgetbook/lib/reader_preview.dart) |
| Live read finished | [Completed Speak](../../apps/widgetbook/lib/reader.g.dart#L10) | [Review a phrase after Speak](reader.feature#L64) | [Flutter](../../apps/widgetbook/test/reader_catalog_test.dart#L222) | [Tab S9](../android/data/playback-tabs9-v1.0.12/completed-speak-idle.png) [origin](../android/data/playback-tabs9-v1.0.12/README.md) |
| Recording ready | [Completed Render](../../apps/widgetbook/lib/reader.g.dart#L11) | [Review a phrase after Render](reader.feature#L65) | [Flutter](../../apps/widgetbook/test/reader_catalog_test.dart#L222) | [Tab S9](../android/data/playback-tabs9-v1.0.12/completed-render-idle.png) [origin](../android/data/playback-tabs9-v1.0.12/README.md) |
| Discard partial audio | [Stop and recover](../../apps/widgetbook/lib/reader.g.dart#L12) | [Cancel an unfinished recording](reader.feature#L35) | [Flutter](../../apps/flutter/test/silent_render_test.dart#L214) | — |
| Retry opening the file | [Playback error and retry](../../apps/widgetbook/lib/reader.g.dart#L13) | [Retry playback when the file fails to open](reader.feature#L74) | [Flutter](../../apps/widgetbook/test/reader_catalog_test.dart#L250) | — |
| Play, pause, seek or skip 10 s | — | [Return to the start of a paused recording](reader.feature#L68) | [Flutter](../../apps/widgetbook/test/reader_catalog_test.dart#L222) | [Tab S9](../android/data/playback-tabs9-v1.0.12/completed-render-paused-seek.png) [origin](../android/data/playback-tabs9-v1.0.12/README.md) |
| Generation failed | — | [Recover from a failed generation](reader.feature#L40) | [Flutter](../../apps/flutter/test/silent_render_test.dart#L323) | — |
| Switch language while paused | — | [Change the interface language while paused](reader.feature#L81) | [Flutter](../../apps/widgetbook/test/reader_catalog_test.dart#L57) | [Tab S9](../android/data/language-tabs9-v1.0.12/hong-kong-paused.png) [origin](../android/data/language-tabs9-v1.0.12/README.md) |
| Choose the reading language | — | [Read in another language the model has](reader.feature#L89) | [Flutter](../../apps/flutter/test/read_language_reader_test.dart#L259) — The app test uses a stand-in engine. | — |
| Told that the model cannot read it | — | [The model cannot read the chosen language](reader.feature#L97) | [Flutter](../../apps/flutter/test/read_language_reader_test.dart#L663) | — |
| Asked before reading | — | [The model cannot be told a language](reader.feature#L105) | [Flutter](../../apps/flutter/test/read_language_reader_test.dart#L488) | — |
| Listen with another app open | — | [Listen with another app open](reader.feature#L46) | [Flutter](../../apps/flutter/test/read_control_integration_test.dart#L3677) | — |

[Journey source](reader.json) · [How to update](README.md)

<!-- journey:end -->

## Reader and focus mode

| Paste a passage | Follow an EPUB |
| --- | --- |
| <img src="../images/reader.png" width="300" alt="Speak and Render below a pasted passage"> | <img src="../images/reader-focus.png" width="300" alt="Chapter text and a simulated highlight in focus mode"> |

These [reader previews](../../apps/flutter/README.md#refresh-the-reader-screenshots) use simulated model and book data. The full-screen control hides the model and settings panels. See [reading a book](books.md) to select chapters.

The model row is closed in the first preview. Expand it to see the voice and the reading language.

The [Galaxy Z Fold5](../images/app-fold5.png) and [Galaxy Tab S9](../images/app-s9.png) story screenshots from December 2026 show an earlier reader layout. They document those individual reads.

## Widgetbook simulations

In **Journeys → Reader**, open **Enter text** and choose an action. These two Widgetbook previews simulate generation. Neither plays sound.

| Speak live | Render silently |
| --- | --- |
| ![Speak in progress with Pause and Stop](reader-speak-live.png) | ![Silent generation with progress and Stop](reader-render-silently.png) |

### Historical Android playback captures from v1.0.12

The player layout has since changed. These are Tab S9 captures of the same 59-character passage on an [instrumented development build](../android/data/playback-tabs9-v1.0.12/README.md). The controls at the bottom distinguish starting a new read from playing the finished file.

| After Speak | After Render |
| --- | --- |
| ![Finished live read with Play available](../android/data/playback-tabs9-v1.0.12/completed-speak-idle.png) | ![Silent render complete with Play available](../android/data/playback-tabs9-v1.0.12/completed-render-idle.png) |
| [Playing](../android/data/playback-tabs9-v1.0.12/completed-speak-playing.png) · [Paused at halfway](../android/data/playback-tabs9-v1.0.12/completed-speak-paused-seek.png) · [Ended](../android/data/playback-tabs9-v1.0.12/completed-speak-ended.png) | [Playing](../android/data/playback-tabs9-v1.0.12/completed-render-playing.png) · [Paused at halfway](../android/data/playback-tabs9-v1.0.12/completed-render-paused-seek.png) · [Ended](../android/data/playback-tabs9-v1.0.12/completed-render-ended.png) |

## Journey map

This retrospective describes observed behavior and expected user goals. We have no interviews establishing how listeners felt. The questions below are hypotheses for usability testing.

| Phase | Action and expectation | Product response | Question to test |
| --- | --- | --- | --- |
| Prepare | Enter or open text and choose a voice | The reader shows the text, character count and available actions | Is the selected voice clear? |
| Choose | Listen now or wait until later | Speak is the primary button. Render sits beside it. | Does “Render” convey silence before the first tap? |
| Generate | Follow progress or stop | A fresh Speak streams. Render makes no live output. Stopping drops unfinished audio. | Can a listener tell that a quiet render is progressing? |
| Review | Play the finished file | Play opens the file. The duration becomes known on first Play. | Does “Unavailable” look like a broken file? |
| Locate | Pause, seek, resume or restart | Both probes reached 8.440 s of 16.880 s and restarted at zero without another synthesis. | Can someone find a difficult syllable twice? |
| Keep | Save the read or discard it | The reader offers explicit actions for a pending read. | Is it clear what survives leaving the screen? |

A separate [language check](../android/data/language-tabs9-v1.0.12/README.md) held the paused position at 1.065 s when switching from English to 繁體中文（香港） and back. The recording and input did not change.

## How to explore and verify

Open the [Flutter catalog](../../apps/widgetbook/README.md) to exercise controls with simulated audio. The [Gherkin scenarios](reader.feature) describe observable behavior. They are specifications. The executable checks live in [silent render](../../apps/flutter/test/silent_render_test.dart), [completed playback](../../apps/flutter/test/completed_read_player_test.dart) and [translated views](../../apps/flutter/test/translated_views_test.dart). Device evidence above establishes real playback for those captures only.

## How to add a journey

Group the catalog by product area, component and named use case. One use case reproduces one starting state. A journey connects states across a user goal. Keep a [story card, conversation and confirmation](https://agilealliance.org/glossary/three-cs/) in the issue, decisions and acceptance examples. Map the actor, goal, phases, actions and opportunities using [journey mapping](https://www.nngroup.com/articles/journey-mapping-101/). Express examples with [Gherkin](https://cucumber.io/docs/gherkin/reference/) and link their tests and captures. Separate observations from assumptions.

[Storybook 11 recommends CSF 4](https://storybook.js.org/docs/releases/migration-guide). Its [official integrations](https://storybook.js.org/docs/configure/integration/frameworks) do not list Flutter. The Flutter catalog uses [Widgetbook](https://pub.dev/packages/widgetbook) and native Dart use cases. It ships separately from ggtts.

To use a reference voice, start with [recording and transcript setup](cloning.md). A playback position alone cannot identify a character for [Jyutping selection](https://github.com/dandelion-love/ggtts/issues/1111).
