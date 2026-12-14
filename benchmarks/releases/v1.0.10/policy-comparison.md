# v1.0.10 policy comparison

## Decision

**Keep the current playback policy.** The candidate widened the planner tie with `rtf_tie=100` to favor earlier starts among eligible plans. Both devices had earlier median handoffs, but the same `hk-100-b` passage crossed the 800 ms callback-gap threshold in both candidate repeats. Fold5 also crossed it on `hk-240-b` twice and on `hk-015-c` in trial 2.

This is a per-plan change. Playback code and the native library stayed the same. Each changed plan was rendered on device. No holds were transplanted between plans. `hk-100-b` changed from five to seven pieces. On Fold5 trial 1, unchanged native deliveries imply a 3,900 ms hindsight startup-buffer bound from 782 ms already used plus a 3,118 ms shortage. Full buffering would add 24,523 ms from first to last delivery. Neither bound identifies sound at the speaker.

## Six completed runs

Each live-benchmark flow completed all 24 fixture reads. Fresh-install is a separate flow. Fold5 fresh-install RTF was 1.30, 1.30 and 1.36 against v1.0.9 at 1.09. Those checks failed, including the default matched run. The live-benchmark flows passed. Tab S9 fresh-install RTF was 1.08, 1.01 and 1.09. Its v1.0.9 fresh-install baseline is unavailable.

| Device | Run | Recorded UTC | Reads | Fresh RTF / v1.0.9 | First audio / baseline | Fresh check | Handoff median / worst ms | Gap median / worst ms | Estimated sample median / worst ms | Retained RTF median / worst | Max sampled HWM KiB | Thermal warning | Cooldown timeout |
|---|---|---|---:|---|---|---|---:|---:|---:|---:|---:|---|---|
| Fold5 | matched-1 | 2026-12-12T23:09:42.677212Z | 24/24 | 1.30 / 1.09 | 5.7 / 4.9 s | fail | 7546 / 13056 | 0 / 664 | 8020 / 17383 | 0.936 / 1.585 | 3142680 | false | false |
| Fold5 | trial-1 | 2026-12-12T22:36:11.219823Z | 24/24 | 1.30 / 1.09 | 5.7 / 4.9 s | fail | 6666 / 11742 | 0 / 3086 | 7420 / 15774 | 1.171 / 1.931 | 3114676 | false | false |
| Fold5 | trial-2 | 2026-12-12T23:51:22.846019Z | 24/24 | 1.36 / 1.09 | 6.0 / 4.9 s | fail | 6651 / 13567 | 0 / 3401 | 7784 / 18907 | 1.171 / 1.919 | 3130196 | true | false |
| Tab S9 | matched-1 | 2026-12-12T23:04:02.689245Z | 24/24 | 1.08 / unknown | 4.6 / unknown s | pass | 6248 / 10604 | 0 / 145 | 6606 / 10603 | 0.755 / 1.185 | 3271264 | false | false |
| Tab S9 | trial-1 | 2026-12-12T22:39:34.869929Z | 24/24 | 1.01 / unknown | 4.5 / unknown s | pass | 4893 / 8577 | 0 / 1694 | 5252 / 8870 | 0.975 / 1.368 | 3803600 | false | false |
| Tab S9 | trial-2 | 2026-12-12T23:29:43.575135Z | 24/24 | 1.09 / unknown | 4.9 / unknown s | pass | 4938 / 8707 | 0 / 1745 | 5607 / 9410 | 0.992 / 1.407 | 3857252 | false | false |

Handoff is the observed legacy software callback, not speech onset. Estimated retained start uses a software clock. A fresh-install gate failure does not mean the live-benchmark flow failed.

## Threshold misses

Observed legacy handoffs and estimated retained-sample starts are separate. Shortage is a plan estimate.

