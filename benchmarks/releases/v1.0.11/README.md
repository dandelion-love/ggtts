# v1.0.11 live reader benchmark

Both Android reference devices completed the 24 public passages with captured timing traces. Each profile starts after cooling and includes an unscored warm-up. The timing manifest records the app and native source revisions. The standalone capture receipt identifies the installed test APK and the screenshot pagination overlay.

The renderer first-piece interval starts at the render stream. Software handoff starts at the read tap. Estimated retained onset and modeled shortages use the delivery timeline. Speaker presentation remains unknown. The [resident controls](https://github.com/dandelion-love/ggtts/pull/1081) compare v1.0.10 with earlier integrated build a01873f0 and include same-build variation.

## Galaxy Z Fold5 (SM-F946W)

[Live benchmark JSON](benchmark-fold5.json) · [offline replay](timing-replay-replayed/index.html)

Attempt reference-1. Capture 2026-12-16T16:11:11.524798+00:00 to 2026-12-16T16:27:06.933948+00:00. Battery 30.2 °C at profile start and 39.4 °C at end. Android thermal status 0 → 1.
App source: 7380677f28f34ca10913c6454c17745ac6aaf22d. Native source: 7380677f28f34ca10913c6454c17745ac6aaf22d. Native ggtts FFI SHA-256: bc3011035b6aed9b63508bc9897c2c0a8a64c59e75baaa63146903a92d4c52e3.
Observed model hk-cantonese-1.7b, voice hk_voice_343, decoder litert-gpu-fp16. Live reference gate disposition: incomplete.

**Details screenshots** · [1](benchmark-fold5-details-1.png) · [2](benchmark-fold5-details-2.png) · [3](benchmark-fold5-details-3.png)

The table gives reference medians and worst observations. The final column pairs identical fixture labels.

| Measure | v1.0.10 median / worst | New median / worst | Paired median change |
| --- | ---: | ---: | ---: |
| First renderer piece | 7.274 s / 13.176 s | 7.862 s / 14.247 s | 0.076 s |
| First software handoff | 7.357 s / 13.288 s | 8.001 s / 14.337 s | 0.098 s |
| Estimated retained start | 8.002 s / 16.199 s | 7.896 s / 15.908 s | 0.076 s |
| Longest legacy callback gap | 0.000 s / 1.072 s | 0.000 s / 0.909 s | 0.000 s |
| Largest modeled shortage | 0.000 s / 1.130 s | 0.000 s / 1.014 s | 0.000 s |
| Per-read legacy RTF | 0.849 / 1.557 | 0.872 / 1.483 | 0.006 |

Standalone capture used Android 17, 1812x2176 pixels and USB power. Observed AP 31.0 → 43.3 °C from cooldown completion to the host end sample. The [capture provenance](capture-provenance.json) pins the isolated APK and tested flow overlay.

Aggregate retained RTF uses summed measured generation milliseconds divided by summed retained audio milliseconds.
v1.0.10 0.828 (445996 / 538920 ms) · new 0.838 (451254 / 538680 ms).
The trace contains 123 output-observation rows and 116 rows with an observed track cursor. Speaker presentation remains unknown.

- First renderer piece above 10 s: hk-060-c (10031 ms), hk-060-b (10396 ms), hk-150-a (12348 ms), hk-030-b (14247 ms), hk-030-a (12349 ms).
- First software handoff above 10 s: hk-060-c (10152 ms), hk-030-c (10076 ms), hk-060-b (10489 ms), hk-150-a (12578 ms), hk-030-b (14337 ms), hk-030-a (12471 ms).
- Estimated retained start above 10 s: hk-060-c (10029 ms), hk-060-b (10394 ms), hk-150-a (15908 ms), hk-150-c (15144 ms), hk-030-b (14245 ms), hk-030-a (12347 ms), hk-150-b (14456 ms).
- Longest legacy callback gap above 800 ms: hk-100-b (909 ms).
- Largest modeled shortage above 800 ms: hk-100-b (1014 ms).

## Galaxy Tab S9 (SM-X710)

[Live benchmark JSON](benchmark-tabs9.json) · [offline replay](timing-replay-replayed/index.html)

Attempt reference-1. Capture 2026-12-16T15:46:43.815276+00:00 to 2026-12-16T16:01:28.025753+00:00. Battery 26.3 °C at profile start and 28.2 °C at end. Android thermal status 0 → 0.
App source: 7380677f28f34ca10913c6454c17745ac6aaf22d. Native source: 7380677f28f34ca10913c6454c17745ac6aaf22d. Native ggtts FFI SHA-256: bc3011035b6aed9b63508bc9897c2c0a8a64c59e75baaa63146903a92d4c52e3.
Observed model hk-cantonese-1.7b, voice hk_voice_343, decoder litert-gpu-fp16. Live reference gate disposition: incomplete.

**Details screenshots** · [1](benchmark-tabs9-details-1.png) · [2](benchmark-tabs9-details-2.png)

The table gives reference medians and worst observations. The final column pairs identical fixture labels.

| Measure | v1.0.10 median / worst | New median / worst | Paired median change |
| --- | ---: | ---: | ---: |
| First renderer piece | 6.181 s / 10.878 s | 6.069 s / 9.543 s | -0.135 s |
| First software handoff | 6.259 s / 10.990 s | 6.130 s / 9.617 s | -0.122 s |
| Estimated retained start | 6.644 s / 10.875 s | 6.579 s / 9.538 s | -0.152 s |
| Longest legacy callback gap | 0.000 s / 0.167 s | 0.000 s / 0.065 s | 0.000 s |
| Largest modeled shortage | 0.000 s / 0.229 s | 0.000 s / 0.135 s | 0.000 s |
| Per-read legacy RTF | 0.694 / 1.132 | 0.679 / 1.263 | -0.022 |

Standalone capture used Android 16, 1600x2560 pixels and USB power. Observed AP 27.9 → 39.0 °C from cooldown completion to the host end sample. The [capture provenance](capture-provenance.json) pins the isolated APK and tested flow overlay.

Aggregate retained RTF uses summed measured generation milliseconds divided by summed retained audio milliseconds.
v1.0.10 0.703 (378775 / 538920 ms) · new 0.682 (367531 / 538920 ms).
The trace contains 123 output-observation rows and 123 rows with an observed track cursor. Speaker presentation remains unknown.

- First renderer piece above 10 s: none.
- First software handoff above 10 s: none.
- Estimated retained start above 10 s: none.
- Longest legacy callback gap above 800 ms: none.
- Largest modeled shortage above 800 ms: none.

## Files and offline verification

[Reference comparison JSON](reference-comparison.json) · [Screenshot ZIP](benchmark-screens.zip) · [Timing replay ZIP](timing-replay.zip) · [SHA-256 inventory](SHA256SUMS.txt) · [Timing manifest](timing-replay/manifest.json) · [Device summary](timing-replay-replayed/device-summary.json)

Extract timing-replay.zip and open timing-replay-replayed/index.html. From the extracted directory, run the verifier with Python 3 and the Dart SDK executable:

    python apps/flutter/tool/verify_read_timing_replay.py --bundle timing-replay --out timing-replay-replayed --dart /path/to/dart

The verifier regenerates and checks the offline reports without a phone or model. The promotion gate uses its own broader device and host evidence.

## Release timings

Published December 17, 2026 UTC. The table comes from the promotion gate receipt and the attested release timing asset. [Promotion gate receipt](https://github.com/dandelion-love/ggtts/issues/1057/artifacts/3) and [published timing JSON](https://github.com/dandelion-love/ggtts/releases/download/v1.0.11/release-timings.json).

The device gate passed all 12 functional flows. The maintainer waived two Fold5 speed comparisons for this release. [Promotion gate receipt](https://github.com/dandelion-love/ggtts/issues/1057/artifacts/3).

| Stage | Started (UTC) | Finished (UTC) | Time (h:mm:ss) | Source |
|---|---|---|---|---|
| Device gate | 2026-12-17T02:52:41Z | 2026-12-17T03:59:04Z | 1:06:23 | device report |
| CUDA gate | 2026-12-17T04:11:55Z | 2026-12-17T04:23:35Z | 0:11:40 | rc_gate |
| Changelog | 2026-12-16T16:34:00Z | 2026-12-16T16:49:08Z | 0:15:08 | git |
| Promotion | 2026-12-17T04:25:25Z | 2026-12-17T05:24:41Z | 0:59:16 | git |
| Release build | 2026-12-17T05:25:05Z | 2026-12-17T06:06:09Z | 0:41:04 | release workflow |
| Asset upload | 2026-12-17T06:06:34Z | 2026-12-17T06:06:53Z | 0:00:19 | release workflow |

Total: 13:32:53 from the first recorded start to the last recorded end; the 6 recorded stages took 3:13:50 between them.
