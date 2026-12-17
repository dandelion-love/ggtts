# Matched ordinary reader timing comparison

This host harness implements the acquisition and analysis protocol registered
on [#1060](https://github.com/dandelion-love/ggtts/issues/1060#issuecomment-7761726228).
It does not command a device, change the shipped reader, or modify the release
thresholds. The investigation starts with a short Fold5 pilot. Record incomplete
blocks instead of extending the timebox or dropping failures.

## Build once per source

Apply the study overlay to two disposable checkouts, one at v1.0.10 and one
at the pinned candidate SHA. A clean overlay check is available with `--check`.
The overlay drives the existing ordinary size-ladder flow through the Speak
button and refuses benchmark mode. Off and hidden both suppress the live chart;
visible enables the live chart and populated playback timing panel. Hidden and
visible both request the native timing observer. A hidden-to-visible comparison
includes the cost of both the panel and the live chart.
The test records whether trace lines arrived and whether the actual chart painter
ran. The trace request is read from the runtime input file, so one APK per source
can exercise all three modes.

From the harness source checkout:

```sh
# Use a disposable v1.0.11 checkout. Later builds removed the measured chart.
python apps/flutter/tool/render_cost.py patch /path/to/disposable-checkout
```

In each overlaid Flutter app, build the same debug target and Dart defines. Use
the release's Android native library build and the same Android target ABI.
Keep the exact same APK and settings for all mode toggles and relaunches for
that source and device. The suffix keeps the regular app's package separate.

```sh
GGTTS_APPLICATION_ID_SUFFIX=.cost111 flutter build apk --debug \
  --target-platform android-arm64 --target integration_test/app_flows_test.dart \
  --dart-define=FLOW_ONLY=size-ladder \
  --dart-define=FLOW_TEXTS_FILE=cost-flow-texts.json \
  --dart-define=FLOW_RUN_ID=cost111
```

Verify the package ID before installing the test APK. Use an authorized device
session and only the isolated package. Prepare the existing model with LiteRT GPU FP16. The test selects voice 343
through the reader voice control before warming up or measuring. Pin model and codec file hashes, thread count, seed
policy, scheduler and batch settings, output and display mode, power conditions,
and the Android OS. The ordinary progress/evidence routes are mutually exclusive
in the app, so the overlay suppresses the following/evidence stream in every arm.
Pause, adaptive and frame output configurations are outside the matched control.
Unmatched conditions are failures to match.

## Pilot and capture

```sh
python apps/flutter/tool/render_cost.py plan pilot.json --pilot --candidate CANDIDATE_SHA
python apps/flutter/tool/render_cost.py input pilot.json fold5-resident-off-control-0 cost-flow-texts.json
```

Copy that runtime input to the isolated package's external files directory before
launching the previously built APK. The file includes public fixture text for
input only. Archive the manifest and redacted receipts. The flow reads the input
on test startup, so stop the isolated process between jobs without rebuilding.
The resident job does an unscored warmup before starting its listed reads.
Cold jobs require `input --label LABEL` and a separate process for each label.
Observe both processor and battery at or below 33 °C before each cold receipt.
Mark a cooling timeout explicitly. Do not accept it as a cold read.

The pilot has one short label across the three routes, one A/A pair per route,
and the ABBA comparison to prove the routing of both APKs. Check all pilot jobs
before starting longer work. On output failure, a mismatched backend, or a missing
required trace, stop the current block. Save what ran and record the cause.
For each acquisition keep the unmodified local test report and the metadata that
pins the build and running conditions. The helper copies only the named
cost fields, label, terminal status and sanitized trace to the public receipt.

Example metadata fields:

```json
{
  "source_commit": "<40-character source commit>",
  "app_sha256": "<APK SHA-256>",
  "native_sha256": "<SHA-256 of native-library digest inventory>",
  "model_sha256": "<SHA-256 of model-and-codec digest inventory>",
  "settings_sha256": "<SHA-256 of the fixed settings manifest>",
  "abi": "arm64-v8a",
  "build_mode": "debug",
  "os": "Android 16",
  "display": "unfolded",
  "power": "usb",
  "battery_start_c": 31,
  "battery_end_c": 32,
  "processor_start_c": 32,
  "processor_end_c": 33,
  "cooling_timeout": false
}
```

Record the fixed display and power settings and their digest alongside the raw
capture. Public receipts use closed posture and power categories. Use actual
settings and temperatures per receipt. A cold job can have several
separate per-label receipts. Prefix the receipt filenames with acquisition ordinals so that the shell expansion passes them in order.
The app report's per-read start/end timestamps check job order. Test setup and
renderer failure details belong with the operator's local raw artifacts.

```sh
python apps/flutter/tool/render_cost.py collect pilot.json JOB report.json metadata.json receipt.json
python apps/flutter/tool/render_cost.py compare pilot.json pilot-result.json receipts/*.json
python apps/flutter/tool/render_cost.py plan full.json --candidate CANDIDATE_SHA --pilot-receipt pilot-result.json
```

The full plan requires a clean same-fixture, same-source pilot result. For each
device, mode and load stratum it emits two same-build controls followed by
A B B A. The second pair reverses the same seeded 24-label order. Start with the Fold5
resident trace-off block and the Tab S9 resident trace-off cross-check. The
remaining routes and cold blocks stay inconclusive if their matched receipts
are missing when the one-working-day timebox ends. Supply partial receipts to `compare` instead of filling
missing entries. Fold5 and Tab S9 are summarized separately.

## Read the results

Render-wait RTF uses renderer callback wait over delivered PCM duration in both
trace states. Aggregate render-wait RTF divides summed waits by summed audio.
Native generation RTF is separate and only appears with a measured
`read_end.generation_ms` for all reads in that arm. The trace-off arm can be
missing this value. First handoff is a software event. An observed retained
boundary can be attached as metadata `retained_starts` keyed by label, with
`source: "observed_retained_boundary"`, `offset_ms` and `evidence_sha256`.
Model estimates and bare cursors do not become observed retention times.
Intentional hold samples already in delivered PCM extend the previous piece
once. The chart model measures the residual unplanned gaps.

The result gives per-label B-minus-A values for both orderings and the median,
p90 and maximum. It calls a direction only when both medians agree and each
exceeds the absolute same-build paired p90 for that metric. Incomplete,
unmatched or pilot blocks remain inconclusive. Within-build mode contrasts are descriptive because mode order is not
counterbalanced. Each successful traced read must contain a complete validated
trace, with its terminal delivered samples matching its piece deliveries and
app-side PCM duration within per-piece rounding.

Component occupancy needs a separate instrumentation receipt. The baseline
cannot report it. Candidate aggregate occupancy bins show graph work, but
do not identify the interval or missed deadline. Optional metadata `occupancy`
rows can describe individually observed graph passes using `graph`,
`live_rows`, `capacity_rows`, `label`, `row_epoch`, `start_ms`, `end_ms` and
`deadline_ms`, all aligned by a verified `clock: "verified_render_origin"`.
Attach the aligned source receipt digest as `occupancy_evidence_sha256`.
The analysis rejects overlapping intervals within each graph and piece, and
keeps the talker and predictor totals separate. It supports a one-live-row
experiment only when verified one-live-row padded work overlaps a missed
deadline and exceeds the matched control gap variation in at least two
candidate jobs. The result lists the overlapping intervals and matched deadlines
for inspection. Coincident work supplies an experiment target. A targeted arm
is needed to measure whether suppressing padded work changes the missed deadline.
Without those observations the occupancy decision remains inconclusive.
The next discriminating test is to capture those matched graph intervals and
the scheduler's deadline boundary in a short verified pair.

## Fold5 short pilot on 2026-12-16

The resident pilot passed all 18 jobs on the 15-character fixture label.
The isolated debug APKs used v1.0.10 and candidate
a01873f0760f1e39bb4425f45d1e7f5496f65318. Each scored read completed
with voice 343 and LiteRT GPU FP16. The off route recorded no native
events or chart paints. Hidden recorded 20 native events on A and 27 on B
and did not paint the chart. Visible captured the same event counts and
painted the chart 40–44 times. The receipts were regenerated and validated
after completing acquisition. These observations verify the three routes.
The one-label pilot does not estimate the release effect.

The full acquisition starts with the Fold5 resident trace-off A/A and ABBA
block. The current sizing estimate is 12–18 minutes per 24-label resident
job. Start later blocks only if the timebox permits completing them.
