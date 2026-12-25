---
type: Research Finding
title: The cost model a live read is planned against
description: A batched Qwen3-TTS read on a Galaxy Z Fold5 costs edge steps per chunk, steps per character, a solo step, and a batched step that grows with live rows and with the context they have made. Since #1022 the batched terms are refitted to 186 live piece arrivals and predict held-out texts within 8 to 12% (median). It fits the frame counts it was fitted to within 8% and the app ladder within 14%, predicts the frames of 24 held-out texts within 0.4% in total, and the live planner uses it to start within about a second of today's first audio with under a second of silence where any plan can.
tags: [android, performance, planning]
status: draft
generated: { by: claude-code/opus-5.5, at: 2026-12-10T12:00:00-08:00 }
---
# Fold3 VoxCPM calibration (#1383)

The [Fold3 measurements](../../data/voxcpm-fold3-calibration.json) exercise the sequential
`frame_all` path. The [fit](../../../../scripts/fit_voxcpm_cost.py) reuses Qwen's
`hk-sizes.json`, spoken-character rule, text holdouts and device-flow gap accounting.
[The admission test](../../../../crates/ggtts-core/tests/cost_model_fit.rs) feeds the measured
costs through `flow_step_s` and `frame_stream_fits` for a single opener. Even before the first
narrator handoff, this configuration falls behind. No automatic scheduling defaults change.

The recorded calibration predates the corrected `flow_solve.calls` counter: its units are nominal solver
rows, including the idle first step (20 per patch at ten steps and guidance 2). New reports count evaluated
rows (18 at those settings). The fitter rejects captures with different calls per patch; keep captures from
one counting convention together. The historical fit remains in its recorded units.
## Fold3 observations

This timing screen used 12 of the 24 size texts, one fresh process each. The 15, 30 and 60
character rungs were interleaved, followed by the three 100-character reads. Battery readings
during the run rose from 24.4 to 32.0 °C. The phone was USB powered. Temperature and text
length are confounded. These numbers apply to this build and setting only.

| Target characters | Total wait | Longest wait | RTF | First PCM |
| ---: | ---: | ---: | ---: | ---: |
| 15 | 11.17 s | 0.57 s | 4.55 | 912 ms |
| 30 | 24.85 s | 0.67 s | 4.82 | 1273 ms |
| 60 | 51.21 s | 6.51 s | 4.98 | 1464 ms |
| 100 | 91.14 s | 6.79 s | 5.84 | 1685 ms |

Each cell is the median of the three texts. First PCM starts at render entry, after load.
Waits replay the CLI's engine-time arrivals through the same silence calculation as the
device ladder. They exclude sink stalls and assume immediate consumption. Actual Android
playback, taps and audible silence were outside this measurement. The 0.8 s planner objective
concerns a single gap. The device ladder separately flags a median total over 1 s.
On the 15-character rung every individual wait stayed below 0.8 s, yet the median total
was over 11 seconds. Both measures matter.

One patch supplies 160 ms of audio. Recurring generation averaged
711.2 ms, including 625.0 ms for the flow solve. Inline decode took
another 87.7 ms per patch. Across the three held-out suffixes, median absolute
relative error for recurring work ranged from 5.5% to 13.6%. The error covers recurring compute only.

The 6 cold handoffs cost approximately 495 ms to prepare and encode plus
208 ms to prime per second of capped opener. Held-out median absolute errors
for this one-off cost ranged from 282 to 582 ms across folds. The 3 later cache hits
averaged 1.96 ms for lookup. Reducing the recurring flow cost has the most leverage
across the whole read. Making the cache faster cannot remove the first miss.

## What the timers mean

```mermaid
sequenceDiagram
    participant P as Pipeline
    participant V as VoxCPM
    participant C as Reference cache
    P->>V: First chunk
    V-->>P: PCM patches
    P->>V: Next chunk with opener reference
    V->>C: Look up reference
    alt Cache miss
        V->>V: Prepare samples and encode
        V->>V: Prime language model state
        V->>C: Retain primed reference
    else Cache hit
        C-->>V: Reuse primed reference
    end
    V->>V: Text prefill and patch generation
    V-->>P: PCM patches
```

For a fresh story the first chunk sets the narrator. A miss pays encoding and priming once.
A hit measures the cache lookup and promotion. Separate counters distinguish an unused stage
from a lookup that rounds to zero milliseconds. Load-time voice preparation is outside this fit.
The opener length estimate uses generated frames times frame duration capped at the pipeline's
10 seconds. This path streams raw frames and bypasses edge trimming. The estimate excludes the
punctuation pause. A path that trims needs the kept duration.

