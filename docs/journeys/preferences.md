# Set the display language

Open **Settings** and select **Display language**. English is the default, including on a Chinese-language system. Choose **繁體中文（香港）** for Hong Kong Traditional Chinese. The app saves the display preference independently of engine options. If it encounters an unknown saved display language, it uses English. Open **Settings → About ggtts** or tap **ⓘ** in the Reader to see the app version, build number and licences. Choose **ggtts · MIT** to read the app licence offline. Expand a published model to see the licences and sources for its files. For imported voices, check the original recording’s terms.

Most settings are kept as soon as you choose them. Another model, and the advanced options that the model is loaded with, take effect when you choose **Apply and reload**. If you go back first, the app asks whether to load the model again or keep the current one. If the new model has to be downloaded first and you say no, the reader goes back to the model that was in use. A number that is not valid says why, and the last valid one stays in use.

You can switch languages while completed playback is paused, return to Reader and resume. The [paused playback example](reader.feature#L67) covers the expected result. An instrumented Tab S9 run switched to Hong Kong Traditional Chinese and back while paused. The source passage, saved voice options, audio hash and paused position were preserved. The recorded audio resumed from the held position. [Tab S9 measurements](../android/data/language-tabs9-v1.0.12/README.md)

<!-- journey:start -->

## Journey through Set the display language

```mermaid
flowchart TD
  step_opened["Open Settings in English"]
  step_select["Choose Hong Kong Traditional Chinese"]
  step_fallback["Fall back to English"]
  step_paused["Switch while paused and resume"]
  step_licences["View the version and licences"]
  step_unsaved["Leave Settings with a choice that is not saved"]
  step_opened -->|Change display language| step_select
  step_opened -->|Unknown saved tag| step_fallback
  step_fallback -->|Choose a known language| step_select
  step_select -->|Switch during paused playback| step_paused
  step_paused -->|Switch back in Settings| step_select
  step_opened -->|Choose About ggtts| step_licences
  step_select -->|Choose About ggtts| step_licences
  step_opened -->|Choose a model and go back| step_unsaved
```

Open **Journeys → Preferences** in [Widgetbook](../../apps/widgetbook/README.md). Story links show the generated Dart entries. A dash means no standalone story or capture. Device captures come from instrumented builds. Test links identify checks, not run results.

| Step | Widgetbook | Acceptance example | Evidence | Capture |
| --- | --- | --- | --- | --- |
| Open Settings in English | [Settings and models](../../apps/widgetbook/lib/preferences.g.dart#L7) | [Open Settings in English](preferences.feature#L4) | [Flutter](../../apps/flutter/test/display_language_test.dart#L30) — Widget test with a Chinese platform locale. | — |
| Choose Hong Kong Traditional Chinese | — | [Choose Hong Kong Traditional Chinese](preferences.feature#L10) | [Flutter](../../apps/flutter/test/display_language_test.dart#L30) — Widget remount with the same preference store. | — |
| Fall back to English | — | [Fall back to English](preferences.feature#L16) | [Flutter](../../apps/flutter/test/display_language_test.dart#L23) — Tag parser check. Corrupt preference file handling has a separate widget case. | — |
| Switch while paused and resume | — | [Switch while paused and resume](preferences.feature#L22) | [Source](../android/data/language-tabs9-v1.0.12/README.md#L5) — One isolated Tab S9 probe. It checks the recorded voice selection and playback position. | — |
| View the version and licences | — | [View the version and licences](preferences.feature#L28) | [Flutter](../../apps/flutter/test/licence_page_test.dart#L77) — Widget test with a sample catalogue. Voice terms depend on the source. | [Emulator](walk-about.png) [origin](../../apps/flutter/tool/happy_path.py) |
| Leave Settings with a choice that is not saved | — | [Leave Settings with a choice that is not saved](preferences.feature#L36) | [Flutter](../../apps/flutter/test/settings_page_test.dart#L177) — Widget tests for save, discard and staying on the page. | [Emulator](walk-unsaved-settings.png) [origin](../../apps/flutter/tool/happy_path.py) |

[Journey source](preferences.json) · [How to update](README.md)

<!-- journey:end -->
