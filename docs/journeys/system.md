# Android system speech

Install the Flutter APK and [prepare a voice](../../android/README.md#androids-text-to-speech-engine) from the shared model folder. The system service reopens the last successfully loaded voice for each language. It cannot download a missing model for you. A scheduler that you choose in Settings reaches it the next time the Reader loads a model.

| Choose the preferred engine | Choose Cantonese (Hong Kong) |
| --- | --- |
| ![Fold5 preferred engine list](../images/systts-engine.png) | ![Fold5 language setting](../images/systts-settings.png) |

In Android text-to-speech settings, select **ggtts**, choose the language and tap **Listen to an example**. The Galaxy Z Fold5 settings captures above show the Android configuration only. Menu names can differ by device. A client can also request `dev.ggtts.ggtts_app` explicitly without changing the preferred engine.

**Settings works but a book uses another voice?** In ReadEra multilingual mode, open that book’s read-aloud voice settings and assign **ggtts → Chinese (Hong Kong)** to **Chinese**. Otherwise ReadEra may send Chinese text to Google without calling ggtts. With multilingual mode off, choose Cantonese. Both `zh-HK` and `yue-HK` reach the same Cantonese voice. Regionless Chinese also resolves to Cantonese. For English, prepare the US Kitten voice separately.

The service streams PCM to Android. Startup can take tens of seconds, making this unsuitable for screen readers. Rate and pitch requests are ignored. Stop ends the current request. If access is lost, restore the shared folder grant, prepare again and retry.

<!-- journey:start -->

## Journey through Android system speech

```mermaid
flowchart TD
  step_prepare["Prepare the voice"]
  step_settings["Select ggtts in Settings"]
  step_language["Choose Cantonese"]
  step_sample["Listen to an example"]
  step_explicit["Request the engine by package"]
  step_book["Assign Chinese in ReadEra"]
  step_read["Stream to Android"]
  step_stop["Stop the request"]
  step_missing["Restore folder access"]
  step_busy["Wait for the app"]
  step_unsupported["Change unsupported locale"]
  step_retry["Release the failed engine"]
  step_prepare -->|Use system default| step_settings
  step_settings -->|Set language| step_language
  step_language -->|Request sample| step_sample
  step_sample -->|Submit| step_read
  step_prepare -->|Name package| step_explicit
  step_explicit -->|Submit| step_read
  step_settings -->|Multilingual book| step_book
  step_book -->|Choose Hong Kong| step_language
  step_book -->|Read selection| step_read
  step_language -->|Mandarin| step_unsupported
  step_unsupported -->|Choose supported voice| step_language
  step_read -->|Cancel| step_stop
  step_stop -->|New request| step_read
  step_read -->|Model unavailable| step_missing
  step_missing -->|Regrant and reload| step_prepare
  step_read -->|App in use| step_busy
  step_busy -->|Wait then resubmit| step_read
  step_read -->|Synthesis failed| step_retry
  step_retry -->|Resubmit| step_read
```

Evidence links identify sources and checks. A dash means no standalone preview or capture. See the limits in each row.

| Step | Widgetbook | Acceptance example | Evidence | Capture |
| --- | --- | --- | --- | --- |
| Prepare the voice | — | [Prepare the voice](system.feature#L4) | [Source](../../apps/flutter/test/system_engine_test.dart#L126) — The staged-load test uses a fake handoff. | — |
| Select ggtts in Settings | — | [Select ggtts in Settings](system.feature#L10) | [Source](../../android/README.md#L93) — Manual OS choice. | [Fold5](../images/systts-engine.png) [origin](system.md) |
| Choose Cantonese | — | [Choose Cantonese](system.feature#L16) | [Kotlin](../../android/system/src/test/kotlin/ggtts/system/SystemEngineTest.kt#L128) — Locale lookup only. | [Fold5](../images/systts-settings.png) [origin](system.md) |
| Listen to an example | — | [Listen to an example](system.feature#L22) | [Kotlin](../../android/system/src/test/kotlin/ggtts/system/SystemEngineTest.kt#L100) — No acoustic observation. | — |
| Request the engine by package | — | [Request the engine by package](system.feature#L28) | [Source](../../android/README.md#L92) — Client integration documented only. | — |
| Assign Chinese in ReadEra | — | [Assign Chinese in ReadEra](system.feature#L34) | [Source](../../android/README.md#L113) — Documented behavior only. No ReadEra capture. | — |
| Stream to Android | — | [Stream to Android](system.feature#L40) | [Kotlin](../../android/system/src/test/kotlin/ggtts/system/SystemEngineTest.kt#L171) — Fake engine and callback. No device audio measurement. | — |
| Stop the request | — | [Stop the request](system.feature#L46) | [Kotlin](../../android/system/src/test/kotlin/ggtts/system/SystemEngineTest.kt#L180) — Fake engine and callback. No device audio measurement. | — |
| Restore folder access | — | [Restore folder access](system.feature#L52) | [Kotlin](../../android/system/src/test/kotlin/ggtts/system/HostAppTest.kt#L107) — Regrant is a manual recovery step. | — |
| Wait for the app | — | [Wait for the app](system.feature#L58) | [Kotlin](../../android/system/src/test/kotlin/ggtts/system/HostAppTest.kt#L80) | — |
| Change unsupported locale | — | [Change unsupported locale](system.feature#L64) | [Kotlin](../../android/system/src/test/kotlin/ggtts/system/SystemEngineTest.kt#L153) | — |
| Release the failed engine | — | [Release the failed engine](system.feature#L70) | [Kotlin](../../android/system/src/test/kotlin/ggtts/system/SystemEngineTest.kt#L214) — Checks eviction and an idle cache. A second request is unobserved. | — |

[Journey source](system.json) · [How to update](README.md)

<!-- journey:end -->
