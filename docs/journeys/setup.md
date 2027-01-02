# Install and prepare a voice

Open **Settings**, choose a published model and press **Apply and reload**. The Qwen3-TTS 1.7B card gives you the latest version in 4-bit, which suits most people. For the 8-bit file or an older version, select the card and open **Version and size**. If the files are not on your device, the reader tells you the size and asks before it downloads them. The [publisher’s language lists](https://huggingface.co/jmtl/hk-cantonese-cc0-qwen3-tts-GGUF#asking-for-a-language) are there too, before you download. Both v0.0.6 files include Cantonese, Mandarin and English. The 4-bit file lists eight languages. The 8-bit file adds Japanese, Portuguese and Italian. The reader can offer more choices than the publisher lists for a particular file. Cantonese is the default. The smaller 0.6B is a pre-release with more reading errors. For Kitten, select a prepared voice JSON before downloading. VoxCPM2 can start with a generated voice. Expand the model row after loading to choose a voice, use a saved clip, or describe the voice. [Reference setup](cloning.md) covers permission and transcripts.

<img src="walk-first-launch.png" width="270" alt="First launch: one card with the voice, its size, Download model, and two quieter buttons for an existing folder and another model">

After you reinstall ggtts on Android, the Reader may say that it needs permission to open the model folder again. Choose **Allow folder access** and pick the same folder. Your model files are still there, and nothing is downloaded again. If the Reader offers **Use existing folder** instead, choose that and select the folder directly containing the published files. The app checks original filenames and ggtts-generated names against the expected size and SHA-256. A complete set loads offline. If any files are missing or different, choose **Download missing model files**. Existing files stay in place.

For a new installation without any files, the Reader shows one card: the voice, its size and **Download model**. The text, the sound controls and **Speak** come when the model is ready. Text that another app shared waits until then. Windows shows the same card, without the folder. If you leave Android's folder picker or stop the download, the card says so and you can try again. Choose **Download model** to begin. Android asks you to choose a folder. The files stay there if you reinstall ggtts. One progress bar covers all the files. If you stop, files that have finished stay. The published download checks pinned sizes and hashes. Windows uses the engine cache or desktop paths. Android published downloads require a shared folder grant. Verified files already present can be reused, including eligible Android private-cache files copied into the shared folder. For manual selection, use the matching Qwen talker and codec, the Kitten LM, S3Gen and prepared voice, or the VoxCPM model GGUF. Android stores the selected provider document URIs. On Windows, select the local files by path.

Wait for preparation to finish with the selected voice before reading offline. If Android loses access, restore or reselect the folder and retry. If the installation stays unavailable, use the explicit **Download model again** action. It clears the unavailable entry, rechecks the folder and downloads missing files. A failed folder change preserves the prior settings and inventory. For a missing or invalid manual voice, return to Settings and supply a complete compatible set. If a file that you choose by hand has the name of a file in a published 1.7B model, the reader compares its size and SHA-256 with the published ones, and refuses a damaged or changed copy. This reads the whole file, which takes longer for a large one. Files with other names are not compared.

### Update the Android app

Open **Settings**, scroll to **App version** below the models, and choose **Check for updates**. If there is a newer release, choose **Update**. ggtts downloads the APK from its GitHub release and checks its size and SHA-256. Android then asks you to confirm. The first time, choose **Open Android settings** and allow ggtts to install apps. The download goes on if you switch to another app, and a notification shows its progress. It ends if you swipe ggtts away. ggtts does not start the installation while it is reading, playing or exporting, or after you leave Settings. In that case, a notification says that the update is ready. Return to Settings and choose **Install**. Saved reads and settings stay, but text you typed in the Reader does not, so copy it first.

**Check once a day** is off by default. When it is on, ggtts asks GitHub for the latest version when it opens, at most once a day, and marks the Settings button if there is one. It never downloads an update by itself. On Windows, download new versions from the [latest release](https://github.com/dandelion-love/ggtts/releases/latest).

To see which version you have, open **Settings** and choose **About ggtts** at the end of the page. The version and build number are at the top of the page.

### When a model has a newer version

An update of the app does not change the model on your device. The reader goes on with the files you have, without a network. When there is a newer version, **Settings** shows one line above the models, such as "v0.0.6 adds Mandarin. 1.30 GB.", and an **Update** button. Nothing is downloaded before you press it, and only the files that changed are downloaded. If the update stops or fails, the reader goes on with the model you had.

After the update you can go back to the older version under **Version and size** on the model's card. The app does not delete the old file. If you no longer want it, delete the file with v0.0.5 in its name from your model folder on Android. On Windows, [the download page](../model-downloads.md#moving-from-v005-to-v006) says where it is. Saved reads made with the old version still play.

[File roles](../../android/README.md) · [Download pins and cache](../model-downloads.md) · [Read or render a passage](reader.md)

<!-- journey:start -->

## Journey through Install and prepare a voice

```mermaid
flowchart TD
  step_catalog["Choose a published model"]
  step_versions["Choose another version or size"]
  step_ask["Be asked before a download"]
  step_offer["See that a newer version is available"]
  step_update["Update the model"]
  step_keep["Go on after an update that did not finish"]
  step_download["Grant a folder and download"]
  step_verify["Verify published files"]
  step_manual["Supply matching local files"]
  step_voice["Supply a prepared Kitten voice"]
  step_cache["Reuse verified files"]
  step_ready["Prepare the selected release"]
  step_allow["Allow the model folder again"]
  step_recover["Recover the previous selection"]
  step_retry["Explicitly redownload"]
  step_catalog -->|Open Version and size| step_versions
  step_versions -->|Apply and reload| step_ask
  step_catalog -->|Files missing| step_ask
  step_ask -->|Download| step_verify
  step_ask -->|Not now| step_ready
  step_catalog -->|The model has a newer version| step_offer
  step_offer -->|Press Update| step_update
  step_update -->|Stopped or failed| step_keep
  step_keep -->|Try again| step_update
  step_update -->|Files verified| step_ready
  step_catalog -->|Files missing on Android| step_download
  step_catalog -->|Desktop download| step_verify
  step_catalog -->|Choose manual files| step_manual
  step_catalog -->|Kitten selected| step_voice
  step_voice -->|Apply and reload| step_catalog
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
  step_ready -->|App reinstalled| step_allow
  step_allow -->|Same folder allowed| step_ready
```

Open **Journeys → Setup** in [Widgetbook](../../apps/widgetbook/README.md). Story links show the generated Dart entries. A dash means no standalone story or capture. Device captures come from instrumented builds. Test links identify checks, not run results.

| Step | Widgetbook | Acceptance example | Evidence | Capture |
| --- | --- | --- | --- | --- |
| Choose a published model | — | [Choose a published model](setup.feature#L4) | [Flutter](../../apps/flutter/test/settings_page_test.dart#L636) — Injected catalog and settings. | [Emulator](walk-model-choices.png) [origin](../../apps/flutter/tool/happy_path.py) |
| Choose another version or size | — | [Choose another version or size](setup.feature#L11) | [Flutter](../../apps/flutter/test/settings_page_test.dart#L1539) — English and Traditional Chinese widget tests with stand-in files. | — |
| Be asked before a download | — | [Be asked before a download](setup.feature#L18) | [Source](../../apps/flutter/test/model_update_test.dart#L488) — App test with stand-in Android channels and small files. No real download or phone. | — |
| See that a newer version is available | — | [See that a newer version is available](setup.feature#L25) | [Flutter](../../apps/flutter/test/settings_page_test.dart#L1423) — Widget test with two releases and injected sizes. | — |
| Update the model | — | [Update the model](setup.feature#L32) | [Flutter](../../apps/flutter/test/model_update_test.dart#L274) — App test with stand-in Android channels and small files. No real download or phone. | — |
| Go on after an update that did not finish | — | [Go on after an update that did not finish](setup.feature#L39) | [Source](../../apps/flutter/test/model_update_test.dart#L349) — One app test for each cause: failed, out of space, unreadable, stopped. Stand-in Android channels. | — |
| Grant a folder and download | [Set up the first voice](../../apps/widgetbook/lib/setup.g.dart#L7) | [Grant a folder and download](setup.feature#L45) | [Source](../../apps/flutter/integration_test/app_flows_test.dart#L1207) — Fresh-install integration fixture. A declaration does not establish a run on this revision. | [Emulator](walk-first-launch.png) [origin](../../apps/flutter/tool/happy_path.py) |
| Verify published files | — | [Verify published files](setup.feature#L52) | [Flutter](../../apps/flutter/test/android_shared_model_storage_test.dart#L151) — Mock channel. Real-provider revocation and recovery were not observed here. | — |
| Supply matching local files | — | [Supply matching local files](setup.feature#L58) | [Flutter](../../apps/flutter/test/settings_page_test.dart#L1067) — Injected Android picker. Desktop path selection is documented separately. | — |
| Supply a prepared Kitten voice | — | [Supply a prepared Kitten voice](setup.feature#L64) | [Flutter](../../apps/flutter/test/settings_page_test.dart#L550) — Widget checks selection, not reference recording or inference. | — |
| Reuse verified files | — | [Reuse verified files](setup.feature#L70) | [Flutter](../../apps/flutter/test/shared_model_install_test.dart#L146) — Injected document lookup and persisted inventory. No physical provider run. | — |
| Prepare the selected release | — | [Prepare the selected release](setup.feature#L77) | [Source](../flutter-reader-design.md#L23) — Recorded Windows inference for one model and short passage. | — |
| Allow the model folder again | — | [Allow the model folder again](setup.feature#L83) | [Flutter](../../apps/flutter/test/shared_model_recovery_ui_test.dart#L186) — Injected storage. The emulator walk repeats it with a reinstalled app and restored files. | — |
| Recover the previous selection | — | [Recover the previous selection](setup.feature#L89) | [Flutter](../../apps/flutter/test/shared_model_recovery_ui_test.dart#L141) — Simulated folder access. Revoking a real grant and recovering an incomplete voice together remain unobserved. | — |
| Explicitly redownload | — | [Explicitly redownload](setup.feature#L95) | [Flutter](../../apps/flutter/test/shared_model_recovery_ui_test.dart#L316) — UI recovery with injected storage. | — |

[Journey source](setup.json) · [How to update](README.md)

<!-- journey:end -->
