# Export an audiobook

Open a book and choose **Export audiobook** in the menu (⋮) beside its title to export that book. With no book open, the same menu asks for an EPUB. If the book cannot be exported now, the menu says why. M4B includes chapter markers. FLAC creates one lossless audio file. The export uses the selected voice, including a narrator already kept for that book. It is read in the [reading language](reader.md). If the model does not have that language, the reader says so once you have chosen the book, and exports nothing.

### Android

Pick the format and grant access to a destination folder. A notification shows progress while the app works in the background. Leave space on the device for the book, rendered chapters and finished file. The app copies the finished audiobook to your chosen folder.

If you stop the export or reach Android’s background limit, choose **Continue export** in the reader. Keep the same model, voice and settings to reuse completed chapters. The book goes on in the language it was started in, whatever you have chosen since, and on another model too. If the loaded model does not have that language, or its file does not say that it does, the reader says so and keeps the unfinished export: load the model it was started with. If you have updated the model since, the book still goes on with the version it was started with, as long as its file is there. Otherwise it goes on with the one you use now. An export started in an earlier version of the app, or with a model that takes no language, has no language recorded. It goes on in the one that the loaded model and your settings give. Exporting the same book again instead of continuing starts it in the language chosen now, and renders every chapter again if that is another language. The app keeps unfinished work in private storage, so clearing app data loses it.

### Windows

Choose a new filename ending in **.flac** or **.m4b**. On a drive without hard links, such as some USB drives, the export can still fail at the end, so choose an NTFS drive. The app needs permission to create the output and its adjacent work directory. Choose **Stop export** to cancel. To resume, export again to the same path with the same book, voice, model, reading language and render settings. After an update of the model, that export too goes on with the version it was started with if its file is there and has the reading language. In another language every chapter is rendered again, so the book is never read partly in one language and partly in another. If the final file already exists, choose a new path.

[Render a single passage](reader.md) · [Book export and resume rules](../book.md)

<!-- journey:start -->

## Journey through Export an audiobook

```mermaid
flowchart TD
  step_choose["Choose the book and destination"]
  step_android["Choose a format and folder on Android"]
  step_continue["Continue an interrupted Android export"]
  step_publish["Publish FLAC or chaptered M4B"]
  step_stop["Stop and resume"]
  step_changed["Reject incompatible resume data"]
  step_updatedModel["Continue after an update of the model"]
  step_typedCodec["Keep a typed codec path on Android"]
  step_resumeLanguage["Keep the original language on Android"]
  step_changedLanguage["Export again in another language"]
  step_lacksLanguage["Told that the model cannot continue it"]
  step_protected["Protect the destination"]
  step_choose -->|Android| step_android
  step_android -->|Finish in background| step_publish
  step_android -->|Stop or reach background limit| step_continue
  step_continue -->|Finish| step_publish
  step_continue -->|The model lacks its language| step_lacksLanguage
  step_lacksLanguage -->|Load the model it was started with| step_continue
  step_continue -->|The model was updated| step_updatedModel
  step_stop -->|The model was updated| step_updatedModel
  step_updatedModel -->|Finish| step_publish
  step_updatedModel -->|Typed a codec path| step_typedCodec
  step_typedCodec -->|Finish| step_publish
  step_updatedModel -->|Saved language also changed| step_resumeLanguage
  step_resumeLanguage -->|Finish| step_publish
  step_stop -->|Changed reading language| step_changedLanguage
  step_changedLanguage -->|Render again| step_publish
  step_choose -->|Windows| step_publish
  step_choose -->|Stop in progress| step_stop
  step_stop -->|Resume with matching input| step_publish
  step_stop -->|Changed model| step_changed
  step_changed -->|Render again| step_publish
  step_choose -->|Destination already exists| step_protected
  step_protected -->|Choose a new file| step_choose
```

Open **Journeys → Export** in [Widgetbook](../../apps/widgetbook/README.md). Story links show the generated Dart entries. A dash means no standalone story or capture. Device captures come from instrumented builds. Test links identify checks, not run results.

| Step | Widgetbook | Acceptance example | Evidence | Capture |
| --- | --- | --- | --- | --- |
| Choose the book and destination | — | [Choose the book and destination](export.feature#L4) | [Source](../book.md#L11) — Windows file chooser. Integration flows supply paths. | [Emulator](walk-menu.png) [origin](../../apps/flutter/tool/happy_path.py) |
| Choose a format and folder on Android | [Choose an audiobook format](../../apps/widgetbook/lib/export.g.dart#L7) | [Choose a format and folder on Android](export.feature#L12) | [Source](../../apps/flutter/lib/main.dart#L6447) — Reader flow only. A device provider must grant folder access. | [Emulator](walk-export-format.png) [origin](../../apps/flutter/tool/happy_path.py) |
| Continue an interrupted Android export | — | [Continue an interrupted Android export](export.feature#L18) | [Source](../../apps/flutter/lib/main.dart#L6497) — Source entry point. Background limits and notification delivery depend on the device. | — |
| Publish FLAC or chaptered M4B | — | [Publish FLAC or chaptered M4B](export.feature#L25) | [Source](../../apps/flutter/integration_test/app_flows_test.dart#L2479) — Opt-in fixture checks a nonempty file. It does not verify M4B chapter metadata. | — |
| Stop and resume | — | [Stop and resume](export.feature#L31) | [Source](../../apps/flutter/integration_test/app_flows_test.dart#L2499) — Opt-in integration uses injected input and output paths. The fixture detects a completed FLAC chunk before stopping. | — |
| Reject incompatible resume data | — | [Reject incompatible resume data](export.feature#L37) | [Rust](../../crates/ggtts-book/tests/engine.rs#L125) — Native fixture checks model identity with a fake engine. | — |
| Continue after an update of the model | — | [Continue after an update of the model](export.feature#L43) | [Flutter](../../apps/flutter/test/model_update_test.dart#L943) — App test with a stand-in engine and stand-in Android channels. | — |
| Keep a typed codec path on Android | — | [Continue after typing a codec path on Android](export.feature#L50) | [Flutter](../../apps/flutter/test/model_update_test.dart#L986) — The stand-in Android phone checks the export and next read with the old model present and missing. | — |
| Keep the original language on Android | — | [Continue a book after both the model and saved language change](export.feature#L58) | [Flutter](../../apps/flutter/test/model_update_test.dart#L1048) — The widget test checks the language and model sent to the export using stand-in Android channels. | — |
| Export again in another language | — | [Export again in another language](export.feature#L66) | [Rust](../../crates/ggtts-ffi/tests/book_language.rs#L144) — Native fixture with a test engine that draws other audio for each language. | — |
| Told that the model cannot continue it | — | [The model cannot continue the audiobook](export.feature#L72) | [Flutter](../../apps/flutter/test/read_language_export_test.dart#L1025) — App test with a stand-in engine and stand-in Android channels. | — |
| Protect the destination | — | [Protect the destination](export.feature#L79) | [Rust](../../crates/ggtts-book/tests/export.rs#L426) — Native no-clobber check. OS-protected or read-only folder handling was not directly observed. | — |

[Journey source](export.json) · [How to update](README.md)

<!-- journey:end -->
