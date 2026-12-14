# v1.0.9 reference results: live-read-1

Cold runs of the live-read benchmark profile (`live-read-1`), one per phone, on 2026-12-12, after the cost-model refit
(#1022). Each phone ran `device_flows.py --fresh --flows fresh-install,live-benchmark --cool-to 33`: a fresh install
that downloaded the default model, then the default voice and settings, with the phone unlocked and on USB power.

| Phone | Report | Details view | Battery at start, end (thermal status) |
|---|---|---|---|
| Galaxy Z Fold5 (SM-F946W) | [benchmark-fold5.json](benchmark-fold5.json) | [1](benchmark-fold5-details-1.png), [2](benchmark-fold5-details-2.png) | 27.6 C (0), 35.9 C (1) |
| Galaxy Tab S9 (SM-X710) | [benchmark-tabs9.json](benchmark-tabs9.json) | [1](benchmark-tabs9-details-1.png) | 23.0 C (0), 24.1 C (0) |

**Build.** App revision 00f7ee9e, on rc a0516dbe. The native libraries were built from a0516dbe (`libggtts_ffi.so`
arm64 sha256 `0fa6dd92…5e03`). The commit after a0516dbe changes only `scripts/fit_stream_rate.py`. The app was the
device-flows test build: Dart in debug mode, native code in release mode.

## Release timings

v1.0.9 was released before the gate and the release workflow recorded their stage times, so only the stages git
records are given (`scripts/release_timings.py collect --tag v1.0.9`, then `render --markdown`):

| Stage | Started (UTC) | Finished (UTC) | Time (h:mm:ss) | Source |
|---|---|---|---|---|
| Device gate | - | - | not recorded | - |
| CUDA gate | - | - | not recorded | - |
| Changelog | 2026-12-12T14:24:45Z | 2026-12-12T14:52:28Z | 0:27:43 | git (#1029) |
| Promotion | 2026-12-12T14:52:37Z | 2026-12-12T15:38:25Z | 0:45:48 | git (#1030) |
| Release build | - | - | not recorded | - |
| Asset upload | - | - | not recorded | - |

Total: 1:13:40 from the first recorded start to the last recorded end; the 2 recorded stages took 1:13:31 between them.
