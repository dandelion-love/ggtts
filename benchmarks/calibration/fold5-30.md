# Fold5 cold calibration for 30-character reads

Keep the active v1.0.9 reference. The candidate from three clean runs is **RTF 1.03**
and **8.9 s to first audio**. The active reference is 0.93 and 8.3 s.
The single later run used by [PR 1056](https://github.com/dandelion-love/ggtts/pull/1056)
is 1.12 and 10.0 s. Adopting either candidate would relax the current gate.
No release threshold, baseline or waiver changes here.

## Method

The [measurement extract](fold5-30.json) retains all 24 labels, their order,
RTF, first audio, completion status, start temperatures, report digest and native
library digest for each of four existing SM-F946W debug device runs. It excludes
private paths, device identifiers and text. Cold means battery and processor at
or below 33 °C when the ladder starts. The model can already be resident.
These are repeated full ladders on one device, so their order and thermal history
still matter.

Use all three clean repeats from commit 4d1701c1. All passed their device flows
and started the ladder without a cooling timeout. The fourth report at cd052050
has the same native digest and is kept separate to evaluate the single-run proposal.
For each label take the median RTF and median first audio independently over
the three repeats. Apply the release gate's median across the three labels.
Report individual values to make the effect of passage order visible.

| Label | Run 1 RTF | Run 2 | Run 3 | Median RTF | Median first audio | Fourth RTF |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| hk-030-a | 1.15 | 0.91 | 0.91 | 0.91 | 8.2 s | 1.12 |
| hk-030-b | 1.04 | 1.38 | 1.08 | 1.08 | 10.5 s | 1.17 |
| hk-030-c | 1.03 | 0.89 | 1.24 | 1.03 | 8.9 s | 0.86 |

## Replay and safeguards

Run `python apps/flutter/tool/test_device_flows.py` from the repository root.
The calibration test recomputes both candidate medians from the extract. The
recording test exercises a complete control and rejects incomplete, duplicate,
unmeasured and misidentified inputs without changing the previous file.
`--record-baseline` replaces each submitted flow as a whole. It does not combine
repeat measurements. Review calibration separately before adopting new values.

Two historical short runs at 7c65495c used local FLOW_SIZES and FLOW_RENDER
filters plus renderFlags in app_flows_test.dart to limit sizes to 15–30 and
switch render.live_plan off or on. The historical 1.46 short-size bar includes
those runs. For the current comparison use the full size-ladder flow without
those filters. No historical release entry has been rewritten.
