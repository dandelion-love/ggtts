# v1.0.10 live reading

**What was playing?** The public Cantonese passage `hk-100-b` describes an air conditioner that keeps leaking and the choice between repairing and replacing it. It has 98 Unicode characters. Both reference devices used the default voice `hk_voice_343` and LiteRT GPU decoder. The planned text is available for inspection. The bundle contains no audio.

| Read | First retained sample, estimated | Largest estimated shortage | Legacy callback gap | Trace |
|---|---:|---:|---:|---|
| [Galaxy Z Fold5](timing-replay-replayed/reads/fold5/reference-1/hk-100-b.svg) | 8,029 ms | 854 ms | 760 ms | [JSON](timing-replay-replayed/reads/fold5/reference-1/hk-100-b.json) |
| [Galaxy Tab S9](timing-replay-replayed/reads/tabs9/reference-1/hk-100-b.svg) | 6,305 ms | 229 ms | 167 ms | [JSON](timing-replay-replayed/reads/tabs9/reference-1/hk-100-b.json) |

Download [timing-replay.zip](https://github.com/dandelion-love/ggtts/releases/download/v1.0.10/timing-replay.zip), extract it, then open `timing-replay-replayed/index.html`. Select the device and fixture. Choose a piece to highlight its planned words. The blue tick marks when the piece was needed. The dot marks its arrival. The table reports exact values. A gap in this model estimates starvation at the delivery boundary. Speaker presentation remains unknown.

**Decision.** Keep the shipped scheduling policy. [Six controlled runs](policy-comparison.md) found that earlier starts also introduced waits over 800 ms on both devices. Inspect the [paired measurements](policy-measurements.json) and [tracing overhead](trace-overhead.md).

## Reading the results

All 48 reads completed. The final release gate passed all 11 Fold5 functional flows and waived the separate speed comparison only. Four speed comparisons missed their bars. The details are in [Release timings](#release-timings). The screenshots come from the isolated debug integration app and show its debug ribbon.

The measured revision `1c0bb577` has the same Git tree as the merge into rc at `9272bda8`. Each device ran the 24 public passages with default settings, a cooldown before the profile and a warm-up before measurement. Use the legacy columns to compare with v1.0.9. The earlier release did not record retained-sample timing.

### Galaxy Z Fold5 (SM-F946W)

Attempt `reference-1`. Device-flow run started 2026-12-13T00:05:15Z and finished 2026-12-13T00:36:42Z UTC. Cold start battery 31.8 C, end battery 38.0 C. App revision `1c0bb577756a449e2a28eb181f970c6d54c16091`. Native build source `1c0bb577756a449e2a28eb181f970c6d54c16091`. `libggtts_ffi.so` arm64 SHA-256 `517a19a3ca5e1f84b2ea124fbd47d4e89c30dff7ba97012ab8102a40c5cd1657`. Decoder `litert-gpu-fp16`. Model `hk-cantonese-1.7b`. All 24 live-profile reads completed with traces. Device-flow report status is `fail_speed_only`. Promotion rc_gate is separate and is not represented by this benchmark run.

Recorded device-flow speed-check finding: fresh-install / short line: RTF 1.09 -> 1.37 (+0.28, allowed +0.16) against the SM-F946W v1.0.9 baseline. The failed host status is preserved in the timing replay manifest. This is a short-line RTF comparison, not a failed live-profile read.

Medians and worst across the 24 fixture IDs. Effective start is the estimated retained-sample start. It is not measured playback or listener audibility.

| Measure | v1.0.9 legacy | v1.0.10 legacy | v1.0.10 effective / retained |
|---|---:|---:|---:|
| First piece / estimated retained start, median / worst | 6.41 s / 11.09 s | 7.27 s / 13.18 s | 8.00 s / 16.20 s |
| RTF, median / worst | 0.789 / 1.367 | 0.849 / 1.557 | 0.915 / 1.709 |

| Fixture ID | Nominal / actual chars | v1.0.9 first / RTF | v1.0.10 first / legacy RTF | Estimated retained start / retained RTF |
|---|---:|---:|---:|---:|
| hk-015-a | 15 / 15 | 3.10 s / 0.907 | 3.28 s / 0.939 | 4.63 s / 1.367 |
| hk-015-b | 15 / 14 | 4.07 s / 1.085 | 4.61 s / 1.230 | 4.61 s / 1.258 |
| hk-015-c | 15 / 15 | 4.12 s / 1.367 | 4.45 s / 1.557 | 4.45 s / 1.709 |
| hk-020-a | 20 / 20 | 6.39 s / 1.070 | 6.35 s / 1.064 | 6.35 s / 0.911 |
| hk-020-b | 20 / 19 | 6.35 s / 1.172 | 7.89 s / 1.455 | 7.89 s / 1.318 |
| hk-020-c | 20 / 20 | 6.27 s / 1.118 | 7.00 s / 1.249 | 7.00 s / 1.114 |
| hk-025-a | 25 / 25 | 5.30 s / 0.852 | 6.15 s / 0.982 | 6.14 s / 1.025 |
| hk-025-b | 25 / 25 | 6.40 s / 1.118 | 7.26 s / 1.227 | 7.26 s / 1.317 |
| hk-025-c | 25 / 25 | 5.94 s / 0.764 | 5.93 s / 0.762 | 5.92 s / 0.783 |
| hk-030-a | 30 / 29 | 8.98 s / 1.014 | 11.51 s / 1.301 | 11.51 s / 1.314 |
| hk-030-b | 30 / 30 | 11.09 s / 1.154 | 13.18 s / 1.371 | 13.17 s / 1.384 |
| hk-030-c | 30 / 29 | 8.77 s / 1.023 | 8.57 s / 1.000 | 8.56 s / 1.077 |
| hk-060-a | 60 / 60 | 7.54 s / 0.573 | 8.43 s / 0.649 | 8.42 s / 0.670 |
| hk-060-b | 60 / 59 | 8.92 s / 0.814 | 9.11 s / 0.860 | 9.11 s / 0.919 |
| hk-060-c | 60 / 60 | 8.98 s / 0.617 | 9.95 s / 0.679 | 9.95 s / 0.693 |
| hk-100-a | 100 / 100 | 3.41 s / 0.464 | 3.74 s / 0.484 | 8.20 s / 0.593 |
| hk-100-b | 100 / 98 | 6.60 s / 0.614 | 8.04 s / 0.727 | 8.03 s / 0.778 |
| hk-100-c | 100 / 98 | 6.97 s / 0.499 | 7.28 s / 0.527 | 8.10 s / 0.577 |
| hk-150-a | 150 / 149 | 10.22 s / 0.755 | 12.47 s / 0.839 | 16.20 s / 0.969 |
| hk-150-b | 150 / 150 | 6.91 s / 0.651 | 7.66 s / 0.676 | 11.15 s / 0.809 |
| hk-150-c | 150 / 150 | 9.54 s / 0.713 | 9.37 s / 0.738 | 14.34 s / 0.892 |
| hk-240-a | 240 / 239 | 5.75 s / 0.459 | 6.21 s / 0.557 | 7.98 s / 0.812 |
| hk-240-b | 240 / 240 | 6.30 s / 0.575 | 6.38 s / 0.641 | 7.69 s / 0.737 |
| hk-240-c | 240 / 242 | 6.42 s / 0.510 | 6.78 s / 0.539 | 6.76 s / 0.678 |

Example read, nominal 240 and actual 239 Unicode characters: [SVG](timing-replay-replayed/reads/fold5/reference-1/hk-240-a.svg) · [JSON](timing-replay-replayed/reads/fold5/reference-1/hk-240-a.json).

### Galaxy Tab S9 (SM-X710)

Attempt `reference-1`. Device-flow run started 2026-12-12T23:44:47Z and finished 2026-12-13T00:09:19Z UTC. The run crossed UTC midnight. Cold start battery 29.0 C, end battery 28.9 C. App revision `1c0bb577756a449e2a28eb181f970c6d54c16091`. Native build source `1c0bb577756a449e2a28eb181f970c6d54c16091`. `libggtts_ffi.so` arm64 SHA-256 `517a19a3ca5e1f84b2ea124fbd47d4e89c30dff7ba97012ab8102a40c5cd1657`. Decoder `litert-gpu-fp16`. Model `hk-cantonese-1.7b`. All 24 live-profile reads completed with traces. Device-flow report status is `pass`. Promotion rc_gate is separate and is not represented by this benchmark run.

The fresh-install short-line speed check has no per-read baseline on this phone, so that comparison was not made.

Medians and worst across the 24 fixture IDs. Effective start is the estimated retained-sample start. It is not measured playback or listener audibility.

| Measure | v1.0.9 legacy | v1.0.10 legacy | v1.0.10 effective / retained |
|---|---:|---:|---:|
| First piece / estimated retained start, median / worst | 5.68 s / 9.33 s | 6.18 s / 10.88 s | 6.64 s / 10.88 s |
| RTF, median / worst | 0.667 / 1.016 | 0.694 / 1.132 | 0.766 / 1.157 |

| Fixture ID | Nominal / actual chars | v1.0.9 first / RTF | v1.0.10 first / legacy RTF | Estimated retained start / retained RTF |
|---|---:|---:|---:|---:|
| hk-015-a | 15 / 15 | 2.67 s / 0.820 | 2.74 s / 0.844 | 3.76 s / 1.153 |
| hk-015-b | 15 / 14 | 3.51 s / 0.936 | 3.58 s / 0.955 | 3.58 s / 0.967 |
| hk-015-c | 15 / 15 | 2.94 s / 1.016 | 3.07 s / 1.061 | 3.06 s / 1.157 |
| hk-020-a | 20 / 20 | 5.69 s / 0.953 | 6.13 s / 1.026 | 6.12 s / 0.876 |
| hk-020-b | 20 / 19 | 5.23 s / 0.965 | 5.43 s / 1.002 | 5.43 s / 0.865 |
| hk-020-c | 20 / 20 | 5.09 s / 0.907 | 5.57 s / 0.992 | 5.56 s / 0.860 |
| hk-025-a | 25 / 25 | 4.08 s / 0.661 | 4.13 s / 0.668 | 4.13 s / 0.693 |
| hk-025-b | 25 / 25 | 4.87 s / 0.886 | 5.23 s / 0.946 | 5.23 s / 0.961 |
| hk-025-c | 25 / 25 | 5.49 s / 0.705 | 6.69 s / 0.859 | 6.68 s / 0.885 |
| hk-030-a | 30 / 29 | 7.50 s / 0.848 | 8.21 s / 0.928 | 8.21 s / 0.932 |
| hk-030-b | 30 / 30 | 9.33 s / 0.971 | 10.88 s / 1.132 | 10.88 s / 1.140 |
| hk-030-c | 30 / 29 | 6.73 s / 0.786 | 7.07 s / 0.825 | 7.07 s / 0.882 |
| hk-060-a | 60 / 60 | 6.64 s / 0.507 | 6.95 s / 0.529 | 6.95 s / 0.547 |
| hk-060-b | 60 / 59 | 7.27 s / 0.674 | 7.53 s / 0.706 | 7.53 s / 0.753 |
| hk-060-c | 60 / 60 | 8.17 s / 0.563 | 8.79 s / 0.602 | 8.79 s / 0.612 |
| hk-100-a | 100 / 100 | 3.14 s / 0.422 | 3.40 s / 0.449 | 7.26 s / 0.536 |
| hk-100-b | 100 / 98 | 5.97 s / 0.544 | 6.31 s / 0.581 | 6.30 s / 0.609 |
| hk-100-c | 100 / 98 | 6.18 s / 0.445 | 6.39 s / 0.466 | 6.60 s / 0.501 |
| hk-150-a | 150 / 149 | 8.00 s / 0.613 | 8.57 s / 0.682 | 8.55 s / 0.710 |
| hk-150-b | 150 / 150 | 5.27 s / 0.517 | 5.83 s / 0.576 | 5.82 s / 0.631 |
| hk-150-c | 150 / 150 | 7.04 s / 0.574 | 7.22 s / 0.620 | 7.22 s / 0.669 |
| hk-240-a | 240 / 239 | 5.22 s / 0.414 | 5.51 s / 0.439 | 6.88 s / 0.779 |
| hk-240-b | 240 / 240 | 5.67 s / 0.494 | 5.96 s / 0.539 | 6.86 s / 0.698 |
| hk-240-c | 240 / 242 | 5.78 s / 0.457 | 6.24 s / 0.495 | 6.22 s / 0.659 |

Example read, nominal 240 and actual 239 Unicode characters: [SVG](timing-replay-replayed/reads/tabs9/reference-1/hk-240-a.svg) · [JSON](timing-replay-replayed/reads/tabs9/reference-1/hk-240-a.json).

## Where the default still missed

The Fold5 took longer than 10 s to reach the estimated first retained sample on `hk-150-a`, `hk-150-c`, `hk-030-b`, `hk-030-a` and `hk-150-b`. The Tab S9 crossed 10 s on `hk-030-b`. The Fold5 exceeded 800 ms of estimated shortage on `hk-015-c` (1,130 ms) and `hk-100-b` (854 ms). The Tab S9 stayed below 800 ms. The 854 ms reading is a new run. The historical 857 and 475 ms gate estimates and 195 ms callback figure belong to other attempts.

**Details screens** · Fold5 [1](benchmark-fold5-details-1.png) [2](benchmark-fold5-details-2.png) [3](benchmark-fold5-details-3.png) · Tab S9 [1](benchmark-tabs9-details-1.png) [2](benchmark-tabs9-details-2.png) [3](benchmark-tabs9-details-3.png)

[SHA-256 inventory](SHA256SUMS.txt) covers the device JSON, screenshots, replay inputs and outputs, and both downloadable ZIPs. To check the entire list, place the two release ZIPs in this directory first.

## Outlier diagnostics

- **fold5** Galaxy Z Fold5 (SM-F946W) estimated retained-sample start outliers: hk-150-a 16.20 s, hk-150-c 14.34 s, hk-030-b 13.17 s.
  Largest legacy callback gaps: hk-015-c 1.07 s, hk-100-b 0.76 s, hk-015-a 0.00 s. Highest retained RTF: hk-015-c 1.709, hk-030-b 1.384, hk-015-a 1.367. These are diagnostics, not policy thresholds or verdicts.
- **tabs9** Galaxy Tab S9 (SM-X710) estimated retained-sample start outliers: hk-030-b 10.88 s, hk-060-c 8.79 s, hk-150-a 8.55 s.
  Largest legacy callback gaps: hk-100-b 0.17 s, hk-015-a 0.00 s, hk-015-b 0.00 s. Highest retained RTF: hk-015-c 1.157, hk-015-a 1.153, hk-030-b 1.140. These are diagnostics, not policy thresholds or verdicts.

## Timing interpretation

`first_audio_ms` is the legacy stream-to-first-piece measure. `estimated_retained_sample_ms` estimates when retained audio becomes available from delivery events and is not device playback. Every replayed read reports `presentation` as unknown because no validated cursor was captured. RTF is generation time divided by retained audio for the retained measure. The legacy RTF remains shown separately for comparison.

These measurements describe timing and delivery metadata only. They do not establish speech quality, intelligibility, continuity as heard, or a reason to change live-read policy.

## Replay and files

[timing replay overview](timing-replay-replayed/index.html) · [device summary](timing-replay-replayed/device-summary.json) · [outlier index](timing-replay-replayed/outlier-index.json) · [bundle manifest](timing-replay/manifest.json) · [bundle download](https://github.com/dandelion-love/ggtts/releases/download/v1.0.10/timing-replay.zip)

[Fold5 benchmark JSON](benchmark-fold5.json) · [Tab S9 benchmark JSON](benchmark-tabs9.json) · [all benchmark screenshots](https://github.com/dandelion-love/ggtts/releases/download/v1.0.10/benchmark-screens.zip)

The timing replay bundle is text-free and hash-pinned. Its ZIP contains the Dart reducer, replay command, verifier, bundle, replayed pages, README and SHA-256 inventory. To verify offline, install Dart and Python 3, extract `timing-replay.zip`, then run one command from the extracted directory.

Linux/macOS, from the archive root: `python3 apps/flutter/tool/verify_read_timing_replay.py --bundle timing-replay --out timing-replay-replayed --dart "$(command -v dart)"`.

Windows PowerShell, from the archive root: `python apps/flutter/tool/verify_read_timing_replay.py --bundle timing-replay --out timing-replay-replayed --dart (Get-Command dart.exe).Source`.

## Release timings

Published 2026-12-14 UTC. The changelog was frozen on 2026-12-13. The timings below are the exact output of `scripts/release_timings.py render --markdown` for the published gate receipt and workflow timing JSON. No durations are inferred.

| Stage | Started (UTC) | Finished (UTC) | Time (h:mm:ss) | Source |
|---|---|---|---|---|
| Device gate | 2026-12-14T07:15:00Z | 2026-12-14T08:14:04Z | 0:59:04 | device report |
| CUDA gate | 2026-12-14T08:14:25Z | 2026-12-14T08:25:37Z | 0:11:12 | rc_gate |
| Changelog | 2026-12-13T00:43:34Z | 2026-12-13T00:58:29Z | 0:14:55 | git |
| Promotion | 2026-12-14T08:14:53Z | 2026-12-14T09:33:25Z | 1:18:32 | git |
| Release build | 2026-12-14T09:33:45Z | 2026-12-14T10:22:35Z | 0:48:50 | release workflow |
| Asset upload | 2026-12-14T10:22:52Z | 2026-12-14T10:23:07Z | 0:00:15 | release workflow |

Total: 33:39:33 from the first recorded start to the last recorded end. The six recorded stages took 3:32:48 between them.

## Artifacts and context

[repository release overview](https://github.com/dandelion-love/ggtts/tree/v1.0.10/benchmarks/releases/v1.0.10) · [promotion #1054](https://github.com/dandelion-love/ggtts/pull/1054) · [#1035 gate receipt, artifact 14](https://github.com/dandelion-love/ggtts/issues/1035/artifacts/14) · [published release timings JSON](https://github.com/dandelion-love/ggtts/releases/download/v1.0.10/release-timings.json)

Promotion completed with all 11 Fold5 functional flows passed. The maintainer waived the speed comparison only. Fresh-install RTF rose from 1.09 to 1.29. First handoff with the alternate voice took 21.0 s versus 15.2 s. For 30 characters, median RTF rose from 0.93 to 1.12 and median handoff from 8.3 to 10.0 s. The waiver does not change those measured results or the benchmark claims above. Release downloads were verified, and offline replay regenerated 147 outputs.
