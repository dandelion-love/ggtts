# Install and prepare a voice

Open **Settings**, choose a published model and save. Choose the 1.7B Cantonese release where it fits. The smaller 0.6B is a pre-release with more reading errors. For Kitten, select a prepared voice JSON before downloading. Recording a reference and supplying a transcript are separate from selecting a ready-to-load voice file.

Return to Reader and choose **Download model** if files are missing. The published download checks pinned sizes and hashes. Windows uses the engine cache or desktop paths. Android published downloads require a shared folder grant. Verified files already present can be reused, including eligible Android private-cache files copied into the shared folder. For manual selection, use the matching Qwen talker and codec or the Kitten LM, S3Gen and prepared voice. Android stores the selected provider document URIs. On Windows, select the local files by path.

Wait for preparation to finish with the selected voice before reading offline. If Android loses access, restore or reselect the folder and retry. If the installation stays unavailable, use the explicit **Download model again** action. It forgets the unavailable installation entry so it can be downloaded again. A failed folder change preserves the prior settings and inventory. For a missing or invalid manual voice, return to Settings and supply a complete compatible set.

[File roles](../../android/README.md) · [Download pins and cache](../model-downloads.md) · [Read or render a passage](reader.md)

<!-- journey:start -->

## Journey through Install and prepare a voice

```mermaid
flowchart TD
  step_catalog["Choose a published model"]
  step_download["Grant a folder and download"]
  step_verify["Verify published files"]
  step_manual["Supply matching local files"]
  step_voice["Supply a prepared Kitten voice"]
  step_cache["Reuse verified files"]
  step_ready["Prepare the selected release"]
  step_recover["Recover the previous selection"]
  step_retry["Explicitly redownload"]
  step_catalog -->|Files missing on Android| step_download
  step_catalog -->|Desktop download| step_verify
  step_catalog -->|Choose manual files| step_manual
  step_catalog -->|Kitten selected| step_voice
  step_voice -->|Save selection| step_catalog
  step_voice -->|Use manual files| step_manual
  step_download -->|Folder granted| step_verify
  step_verify -->|Files verified| step_ready
  step_catalog -->|Files already available| step_cache
  step_cache -->|Reuse files| step_ready
  step_manual -->|Prepare| step_ready
  step_ready -->|Folder inaccessible| step_recover
  step_download -->|Folder unavailable| step_recover
  step_recover -->|Restore access| step_cache
  step_recover -->|Choose redownload| step_retry
  step_retry -->|Install again| step_download
  step_manual -->|Correct rejected input| step_catalog
```

Evidence links identify sources and checks. A dash means no standalone preview or capture. See the limits in each row.

| Step | Widgetbook | Acceptance example | Evidence | Capture |
| --- | --- | --- | --- | --- |
| Choose a published model | — | [Choose a published model](setup.feature#L4) | [Flutter](../../apps/flutter/test/settings_page_test.dart#L426) — Injected catalog and settings. | — |
| Grant a folder and download | — | [Grant a folder and download](setup.feature#L10) | [Source](../../apps/flutter/integration_test/app_flows_test.dart#L704) — Fresh-install integration fixture. A declaration does not establish a run on this revision. | — |
| Verify published files | — | [Verify published files](setup.feature#L16) | [Flutter](../../apps/flutter/test/android_shared_model_storage_test.dart#L126) — Mock channel. Real-provider revocation and recovery were not observed here. | — |
| Supply matching local files | — | [Supply matching local files](setup.feature#L22) | [Flutter](../../apps/flutter/test/settings_page_test.dart#L791) — Injected Android picker. Desktop path selection is documented separately. | — |
| Supply a prepared Kitten voice | — | [Supply a prepared Kitten voice](setup.feature#L28) | [Flutter](../../apps/flutter/test/settings_page_test.dart#L337) — Widget checks selection, not reference recording or inference. | — |
| Reuse verified files | — | [Reuse verified files](setup.feature#L34) | [Source](../flutter-reader-design.md#L39) — Design documents Android cache migration and its provider limits. | — |
| Prepare the selected release | — | [Prepare the selected release](setup.feature#L40) | [Source](../flutter-reader-design.md#L21) — Recorded Windows inference for one model and short passage. | — |
| Recover the previous selection | — | [Recover the previous selection](setup.feature#L46) | [Flutter](../../apps/flutter/test/shared_model_recovery_ui_test.dart#L84) — Simulated folder access. Revoking a real grant and recovering an incomplete voice together remain unobserved. | — |
| Explicitly redownload | — | [Explicitly redownload](setup.feature#L52) | [Flutter](../../apps/flutter/test/shared_model_recovery_ui_test.dart#L164) — UI recovery with injected storage. | — |

[Journey source](setup.json) · [How to update](README.md)

<!-- journey:end -->
