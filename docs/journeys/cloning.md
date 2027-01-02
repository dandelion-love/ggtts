# Clone a voice

Choose **Voice → Add or manage voices…**. Record a prompt or import a clip with the exact words spoken. Listen back before confirming permission and saving. **Save reference** keeps the pair on the device. **Use** prepares it and changes the reader voice. Tap **Speak** or **Render** with new text. On Android the Reader keeps the model files open when changing voices. Choosing **Model default** keeps the reference available. A model that makes up its own voice also offers **Try another voice** and **Keep this voice**. A kept voice appears in the Voice list. Continue to [Reader](reader.md) to explore Speak and Render.

The [Reader regression test](../../apps/flutter/test/voice_references_test.dart) follows **Use → Speak → Model default** with simulated Android files and a test worker. It checks the voice path, model files and their lifetime.

Widgetbook simulates the picker, files, microphone, playback clock and encoder. The library and editor are Flutter app widgets. No audio is captured or played here. For real synthesis see the [Android encoder guide](../../apps/flutter/tool/icl/README.md).

<!-- journey:start -->

## Journey through Cloning

```mermaid
flowchart TD
  step_picker["Choose a voice"]
  step_library["Add a voice"]
  step_guided["Record a voice"]
  step_importClip["Import a recording"]
  step_denied["Microphone denied"]
  step_review["Check and save"]
  step_saved["Use a saved voice"]
  step_missing["Encoder unavailable"]
  step_reset["Restore model default"]
  step_picker -->|Manage| step_library
  step_library -->|Record| step_guided
  step_library -->|Import| step_importClip
  step_guided -->|Permission refused| step_denied
  step_denied -->|Go back| step_library
  step_guided -->|Continue| step_review
  step_importClip -->|Continue| step_review
  step_review -->|Save| step_saved
  step_saved -->|Preparation failed| step_missing
  step_missing -->|Back| step_library
  step_saved -->|Use| step_reset
  step_reset -->|Model default| step_picker
```

Open **Journeys → Cloning** in [Widgetbook](../../apps/widgetbook/README.md). Story links show the generated Dart entries. A dash means no standalone story or capture. Device captures come from instrumented builds. Test links identify checks, not run results.

| Step | Widgetbook | Acceptance example | Evidence | Capture |
| --- | --- | --- | --- | --- |
| Choose a voice | [Open the Voice menu](../../apps/widgetbook/lib/cloning.g.dart#L7) | [Open the Voice menu](cloning.feature#L4) | [Flutter](../../apps/widgetbook/test/cloning_test.dart#L65) | — |
| Add a voice | [Choose a recording method](../../apps/widgetbook/lib/cloning.g.dart#L8) | [Choose a recording method](cloning.feature#L10) | [Flutter](../../apps/widgetbook/test/cloning_test.dart#L71) | — |
| Record a voice | [Read a guided prompt](../../apps/widgetbook/lib/cloning.g.dart#L9) | [Read a guided prompt](cloning.feature#L16) | [Flutter](../../apps/widgetbook/test/cloning_test.dart#L76) | — |
| Import a recording | [Pair audio with text](../../apps/widgetbook/lib/cloning.g.dart#L10) | [Pair audio with text](cloning.feature#L22) | [Flutter](../../apps/widgetbook/test/cloning_test.dart#L83) | — |
| Microphone denied | [Recover from denied access](../../apps/widgetbook/lib/cloning.g.dart#L11) | [Recover from denied access](cloning.feature#L28) | [Flutter](../../apps/widgetbook/test/cloning_test.dart#L92) | — |
| Check and save | [Review the words and consent](../../apps/widgetbook/lib/cloning.g.dart#L12) | [Review the words and consent](cloning.feature#L34) | [Flutter](../../apps/widgetbook/test/cloning_test.dart#L101) | — |
| Use a saved voice | [Select a saved reference](../../apps/widgetbook/lib/cloning.g.dart#L13) | [Select a saved reference](cloning.feature#L40) | [Flutter](../../apps/widgetbook/test/cloning_test.dart#L115) | — |
| Encoder unavailable | [Keep a reference after failure](../../apps/widgetbook/lib/cloning.g.dart#L14) | [Keep a reference after failure](cloning.feature#L47) | [Flutter](../../apps/widgetbook/test/cloning_test.dart#L121) | — |
| Restore model default | [Return to a model voice](../../apps/widgetbook/lib/cloning.g.dart#L15) | [Return to a model voice](cloning.feature#L53) | [Flutter](../../apps/widgetbook/test/cloning_test.dart#L130) | — |

[Journey source](cloning.json) · [How to update](README.md)

<!-- journey:end -->
