# Reader acceptance for v1.0.14

[Release epic #1197](https://github.com/dandelion-love/ggtts/issues/1197) · [Journey catalogue](../journeys/README.md)

Candidate source is `918e045c`. Baseline is the peeled v1.0.12 commit `6cc45600`. These results describe the fixtures below. A later build needs its own results.

| Journey | Failure on v1.0.12 | Corrected outcome | Boundary |
| --- | --- | --- | --- |
| [Licences](../journeys/preferences.md) | Hong Kong Settings had no Licences entry. The reader info icon showed a summary. | Settings opened the bundled MIT notice and copyright. | Flutter widgets and real assets |
| [Returning user](../journeys/setup.md) | Fresh inventory plus populated folder reported a download required. No reuse action on the fresh Android reader. | Two verified files leased, no download or provider write. Reuse button enabled in the v1.0.13 reader. | Mock document provider and separate Android 14 APK UI dumps |
| [Clone then Speak](../journeys/cloning.md) | Use invalidated the shared files before Speak. | Worker received the selected voice and still-open files, then the UI reached Ready to save. | Actual reader and resident protocol, simulated descriptors and audio |
| [Large book](../journeys/books.md) | Speak and Render each sent 204,026 characters. | Both sent the selected 26 characters. | Real Flutter request, simulated import and worker. No acoustic timing claim. |
| [Upgrade](signing.md) | Android 14 rejected the published v1.0.11 → v1.0.12 update with INSTALL_FAILED_UPDATE_INCOMPATIBLE. | Two temporary reader copies signed with the permanent key passed the same signer check. [Isolated update retained Hong Kong Chinese](https://github.com/dandelion-love/ggtts/issues/1064#issuecomment-7845237582). | First two public permanent-key releases still pending [#1194](https://github.com/dandelion-love/ggtts/issues/1194). |

## Reproduce

From the repository root with Flutter dependencies cached, run these commands. The historical replay needs the v1.0.12 commit locally. CI runs the current assertions before Flutter packaging. A missing test, skipped case, runner error or timeout cannot pass.

```sh
(cd apps/flutter && flutter pub get && flutter gen-l10n)
python3 scripts/replay_reader_112.py
python3 scripts/reader_acceptance.py
```

The replay extracts the original Flutter app into a temporary directory. All five Flutter cases must fail for their expected reasons. The old folder API has no discovery function. The test-only adapter reloads the preferred inventory exactly as the [old caller](https://github.com/dandelion-love/ggtts/blob/v1.0.12/apps/flutter/lib/main.dart) did and exercises its original installer. The candidate calls the production discovery function. No production file is patched. This proves the decision to download, not network traffic on a physical device.

On an isolated English Android instance, launch a fresh install of each reader separately and capture the initial UI with UI Automator. Run `python3 scripts/check_reader_folder_ui.py reader.xml` against each dump. Keep dumps private. For updates, use the actual Flutter downloads and GitHub SHA-256 digests, with Build Tools on PATH.

```sh
python3 scripts/check_reader_upgrade.py previous.apk "$PREVIOUS_SHA256" candidate.apk "$CANDIDATE_SHA256"
```

The two historical digests are `5027de746a1b7c074dd1ef72719e8601734b0b2b7057bf9b5e8501635dcf2783` (v1.0.11) and `5a31fcfae0ab1d708ad68456da136993288298b42d75a1beda1a204a6412da9d` (v1.0.12). Expect incompatible signers. For future releases require the pinned signer and a real update preserving settings. Never treat the one-time migration from debug keys as a successful upgrade.

## Time budget

The [release timings](https://github.com/dandelion-love/ggtts/releases/download/v1.0.13/release-timings.json) span 2h19m05s. The 10m13s host CUDA gate overlapped promotion. Adding it to elapsed time would double-count it.

| Stage | Elapsed | What controlled the finish |
| --- | ---: | --- |
| [Notes and waiver](https://github.com/dandelion-love/ggtts/actions/runs/50230804355) | 34m55s | A workflow edit selected Flutter packaging, finishing 33m50s after CI started. |
| [Promotion](https://github.com/dandelion-love/ggtts/actions/runs/50235314005) | 45m35s | CUDA finished at 44m40s, Android at 28m23s. |
| [Tag build](https://github.com/dandelion-love/ggtts/actions/runs/50241343011) | 57m08s | CUDA took 42m15s. The Linux lock test failure delayed the retry until after CUDA smoke. See [#1189](https://github.com/dandelion-love/ggtts/issues/1189). |

The candidate host suite took 10.0s and 7.7s on two runs with dependencies installed. This is a separate measurement from end-to-end Android acceptance. The exact changelog and digest pair now avoids two CPU builds and the planted ceiling probe on rc PRs. Frozen-note verification still runs. Mixed changes including the v1.0.13 workflow edit stay ineligible.

For v1.0.14 put release evidence and packaging changes through normal review early. Keep final notes and their checksum together. Measure all stages again before claiming a saving. Reusing a trusted, tree-matched CUDA build ([#962](https://github.com/dandelion-love/ggtts/issues/962)) alone cannot remove the concurrent Android build. Earlier availability ([#856](https://github.com/dandelion-love/ggtts/issues/856)) and avoiding redundant historical checks ([#680](https://github.com/dandelion-love/ggtts/issues/680)) remain distinct decisions. The sub-hour target is unproven.
