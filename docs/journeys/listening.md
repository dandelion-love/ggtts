# Listening assignments

This page is for people invited to a listening test. Open **Settings → Listening tests**, at the end of the page, enter the configured source URL and sign in. Choose an assigned session and then a clip. **Play clip** previews the supplied audio. **Prepare shared feedback page** packages that same audio and exact displayed text. The binding checks the opaque session and clip identities and the fetched FLAC hash. If an audio URL expires, the app asks the source for another and tries it once.

On Android, open the prepared page in the hosted WebView and return the result to Flutter. On desktop, open the generated HTML in a browser, export its JSON and paste it back into the app. Mark pronunciation errors on individual CJK characters, choose a verdict, and add item or page notes. Submit to return the annotations to the configured source. The adapter maps character ordinals to Unicode scalar ranges and preserves both notes.

A result from another clip is refused. Reopen the page for the chosen clip to recover. A transient upload failure leaves the exact submission on disk. Retry using the same key and body, and sign in again if the token expired. The joined Chromium check talks to a loopback fake. The Android route has a Flutter channel fixture.

[Listening source API](../listening-source-api.md)

<!-- journey:start -->

## Journey through Listening assignments

```mermaid
flowchart TD
  step_signin["Sign in and choose an assignment"]
  step_play["Play the supplied clip"]
  step_prepare["Prepare the bound feedback page"]
  step_android["Return feedback from Android"]
  step_desktop["Import browser feedback on desktop"]
  step_wrong["Reject feedback for another clip"]
  step_retry["Submit or retry the durable result"]
  step_signin -->|Select clip| step_play
  step_signin -->|Prepare selected clip| step_prepare
  step_play -->|Prepare page| step_prepare
  step_prepare -->|Open Android host| step_android
  step_prepare -->|Open desktop browser| step_desktop
  step_android -->|Return mismatched result| step_wrong
  step_desktop -->|Paste mismatched result| step_wrong
  step_wrong -->|Reopen selected clip page| step_prepare
  step_android -->|Submit valid result| step_retry
  step_desktop -->|Submit valid result| step_retry
  step_retry -->|Transient failure or sign in again| step_retry
```

Evidence links identify sources and checks. A dash means no standalone preview or capture. See the limits in each row.

| Step | Widgetbook | Acceptance example | Evidence | Capture |
| --- | --- | --- | --- | --- |
| Sign in and choose an assignment | — | [Sign in and choose an assignment](listening.feature#L4) | [Source](../listening-source-api.md#L15) — API contract. The joined test uses a loopback source. | — |
| Play the supplied clip | — | [Play the supplied clip](listening.feature#L10) | [Flutter](../../apps/flutter/test/listening_client_independent_test.dart#L8) — Loopback HTTP fixture checks fetch and refresh. No speaker playback observation. | — |
| Prepare the bound feedback page | — | [Prepare the bound feedback page](listening.feature#L16) | [Source](../../apps/flutter/lib/listening_page.dart#L225) — Source shows page generation and the binding to fetched audio. | — |
| Return feedback from Android | — | [Return feedback from Android](listening.feature#L22) | [Flutter](../../apps/flutter/test/shared_listening_page_test.dart#L189) — Mock method channel. Android WebView playback is not observed here. | — |
| Import browser feedback on desktop | — | [Import browser feedback on desktop](listening.feature#L28) | [Flutter](../../apps/flutter/test/shared_feedback_joined_browser_test.dart#L85) — Linux Chromium against a loopback fake. Requires Chromium for playback. | — |
| Reject feedback for another clip | — | [Reject feedback for another clip](listening.feature#L34) | [Flutter](../../apps/flutter/test/shared_feedback_mapping_test.dart#L107) — Mapper fixture checks an audio swap even when the text is identical. | — |
| Submit or retry the durable result | — | [Submit or retry the durable result](listening.feature#L40) | [Flutter](../../apps/flutter/test/shared_listening_page_test.dart#L85) — Widget fixture exercises persisted retry with a fake source. | — |

[Journey source](listening.json) · [How to update](README.md)

<!-- journey:end -->
