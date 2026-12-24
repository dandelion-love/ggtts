# ggtts v1.1.3 Android benchmark exception

v1.1.3 ships under the speed exception v1.1.1 shipped under. The evidence comes from one phone, the unfolded Galaxy Z Fold3 (Snapdragon 888, Android 15), and a debug build. No speed work ships in this release and no speedup is claimed.

On 221fa1d4, 13 of 13 functional flows passed. `fresh-install`, the flow that installs the app and downloads the models from nothing, was not part of that run. After 221fa1d4 only documentation, images and one test helper changed before these notes. The `rc-gate.json` in the promotion pull request says which phone run was read on the released commit and what was waived.

Four of the eight short-read size medians missed their limits: 15, 20, 30 and 60 characters. A lower real-time factor (RTF) is faster.

| Size (characters) | Median RTF | Range | Limit | v1.1.1 median [range] | Median first audio |
|---|---:|---:|---:|---:|---:|
| 15 | 1.69 | 1.19-1.83 | under 1.44 | 1.74 [1.07-1.94] | 5.5 s |
| 20 | 1.63 | 1.59-1.75 | under 1.32 | 1.60 [1.59-1.69] | 9.0 s |
| 25 | 1.11 | 0.99-1.50 | under 1.22 | 1.28 [1.15-1.37] | 8.7 s |
| 30 | 1.53 | 1.15-1.80 | under 1.46 | 1.53 [1.47-1.80] | 13.7 s |
| 60 | 1.00 | 0.85-1.21 | under 1.00 | 1.05 [0.86-1.20] | 13.1 s |
| 100 | 0.71 | 0.61-0.84 | under 1.00 | 0.71 [0.62-0.85] | 9.5 s |
| 150 | 0.75 | 0.73-0.81 | under 1.00 | 0.75 [0.74-0.86] | 11.4 s |
| 240 | 0.64 | 0.62-0.75 | under 1.00 | 0.69 [0.68-0.71] | 10.0 s |

Each size is the median of three reads of the Hong Kong Cantonese size fixture with Qwen3-TTS and the LiteRT GPU decoder (fp16). This run let the phone cool to 33 °C or below before every flow, and v1.1.1's run did not, so a small gain here may come from the cooler phone and not from the code.

VoxCPM2 and VoxCPM 1.5 now redraw a silent chunk up to twice, so a read with a silent chunk takes longer to make. That cost was not measured on a phone.

The live-read speed limits, and the Galaxy Z Fold5 and Galaxy Tab S9 reference profiles, screenshots and timing replays, are waived for this release. No speed figure is claimed for any phone but the Fold3. Matched Android playback, gap and speed results are tracked in [#1295](https://github.com/dandelion-love/ggtts/issues/1295), and this release in [#1421](https://github.com/dandelion-love/ggtts/issues/1421).

Not covered by this release, and listed as limitations: a read continuing with the screen off ([#1283](https://github.com/dandelion-love/ggtts/issues/1283)) and a read with the phone folded ([#1300](https://github.com/dandelion-love/ggtts/issues/1300)), which each need a person at the phone.
