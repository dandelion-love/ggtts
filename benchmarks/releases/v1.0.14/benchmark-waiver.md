# ggtts v1.0.14 Android benchmark exception

The maintainer [approved this exception](https://github.com/dandelion-love/ggtts/issues/1203#issuecomment-7873063669) for v1.0.14 only. The unfolded Galaxy Z Fold3 passed 12 of 12 functional checks on 753b904a. Three short-read medians missed the speed limits. Lower real-time factor (RTF) is faster.

| Characters | Median RTF | Required below |
|---:|---:|---:|
| 15 | 1.74 | 1.44 |
| 20 | 1.57 | 1.32 |
| 25 | 1.26 | 1.22 |

The [device report summary](https://github.com/dandelion-love/ggtts/issues/1203#issuecomment-7867224932) includes all eight sizes and timings. No historical Fold3 baseline was available. The Fold5 and Tab S9 reference profiles, screenshots and timing replays were waived for this release. No comparison with earlier releases is claimed. Follow [short-read performance](https://github.com/dandelion-love/ggtts/issues/971) for further work.
