# v1.0.12 live reader benchmark

The Galaxy Z Fold5 and Galaxy Tab S9 each completed 24 scored passages. The profiles started after cooldown and exclude warm-up. This guide compares their measurements with the corresponding v1.0.11 reference runs.

First renderer piece uses the render-stream clock. First software handoff uses the reader clock. The trace estimates retained onset and delivery shortages from the software timeline. No acoustic onset was measured.

## Capture history

The release profiles use app and native revision [28c1e343](https://github.com/dandelion-love/ggtts/commit/28c1e3432238f240c7ae7451f4a2d8c1ed38ad14), with the isolated benchmark runner and its screenshot pagination overlay. See [capture provenance](capture-provenance.json). A preliminary Fold5 profile before localization completed on 34b04cb3 and is excluded here. The first attempt on the localized Fold5 build stopped during cooldown when a device query failed, before any scored read. A fresh run completed the full profile. The Tab S9 completed on its first attempt with this build.

The [paired playback probe](../../../docs/android/data/playback-tabs9-v1.0.12) and [language switch](../../../docs/android/data/language-tabs9-v1.0.12) document separate instrumented builds and their limitations.

## Galaxy Z Fold5 (SM-F946W)

[Live benchmark JSON](benchmark-fold5.json) · [offline replay](timing-replay-replayed/index.html)

Attempt reference-1. Capture 2026-12-17T07:14:48.999668+00:00 to 2026-12-17T07:30:30.631799+00:00. Battery 31.6 °C at profile start and 37.7 °C at end. Android thermal status 0 → 1.
App source: 28c1e3432238f240c7ae7451f4a2d8c1ed38ad14. Native source: 28c1e3432238f240c7ae7451f4a2d8c1ed38ad14. Native ggtts FFI SHA-256: a735c6903b1c6b0b99f3f76cca2fe2393232d706efd6243d0407932c85a3d641.
Observed model hk-cantonese-1.7b, voice hk_voice_343, decoder litert-gpu-fp16. Live reference gate disposition: incomplete.

**Details screenshots** · [1](benchmark-fold5-details-1.png) · [2](benchmark-fold5-details-2.png) · [3](benchmark-fold5-details-3.png)

The table gives reference medians and worst observations. The final column pairs identical fixture labels.

| Measure | v1.0.11 median / worst | v1.0.12 median / worst | Paired median change |
| --- | ---: | ---: | ---: |
| First renderer piece | 7.862 s / 14.247 s | 7.179 s / 12.846 s | -0.490 s |
| First software handoff | 8.001 s / 14.337 s | 7.306 s / 12.995 s | -0.511 s |
| Estimated retained start | 7.896 s / 15.908 s | 7.830 s / 16.191 s | -0.490 s |
| Longest legacy callback gap | 0.000 s / 0.909 s | 0.000 s / 0.827 s | 0.000 s |
| Largest modeled shortage | 0.000 s / 1.014 s | 0.000 s / 0.928 s | 0.000 s |
| Per-read legacy RTF | 0.872 / 1.483 | 0.866 / 1.438 | -0.030 |

Standalone capture used Android 17, 1812x2176 pixels and USB power. Observed AP 32.9 → 42.9 °C from cooldown completion to the host end sample. The [capture provenance](capture-provenance.json) pins the isolated APK and tested flow overlay.

Aggregate retained RTF uses summed measured generation milliseconds divided by summed retained audio milliseconds.
v1.0.11 0.838 (451254 / 538680 ms) · v1.0.12 0.819 (441156 / 538920 ms).
The trace contains 123 output-observation rows and 116 rows with an observed track cursor. Speaker presentation remains unknown.

- First renderer piece above 10 s: hk-150-a (12463 ms), hk-030-b (12846 ms), hk-030-a (10039 ms).
- First software handoff above 10 s: hk-150-a (12678 ms), hk-030-b (12995 ms), hk-030-a (10155 ms).
- Estimated retained start above 10 s: hk-150-a (16191 ms), hk-150-c (12093 ms), hk-030-b (12844 ms), hk-030-a (10037 ms), hk-150-b (12142 ms).
- Longest legacy callback gap above 800 ms: hk-100-b (827 ms).
- Largest modeled shortage above 800 ms: hk-100-b (928 ms).

## Galaxy Tab S9 (SM-X710)

[Live benchmark JSON](benchmark-tabs9.json) · [offline replay](timing-replay-replayed/index.html)

Attempt reference-1. Capture 2026-12-17T07:14:24.054962+00:00 to 2026-12-17T07:29:06.065105+00:00. Battery 26.1 °C at profile start and 26.7 °C at end. Android thermal status 0 → 0.
App source: 28c1e3432238f240c7ae7451f4a2d8c1ed38ad14. Native source: 28c1e3432238f240c7ae7451f4a2d8c1ed38ad14. Native ggtts FFI SHA-256: a735c6903b1c6b0b99f3f76cca2fe2393232d706efd6243d0407932c85a3d641.
Observed model hk-cantonese-1.7b, voice hk_voice_343, decoder litert-gpu-fp16. Live reference gate disposition: incomplete.

**Details screenshots** · [1](benchmark-tabs9-details-1.png) · [2](benchmark-tabs9-details-2.png)

The table gives reference medians and worst observations. The final column pairs identical fixture labels.

| Measure | v1.0.11 median / worst | v1.0.12 median / worst | Paired median change |
| --- | ---: | ---: | ---: |
| First renderer piece | 6.069 s / 9.543 s | 5.942 s / 9.942 s | 0.059 s |
| First software handoff | 6.130 s / 9.617 s | 6.006 s / 10.017 s | 0.054 s |
| Estimated retained start | 6.579 s / 9.538 s | 6.487 s / 9.941 s | 0.059 s |
| Longest legacy callback gap | 0.000 s / 0.065 s | 0.000 s / 0.087 s | 0.000 s |
| Largest modeled shortage | 0.000 s / 0.135 s | 0.000 s / 0.140 s | 0.000 s |
| Per-read legacy RTF | 0.679 / 1.263 | 0.676 / 1.039 | 0.005 |

Standalone capture used Android 16, 1600x2560 pixels and USB power. Observed AP 28.5 → 38.4 °C from cooldown completion to the host end sample. The [capture provenance](capture-provenance.json) pins the isolated APK and tested flow overlay.

Aggregate retained RTF uses summed measured generation milliseconds divided by summed retained audio milliseconds.
v1.0.11 0.682 (367531 / 538920 ms) · v1.0.12 0.682 (367805 / 538920 ms).
The trace contains 123 output-observation rows and 122 rows with an observed track cursor. Speaker presentation remains unknown.

- First renderer piece above 10 s: none.
- First software handoff above 10 s: hk-030-b (10017 ms).
- Estimated retained start above 10 s: none.
- Longest legacy callback gap above 800 ms: none.
- Largest modeled shortage above 800 ms: none.

## Verify the evidence

[Per-read comparison](reference-comparison.json) · [Screenshot ZIP](benchmark-screens.zip) · [Timing replay ZIP](timing-replay.zip) · [SHA-256 inventory](SHA256SUMS.txt) · [Timing manifest](timing-replay/manifest.json) · [Device summary](timing-replay-replayed/device-summary.json)

Extract the timing replay ZIP and open timing-replay-replayed/index.html. To regenerate the timing reports offline, run this from the extracted root with Python 3 and the Dart SDK:

    python apps/flutter/tool/verify_read_timing_replay.py --bundle timing-replay --out timing-replay-replayed --dart /path/to/dart
