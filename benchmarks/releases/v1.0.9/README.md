# v1.0.9 reference results: live-read-1

Cold runs of the live-read benchmark profile (`live-read-1`) on 2026-12-12, one per phone, through
`device_flows.py --fresh --flows fresh-install,live-benchmark --cool-to 33`. Each run was a fresh install that
downloaded the default model, used the default voice and settings, and had the phone unlocked on USB power.

| Phone | Report | Details view | Battery at start, end (thermal status) |
|---|---|---|---|
| Galaxy Z Fold5 (SM-F946W) | [benchmark-fold5.json](benchmark-fold5.json) | [1](benchmark-fold5-details-1.png), [2](benchmark-fold5-details-2.png) | 29.3 C (0), 36.6 C (1) |
| Galaxy Tab S9 (SM-X710) | [benchmark-tabs9.json](benchmark-tabs9.json) | [1](benchmark-tabs9-details-1.png) | 24.7 C (0), 25.5 C (0) |

**Build.** Both runs used app revision 40f8963b, on rc 2a70bd3d. The native libraries were built from 2a70bd3d (`libggtts_ffi.so` arm64 sha256 `cabc0807…a5ca`). The commits after 2a70bd3d change only the benchmark's Dart code, docs and device-flow tooling. The app was the device-flows test build (debug Dart, release native), whose speed work is all native.