| Device | Run | Observed handoff >10 s | New handoff >10 s vs v1.0.9 | Estimated retained start >10 s | New callback gap >800 ms | Estimated shortage >800 ms |
|---|---|---|---|---|---|---|
| Fold5 | matched-1 | hk-030-a, hk-030-b, hk-150-a | hk-030-a | hk-030-a, hk-030-b, hk-150-a, hk-150-b, hk-150-c | none | none |
| Fold5 | trial-1 | hk-150-a | none | hk-030-b, hk-060-b, hk-100-c, hk-150-a, hk-150-b, hk-150-c, hk-240-a | hk-100-b, hk-240-b | hk-100-b, hk-240-b |
| Fold5 | trial-2 | hk-150-a | none | hk-030-b, hk-060-b, hk-100-c, hk-150-a, hk-150-c | hk-015-c, hk-100-b, hk-240-b | hk-015-c, hk-100-b, hk-240-b |
| Tab S9 | matched-1 | hk-030-b | hk-030-b | hk-030-b | none | none |
| Tab S9 | trial-1 | none | none | none | hk-100-b | hk-100-b |
| Tab S9 | trial-2 | none | none | none | hk-100-b | hk-100-b |

The candidate repeats on both devices reproduce the `hk-100-b` interruption. Fold5 repeats the `hk-240-b` gap as well. Tab S9 has no new legacy handoff miss in either candidate. Fold5 `hk-030-b` and `hk-150-a` were already over 10 s in v1.0.9 handoff results. They remain visible above as actual handoff values.

The #1026 spotlight fixtures `hk-030-b`, `hk-060-c` and `hk-100-b` retain their per-attempt readings in the tables and JSON.

## Plan versus step

The candidate changed plan selection through `rtf_tie`. It did not change per-step generation, decoding or playback code. Structural comparison counts only source spans and piece character sizes. Arrival estimates do not count as a plan change.

| Device | Trial | Structural plans different from matched |
|---|---|---:|
| Fold5 | trial-1 | 10 / 24 |
| Fold5 | trial-2 | 10 / 24 |
| Tab S9 | trial-1 | 10 / 24 |
| Tab S9 | trial-2 | 10 / 24 |

The JSON keeps per-piece stage status, measured durations, delivery offsets, delivered samples, trim samples, holds and punctuation. Read-level generation time stays separate. The hindsight reserve bound is the maximum of zero and each delivery offset from the first arrival minus the delivered audio from prior pieces. Inserted samples are counted once. Full-buffer bound is last delivery minus first delivery.

## Legacy replay controls

The first gate replay reconstructs 857 ms from 11,981 − (7,464 + 3,660). The second reconstructs 475 ms. The no-op reproduced every arrival and gap. The separate callback reference is 195 ms. These are distinct measurements.

## Limits

Some reads have retained RTF above one and no reported legacy callback gap. That does not prove uninterrupted sound. Speaker presentation was not measured. No listening, intelligibility or speech-quality result is included. AC2 remains partial.

## All 24 public fixtures

Each cell is `legacy handoff ms / callback gap ms / estimated retained start ms / retained RTF / piece count`. v1.0.9 provides legacy handoff and gap. Candidate trials remain separate. Full per-piece values and threshold flags are in the JSON.

### Fold5

