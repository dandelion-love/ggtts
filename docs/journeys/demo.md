# Native Android demo

Install the separate Kotlin demo APK. From the overflow menu, use **Import a model file** to copy the required files from the picker, then select an available voice. Type or paste text, share plain text, send a selection via Android’s **Read aloud** action, or open a UTF-8 text file. These handoffs fill the text card. Check the text and tap the demo’s **Read aloud** to start.

The foreground service keeps reading when you leave the screen. Use **Pause**, **Play** or **Stop** from the media notification, or pause and resume from Android media controls. Pause holds playback while rendering can continue. On Android 13 and later, allow notifications to see those controls in the notification shade. You can also return to the app and tap **Stop**.

If an input is refused, supply valid text and press **Read aloud** again. If the model cannot be opened, restore access or reimport the missing file and try again. This APK does not register a system TTS engine. The actions here belong to the demo.

[Native Android setup](../../android/README.md)

<!-- journey:start -->

## Journey through Native Android demo

```mermaid
flowchart TD
  step_import["Import model files"]
  step_receive["Receive text into the card"]
  step_invalid["Refuse unusable input"]
  step_read["Press Read aloud"]
  step_missing["Restore missing model access"]
  step_background["Use background media controls"]
  step_stop["Stop the active read"]
  step_import -->|Select voice| step_receive
  step_receive -->|Refused input| step_invalid
  step_invalid -->|Supply valid text| step_receive
  step_receive -->|Press Read aloud| step_read
  step_read -->|Model unavailable| step_missing
  step_missing -->|Restore or import files| step_import
  step_read -->|Leave screen| step_background
  step_read -->|Stop| step_stop
  step_background -->|Stop| step_stop
  step_stop -->|Return to text| step_receive
```

Evidence links identify sources and checks. A dash means no standalone preview or capture. See the limits in each row.

| Step | Widgetbook | Acceptance example | Evidence | Capture |
| --- | --- | --- | --- | --- |
| Import model files | — | [Import model files](demo.feature#L4) | [Kotlin](../../android/demo/src/test/kotlin/ggtts/demo/ModelImportTest.kt#L53) — File fixture. No system picker observation. | — |
| Receive text into the card | — | [Receive text into the card](demo.feature#L10) | [Kotlin](../../android/demo/src/test/kotlin/ggtts/demo/IncomingTest.kt#L102) — Parser fixture. Explicit Read is the documented app action. | — |
| Refuse unusable input | — | [Refuse unusable input](demo.feature#L16) | [Kotlin](../../android/demo/src/test/kotlin/ggtts/demo/IncomingTest.kt#L137) — Parser check. No Android intent playback observation. | — |
| Press Read aloud | — | [Press Read aloud](demo.feature#L22) | [Kotlin](../../android/demo/src/test/kotlin/ggtts/demo/DemoControllerTest.kt#L84) — Fake binding and audio sink. | — |
| Restore missing model access | — | [Restore missing model access](demo.feature#L28) | [Kotlin](../../android/demo/src/test/kotlin/ggtts/demo/DemoControllerTest.kt#L180) — Fake loader. Restoring access is a manual recovery. | — |
| Use background media controls | — | [Use background media controls](demo.feature#L34) | [Kotlin](../../android/demo/src/test/kotlin/ggtts/demo/MediaControlsTest.kt#L97) — Controller fixture. Foreground service and OS notification delivery are documented behavior. | — |
| Stop the active read | — | [Stop the active read](demo.feature#L40) | [Kotlin](../../android/demo/src/test/kotlin/ggtts/demo/DemoControllerTest.kt#L98) — Fake renderer and player. | — |

[Journey source](demo.json) · [How to update](README.md)

<!-- journey:end -->
