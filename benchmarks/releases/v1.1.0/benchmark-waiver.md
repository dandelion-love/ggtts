# ggtts v1.1.0 Android benchmark exception

The maintainer [approved this exception](https://github.com/dandelion-love/ggtts/issues/1248#issuecomment-7880650819) for v1.1.0 only. v1.1.0 ships on evidence from one phone, the unfolded Galaxy Z Fold3 (Snapdragon 888, Android 15). It passed 14 of 14 functional checks on ad21f65d. Three of the eight short-read size medians missed their limits: 15, 20 and 60 characters. Lower real-time factor (RTF) is faster.

| Size (characters) | Median RTF | Range | Limit | Median first audio |
|---|---:|---:|---:|---:|
| 15 | 1.54 | 1.07-1.69 | under 1.44 | 4.6 s |
| 20 | 1.37 | 1.30-1.71 | under 1.32 | 7.6 s |
| 25 | 1.10 | 1.00-1.27 | under 1.22 | 7.6 s |
| 30 | 1.37 | 1.26-1.47 | under 1.46 | 11.8 s |
| 60 | 1.00 | 0.74-1.13 | under 1.00 | 12.3 s |
| 100 | 0.67 | 0.64-0.84 | under 1.00 | 10.9 s |
| 150 | 0.75 | 0.70-0.86 | under 1.00 | 12.7 s |
| 240 | 0.77 | 0.67-0.77 | under 1.00 | 10.5 s |

Each size is the median of three reads of the Hong Kong Cantonese size fixture with Qwen3-TTS and the LiteRT GPU decoder (fp16).

The [device report summary](https://github.com/dandelion-love/ggtts/issues/1248#issuecomment-7889649924) includes all eight sizes and timings. The live-read speed limits, and the Galaxy Z Fold5 and Galaxy Tab S9 reference profiles, screenshots and timing replays, were waived for this release. No speed figure is claimed for any phone other than the Fold3, and no comparison with earlier releases is claimed.

VoxCPM's ARM speed-up in this release (the flow head from 57 to 35 ms per call, a render from 8.6 to 5.7 times real time) was measured only on the Fold3. That phone's CPU has dot product and no int8 matrix multiply, so ggml runs its 8x4 kernels there. The Fold5 and Tab S9 run the 8x8 kernels, which were not measured.

Not covered by this release, and listed as limitations: the memory warning before a load on a Galaxy Z Fold5, the Galaxy Tab S9 run of the reader's audio settings, and the on-device runs of VoxCPM's optional LiteRT decoder and flow head. Follow [short-read performance](https://github.com/dandelion-love/ggtts/issues/971) and [VoxCPM live-read bars](https://github.com/dandelion-love/ggtts/issues/1165) for further work.