Recurring work sums the flow solve, local encoder and language model step. The held-out estimate
uses spoken characters times training patches per character times training milliseconds per patch.
Cold predictions use measured opener length times training encode and prime milliseconds per opener
second. They are conditional on having the opener. Miss lookup, prefill, decode and output writes
stay separate. The trace's `decode_in_generate` timer is inside generation. Adding it to render
time would count it twice. The standalone decode timer is zero on this path.

## Reproduce the screen

Use a Galaxy Z Fold3 (SM-F926W), four CPU threads, the armv8.2_2 ggml variant and the model hash
in the capture. The Android arm64 CLI used the code in #1383 over `8487b97b`, NDK 27.2.12479018,
API 28, ggml and bindgen. Its SHA-256 was
`71313f3c98fbb495e65b104f59c19d4c1689f7232587752bbdcfc95cb2954330`.

Run one process per label in a fresh directory. Use the fixture ID as the first line of
`story.txt` and the matching fixture text on the second. Use the same build, device, model
and thread count throughout. The CLI logs cannot establish the phone identity or thread count.

```sh
ggtts-render --engine voxcpm --model "$MODEL" --offline --threads 4 \
  --flow-steps 10 --flow-guidance 2 --story story.txt --scheduler sequential \
  --stream-unit frame_all --stream-raw --stream stream.wav --out read.flac \
  --timing-report timing.json --timing-version 3 --log-level info --log-format json \
  --trace trace.jsonl --trace-level 1 >render.log 2>&1
```

Collect `timing.json`, `trace.jsonl` and `render.log` under each label. From the checkout run
`python3 scripts/fit_voxcpm_cost.py CAPTURES --allow-partial --summary`.
Omit `--allow-partial` to require all 24 texts. Omit `--summary` to inspect exact piece arrivals.
Run `python3 scripts/test_fit_voxcpm_cost.py` to refit the committed measurements without a phone.

# Status, 2026-12-18: the model is stated in generation steps, and gains a decode term (#1158)

The model counted one model step as one 80 ms codec frame at a fixed cost, and left decoding out. Both fit Qwen3-TTS
only. An engine whose step makes a patch of latent frames, whose step cost follows its flow settings, or whose decoder
shares the processor with generation could not be planned against it.

**The change.**
- **The terms are per generation step.** A step is one pass of the engine's generator, and makes `step_audio_s`
  seconds of audio. `edge_frames`, `frames_per_char` and `frame_s` are now `edge_steps`, `steps_per_char` and
  `step_audio_s`. For Qwen3-TTS a step is one codec frame, so every number is the number it was.
- **The engine supplies the rate, from its load.** Where a load setting changes what a step costs, the engine computes
  the step terms from it. For a flow-matching engine that is `flow_step_s`: the language model's step plus the
  solver's network evaluations in a step, which follow `load.flow_steps` and double when guidance is on. Halving the
  flow steps then shortens the planned holds with no constant edited.
- **Decode has a term.** `decode_s_per_audio_s` is what a chunk's decode costs for each second of audio it generated,
  while generation waits. It is 0 for a decoder that runs beside generation, which is Qwen3-TTS's case, and positive
  for one that shares the generator's processor. Each chunk then arrives later by its own decode and by the decodes
  before it.
- **Frame streaming is the planner's to pick, and only when it is safe.** `render.stream_unit` `auto` hands a read's
  first chunk to the output as it is made only when the rate predicts no silence over `render.max_gap_s`, at the rate
  and at 1.4 times the step times (`frame_stream_fits`). Otherwise the read is planned in chunks with holds, as before.
  The default stays `chunk`.

**What did not change.** The objectives, their order and their defaults. Qwen3-TTS's constants. Its live plans: on
the 24 texts of `hk-sizes.json` the chunk lengths, the opening and every predicted time are the recorded ones to the
bit (`crates/ggtts-core/tests/fixtures/hk-sizes-live-plans.json`, recorded before the change). An engine that declares
no rate still gets the balanced plan and no live plan.

**Why frame streaming needs the check.** A first chunk streamed by frame is heard from its first step, so the read
starts early. But each step then has to arrive before the one before it has played, and nothing holds for the chunks
that follow. On the Fold5 a Qwen3-TTS step costs 85 ms and plays 80 ms: a frame-streamed read started at 1.1 s and
then left 4.4 s of silence. The prediction counts the steps that fall behind in the first chunk as one silence, and
each later chunk's wait as another. At the Fold5 rate it refuses frame streaming for Qwen3-TTS.