| Fixture | Chars | v1.0.9 handoff / gap | Matched handoff / gap / sample / RTF / pieces | Trial 1 handoff / gap / sample / RTF / pieces | Trial 2 handoff / gap / sample / RTF / pieces |
|---|---:|---|---|---|---|
| hk-015-a | 15 | 3100 / 0 | 3331 / 0 / 4713 / 1.330 / 2 | 4844 / 0 / 7148 / 1.931 / 2 | 4843 / 0 / 7147 / 1.919 / 2 |
| hk-015-b | 14 | 4069 / 0 | 4315 / 0 / 4314 / 1.175 / 2 | 4000 / 0 / 5227 / 1.871 / 2 | 3940 / 0 / 5115 / 1.887 / 2 |
| hk-015-c | 15 | 4119 / 447 | 4330 / 636 / 4328 / 1.585 / 2 | 3585 / 308 / 5084 / 1.861 / 2 | 2955 / 851 / 3767 / 1.689 / 2 |
| hk-020-a | 20 | 6389 / 0 | 6707 / 0 / 6706 / 0.975 / 1 | 5003 / 0 / 5002 / 1.151 / 2 | 5114 / 0 / 5113 / 1.167 / 2 |
| hk-020-b | 19 | 6354 / 0 | 7322 / 0 / 7321 / 1.214 / 1 | 6713 / 0 / 6711 / 1.526 / 2 | 6093 / 0 / 6092 / 1.354 / 2 |
| hk-020-c | 20 | 6274 / 0 | 8006 / 0 / 8004 / 1.294 / 1 | 6763 / 0 / 6762 / 1.674 / 2 | 6602 / 0 / 6600 / 1.599 / 2 |
| hk-025-a | 25 | 5299 / 0 | 5626 / 0 / 5624 / 0.961 / 3 | 6162 / 0 / 6160 / 1.035 / 3 | 6659 / 0 / 6658 / 1.117 / 3 |
| hk-025-b | 25 | 6402 / 0 | 7713 / 0 / 7751 / 1.394 / 2 | 7709 / 0 / 7745 / 1.437 / 2 | 7397 / 0 / 7396 / 1.335 / 2 |
| hk-025-c | 25 | 5942 / 0 | 6165 / 0 / 6162 / 0.814 / 3 | 4018 / 0 / 4271 / 1.180 / 3 | 3926 / 0 / 4098 / 1.175 / 3 |
| hk-030-a | 29 | 8976 / 0 | 11034 / 0 / 11032 / 1.259 / 2 | 7451 / 0 / 8884 / 1.519 / 2 | 6845 / 0 / 7820 / 1.269 / 2 |
| hk-030-b | 30 | 11090 / 0 | 13056 / 0 / 13054 / 1.371 / 2 | 8501 / 0 / 13240 / 1.495 / 2 | 8017 / 0 / 12216 / 1.345 / 2 |
| hk-030-c | 29 | 8765 / 0 | 9315 / 0 / 9313 / 1.169 / 3 | 6620 / 0 / 7988 / 1.704 / 3 | 6919 / 0 / 8661 / 1.750 / 3 |
| hk-060-a | 60 | 7544 / 0 | 8041 / 0 / 8036 / 0.645 / 4 | 6025 / 0 / 8325 / 1.162 / 5 | 6643 / 0 / 9934 / 1.203 / 5 |
| hk-060-b | 59 | 8922 / 0 | 9445 / 0 / 9441 / 0.923 / 5 | 8323 / 0 / 15774 / 1.249 / 5 | 6957 / 0 / 12353 / 1.132 / 5 |
| hk-060-c | 60 | 8980 / 0 | 9486 / 0 / 9484 / 0.664 / 3 | 5855 / 0 / 6966 / 1.099 / 5 | 6317 / 0 / 7867 / 1.139 / 5 |
| hk-100-a | 100 | 3413 / 0 | 3843 / 0 / 8472 / 0.600 / 6 | 6804 / 0 / 6799 / 0.692 / 6 | 7679 / 0 / 8484 / 0.745 / 6 |
| hk-100-b | 98 | 6596 / 195 | 7532 / 664 / 7523 / 0.804 / 5 | 4654 / 3086 / 6575 / 1.083 / 7 | 4052 / 1940 / 4920 / 0.947 / 7 |
| hk-100-c | 98 | 6973 / 0 | 7270 / 0 / 8085 / 0.565 / 5 | 8938 / 0 / 14122 / 1.431 / 7 | 9528 / 0 / 17070 / 1.515 / 7 |
| hk-150-a | 149 | 10218 / 0 | 11062 / 0 / 12748 / 0.950 / 7 | 11742 / 0 / 14422 / 0.974 / 7 | 13567 / 0 / 18907 / 1.063 / 7 |
| hk-150-b | 150 | 6907 / 0 | 9254 / 0 / 17383 / 0.879 / 6 | 9384 / 0 / 13330 / 0.909 / 8 | 7761 / 0 / 7748 / 0.889 / 8 |
| hk-150-c | 150 | 9544 / 0 | 9445 / 0 / 14590 / 0.885 / 6 | 9445 / 0 / 14586 / 0.914 / 6 | 8386 / 0 / 10713 / 0.783 / 6 |
| hk-240-a | 239 | 5746 / 0 | 6327 / 0 / 8155 / 0.817 / 9 | 4581 / 0 / 10066 / 0.679 / 11 | 4402 / 0 / 8746 / 0.699 / 11 |
| hk-240-b | 240 | 6302 / 0 | 6334 / 0 / 7601 / 0.743 / 9 | 6358 / 2786 / 7691 / 0.901 / 14 | 6469 / 3401 / 8212 / 0.854 / 14 |
| hk-240-c | 242 | 6420 / 0 | 7560 / 0 / 7544 / 0.698 / 10 | 6983 / 0 / 6969 / 0.697 / 10 | 6900 / 0 / 6893 / 0.690 / 10 |

