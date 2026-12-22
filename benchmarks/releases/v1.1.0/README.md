# ggtts v1.1.0

[Release](https://github.com/dandelion-love/ggtts/releases/tag/v1.1.0) · [Device results](https://github.com/dandelion-love/ggtts/issues/1248#issuecomment-7889649924) · [Qualification](https://github.com/dandelion-love/ggtts/issues/1248/artifacts/3) · [Published timings](https://github.com/dandelion-love/ggtts/releases/download/v1.1.0/release-timings.json)

All 14 functional checks passed on an unfolded Galaxy Z Fold3 on ad21f65d, including the every-engine and voice-clip import flows. Three short-read medians missed their targets (15, 20 and 60 characters). The [exception](benchmark-waiver.md) covers those misses and the missing Fold5 and Tab S9 benchmarks. The final release candidate f5e5b50d changed only release notes, the exception and its checksum, one release workflow condition, and regenerated journey doc line anchors. No speed is claimed for any phone but the Fold3.

## Release timings

The reader checks took 1h03m01s, against 36m14s for v1.0.14: they now run 14 flows, and the every-engine flow downloads each engine's model. The release took **3h09m10s from notes to upload**, exceeding the one-hour target but under the previous release's 3h53m07s.

| Stage | Start UTC, 20 Dec 2026 | End UTC | Elapsed |
|---|---:|---:|---:|
| Fold3 run on ad21f65d | 14:29:49 | 15:32:50 | 1:03:01 |
| Changelog | 15:48:54 | 15:50:41 | 0:01:47 |
| Final CUDA gate on f5e5b50d | 17:10:42 | 17:18:16 | 0:07:34 |
| Promotion | 17:07:32 | 17:58:42 | 0:51:10 |
| Release build | 17:58:59 | 18:57:38 | 0:58:39 |
| Asset upload | 18:57:53 | 18:58:04 | 0:00:11 |

The promotion row starts at the rebuilt promotion commit. The first promotion commit (15:51:35) was held for over an hour on a stale generated journey doc that the promotion CI refused, so promotion took 2h07m07s in all. The changelog row is the release notes commit and its merge. A CUDA gate on 1356d51a (15:54 to 16:02) passed before that fix and was superseded by the gate on f5e5b50d. The full interval from the phone run to upload was 4h28m15s. The final gate records the device waiver; the phone row comes from the original run and the CUDA row from the final gate. Qwen reused the identical reviewed tree ad21f65d. Kitten ran again.