**At the time of #1158** no flow engine had been fitted. `flow_step_s` is the shape its terms take, and the latent
test engine's numbers are stand-ins. The decode term is a model of a decoder that blocks generation, not of one that
slows it by sharing cores.

# Status, 2026-12-12, later: the batched costs are refitted to live reads, with a context term (#1022)

A cold Fold5 run of the size ladder at aa9df270 met outcomes the planner had ruled out: first audio 12.3 s on hk-060-b,
a gap of about 2.9 s on hk-060-a, and 1.2 to 1.8 s of silence on 100-character reads. The cause is the cost model.

**What was off.** Over two cold runs of all 24 texts (the gate at aa9df270 and the live-read-1 reference at 40f8963b,
both drawing every chunk in passes), the planner's predicted piece arrivals against the engine log's:
- The frames are right: predicted totals within 1.4% on average (median 4.9% per read).
- The step costs are not. Pieces arrived 8% later than predicted on average, and 52% of them more than 10% later.
- The error has a shape. The first piece came about on time and later pieces late: measured over predicted, the time
  after the first piece ran a median 1.27 times the first piece's own ratio, 1.99 at the 90th percentile. The live loop
  rescales its holds by the first piece's arrival, so it cannot see this, and a uniform refit of the pass and row terms
  leaves the replayed gaps where they were.
- On hk-060-a, the plan [14, 24, 22] predicted the third piece in time; it came 2.7 s after the second ended in both
  runs.

**The change.**
- A batched step costs more as its rows' context grows: `kv_step_s`, 0.48 ms a step for each frame the live rows
  have already made, on average across them. Each step attends over every earlier frame, so this is the term the
  shape points at; offered a warm-up term as well, the fit put it at zero. It applies to the padded graph only: a
  one-row step stays at `solo_step_s` flat, as fitted in #1003, since no read in these runs drew a chunk alone.
- The batched terms are refitted to these arrivals: pass 102 ms + 6 ms a live row (was 90 + 12).
- Each later piece may also come `DRAW_SPREAD` (a fifth) of its own generation time late. A plan is scored that way
  too, and its holds, offline and live, allow for it.

**Held out.** Fitted on two thirds of the texts and checked on the third (the -a, -b and -c texts in turn), the median
error per arrival is 8.4%, 8.4% and 11.8% (90th percentile 18.9%, 25.2%, 29.1%). The old constants on the same
held-out texts: 9.0%, 13.3%, 12.9% (23.3%, 28.0%, 25.6%), and early on average by 9.1%, 10.5% and 5.1%. A plain refit
of the pass and row terms without the context term gives 11.0%, 8.6% and 13.6%: the context term adds 0.2 to 2.6
points, real but modest. Holding out one run instead: 8.2% on the gate run (fitted on the reference) and 10.1% on the
reference run. By size, mean error per arrival, old then new:

| size | 15 | 20 | 25 | 30 | 60 | 100 | 150 | 240 |
|---|---|---|---|---|---|---|---|---|
| old | +2% | −14% | −8% | −16% | −14% | −1% | −14% | −5% |
| new | +11% | 0% | 0% | −4% | −6% | +6% | −5% | +3% |

The 15-character reads are the one size the refit makes worse on average (two chunks, nearly all edge frames); they
are over-predicted, which is conservative for gaps.

**The draw spread is a margin chosen on two cold runs of one phone.** It is measured as the live loop predicts: once
the first piece has arrived, the later predictions are rescaled by its measured over predicted arrival (clamped to 0.5
to 4, as `LiveHolds` does), and a later piece is covered if it came no later than that plus the spread. The spread is
the least, in steps of 0.05, that covers 85% of the later pieces of the training reads, with the costs refitted on
those reads alone. Share of held-out later pieces covered:

| held out | chosen | at the chosen spread | at 0.1 |
|---|---|---|---|
| -a texts | 0.20 | 91% | 83% |
| -b texts | 0.20 | 91% | 73% |
| -c texts | 0.20 | 92% | 75% |
| gate run | 0.20 | 78% | 61% |
| reference run | 0.20 | 97% | 88% |

In-sample with the shipped constants: 38% with no spread, 74% at 0.1, 90% at 0.2. An earlier version of this change
shipped 0.1, chosen in-sample on a comparison without the rescale (86% that way); measured as the loop predicts, 0.1
covered 74%. Replaying the measured arrivals through the live loop, rc's holds leave a gap over 0.8 s on four reads of
48 (11.2 s in all), the changed holds at 0.2 on none (0.1 s in all). That replay is in-sample: the spread was chosen on
the same runs, and the replay holds the measured arrivals fixed, so it cannot count what the new plans change.
`scripts/fit_stream_rate.py` reproduces every number in this section from
`crates/ggtts-qwen3-tts/fixtures/sizes/hk-sizes-fold5-live.json`.