### Tab S9

| Fixture | Chars | v1.0.9 handoff / gap | Matched handoff / gap / sample / RTF / pieces | Trial 1 handoff / gap / sample / RTF / pieces | Trial 2 handoff / gap / sample / RTF / pieces |
|---|---:|---|---|---|---|
| hk-015-a | 15 | 2670 / 0 | 2791 / 0 / 3845 / 1.185 / 2 | 3435 / 0 / 4882 / 1.368 / 2 | 3339 / 0 / 4728 / 1.316 / 2 |
| hk-015-b | 14 | 3509 / 0 | 3631 / 0 / 3630 / 0.981 / 2 | 2966 / 0 / 3337 / 1.324 / 2 | 3064 / 0 / 3517 / 1.407 / 2 |
| hk-015-c | 15 | 2938 / 0 | 3161 / 0 / 3160 / 1.185 / 2 | 1982 / 389 / 1981 / 1.134 / 2 | 1985 / 410 / 1984 / 1.139 / 2 |
| hk-020-a | 20 | 5687 / 0 | 5988 / 0 / 5987 / 0.855 / 1 | 4807 / 0 / 4806 / 1.094 / 2 | 4627 / 0 / 4626 / 1.063 / 2 |
| hk-020-b | 19 | 5232 / 0 | 6015 / 0 / 6013 / 0.974 / 1 | 4474 / 0 / 4473 / 1.032 / 2 | 4761 / 0 / 4760 / 1.076 / 2 |
| hk-020-c | 20 | 5088 / 0 | 5337 / 0 / 5335 / 0.818 / 1 | 4396 / 0 / 4395 / 1.078 / 2 | 4576 / 0 / 4575 / 1.121 / 2 |
| hk-025-a | 25 | 4081 / 0 | 4353 / 0 / 4350 / 0.710 / 3 | 4320 / 0 / 4319 / 0.721 / 3 | 4280 / 0 / 4278 / 0.715 / 3 |
| hk-025-b | 25 | 4871 / 0 | 5138 / 0 / 5137 / 0.947 / 2 | 5231 / 0 / 5229 / 0.965 / 2 | 5459 / 0 / 5458 / 0.999 / 2 |
| hk-025-c | 25 | 5487 / 0 | 6616 / 0 / 6614 / 0.876 / 3 | 4043 / 0 / 4317 / 1.137 / 3 | 3841 / 0 / 3939 / 1.126 / 3 |
| hk-030-a | 29 | 7501 / 0 | 9030 / 0 / 9029 / 1.027 / 2 | 5278 / 0 / 5276 / 1.035 / 2 | 5670 / 0 / 5756 / 1.098 / 2 |
| hk-030-b | 30 | 9329 / 0 | 10604 / 0 / 10603 / 1.111 / 2 | 6433 / 0 / 8870 / 1.118 / 2 | 6688 / 0 / 9410 / 1.151 / 2 |
| hk-030-c | 29 | 6734 / 0 | 7016 / 0 / 7014 / 0.876 / 3 | 4979 / 0 / 4977 / 1.220 / 3 | 5055 / 0 / 5053 / 1.245 / 3 |
| hk-060-a | 60 | 6637 / 0 | 7213 / 0 / 7208 / 0.564 / 4 | 4410 / 0 / 5174 / 0.817 / 5 | 4786 / 0 / 5902 / 0.864 / 5 |
| hk-060-b | 59 | 7270 / 0 | 7360 / 0 / 7356 / 0.732 / 5 | 4693 / 0 / 6678 / 0.798 / 5 | 4820 / 0 / 6993 / 0.808 / 5 |
| hk-060-c | 60 | 8173 / 0 | 8585 / 0 / 8583 / 0.603 / 3 | 5556 / 0 / 6383 / 0.984 / 5 | 5391 / 0 / 6061 / 0.984 / 5 |
| hk-100-a | 100 | 3140 / 0 | 3419 / 0 / 7305 / 0.540 / 6 | 6185 / 0 / 6176 / 0.605 / 6 | 6452 / 0 / 6444 / 0.610 / 6 |
| hk-100-b | 98 | 5968 / 0 | 6297 / 145 / 6290 / 0.607 / 5 | 3691 / 1694 / 3910 / 0.859 / 7 | 3645 / 1745 / 3783 / 0.873 / 7 |
| hk-100-c | 98 | 6178 / 0 | 6391 / 0 / 6598 / 0.502 / 5 | 6268 / 0 / 6263 / 1.056 / 7 | 6680 / 0 / 6673 / 1.096 / 7 |
| hk-150-a | 149 | 7999 / 0 | 8374 / 0 / 8363 / 0.706 / 7 | 8577 / 0 / 8565 / 0.716 / 7 | 8707 / 0 / 8695 / 0.726 / 7 |
| hk-150-b | 150 | 5270 / 0 | 6298 / 0 / 6285 / 0.626 / 6 | 5968 / 0 / 5954 / 0.658 / 8 | 7046 / 0 / 7035 / 0.692 / 8 |
| hk-150-c | 150 | 7038 / 0 | 7201 / 0 / 7193 / 0.656 / 6 | 7355 / 0 / 7346 / 0.659 / 6 | 7462 / 0 / 7454 / 0.675 / 6 |
| hk-240-a | 239 | 5222 / 0 | 5446 / 0 / 6780 / 0.777 / 9 | 3188 / 0 / 5477 / 0.523 / 11 | 3155 / 0 / 5376 / 0.534 / 11 |
| hk-240-b | 240 | 5669 / 0 | 5866 / 0 / 6663 / 0.693 / 9 | 5856 / 0 / 5995 / 0.676 / 14 | 5977 / 0 / 6313 / 0.707 / 14 |
| hk-240-c | 242 | 5775 / 0 | 6198 / 0 / 6189 / 0.659 / 10 | 6329 / 0 / 6320 / 0.659 / 10 | 6517 / 0 / 6502 / 0.664 / 10 |

## Provenance

The baseline is immutable tag `v1.0.9` at `d07696aa4097f15e6908d194d1940523602045b4`. The fixture source is [pinned publicly](https://github.com/dandelion-love/ggtts/blob/6b54e31724133dc6f52b215174d6a8c68931111f/crates/ggtts-qwen3-tts/fixtures/sizes/hk-sizes.json). Paired comparison SHA-256 `b21e308adb3ac55cba3d6df5d7e4cec18d483fe8d5743fa2a1703e730358c970`. Approved decision artifact SHA-256 `b3651f8919d7cda87da255249cd03cc85e27df8c3a47a1ca0b7fdc66cc44926f`. Detailed measurements are in `policy-measurements.json`.
