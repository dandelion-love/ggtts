# Galaxy Z Fold8 v1.0.11 supplemental benchmark

One unfolded Galaxy Z Fold8 (SM-F971W, Android 17) completed all 24 public reads in
`live-read-1` on USB power. The isolated standalone debug harness used the app
and native source from tag `v1.0.11` (commit
`be025f87969bd612b3981ff017e6cd7eb6fd2dc1`). The APK and installed APK hashes
matched. The harness overlay paginated the app-only screenshots. Build, model,
native library and overlay hashes are in [capture-provenance.json](capture-provenance.json).

The first attempt stopped at cooling preflight with zero reads. The completed
attempt sampled the current thermal HAL AP sensor with the same start gate
(battery and AP at or below 33 C after at least 120 seconds). After 121 seconds,
the host measured 29.2 C battery and 31.5 C AP. At the end it measured 34.3 C
battery and 42.8 C AP. Separately, the app logged its battery from 29.6 C to
34.2 C, thermal status from 0 to 2, and a thermal warning during the run.

## Comparison

All three captures used the same 24-read public profile and matched the recorded
model hashes, `hk_voice_343`, raw output, zero playback prebuffer and observed
LiteRT GPU FP16 codec. The published reference runs used app and native revision
`7380677f28f34ca10913c6454c17745ac6aaf22d`. The revisions, device thermal
sensors and run conditions differ. This single Fold8 run measures that
configuration and cannot isolate a device effect.
[Published Fold5 report](https://github.com/dandelion-love/ggtts/blob/v1.0.11/benchmarks/releases/v1.0.11/benchmark-fold5.json) |
[Published Tab S9 report](https://github.com/dandelion-love/ggtts/blob/v1.0.11/benchmarks/releases/v1.0.11/benchmark-tabs9.json)

| Device | First renderer piece median / max (ms) | Estimated first retained sample median / max (ms) | Aggregate retained RTF |
| --- | ---: | ---: | ---: |
| Fold8 | 4,451 / 6,804 | 4,448.5 / 6,792 | 0.550 |
| Fold5 | 7,862.5 / 14,247 | 7,896.5 / 15,908 | 0.838 |
| Tab S9 | 6,069 / 9,543 | 6,578.5 / 9,538 | 0.682 |

The first-piece clock begins at stream start and excludes model load. Estimated
first retained sample comes from app playback telemetry. Aggregate retained RTF
divides summed generation time by summed retained audio duration. Offline
replay found zero modeled shortages across the 24 Fold8 reads. These metrics
cannot confirm speaker presentation. The separate speed-gate result is absent
from this live-only capture.

## Evidence and replay

[App benchmark report](live-benchmark.json) |
[Host flow report](report.json) |
[24 timing traces](timing-traces/) |
[SHA-256 inventory](SHA256SUMS.txt)

App-only screenshots [1](live-details-1.png), [2](live-details-2.png),
[3](live-details-3.png) and [4](live-details-4.png).

Run the existing offline tools from the repository root with Python and Dart
on PATH. The commands package and replay the captured data without a phone.

```sh
python apps/flutter/tool/build_read_timing_bundle.py --run fold8 supplemental-1 docs/android/data/fold8-v1.0.11 --native-revision be025f87969bd612b3981ff017e6cd7eb6fd2dc1 --out fold8-replay-input
dart apps/flutter/tool/replay_read_timing.dart --bundle fold8-replay-input --out fold8-replayed
python apps/flutter/tool/verify_read_timing_replay.py --bundle fold8-replay-input --out fold8-replayed --dart dart
```

Verification regenerated 75 outputs from 24 traces. See
`fold8-replayed/device-summary.json` for the completion and shortage counts.
