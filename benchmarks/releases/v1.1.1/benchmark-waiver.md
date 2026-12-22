# ggtts v1.1.1 Android benchmark exception

v1.1.1 ships under the speed exception v1.1.0 shipped under, carried forward because a cooled comparison put it within v1.1.0's range. The evidence comes from one phone, the unfolded Galaxy Z Fold3 (Snapdragon 888, Android 15). On 74ef0bbd it passed 14 of 14 functional checks from a fresh install. Five of the eight short-read size medians missed their limits: 15, 20, 25, 30 and 60 characters. A lower real-time factor (RTF) is faster.

| Size (characters) | Median RTF | Range | Limit | v1.1.0 median [range] | Median first audio |
|---|---:|---:|---:|---:|---:|
| 15 | 1.74 | 1.07-1.94 | under 1.44 | 1.54 [1.07-1.69] | 5.7 s |
| 20 | 1.60 | 1.59-1.69 | under 1.32 | 1.37 [1.30-1.71] | 9.1 s |
| 25 | 1.28 | 1.15-1.37 | under 1.22 | 1.10 [1.00-1.27] | 7.7 s |
| 30 | 1.53 | 1.47-1.80 | under 1.46 | 1.37 [1.26-1.47] | 13.7 s |
| 60 | 1.05 | 0.86-1.20 | under 1.00 | 1.00 [0.74-1.13] | 13.0 s |
| 100 | 0.71 | 0.62-0.85 | under 1.00 | 0.67 [0.64-0.84] | 9.5 s |
| 150 | 0.75 | 0.74-0.86 | under 1.00 | 0.75 [0.70-0.86] | 11.4 s |
| 240 | 0.69 | 0.68-0.71 | under 1.00 | 0.77 [0.67-0.77] | 9.5 s |

Each size is the median of three reads of the Hong Kong Cantonese size fixture with Qwen3-TTS and the LiteRT GPU decoder (fp16). That run did not cool the phone between reads.

To separate the phone's temperature from the code, v1.1.0 (ad21f65d) and v1.1.1 (10b8f4f3, the same engine code as 74ef0bbd) were run on the same phone, letting it cool to 33 °C or below before each build. In the one valid pair, v1.1.0 started at about 23 °C and v1.1.1 at 33 °C, after cooling from 40.5 °C, which favours v1.1.0. Even so, every v1.1.1 median fell within v1.1.0's range at every size. At 20 characters, for example, it was 1.52 against v1.1.0's 1.33 (range 1.31-1.53). Only one pair of runs was valid, with three reads a size, so a slowdown in the code of up to about 15% is not ruled out. The [comparison](https://github.com/dandelion-love/ggtts/issues/1296#issuecomment-7917338974) has every size. Further balanced runs are tracked in [#1295](https://github.com/dandelion-love/ggtts/issues/1295).

The live-read speed limits, and the Galaxy Z Fold5 and Galaxy Tab S9 reference profiles, screenshots and timing replays, are waived for this release. No speed figure is claimed for any phone but the Fold3.

Not covered by this release, and listed as limitations: a read continuing with the screen off ([#1283](https://github.com/dandelion-love/ggtts/issues/1283)) and a read with the phone folded ([#1300](https://github.com/dandelion-love/ggtts/issues/1300)), which each need a person at the phone.
