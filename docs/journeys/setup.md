# Install and prepare a voice

Open **Settings**, choose a published model and save. The Qwen3-TTS 1.7B rows show the model version and bit depth. Expand the language count on either multilingual v0.0.6 row to compare the [publisher’s language lists](https://huggingface.co/jmtl/hk-cantonese-cc0-qwen3-tts-GGUF#asking-for-a-language) before downloading. Both include Cantonese, Mandarin and English. The 4-bit file lists eight languages. The 8-bit file adds Japanese, Portuguese and Italian. The reader can offer more choices than the publisher lists for a particular file. Cantonese is the default. The smaller 0.6B is a pre-release with more reading errors. For Kitten, select a prepared voice JSON before downloading. VoxCPM2 can start with a generated voice. Expand the model row after loading to choose a voice, use a saved clip, or describe the voice. [Reference setup](cloning.md) covers permission and transcripts.

<img src="walk-first-launch.png" width="270" alt="First launch: a sentence about the folder, and one main button, Download model">

On Android after reinstalling, choose **Use existing folder** in the Reader. Select the folder directly containing the published files. The app checks original filenames and ggtts-generated names against the expected size and SHA-256. A complete set loads offline. If any files are missing or different, choose **Download missing model files**. Existing files stay in place.

For a new installation without any files, choose **Download model**. Android asks you to choose a folder. The files stay there if you reinstall ggtts. One progress bar covers all the files. If you stop, files that have finished stay. The published download checks pinned sizes and hashes. Windows uses the engine cache or desktop paths. Android published downloads require a shared folder grant. Verified files already present can be reused, including eligible Android private-cache files copied into the shared folder. For manual selection, use the matching Qwen talker and codec, the Kitten LM, S3Gen and prepared voice, or the VoxCPM model GGUF. Android stores the selected provider document URIs. On Windows, select the local files by path.

Wait for preparation to finish with the selected voice before reading offline. If Android loses access, restore or reselect the folder and retry. If the installation stays unavailable, use the explicit **Download model again** action. It clears the unavailable entry, rechecks the folder and downloads missing files. A failed folder change preserves the prior settings and inventory. For a missing or invalid manual voice, return to Settings and supply a complete compatible set.

### Update the Android app

Open **Settings** and choose **Check for updates** under **App version**. If there is a newer release, choose **Update**. ggtts downloads the APK from its GitHub release and checks its size and SHA-256. Android then asks you to confirm. The first time, choose **Open Android settings** and allow ggtts to install apps. Keep ggtts open during the download. It does not start the installation while it is reading, playing or exporting, or after you leave Settings. In that case, return to Settings afterwards and choose **Install**. Saved reads and settings stay, but text you typed in the Reader does not, so copy it first.

**Check once a day** is off by default. When it is on, ggtts asks GitHub for the latest version when it opens, at most once a day, and marks the Settings button if there is one. It never downloads an update by itself. On Windows, download new versions from the [latest release](https://github.com/dandelion-love/ggtts/releases/latest).

To see which version you have, tap the information icon in the Reader. The version and build number are at the top of the page.

### When a model has a newer version

An update of the app does not change the model on your device. The reader goes on with the files you have, without a network. When there is a newer version, **Settings** shows one line above the models, such as "v0.0.6 adds Mandarin. 1.30 GB.", and an **Update** button. Nothing is downloaded before you press it, and only the files that changed are downloaded. If the update stops or fails, the reader goes on with the model you had.

After the update both versions are in the list, and you can choose either one. The app does not delete the old file. If you no longer want it, delete the file with v0.0.5 in its name from your model folder on Android. On Windows, [the download page](../model-downloads.md#moving-from-v005-to-v006) says where it is. Saved reads made with the old version still play.

[File roles](../../android/README.md) · [Download pins and cache](../model-downloads.md) · [Read or render a passage](reader.md)

<!-- journey:start -->

## Journey through Install and prepare a voice

```mermaid
flowchart TD
  step_catalog["Choose a published model"]
  step_offer["See that a newer version is available"]
  step_update["Update the model"]
  step_keep["Go on after an update that did not finish"]
  step_download["Grant a folder and download"]
  step_verify["Verify published files"]
  step_manual["Supply matching local files"]
  step_voice["Supply a prepared Kitten voice"]
  step_cache["Reuse verified files"]
  step_ready["Prepare the selected release"]
  step_recover["Recover the previous selection"]
  step_retry["Explicitly redownload"]
  step_catalog -->|The model has a newer version| step_offer
  step_offer -->|Press Update| step_update
  step_update -->|Stopped or failed| step_keep
  step_keep -->|Try again| step_update
  step_update -->|Files verified| step_ready
  step_catalog -->|Files missing on Android| step_download
  step_catalog -->|Desktop download| step_verify
  step_catalog -->|Choose manual files| step_manual
  step_catalog -->|Kitten selected| step_voice
  step_voice -->|Save selection| step_catalog
  step_voice -->|Use manual files| step_manual
  step_download -->|Folder granted| step_verify
  step_verify -->|Files verified| step_ready
  step_catalog -->|Use existing folder| step_cache
  step_cache -->|Download missing files| step_download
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
| Choose a published model | — | [Choose a published model](setup.feature#L4) | [Flutter](../../apps/flutter/test/settings_page_test.dart#L510) — Injected catalog and settings. | [Emulator](walk-model-choices.png) [origin](../../apps/flutter/tool/happy_path.py) |
| See that a newer version is available | — | [See that a newer version is available](setup.feature#L10) | [Flutter](../../apps/flutter/test/settings_page_test.dart#L1335) — English and Traditional Chinese widget tests with two model versions and small stand-in files. | — |
| Update the model | — | [Update the model](setup.feature#L17) | [Flutter](../../apps/flutter/test/model_update_test.dart#L203) — App test with stand-in Android channels and small files. No real download or phone. | — |
| Go on after an update that did not finish | — | [Go on after an update that did not finish](setup.feature#L24) | [Source](../../apps/flutter/test/model_update_test.dart#L278) — One app test for each cause: failed, out of space, unreadable, stopped. Stand-in Android channels. | — |
| Grant a folder and download | — | [Grant a folder and download](setup.feature#L30) | [Source](../../apps/flutter/integration_test/app_flows_test.dart#L1210) — Fresh-install integration fixture. A declaration does not establish a run on this revision. | [Emulator](walk-first-launch.png) [origin](../../apps/flutter/tool/happy_path.py) |
| Verify published files | — | [Verify published files](setup.feature#L37) | [Flutter](../../apps/flutter/test/android_shared_model_storage_test.dart#L151) — Mock channel. Real-provider revocation and recovery were not observed here. | — |
| Supply matching local files | — | [Supply matching local files](setup.feature#L43) | [Flutter](../../apps/flutter/test/settings_page_test.dart#L879) — Injected Android picker. Desktop path selection is documented separately. | — |
| Supply a prepared Kitten voice | — | [Supply a prepared Kitten voice](setup.feature#L49) | [Flutter](../../apps/flutter/test/settings_page_test.dart#L421) — Widget checks selection, not reference recording or inference. | — |
| Reuse verified files | — | [Reuse verified files](setup.feature#L55) | [Flutter](../../apps/flutter/test/shared_model_install_test.dart#L146) — Injected document lookup and persisted inventory. No physical provider run. | — |
| Prepare the selected release | — | [Prepare the selected release](setup.feature#L62) | [Source](../flutter-reader-design.md#L23) — Recorded Windows inference for one model and short passage. | — |
| Recover the previous selection | — | [Recover the previous selection](setup.feature#L68) | [Flutter](../../apps/flutter/test/shared_model_recovery_ui_test.dart#L123) — Simulated folder access. Revoking a real grant and recovering an incomplete voice together remain unobserved. | — |
| Explicitly redownload | — | [Explicitly redownload](setup.feature#L74) | [Flutter](../../apps/flutter/test/shared_model_recovery_ui_test.dart#L203) — UI recovery with injected storage. | — |

[Journey source](setup.json) · [How to update](README.md)

<!-- journey:end -->