**What the planner now picks.**
- On the 24 size-ladder texts, every plan predicts no gap over 0.8 s at 1.4 times the step times and with the draw
  spread, and first audio at the rate is within 10 s on all 24 (at most 9.9 s). At 1.4 times the step times, first
  audio is past 10 s on most texts over 20 characters: the start ceiling is judged at the rate, by design (#1003).
- On the story ladder the start rises, because the holds now cover the draw spread. Start hold, then first audio:

  | read | before | after |
  |---|---|---|
  | 59 characters | 0.61 s, 5.23 s | 2.59 s, 7.08 s |
  | 95 characters | 0.90 s, 5.52 s | 5.25 s, 9.74 s |
  | 154 characters | 0.90 s, 5.52 s | 2.51 s, 6.99 s |
  | whole story (238) | 0, 3.66 s | 1.60 s, 5.11 s |

  This is within the owner's order (no long silence first, then the 10 s start ceiling), and
  `the_start_hold_comes_from_the_same_rate_and_closes_every_gap` pins it about 0.2 s above these values.
- v1.0.8's first audio, the one check on reads opened by a chunk drawn alone, is predicted as before (+0.05 to
  +0.35 s on the 59 to 238-character reads), since the context term does not touch a one-row step.

**Limits.**
- Both runs come from one phone, in one session, cold. Fitted on one run and checked on the other, `kv_step_s` came
  out at 0.29 ms and 0.69 ms: the term is real in both runs but its size is not pinned down. The text folds share
  that phone and session, so they cross-validate the constants, not the choice of terms: the context term and the
  spread's form were chosen with all the data in view.
- The context term is fitted on chunks up to about 45 characters (some 170 frames), the default ceiling. It runs high
  past that: the ceiling-120 read, two chunks of about 118 characters, now predicts 80 s to first audio against
  58.8 s measured. That over-prediction is conservative for gaps.
- The spread does not cover a run that drifts more after its first piece than these two did, such as a warmer or
  throttled phone: holding out the gate run already drops its coverage to 78%.
- The phone check comes after the merge.

# Status, 2026-12-12: the live plan is chosen by objective order (#1003)

The weighted score (first audio + 0.5 × holds + 4 × gaps, averaged with the same at 1.4 times the step times;
`GAP_WEIGHT`, `HOLD_WEIGHT`, `score_s`) is gone, and so is the short-lived efficiency grace. Plans and openings are now
chosen in order by `planning::choose_playback`:
1. no gap mid-read longer than `render.max_gap_s` (0.8 s), at the rate and at 1.4 times the step times;
2. first audio within `render.max_first_audio_s` (10 s), or the earliest if none is;
3. the lowest RTF, within `render.rtf_tie` (5%);
4. the earliest first audio.

The evidence for that order and for each default is in [what a listener minds in a live read](live-playback-ux.md).
The scheduler takes its opening from the same rule and the same pieces (`playback_alone`), and holds are planned as
before (`LiveHolds`), so with holds on the predicted gaps stay 0 at both rates. The ceiling is what bounds the start.

On the predictions, against rc 2513d636:
- 25 and 30-character texts draw every chunk in one pass. The cold A/B on the Fold5 gave RTF 0.83 and 0.96 that way,
  against 1.14 and 1.11 with the first chunk drawn alone.
- Reads of 15 to 100 characters that rc opened with chunks drawn alone now batch them: first audio is 1.1 to 4.3 s
  later and RTF 0.12 to 0.57 lower. Those sizes have no phone evidence yet beyond the 25 and 30-character A/B.
- From 150 characters up, gaps stay 0. One 240-character read (hk-240-b) starts 3.3 s later, at RTF 0.50 against 0.59.

The sections below describe the weighted score as it was.

# Status, 2026-12-11: the live plan with holds is the default (#1003)

