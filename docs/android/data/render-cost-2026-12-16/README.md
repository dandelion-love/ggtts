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
| First software handoff | 1001 ms | −521 / +462 ms | −85 / +350 ms |
| Worst modeled unplanned gap | 239 ms | 0 / 0 ms | 0 / 0 ms |
| Modeled unplanned gap count | 0 | 0 / 0 | 0 / 0 |

Every measured metric stayed within the registered control threshold. The two A/A arms had aggregate render-wait RTF 0.728 and 0.748. The forward A/B pair had aggregate RTF 0.732 and 0.708 and the reverse B/A pair 0.700 and 0.712. Each comparison arm had two modeled unplanned gaps across the fixture. The largest ranged from 319 to 624 ms. The A/A arms had two and three modeled gaps, with maxima of 770 and 1067 ms.

The per-arm elapsed acquisition times ranged from 14m06s to 14m47s. Start and end AP temperatures spanned 39.2–47.0 °C. These are resident trace-off observations. The actual retained boundary, native generation RTF in this route and deadline-aligned occupancy remain unknown.

### Tab S9 resident trace off

All 144 scored reads passed on the cross-check using the same fixture, builds and mode. The controls give a separate variation floor for this device.

| Metric | A/A absolute paired p90 | First pair median / p90 | Reverse pair median / p90 |
| --- | ---: | ---: | ---: |
| Render-wait RTF | 0.0278 | +0.0032 / +0.0176 | −0.0012 / +0.0116 |
| First software handoff | 245 ms | +19 / +224 ms | −4.5 / +145 ms |
| Worst modeled unplanned gap | 0 ms | 0 / 0 ms | 0 / 0 ms |
| Modeled unplanned gap count | 0 | 0 / 0 | 0 / 0 |

Every metric stayed within the registered control threshold. Aggregate render-wait RTF was 0.564 and 0.581 in A/A, 0.587 and 0.591 in the forward A/B pair, and 0.591 and 0.590 in the reverse B/A pair. Each A/B arm had one modeled unplanned gap, with a worst gap of 133 ms across those four arms. The controls had zero and one gap, with a worst gap of 149 ms.

AP temperatures spanned 28.6–42.9 °C, with near-matched AP starts within each comparison pair (38.5/38.9 and 40.3/40.2 °C). The two effect orders also differed in sign for render-wait RTF and first handoff. This cross-check supplies an independent observation within its measured same-build variation.

### Other blocks

The resident hidden and visible blocks are pending. Process-cold acquisition remains unmatched because the current route prepares the model before the first scored read.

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
