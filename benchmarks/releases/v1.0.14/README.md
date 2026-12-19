# ggtts v1.0.14

[Release](https://github.com/dandelion-love/ggtts/releases/tag/v1.0.14) · [Device results](https://github.com/dandelion-love/ggtts/issues/1203#issuecomment-7867224932) · [Qualification](https://github.com/dandelion-love/ggtts/issues/1203/artifacts/1) · [Published timings](https://github.com/dandelion-love/ggtts/releases/download/v1.0.14/release-timings.json)

All 12 Fold3 functional checks passed on 753b904a. Three short-read medians missed their targets. The [exception](benchmark-waiver.md) covers those misses and the missing Fold5 and Tab S9 benchmarks. The final release candidate 9e0f5d9b changed only release documentation, checksums and packaging. No speed improvement is claimed.

## Release timings

The reader checks took 36m14s. The release took **3h53m07s from notes to upload**, exceeding the one-hour target and the previous release's 2h19m05s. Promotion alone took 1h37m37s, including runner waits. Measure queue time separately before dropping any test.

| Stage | Start UTC, 19 Dec 2026 | End UTC | Elapsed |
|---|---:|---:|---:|
| Fold3 run on 753b904a | 12:04:02 | 12:40:16 | 0:36:14 |
| Changelog and release branch review | 19:10:28 | 20:07:26 | 0:56:58 |
| Final CUDA gate on 9e0f5d9b | 20:12:24 | 20:21:57 | 0:09:33 |
| Promotion | 20:22:40 | 22:00:17 | 1:37:37 |
| Release build | 22:00:37 | 23:03:08 | 1:02:31 |
| Asset upload | 23:03:22 | 23:03:35 | 0:00:13 |

The full interval from the earlier phone run to upload was 10h59m33s, including the pause before authorization. The final gate records the device waiver. The phone row comes from the original run and the CUDA row from the final gate. Qwen reused the identical reviewed tree c416c061. Kitten ran again.
