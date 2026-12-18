# Set the display language

Open **Settings** and select **Display language**. English is the default, including on a Chinese-language system. Choose **繁體中文（香港）** for Hong Kong Traditional Chinese. The app saves the display preference independently of engine options. If it encounters an unknown saved display language, it uses English. Open **Settings → Licences** or tap the information icon in the Reader. Choose **ggtts · MIT** to read the app licence offline. Expand a published model to see the licences and sources for its files. For imported voices, check the original recording’s terms.

You can switch languages while completed playback is paused, return to Reader and resume. The [paused playback example](reader.feature#L67) covers the expected result. An instrumented Tab S9 run switched to Hong Kong Traditional Chinese and back while paused. The source passage, saved voice options, audio hash and paused position were preserved. The recorded audio resumed from the held position. [Tab S9 measurements](../android/data/language-tabs9-v1.0.12/README.md)

<!-- journey:start -->

## Journey through Set the display language

```mermaid
flowchart TD
  step_default["Open Settings in English"]
  step_select["Choose Hong Kong Traditional Chinese"]
  step_fallback["Fall back to English"]
  step_paused["Switch while paused and resume"]
  step_licences["View app licences"]
  step_default -->|Change display language| step_select
  step_default -->|Unknown saved tag| step_fallback
  step_fallback -->|Choose a known language| step_select
  step_select -->|Switch during paused playback| step_paused
  step_paused -->|Switch back in Settings| step_select
  step_default -->|Choose Licences| step_licences
  step_select -->|Choose Licences| step_licences
```

Evidence links identify sources and checks. A dash means no standalone preview or capture. See the limits in each row.

| Step | Widgetbook | Acceptance example | Evidence | Capture |
| --- | --- | --- | --- | --- |
| Open Settings in English | — | [Open Settings in English](preferences.feature#L4) | [Flutter](../../apps/flutter/test/display_language_test.dart#L30) — Widget test with a Chinese platform locale. | — |
| Choose Hong Kong Traditional Chinese | — | [Choose Hong Kong Traditional Chinese](preferences.feature#L10) | [Flutter](../../apps/flutter/test/display_language_test.dart#L30) — Widget remount with the same preference store. | — |
| Fall back to English | — | [Fall back to English](preferences.feature#L16) | [Flutter](../../apps/flutter/test/display_language_test.dart#L23) — Tag parser check. Corrupt preference file handling has a separate widget case. | — |
| Switch while paused and resume | — | [Switch while paused and resume](preferences.feature#L22) | [Source](../android/data/language-tabs9-v1.0.12/README.md#L5) — One isolated Tab S9 probe. It checks the recorded voice selection and playback position. | — |
| View app licences | — | [View app licences](preferences.feature#L28) | [Flutter](../../apps/flutter/test/licence_page_test.dart#L26) — Widget test with a sample catalogue. Voice terms depend on the source. | — |

[Journey source](preferences.json) · [How to update](README.md)

<!-- journey:end -->