A Galaxy Z Fold5 round at d591bc74 ran the app's `size-ladder` flow, all 24 texts of `hk-sizes.json`, twice: once
with the balanced plan (v1.0.8's behaviour) and once with `render.live_plan` and `render.pause_holds` on. Silence is
measured from the engine's own log: playback starts at the first piece, and each later piece plays at the later of its
arrival and the end of the one before. The live run's holds are audio, so they are not counted as silence. Medians of
three reads per size, in seconds; "heard" adds the hold placed before first audio:

| size | balanced: first audio | balanced: silence per read, total, median [max] | live+holds: first audio (heard) | live+holds: silence per read, total, median [max] | holds placed |
|---|---|---|---|---|---|
| 15 | 3.3 | 0.29 [0.79] | 3.2 (3.2) | 0.99 [1.12] | 0.23 |
| 20 | 7.7 | 0 [0] | 5.2 (5.2) | 0 [0] | 0 |
| 25 | 5.2 | 0 [0] | 6.2 (6.2) | 0 [0] | 0 |
| 30 | 8.1 | 0 [0] | 7.2 (7.4) | 0 [0.29] | 0.37 |
| 60 | 4.8 | 0.99 [3.47] | 5.0 (5.2) | 0.40 [0.55] | 0.44 |
| 100 | 6.7 | 7.20 [7.68] | 5.1 (6.3) | 3.22 [6.58] | 0.80 |
| 150 | 3.9 | 13.04 [14.97] | 6.1 (8.2) | 0.04 [0.41] | 0.40 |
| 240 | 11.4 | 13.23 [15.99] | 8.6 (9.8) | 3.22 [6.55] | 0.80 |

- The balanced plan's predicted gaps are real: from 100 characters up it went silent for 7 to 16 s.
- The live plan cut that to 0 to 3.2 s at the median, though it still leaves gaps of up to 6.6 s on some 100 and
  240-character reads.
- Up to 30 characters both runs drew the same chunks, so their first audio differs only by the run (3.2 to 7.4 s against
  3.3 to 8.1 s; the live run started warmer, at 32.7 C against 24.8 C).
- So `render.live_plan` is now on by default; `--no-live-plan` keeps the balanced plan. A read written whole is
  unchanged.

# Status, 2026-12-10, later: the one-row cost is refitted, and the live plan holds at marks (#1003)

`BATCH_STREAM_RATE.solo_step_s` is now **85 ms**, fitted from the Fold5's whole-frame one-row timings below: about 85
ms a frame in a read's first round (`bench1-phone-onerow`, round 0 of each run: 83 to 94 ms) and the app's
19-character read, drawn alone in one chunk at RTF 1.25. Warm, a frame takes 111 to 121 ms; rather than fit that into
the expected rate, every plan is also scored at `PESSIMISM` (1.4) times the step times
(`ggtts_core::planning::PlaybackPrediction::score_s`), so a plan whose pieces arrive just in time loses to one with slack.
At 85 ms the balanced plan's first audio is predicted within 0.7 s of v1.0.8's on all eight ladder reads (15: 4.22 s
against 4.8 measured; 19: 3.82 / 3.5; 24: 4.18 / 3.7; 33: 4.58 / 3.9; 59, 95, 154: 2.85 / 2.8, 2.5, 2.5; 238: 2.25 /
1.9), checked by `the_refitted_rate_predicts_v1_0_8_first_audio_within_0_7_s`.

The batched terms were checked the same way and kept. On the Fold5, `batch_bench` (first round) times a four-row
pass at 164 ms a step and a single request on the padded graph at 156 ms. Costing passes at those (153 ms + 2.7 ms a
live row) predicts the app ladder's RTF 11 to 47% high (mean 28%) and the 15-character line's first audio at 5.9 s
against 4.8 s measured. The current terms (90 ms + 12 ms a row) fit the app ladder within 14% (mean 8%). The app's
batched read runs faster than the bench, so the bench's batched figures do not replace them.

A lone piece runs at about RTF 1.1 to 1.25, so a live read owes some silence. The live plan now spends it at the clause
and sentence marks between its chunks (`render.pause_holds`, on with `render.live_plan`): one scheduler chooses the
cut plan, at real clause marks only, and a hold at each mark, scored as first audio + 0.5 x the silence held at marks
within their caps + 4 x the silence left as gaps (`HOLD_WEIGHT`, `GAP_WEIGHT`), at the expected and the pessimistic
rate. The balanced plan is one of its candidates. What the caps cannot absorb is held before first audio. As each
piece arrives, `LiveHolds` re-predicts the rest from how late it came and plans the remaining holds again. A read
written whole holds nothing.

# Status, 2026-12-10: the live plan is opt-in (superseded 2026-12-11)

On a Galaxy Z Fold5 (one app round, phone at about 33 C) the live plan lost to v1.0.8's balanced plan:

| Characters | First piece, live (v1.0.8) | RTF, live (v1.0.8) |
|---|---|---|
| 15 | 4.9 s (4.8 s) | 1.18 (1.07) |
| 19 | 6.4 s (3.5 s) | 1.25 (1.02) |
| 24 | 7.5 s (3.7 s) | 1.07 (0.79) |
| 33 | 11.5 s (3.9 s) | 1.23 (0.58) |
| 59 | 6.5 s (2.8 s) | 0.89 (0.64) |
| 95 | 6.9 s (2.5 s) | 1.05 (0.60) |
| 154 | 6.9 s (2.5 s) | 0.90 (0.51) |
| 238 | 4.3 s (1.9 s) | 0.65 (0.54) |

The only clear gain was the read with a chunk ceiling of 120, which heard its first audio after 6.7 s instead of
59 s. So a live read keeps the balanced plan unless `render.live_plan` asks for it.

The model below priced a step on a graph of one row at 61 ms. That number was never measured as a whole frame:

- On the phone a whole frame takes about 85 ms on one row early in a read, counting the talker, the code predictor and
  the prefill. The app's 19-character read drew about 75 frames (5.11 s of audio) in 6.39 s.
- It takes 111 to 121 ms warm (`batch_bench --rows 1`, three runs, medians 111.0 to 117.2 ms for a single draw and
  111.9 to 120.5 ms on a graph of one row).
- At 80 ms of audio a frame, a chunk drawn alone therefore plays at an RTF of 1.1 to 1.5 before its edge frames, about
  1.25 with them. It falls behind playback rather than building a queue.

Re-predicted at 85 ms a frame, the balanced plan's first audio is within 0.7 s of v1.0.8's on all eight reads. No
live plan starts by 3 s without a gap on the 59 to 154-character reads. A new plan goes back to the phone only if, at
the refitted rate, it beats v1.0.8 on first audio and on silence together.


1. **Define the objective per use first.** A live read means no gaps after first audio. A short line means fast
   first audio. Offline output means throughput. The metric follows from the use.
2. **Tune on part of an independent, varied fixture and confirm on held-out items**, across sizes and on at least two
   devices. A gain that shows only where it was tuned is overfit.
3. **Write the cost model before changing anything.** Each change predicts which term it moves and by how much. When
   the measurement disagrees, fix the model.
4. **Label each change.** Per-step changes help every text. Per-plan changes depend on the text, so check them on many
   texts. Per-device changes need two devices before they become a default.
5. **Search earlier attempts** (issues, docs) before proposing one, and record failures with numbers beside wins.
6. **Turn every lesson into a gate or a default, not prose.**

# The model

`ggtts_core::planning::StreamRate` holds it; the 1.7B model's Fold5 values are `ggtts_qwen3_tts::BATCH_STREAM_RATE`.
For a chunk of `c` spoken characters (whitespace and clause marks left out):

| Term | Formula | Fold5 value |
|---|---|---|
| steps generated | `edge_steps + steps_per_char · c` | 16 + 3.5 c |
| audio a step makes | `step_audio_s` | 80 ms (one codec frame) |
| audio played | `steps_per_char · c · step_audio_s + kept_edge_s`, then the pause after the piece | 0.28 s a character + 0.48 s |
| a step on a graph of one row | `solo_step_s` | 61 ms |
| a step on the padded graph, `w` ≥ 1 rows live | `pass_step_s + w · row_step_s` | 102 ms + 6 ms a live row (108 ms at 1, 114 ms at 2, 126 ms at 4) |
| context, on every step | `kv_step_s ·` steps the live rows have made, on average | 0.48 ms a step (#1022) |
| each chunk, once | `chunk_s` | 0 (folded into the edge steps) |
| a chunk's decode, while generation waits | `decode_s_per_audio_s ·` seconds of audio generated | 0 (the decoder runs on the GPU beside generation) |

A generation step is one pass of the engine's generator. For Qwen3-TTS it is one codec frame, which is why the tables
below still speak of frames. The engine supplies these numbers from its load (`Profile::stream_rate`); an engine
whose step cost follows a setting computes them from it (#1158).

So for a read, roughly:

`RTF ≈ step(w) / (w · step_audio_s) × steps generated / steps played`

The edge frames are silence the model writes at each chunk's ends. The trim removes most of it, so it costs steps
but plays little. That is why a split costs speed. Batch fill `w` is how many rows step together. A batched pass
steps a graph of four rows however few are live, so it costs at least 102 ms a step, and a half-empty pass wastes most
of it. Only a graph of one row steps at 61 ms: the engine runs a single request on one (`batch_graph_rows`), and a
chunk drawn alone runs on one.

**Per-step levers help every text.** They lower `solo_step_s`, `pass_step_s` or `row_step_s`: threads, kernels,
predictor batching, the decoder off the critical path. **Per-plan levers depend on the text.** They change how many
chunks there are (edge frames), how full each pass is (`w`), and which chunk is drawn alone (first audio). A per-plan
change must be checked on many texts, never one story.

# Fitted to

Each constant, and the data it was fitted from:

| Constant | Value | Fitted from |
|---|---|---|
| `edge_steps`, `steps_per_char` | 16, 3.5 | Frame counts of the device ladder's six sizes, one draw each at the default seed on the plan of the time (ceiling 45, no balancing), CLI on a Galaxy Tab S9. Frame counts follow the model and the seed, not the device. |
| `kept_edge_s` | 0.48 s | The 15-character line, split into one chunk and into two over five seeds on the Fold5: lead plus tail 1.0 to 1.4 s per chunk before the trim. Splitting added about 12 frames. |
| `solo_step_s` | 61 ms | Fold5 CLI: one row took 58 to 64 ms a step. |
| `pass_step_s`, `row_step_s`, `kv_step_s` | 102 ms, 6 ms, 0.48 ms | Refitted in #1022 to 186 piece arrivals of two cold Fold5 live runs of the 24 `hk-sizes.json` texts (`hk-sizes-fold5-live.json`). Until then 90 ms and 12 ms, no context term: Fold5 CLI, two rows in a pass 110 to 117 ms a step, four rows about 139 ms. |
| `chunk_s` | 0 | Folded into the edge frames. |

# Checked against

`crates/ggtts-core/tests/cost_model_fit.rs` has three checks. The first two are **fit checks**: the constants were
chosen from the same numbers, so passing shows the model can describe them, not that it predicts anything new.

- **Frames (fit):** the device ladder's frame counts, each size within 10%.
- **RTF (fit):** the app's size ladder on the Fold5, the median of 9 rounds for the 15-character rung and 5 for the
  others, with the batched scheduler, two predictor threads and the carried decode. Each rung within 14%, 7.2% on
  average. An earlier version fitted within 10% (4.5% on average) by costing a pass's last live row at one row's step;
  no engine path runs that way, since a padded graph steps every row, so that fit was retracted. With the step times
  held to the measured ones, the 15, 30 and 60-character rungs pull opposite ways and no choice brings all three
  within 12%.
- **Frames (held out):** `crates/ggtts-qwen3-tts/fixtures/sizes/hk-sizes-frames.json`, the frames each of the 58 chunks
  of the 24 `hk-sizes.json` texts took in one CLI render on a desktop CPU (the 1.7B q8_0 model, the default voice and
  seeds). No constant was fitted to it. Predicted 7,022 frames against 7,051 measured (−0.4%), 4.5% off per text on
  average, every text of 60 characters or more within 5%. Short texts spread wider (−20% to +13%), because a short
  chunk is mostly edge silence, whose length varies from draw to draw. The test holds texts of 60 characters or more to
  6%, shorter ones to 25%, the total to 3% and the average to 7%.

The per-step constants have no held-out check yet: that needs a second phone run.

| Rung | Plan | Frames, predicted / measured | RTF, predicted / measured |
|---|---|---|---|
| 15 | [7, 8] | 62 / 59 (one chunk) | 0.95 / 1.07 (−11%) |
| 30 | [6, 13, 5, 9] | 118 / 120 (one chunk) | 0.66 / 0.58 (+14%) |
| 60 | [6, 13, 14, 15, 11] | 214 / 232 ([43, 16]) | 0.57 / 0.64 (−11%) |
| 100 | [6, 18, 24, 19, 13, 15] | 346 / 358 | 0.63 / 0.60 (+5%) |
| 156 | [6, 37, 37, 15, 35, 24] | 566 / 590 | 0.51 / 0.51 |
| 243 | [3, 43, 37, 15, 45, 14, 42, 8, 31] | 890 / 910 | 0.53 / 0.54 (−2%) |

The frames columns use the old ceiling-45 plans the frame counts were measured on. A single draw's chunk lengths vary
by about 10% between seeds, and the 30-character rung read 0.56 to 0.68 over five rounds, so a rung cannot be checked
much closer than that. The one-row step on the phone is measured after merge.

**What it leaves out.**
- Steps get slower as a chunk's context grows. Until #1022 the model left that out, and predicted 44 s for the
  long-chunks read (ceiling 120, two chunks of about 118 characters in one pass) against 58.8 s measured. Its context
  term, fitted on chunks up to about 45 characters, now overshoots it: 80 s.
- It knows nothing of warm-up, thermal state or the little cores off screen.
- It is fitted on one phone. A second device is needed before its numbers become a default anywhere else.

# How the planner uses it

A read handed to a playback sink (the app's reader, `--stream`) is planned with `planning::playback_plan`. Offline
output (a file, a book export) keeps the balanced plan exactly.

The plan tries:
- each first chunk the text can open with at a real clause mark;
- with none, one or up to six of the first chunks drawn alone, one after another, or every chunk drawn alone. One row
  steps faster than real time (61 ms for 80 ms of audio), so a short opener drawn alone is heard soon, and each chunk
  drawn alone after it, sized to be ready when the one before has played, adds a little audio to the queue until it
  covers the first pass's longer wait. Each is costed at one row's step because it runs on a graph of one row;
  on the padded four-row graph it would cost 102 ms a step and every plan that draws chunks alone would fall apart;
- for each later chunk, the longest chunk that still arrives before the audio queued ahead of it runs out.

It keeps the plan with the shortest weighted wait: first audio plus 4 × the silence after it (`GAP_WEIGHT`, unchanged).
The scheduler draws the plan's first chunks alone as the prediction says (`planning::playback_alone`). The opener is
drawn as before; each later one is a batch of one request, which the engine runs on a graph of one row, so the chunks
before it are handed to the sink between its steps. On the tiny real-model fixture a chunk's codes on one row are the
same as in row 0 of the padded graph and as the plain one-chunk draw (`a_single_request_runs_on_one_row`). A planted
engine that runs a single request on the padded graph delivers those chunks up to 21 s later than predicted, and the
test that compares the fake engine with the prediction fails (`a_single_request_on_four_padded_rows_misses_the_prediction`).

**The search is bounded.** The openings are compared on their first 12 chunks (`PLAN_WINDOW`), and only the best is
planned to the end, with each position's candidate chunks worked out once. A 9,400-character read plans in about
22 ms on a desktop (release build), where it took 300 to 540 ms before.

**Against today**, at the Fold5 rate (`every_read_starts_within_a_second_of_today_or_no_plan_can_without_a_gap` in
`crates/ggtts-core/tests/playback_plan.rs`). Today is the balanced plan read live, its opener alone when the plan is
longer than a pass. The targets are first audio at most 1 s later than today and under 1 s of silence after it.

| Read | Today: first audio, silence | Live: first audio, silence | Targets |
|---|---|---|---|
| 59 | 2.04 s, 5.80 s | 4.61 s, 0 | Missed: no plan can (below) |
| 95 | 2.04 s, 7.86 s | 4.61 s, 0 | Missed: no plan can |
| 154 | 2.04 s, 16.03 s | 4.61 s, 0 | Missed: no plan can |
| Whole story | 1.62 s, 18.61 s | 3.66 s, 0.32 s | Missed by 1.0 s, no bound; under 1 s of silence |
| Ceiling 120 | 44.03 s, 0 | 4.61 s, 0 | Met |
| 24 size texts | 2.26 to 9.56 s; 98 s of silence in all | 2.26 to 6.53 s; 0.81 s in all | Met on 22; missed, no plan can, on hk-150-a and hk-240-a |

Met on 23 of 29 reads; missed on 6. On 5 of the misses a bound shows no plan can meet both targets; on the whole
story no bound rules a plan out, and the planner found none. Gap-free wins on all 6 (a dated amendment on #672
records the decision; lowering `GAP_WEIGHT` would undo it).

Why no plan can. On the story's rungs the first clause mark is 6 characters in (5 spoken), and the next one 19. To
start by 3.04 s the opener must be the 6-character clause, which plays for about 2.1 s, and the next clause (12 spoken
characters) takes at least 3.5 s to draw even alone, so at least 1.46 s of silence follows. The test computes this
bound for every read that misses: drawn alone, the next piece is ready no sooner than if drawn alone straight after
the opener; drawn in a pass, every step costs at least a two-row step until the opener stops. hk-150-a leaves at
least 2.89 s, hk-240-a 1.19 s. Those reads keep no gap and start later instead (4.61 s on the rungs, 6.5 and 6.3 s on
the two texts). The whole story opens with its 3-character title, which the bound on the first gap alone cannot rule
out; the planner finds no plan in time, and starts at 3.66 s with 0.32 s of silence.

**A sanity check against the phone.** The 33-character read was the sweet spot on the Fold5: first audio 3.9 s and
0.1 s of silence. At the Fold5 rate the live plan lands near it on the story's rungs, with first audio 4.6 s and no
gap, from a 19-character opener drawn alone. The plan follows the rate: on a device twice as fast it opens with the
6-character clause and draws the next one alone behind it, starting at 1.0 s; on one half as fast it draws more
before starting rather than stopping mid-read.
