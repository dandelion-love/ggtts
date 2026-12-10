---
type: Research Finding
title: The cost model a live read is planned against
description: A batched Qwen3-TTS read on a Galaxy Z Fold5 costs edge frames per chunk, frames per character, a solo step and a batched step that grows with live rows. Fitted to measured frame counts and the app's size ladder, it predicts frames within 8% and RTF within 10% on every rung, and the live planner uses it to play without gaps.
tags: [android, performance, planning]
status: draft
generated: { by: claude-code/opus-5.5, at: 2026-12-10T12:00:00-08:00 }
---
# How we optimize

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
| frames generated | `edge_frames + frames_per_char · c` | 16 + 3.5 c |
| audio played | `frames_per_char · c · frame_s + kept_edge_s`, then the pause after the piece | 0.28 s a character + 0.48 s |
| one row's step | `solo_step_s` | 61 ms |
| a batched step, `w` ≥ 2 rows live | `pass_step_s + w · row_step_s` | 110 ms + 8 ms a row (126 ms at 2, 142 ms at 4) |
| each chunk, once | `chunk_s` | 0 (folded into the edge frames) |

So for a read, roughly:

`RTF ≈ step(w) / (w · 80 ms) × frames generated / frames played`

The edge frames are silence the model writes at each chunk's ends. The trim removes most of it, so it costs steps
but plays little. That is why a split costs speed. Batch fill `w` is how many rows step together. A pass costs about
110 ms however few rows it has, so a half-empty pass wastes most of it.

**Per-step levers help every text.** They lower `solo_step_s`, `pass_step_s` or `row_step_s`: threads, kernels,
predictor batching, the decoder off the critical path. **Per-plan levers depend on the text.** They change how many
chunks there are (edge frames), how full each pass is (`w`), and which chunk is drawn alone (first audio). A per-plan
change must be checked on many texts, never one story.

# Fitted to

- **Frames:** one draw per size at the default seed on the plan of the time (ceiling 45, no balancing), CLI on a
  Galaxy Tab S9. Frame counts follow the model and the seed, not the device.
- **Step times:** the Fold5 CLI. One row took 58 to 64 ms a step. Two rows in a pass took 110 to 117 ms. Four rows
  took about 139 ms.
- **Edge silence:** the 15-character line, split into one chunk and into two over five seeds. Lead plus tail was 1.0
  to 1.4 s per chunk, and splitting added about 12 frames.
- **RTF:** the app's size ladder on the Fold5. The 15-character rung is the median of 9 rounds and the others of 5,
  with the batched scheduler, two predictor threads and the carried decode.

`crates/ggtts-core/tests/cost_model.rs` checks both, on the size-ladder flow's own texts:

| Rung | Plan | Frames, predicted / measured | RTF, predicted / measured |
|---|---|---|---|
| 15 | [7, 8] | 62 / 59 (one chunk) | 1.02 / 1.07 (−5%) |
| 30 | [6, 13, 5, 9] | 118 / 120 (one chunk) | 0.63 / 0.58 (+9%) |
| 60 | [6, 13, 14, 15, 11] | 214 / 232 ([43, 16]) | 0.58 / 0.64 (−10%) |
| 100 | [6, 18, 24, 19, 13, 15] | 346 / 358 | 0.60 / 0.60 |
| 156 | [6, 37, 37, 15, 35, 24] | 566 / 590 | 0.50 / 0.51 |
| 243 | [3, 43, 37, 15, 45, 14, 42, 8, 31] | 890 / 910 | 0.55 / 0.54 |

The frames columns use the old ceiling-45 plans the frame counts were measured on. The mean RTF error is 4.5%. Ten
percent is about as close as a single draw allows: chunk lengths vary by about that much between seeds, and the
30-character rung read 0.56 to 0.68 over five rounds.

**What it leaves out.**
- Steps get slower as a chunk's context grows. The long-chunks read (ceiling 120, two chunks of about 118 characters
  in one pass) waited 58.8 s for first audio on the Fold5, where the model predicts 48 s.
- It knows nothing of warm-up, thermal state or the little cores off screen.
- It is fitted on one phone. A second device is needed before its numbers become a default anywhere else.

# How the planner uses it

A read handed to a playback sink (the app's reader, `--stream`) is planned with `planning::playback_plan`. Offline
output (a file, a book export) keeps the balanced plan exactly.

The plan tries:
- each first chunk the text can open with at a real clause mark, drawn alone or in the first pass;
- for each later chunk, the longest chunk that still arrives before the audio queued ahead of it runs out.

It keeps the plan with the shortest weighted wait: first audio plus 4 × the silence after it (`GAP_WEIGHT`).

**On the 24 independent texts** of `crates/ggtts-qwen3-tts/fixtures/sizes/hk-sizes.json`, predicted:
- **Silence after first audio** falls from 102 s in all (balanced) to 1.7 s (live).
- **First audio** stays under 5.5 s on 16 texts. On the other 8 (60 to 240 characters), the plan starts at 6.3 to
  8.2 s with no gap. The balanced plan starts those at 2.3 to 9.8 s, with up to 16.5 s of silence after.

The reason is the batch's latency. A chunk in a four-row pass needs `16 + 3.5 c` steps at 142 ms, so even an
8-character one takes about 6 s. A short opener drawn alone plays only 2 to 3 s, so either the opener grows or the
read stops after it. A per-plan lever that would help is drawing a second short chunk alone before the pass.

**A sanity check against the phone.** The 33-character read was the sweet spot on the Fold5: first audio 3.9 s and
0.1 s of silence. At the Fold5 rate the live plan lands near it on the story's rungs, with first audio 4.6 s and no
gap. It gets there with a 19-character opener drawn alone. On a device twice as fast, the same rule starts at 2.3 s
and plans fewer, longer pieces.
