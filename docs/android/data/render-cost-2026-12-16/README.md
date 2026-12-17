# December 16 Android resident reader cost

[Registered protocol](https://github.com/dandelion-love/ggtts/issues/1060#issuecomment-7761726228) · [Acquisition harness](https://github.com/dandelion-love/ggtts/pull/1076)

The 18-run Fold5 short pilot passed. The app used the ordinary Speak path for the same 15-character label in all three routes. Trace off recorded zero timing events and zero chart paints. Hidden recorded 20 events on A or 27 on B, with zero chart paints. Visible recorded the same event counts and 40–44 paints. Its measured scope includes both the populated timing panel and live chart.

## Conditions

| Field | Value |
| --- | --- |
| Baseline A | v1.0.10, 9f6e1ebdce85ec76ced40fcc8e9863b76a8cd945 |
| Candidate B | local integration a01873f0760f1e39bb4425f45d1e7f5496f65318, tree df9912b934d2a4cffcfda56efb532444f3f887d7 |
| Acquisition | Isolated ordinary-reader debug APKs, arm64-v8a, voice hk_voice_343, LiteRT GPU FP16 |
| Device displays | Fold5 Android 17, unfolded 1812×2176. Tab S9 Android 16, native 1600×2560. |
| Power | USB, documented separately in each device receipt |
| Fixture | 24 public labels and one unscored warm-up per resident arm |
| Order | Same-build A/A, followed by A B B A. The second A/B pair reverses the fixed shuffled label order. |
| Cutoff | 15:24:45 UTC, eight hours from the integrated candidate commit |

Receipts pin the APK, native library inventory, model inventory and fixed-settings digests. Temperatures and timing are recorded per acquisition. The [provenance inventory](provenance.json) records shared model-role digests and identical per-APK native members across the devices. The comparison reports each device separately.

## Reconstruct candidate B

The measured integration commit ID identifies the acquisition receipt. Its
public source inputs rebuild tree
`df9912b934d2a4cffcfda56efb532444f3f887d7`.
The [reconstruction script](candidate-source.sh) starts from public
`f7feec40da2874ecf822ddb75b46566c70fd970f`, merges 13 pinned public commits
in the acquisition order and checks each intermediate tree. The later reader
UI updates and the adaptive Stop fix in #1080 fall outside this measured
tree.

In a source clone containing this evidence folder:

```sh
git fetch origin rc 10091545fed5dee047f2a6bb38655de54b156334
revision=$(sh docs/android/data/render-cost-2026-12-16/candidate-source.sh)
git rev-parse "$revision^{tree}"
```

Use the verified reconstruction in a disposable checkout before applying
the acquisition overlay. The reconstruction commit ID is synthetic.
The tree hash is the source identity check. The APK and native binary hashes
remain the identities of the measured artifacts.

## Full results

### Fold5 resident trace off

All 144 scored reads passed across the two A/A arms and four A/B arms. B-minus-A differences are paired by fixture label. Each median must clear the absolute paired A/A p90, and both orders must agree, before attributing a shift.

| Metric | A/A absolute paired p90 | First pair median / p90 | Reverse pair median / p90 |
| --- | ---: | ---: | ---: |
| Render-wait RTF | 0.155 | −0.047 / +0.066 | −0.003 / +0.051 |
| First software handoff | 1001 ms | −520.5 / +462 ms | −84.5 / +350 ms |
| Worst modeled unplanned gap | 239 ms | 0 / 0 ms | 0 / 0 ms |
| Modeled unplanned gap count | 0 | 0 / 0 | 0 / 0 |

The two A/A arms had aggregate render-wait RTF 0.728 and 0.748. The forward A/B pair had aggregate RTF 0.732 and 0.708 and the reverse B/A pair 0.700 and 0.712. Each comparison arm had two modeled unplanned gaps across the fixture. The largest ranged from 319 to 624 ms. The A/A arms had two and three modeled gaps, with maxima of 770 and 1067 ms.

The per-arm elapsed acquisition times ranged from 14m06s to 14m47s. Start and end AP temperatures spanned 39.2–47.0 °C. These are resident trace-off observations. The actual retained boundary, native generation RTF in this route and deadline-aligned occupancy remain unknown.

### Fold5 resident trace on, chart hidden

All 144 scored reads passed with complete validated native traces and zero chart paints.

| Metric | A/A absolute paired p90 | First pair median / p90 | Reverse pair median / p90 |
| --- | ---: | ---: | ---: |
| Render-wait RTF | 0.087 | +0.001 / +0.047 | −0.012 / +0.019 |
| Native generation RTF | 0.087 | +0.002 / +0.050 | −0.009 / +0.018 |
| First software handoff | 720 ms | −113 / +388 ms | −32 / +185 ms |
| Worst modeled unplanned gap | 0 ms | 0 / 0 ms | 0 / 0 ms |
| Modeled unplanned gap count | 0 | 0 / 0 | 0 / 0 |

Aggregate native generation RTF was 0.749 and 0.750 in A/A, 0.747 and 0.745 in the forward A/B pair, and 0.736 and 0.755 in the reverse B/A pair. Each arm recorded two modeled unplanned gaps. The largest comparison gap was 615 ms.

### Fold5 resident trace on, panel and chart visible

All 144 scored reads passed with complete native traces and at least one actual
chart paint per read.

| Metric | A/A absolute paired p90 | First pair median / p90 | Reverse pair median / p90 |
| --- | ---: | ---: | ---: |
| Render-wait RTF | 0.098 | −0.010 / +0.035 | −0.024 / +0.005 |
| Native generation RTF | 0.088 | −0.005 / +0.034 | −0.020 / +0.005 |
| First software handoff | 820 ms | +78.5 / +381 ms | −161.5 / +179 ms |
| Worst modeled unplanned gap | 0 ms | 0 / 0 ms | 0 / 0 ms |
| Modeled unplanned gap count | 0 | 0 / 0 | 0 / 0 |

Aggregate native generation RTF was
0.758 and 0.769 in A/A,
0.775 and 0.761 in the forward A/B pair,
and 0.755 and 0.774 in the reverse B/A pair.
The forward and reverse pairs had 4 and 4 modeled unplanned
gaps across their 48 reads each. The largest comparison gap was 938 ms.

### Tab S9 resident trace off

All 144 scored reads passed on the cross-check using the same fixture, builds and mode. The controls give a separate variation floor for this device.

| Metric | A/A absolute paired p90 | First pair median / p90 | Reverse pair median / p90 |
| --- | ---: | ---: | ---: |
| Render-wait RTF | 0.0278 | +0.0032 / +0.0176 | −0.0012 / +0.0116 |
| First software handoff | 245 ms | +19 / +224 ms | −4.5 / +145 ms |
| Worst modeled unplanned gap | 0 ms | 0 / 0 ms | 0 / 0 ms |
| Modeled unplanned gap count | 0 | 0 / 0 | 0 / 0 |

Aggregate render-wait RTF was 0.564 and 0.581 in A/A, 0.587 and 0.591 in the forward A/B pair, and 0.591 and 0.590 in the reverse B/A pair. Each A/B arm had one modeled unplanned gap, with a worst gap of 133 ms across those four arms. The controls had zero and one gap, with a worst gap of 149 ms.

AP temperatures spanned 28.6–42.9 °C, with near-matched AP starts within each comparison pair (38.5/38.9 and 40.3/40.2 °C). The two effect orders also differed in sign for render-wait RTF and first handoff. This cross-check supplies an independent observation within its measured same-build variation.

### Tab S9 resident trace on, chart hidden

All 144 scored reads passed with complete validated native traces and zero chart paints.

| Metric | A/A absolute paired p90 | First pair median / p90 | Reverse pair median / p90 |
| --- | ---: | ---: | ---: |
| Render-wait RTF | 0.0237 | −0.0007 / +0.0095 | +0.0035 / +0.0139 |
| Native generation RTF | 0.0243 | −0.0005 / +0.0064 | +0.0026 / +0.0143 |
| First software handoff | 172 ms | 0 / +143 ms | +44.5 / +203 ms |
| Worst modeled unplanned gap | 0 ms | 0 / 0 ms | 0 / 0 ms |
| Modeled unplanned gap count | 0 | 0 / 0 | 0 / 0 |

Aggregate
native generation RTF was 0.655 and 0.657 in A/A, 0.658 and 0.655 in the
forward A/B pair, and 0.657 and 0.655 in the reverse B/A pair. The four
comparison arms recorded five modeled unplanned gaps in total, with a
maximum of 141 ms. AP temperature spanned 37.3–42.5 °C.

### Tab S9 resident trace on, panel and chart visible

This block is incomplete. The two controls and first A arm completed
72 reads. The first B arm completed 19 and failed on label
`hk-240-a`. Four further labels in that job and the reverse B/A jobs
were unrun. The receipts preserve 91 completed reads and the one failed
read. The registered stop rule ended this block.

The [sanitized event excerpt](s9-visible-interruption.json) records
window focus loss in the isolated app process. The process recorded
`onAudioFocusChange(-2)` and audio focus loss 1.247 seconds later.
The render stopped 21.311 seconds after those audio events. The app
emitted its stream-end event another 189 ms later. The observations
establish event order. The source of the focus
change and any underlying AudioTrack fault are unknown. AP temperature
was 39.2 °C at the beginning of the interrupted arm and 52.6 °C at its
end.

The source-build comparison and hidden-to-visible contrast are inconclusive
on S9. A separate later S9 build passed two requested Stop interactions
reported in [#1079](https://github.com/dandelion-love/ggtts/issues/1079#issuecomment-7765737082).

### Descriptive trace-route contrasts

The hidden-minus-off contrast toggles the requested timing observer while the
chart stays hidden. Acquisition order across routes is fixed. The table
lists per-label median and p90 changes for the two repeats.

| Device and build | Render-wait RTF, repeat 1 / repeat 2 | First software handoff, repeat 1 / repeat 2 |
| --- | ---: | ---: |
| Fold5 A | −0.031 / +0.102 and +0.023 / +0.045 | −439 / +889 ms and +72 / +344 ms |
| Fold5 B | −0.004 / +0.092 and −0.004 / +0.033 | −21 / +529 ms and +37 / +247 ms |
| Tab S9 A | +0.003 / +0.016 and +0.002 / +0.017 | +24 / +183 ms and −3 / +203 ms |
| Tab S9 B | +0.003 / +0.010 and +0.005 / +0.017 | −17 / +80 ms and +57 / +191 ms |

The Fold5 visible-minus-hidden contrast adds the populated playback timing
panel and the live chart. These comparisons also use fixed route order.

| Build | Render-wait RTF median / p90 | Native generation RTF median / p90 | First software handoff median / p90 |
| --- | ---: | ---: | ---: |
| A | +0.018 / +0.065 and +0.025 / +0.078 | +0.012 / +0.065 and +0.021 / +0.075 | +124 / +454 ms and +233 / +783 ms |
| B | +0.023 / +0.078 and +0.026 / +0.055 | +0.016 / +0.077 and +0.022 / +0.047 | +176 / +658 ms and −40 / +580 ms |

### Coverage and next discriminating test

| Device | Resident trace off | Resident hidden | Resident visible |
| --- | ---: | ---: | ---: |
| Fold5 | 144 completed | 144 completed | 144 completed |
| Tab S9 | 144 completed | 144 completed | 91 completed, 1 failed, 52 unrun |

Across the five completed blocks, no measured build comparison cleared the
registered requirement for both paired medians. Tail p90s are reported
separately. These observations leave the reader, tracing and generation
priorities unresolved. The Tab S9 visible block
ended at the output interruption. Process-cold rows remain unrun. The
model-ready step initializes the model before Speak, so process-cold timing
requires a route that measures startup.

The next occupancy test is a short, warm candidate pair with a verified shared
render clock. Record each talker and predictor graph pass with live and
padded rows, the matching scheduler deadline, and the observed output
handoff. Keep the two graph durations separate. Compare repeated padded
one-live-row intervals that overlap missed deadlines with the same-build
gap floor before deciding whether to run a one-live-row experiment. The
current receipts leave actual retained onset and deadline-aligned graph
occupancy unknown.

## Replay

From the repository root in a POSIX shell:

```sh
evidence=docs/android/data/render-cost-2026-12-16
tool=apps/flutter/tool/render_cost.py
find "$evidence/pilot-receipts" -name '*.receipt.json' -print | sort |
  xargs python "$tool" compare "$evidence/pilot.json" /tmp/ggtts-pilot.json
find "$evidence/matched-receipts" -name '*.receipt.json' -print | sort |
  xargs python "$tool" compare "$evidence/full.json" /tmp/ggtts-full.json
cmp /tmp/ggtts-pilot.json "$evidence/pilot-receipts-comparison.json"
cmp /tmp/ggtts-full.json "$evidence/matched-receipts-comparison.json"
```

The receipt fields contain checked timing values, approved categorical values and public fixture labels. The existing fixture digest pins the corresponding text separately. Trace-off carries callback-wait RTF and software handoff. Native generation RTF is available only when the measured terminal events supply generation duration. The chart model estimates unplanned gaps after accounting for intentional holds. Actual retained onset and deadline-aligned graph occupancy remain unknown unless separate observations establish them.
