# Queue passages and share reads on Android

Text comes in from other apps, and recordings go out to them. In between, a queue renders passages while you do something else. [Listen now or prepare a recording](reader.md) describes the queue and shared text. [Keep or replay a recording](library.md) describes **Read options** and feedback.

<!-- journey:start -->

## Journey through Queue passages and share reads on Android

```mermaid
flowchart TD
  step_shared["Take text from another app"]
  step_queue["Queue passages to render later"]
  step_running["Render the queue"]
  step_failed["Try a failed passage again"]
  step_notice["Follow the queue from its notification"]
  step_options["Give a saved read away"]
  step_feedback["Mark what sounds wrong"]
  step_shared -->|Choose Render later| step_queue
  step_queue -->|Press Start| step_running
  step_running -->|Leave the app| step_notice
  step_running -->|A passage fails| step_failed
  step_failed -->|Press Start again| step_running
  step_running -->|Open Saved reads| step_options
  step_options -->|Choose Give feedback| step_feedback
```

Open **Journeys → Phone** in [Widgetbook](../../apps/widgetbook/README.md). Story links show the generated Dart entries. A dash means no standalone story or capture. Device captures come from instrumented builds. Test links identify checks, not run results.

| Step | Widgetbook | Acceptance example | Evidence | Capture |
| --- | --- | --- | --- | --- |
| Take text from another app | [Text from another app](../../apps/widgetbook/lib/phone.g.dart#L7) | [Take text from another app](phone.feature#L4) | [Flutter](../../apps/widgetbook/test/phone_test.dart#L75) — The story simulates it. The emulator walk uses the app itself. | [Emulator](walk-shared-text.png) [origin](../../apps/flutter/tool/happy_path.py) |
| Queue passages to render later | [A queue that waits](../../apps/widgetbook/lib/phone.g.dart#L8) | [Queue passages to render later](phone.feature#L11) | [Flutter](../../apps/widgetbook/test/phone_test.dart#L90) — The story simulates it. The emulator walk uses the app itself. | — |
| Render the queue | [A queue that runs](../../apps/widgetbook/lib/phone.g.dart#L9) | [Render the queue](phone.feature#L18) | [Flutter](../../apps/widgetbook/test/phone_test.dart#L104) — The story simulates it. The emulator walk uses the app itself. | [Emulator](walk-render-queue.png) [origin](../../apps/flutter/tool/happy_path.py) |
| Try a failed passage again | [A passage that failed](../../apps/widgetbook/lib/phone.g.dart#L10) | [Try a failed passage again](phone.feature#L25) | [Flutter](../../apps/widgetbook/test/phone_test.dart#L129) — The story simulates the failure. The app test uses the reader with a fake engine. | — |
| Follow the queue from its notification | — | [Follow the queue from its notification](phone.feature#L32) | [Source](../../apps/flutter/tool/happy_path.py#L723) — An emulator, in the walk that CI runs. Android draws the notification, so it has no story. | [Emulator](walk-render-queue-notification.png) [origin](../../apps/flutter/tool/happy_path.py) |
| Give a saved read away | [Read options](../../apps/widgetbook/lib/phone.g.dart#L11) | [Give a saved read away](phone.feature#L39) | [Flutter](../../apps/widgetbook/test/phone_test.dart#L148) — The story simulates it. The emulator walk uses the app itself. | [Emulator](walk-read-options.png) [origin](../../apps/flutter/tool/happy_path.py) |
| Mark what sounds wrong | — | [Mark what sounds wrong](phone.feature#L45) | [Flutter](../../apps/flutter/test/read_feedback_test.dart#L56) — The page is a web page over the reader, so it has no story. The emulator walk opens and submits it. | [Emulator](walk-feedback-page.png) [origin](../../apps/flutter/tool/happy_path.py) |

[Journey source](phone.json) · [How to update](README.md)

<!-- journey:end -->
