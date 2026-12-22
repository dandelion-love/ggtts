//! #672: the cost model a live read is planned against ([`StreamRate`]): how well it fits the measurements it was
//! fitted to, and checks on data it was not fitted to.
//!
//! The fit checks say the model can describe the numbers its constants were chosen from, not that it predicts anything
//! new; the held-out numbers are stated where they were measured.
//!
//! * **Frames (fit).** `edge_steps` and `steps_per_char` were fitted to [`MEASURED_FRAMES`], CLI frame counts on a
//!   Galaxy Tab S9 for the device ladder's six sizes; the model reproduces each within 10%.
//! * **Arrivals (fit, #1022).** `pass_step_s`, `row_step_s` and `kv_step_s` were refitted to the Galaxy Z Fold5's live
//!   reads of the 24 `hk-sizes.json` texts (`hk-sizes-fold5-live.json`, 186 piece arrivals over two cold runs). Held
//!   out a third of the texts at a time, the fit came within 8.4 to 11.8% (median) on the texts it had not seen
//!   (`scripts/fit_stream_rate.py`). The same file checks [`DRAW_SPREAD`](ggtts_core::planning::DRAW_SPREAD).
//! * **RTF (older ladder).** The app ladder's median RTFs on the Fold5 ([`MEASURED_RTF`]), which the batched terms
//!   were first fitted to, on an older build: read now within 24% per rung ([`WORST`]).
//! * **Frames (held out).** The frame term against `hk-sizes-frames.json`: the frames each chunk of the 24 independent
//!   `hk-sizes.json` texts took in one CLI render on a desktop CPU, which no constant was fitted to. Frames depend on
//!   the model, voice and seed, not the device, so a desktop render checks the phone's frame term. `solo_step_s` has no
//!   check on a live read: no read in the live runs drew a chunk alone.
//!
//! The measurements are public: the size-ladder flow's texts, cut from the story fixture as
//! `apps/flutter/tool/device_flows.py` cuts them. `docs/android/knowledge/research/cost-model.md` has the derivation.

use ggtts_core::options::Options;
use ggtts_core::planning::{predict_playback, Piece, PlanningMode, StreamRate};
use ggtts_core::profile::Profile;
use ggtts_core::text::{plan, PlannedChunk};
use ggtts_qwen3_tts::{BATCH_STREAM_RATE, PROFILE};

const RATE: StreamRate = BATCH_STREAM_RATE;

/// The profile a batching Qwen3-TTS voice declares on a phone.
const LIVE: Profile = Profile {
    balance_rows: 4,
    balance_opening: 12,
    stream_rate: BATCH_STREAM_RATE,
    ..PROFILE
};

/// The app's own default text, the ladder's 15-character rung.
const SHORT: &str = "今日天氣幾好，我哋出去行下啦。";
const CUT: &str = "，。！？、；：,.!?;:";
const SENTENCE_END: &str = "。！？.!?";

/// `device_flows.py`'s `cut_at_punctuation`: the prefix ending at the mark nearest `target` characters, a sentence
/// end winning a tie.
fn cut_at_punctuation(text: &str, target: usize) -> String {
    let chars: Vec<char> = text.chars().collect();
    let best = chars
        .iter()
        .enumerate()
        .filter(|(_, c)| CUT.contains(**c))
        .map(|(i, c)| (i + 1, !SENTENCE_END.contains(*c)))
        .min_by_key(|&(e, not_end)| (e.abs_diff(target), not_end))
        .unwrap()
        .0;
    chars[..best].iter().collect()
}

/// The size-ladder flow's reads (`device_flows.py`'s `ladder`), each as its paragraphs.
fn ladder() -> Vec<(usize, Vec<String>)> {
    let lines: Vec<String> = include_str!("../../ggtts-qwen3-tts/fixtures/story/outing.txt")
        .trim()
        .lines()
        .map(String::from)
        .collect();
    let body: Vec<String> = lines[1..].iter().filter(|l| !l.trim().is_empty()).cloned().collect();
    let joined = body.concat();
    let paragraphs = |text: &str| -> Vec<String> {
        text.lines()
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .map(String::from)
            .collect()
    };
    vec![
        (15, vec![SHORT.to_string()]),
        (30, vec![cut_at_punctuation(&joined, 30)]),
        (60, vec![cut_at_punctuation(&joined, 60)]),
        (100, vec![cut_at_punctuation(&joined, 100)]),
        (156, body[..3].to_vec()),
        (243, paragraphs(&lines.join("\n"))),
    ]
}

fn lens(chunks: &[PlannedChunk]) -> Vec<usize> {
    chunks.iter().map(|c| c.text.chars().count()).collect()
}

/// Frames the engine generated for each ladder size on the plan of the time (the story planner at ceiling 45, no
/// balancing), one draw at the default seed, CLI on a Galaxy Tab S9 with the same model. Frame counts depend on the
/// model and the seed, not the device.
const MEASURED_FRAMES: [(usize, f64); 6] = [
    (15, 59.0),
    (30, 120.0),
    (60, 232.0),
    (100, 358.0),
    (156, 590.0),
    (243, 910.0),
];

/// Median RTF of each rung in the app on a Galaxy Z Fold5, on the balanced plan the app draws: 9 rounds for 15
/// characters, 5 for the rest, with the batched scheduler, two predictor threads and the carried decode.
const MEASURED_RTF: [(usize, f64); 6] = [
    (15, 1.07),
    (30, 0.58),
    (60, 0.64),
    (100, 0.60),
    (156, 0.51),
    (243, 0.54),
];

#[test]
fn the_cost_model_fits_the_frames_it_was_fitted_to_within_ten_percent() {
    let old = Profile {
        balance_rows: 0,
        stream_rate: StreamRate::UNKNOWN,
        ..PROFILE
    };
    for ((size, paragraphs), (m_size, measured)) in ladder().into_iter().zip(MEASURED_FRAMES) {
        assert_eq!(size, m_size);
        let chunks = plan(&old, &paragraphs, old.story_ceiling).unwrap();
        let predicted: f64 = Piece::of_plan(&LIVE, &chunks).iter().map(|p| RATE.steps(p.chars)).sum();
        let err = predicted / measured - 1.0;
        eprintln!(
            "size {size}: plan {:?}, frames predicted {predicted:.0}, measured {measured:.0} ({:+.1}%)",
            lens(&chunks),
            err * 100.0
        );
        assert!(
            err.abs() <= 0.10,
            "size {size}: {predicted:.0} frames against {measured:.0}"
        );
    }
}

/// The worst rung the RTF check allows. One draw's chunk lengths vary by about 10% (the 15-character line drew 57 to
/// 63 frames over five seeds, and a chunk's edge silence 0.44 to 0.92 s), and the app's medians spread about as far
/// (the 30-character rung read 0.56 to 0.68 over five rounds). With step times held to the measured ones, the 15, 30
/// and 60-character rungs pull opposite ways (−11%, +14%, −11%); no choice of the per-step constants within the
/// measured step times brings all three within 12%.
const WORST: f64 = 0.24;

/// The app ladder the batched terms were first fitted to, read now as an older check: since the refit to the Fold5's
/// live reads (#1022) the model reads its 30 to 243-character rungs 19 to 22% slow. Those rungs were measured on an
/// older build with the balanced plan, and the size fixture's live reads at 100 to 240 characters, two releases later,
/// ran at RTF 0.56 to 0.73 where this ladder read 0.51 to 0.60; the refit predicts those within 5% of their last
/// piece. Within 24% per rung and 15% on average.
#[test]
fn the_cost_model_reads_the_older_app_ladder_within_a_quarter() {
    let profile = Options::default().chunk_profile_for(&LIVE, PlanningMode::Offline);
    let mut off = Vec::new();
    let mut errs = Vec::new();
    for ((size, paragraphs), (m_size, measured)) in ladder().into_iter().zip(MEASURED_RTF) {
        assert_eq!(size, m_size);
        let chunks = plan(&profile, &paragraphs, profile.story_ceiling).unwrap();
        let pieces = Piece::of_plan(&LIVE, &chunks);
        // The scheduler's full-speed rule: the opener alone when the plan is longer than a pass.
        let p = predict_playback(&pieces, &RATE, 4, usize::from(pieces.len() > 4));
        let err = p.rtf() / measured - 1.0;
        eprintln!(
            "size {size}: plan {:?}, RTF predicted {:.2}, measured {measured:.2} ({:+.1}%), first audio {:.2} s, render \
             {:.2} s",
            lens(&chunks),
            p.rtf(),
            err * 100.0,
            p.first_audio_s(),
            p.generated_s()
        );
        errs.push(err);
        if err.abs() > WORST {
            off.push(format!("size {size}: RTF {:.2} against {measured:.2}", p.rtf()));
        }
    }
    let mean = errs.iter().map(|e| e.abs()).sum::<f64>() / errs.len() as f64;
    eprintln!("mean absolute error {:.1}%", mean * 100.0);
    assert!(mean <= 0.15, "mean absolute error {:.1}%", mean * 100.0);
    assert!(off.is_empty(), "{off:?}");
}

#[derive(serde::Deserialize)]
struct ChunkFrames {
    id: String,
    frames: f64,
    text: String,
}

#[derive(serde::Deserialize)]
struct FramesFixture {
    chunks: Vec<ChunkFrames>,
}

/// The held-out check: the frames the model predicts for each chunk of the 24 size-fixture texts, against one CLI
/// render's (`hk-sizes-frames.json`), which no constant was fitted to. One draw's lengths vary by about 10% a chunk, and
/// more on a short chunk, whose length is mostly its edge silence, so the tolerance is stated per text and in total:
/// over all 58 chunks within 3%, each text of 60 characters or more within 6%, each shorter one within 25%, and 7% on
/// average over the texts.
#[test]
fn the_cost_model_predicts_frames_it_was_not_fitted_to() {
    let fixture: FramesFixture = serde_json::from_str(include_str!(
        "../../ggtts-qwen3-tts/fixtures/sizes/hk-sizes-frames.json"
    ))
    .unwrap();
    assert_eq!(fixture.chunks.len(), 58);
    let mut texts: Vec<(String, usize, f64, f64)> = Vec::new();
    for c in &fixture.chunks {
        let predicted = RATE.steps(ggtts_core::planning::spoken_chars(&LIVE, &c.text));
        match texts.last_mut() {
            Some(t) if t.0 == c.id => {
                t.1 += c.text.chars().count();
                t.2 += predicted;
                t.3 += c.frames;
            }
            _ => texts.push((c.id.clone(), c.text.chars().count(), predicted, c.frames)),
        }
    }
    assert_eq!(texts.len(), 24);
    let (mut predicted, mut measured, mut sum) = (0.0, 0.0, 0.0);
    for (id, chars, p, m) in &texts {
        let err = p / m - 1.0;
        eprintln!(
            "{id}: {chars} characters, frames predicted {p:.0}, measured {m:.0} ({:+.1}%)",
            err * 100.0
        );
        let tolerance = if *chars >= 60 { 0.06 } else { 0.25 };
        assert!(err.abs() <= tolerance, "{id}: {p:.0} frames against {m:.0}");
        predicted += p;
        measured += m;
        sum += err.abs();
    }
    let total = predicted / measured - 1.0;
    let mean = sum / texts.len() as f64;
    eprintln!(
        "all chunks: frames predicted {predicted:.0}, measured {measured:.0} ({:+.1}%); mean over texts {:.1}%",
        total * 100.0,
        mean * 100.0
    );
    assert!(total.abs() <= 0.03);
    assert!(mean <= 0.07);
}

#[derive(serde::Deserialize)]
struct LiveRead {
    id: String,
    run: String,
    chunks: Vec<String>,
    alone: usize,
    arrivals_s: Vec<f64>,
}

#[derive(serde::Deserialize)]
struct LiveFixture {
    reads: Vec<LiveRead>,
}

/// The live reads the batched terms were refitted to (#1022): each read's chunks as pieces, its measured arrivals, and
/// the arrivals `rate` predicts for it.
/// One live read: its label, its pieces, its measured arrivals and the predicted ones.
type Arrivals = (String, Vec<Piece>, Vec<f64>, Vec<f64>);

fn live_arrivals(rate: &StreamRate) -> Vec<Arrivals> {
    let fixture: LiveFixture = serde_json::from_str(include_str!(
        "../../ggtts-qwen3-tts/fixtures/sizes/hk-sizes-fold5-live.json"
    ))
    .unwrap();
    assert_eq!(fixture.reads.len(), 48);
    fixture
        .reads
        .into_iter()
        .map(|r| {
            assert_eq!(r.chunks.len(), r.arrivals_s.len(), "{}", r.id);
            let pieces: Vec<Piece> = r
                .chunks
                .iter()
                .map(|c| Piece {
                    chars: ggtts_core::planning::spoken_chars(&LIVE, c),
                    pause_s: 0.0,
                    hold_cap_s: 0.0,
                })
                .collect();
            let predicted = predict_playback(&pieces, rate, 4, r.alone).ready_s;
            (format!("{} ({})", r.id, r.run), pieces, r.arrivals_s, predicted)
        })
        .collect()
}

/// Each arrival's error, predicted over measured less 1: mean, median and 90th percentile of the absolute error.
fn arrival_errors(rate: &StreamRate) -> (f64, f64, f64) {
    let mut errs: Vec<f64> = live_arrivals(rate)
        .iter()
        .flat_map(|(_, _, measured, predicted)| measured.iter().zip(predicted).map(|(m, p)| p / m - 1.0))
        .collect();
    let mean = errs.iter().sum::<f64>() / errs.len() as f64;
    errs.iter_mut().for_each(|e| *e = e.abs());
    errs.sort_by(f64::total_cmp);
    (mean, errs[errs.len() / 2], errs[errs.len() * 9 / 10])
}

/// The batched terms against the Fold5's own live reads of the 24 size-fixture texts (#1022), 186 piece arrivals over
/// two cold runs. A **fit check**: `pass_step_s`, `row_step_s` and `kv_step_s` were fitted to these arrivals. Held out a
/// third of the texts at a time, the same fit came within 8.4 to 11.8% (median) and 18.9 to 29.1% (90th percentile) on
/// the texts it had not seen (`scripts/fit_stream_rate.py`). The constants before the refit read these arrivals 8%
/// early on average, and a model that has gone that wrong again fails this check.
#[test]
fn the_cost_model_fits_the_live_arrivals_it_was_refitted_to() {
    let (mean, median, p90) = arrival_errors(&RATE);
    eprintln!(
        "refitted: mean {:+.1}%, median |error| {:.1}%, 90th percentile {:.1}%",
        mean * 100.0,
        median * 100.0,
        p90 * 100.0
    );
    assert!(mean.abs() <= 0.03 && median <= 0.10 && p90 <= 0.23);
    // The terms before the refit, as a no-op would leave them: early on average, so the check above can fail.
    let before = StreamRate {
        pass_step_s: 0.090,
        row_step_s: 0.012,
        kv_step_s: 0.0,
        ..RATE
    };
    let (mean, median, p90) = arrival_errors(&before);
    eprintln!(
        "before the refit: mean {:+.1}%, median |error| {:.1}%, 90th percentile {:.1}%",
        mean * 100.0,
        median * 100.0,
        p90 * 100.0
    );
    assert!(mean < -0.05, "the earlier constants read the arrivals early");
}

/// The draw spread the live plan is also scored with ([`DRAW_SPREAD`](ggtts_core::planning::DRAW_SPREAD), #1022): each
/// later piece late by that share of its own generation time. Measured as the live loop predicts: once the first piece
/// has arrived, the later predictions are rescaled by its measured over predicted arrival (clamped to 0.5 to 4, as
/// `LiveHolds` does), and a later piece is covered if it came no later than that plus the spread. In-sample, most
/// later pieces are covered; with no spread, under 40%. The held-out coverage is in `scripts/fit_stream_rate.py`.
#[test]
fn the_draw_spread_covers_most_later_pieces() {
    let covered = |spread: f64| {
        let (mut within, mut all) = (0usize, 0usize);
        for (_, pieces, measured, predicted) in live_arrivals(&RATE) {
            let factor = (measured[0] / predicted[0]).clamp(0.5, 4.0);
            let mut last = measured[0];
            for j in 1..pieces.len() {
                let frames = RATE.steps(pieces[j].chars);
                let own = RATE.steps_s(frames, RATE.step_s(4, 4), 0.0);
                last = last.max(measured[0] + (predicted[j] - predicted[0]) * factor + spread * own);
                all += 1;
                within += usize::from(measured[j] <= last + 1e-9);
            }
        }
        within as f64 / all as f64
    };
    let spread = covered(ggtts_core::planning::DRAW_SPREAD);
    let none = covered(0.0);
    eprintln!(
        "later pieces within the spread: {:.0}% (no spread: {:.0}%)",
        spread * 100.0,
        none * 100.0
    );
    assert!(spread >= 0.88, "{:.0}%", spread * 100.0);
    assert!(none <= 0.4, "{:.0}%", none * 100.0);
}

/// Reuse the planning gate on a single sequential opener. No batched speedup, narrator cost or extra
/// buffering is assumed. Even this optimistic case must decline early streaming on the measured Fold3.
#[test]
fn fold3_voxcpm_opener_cannot_sustain_live_playback() {
    use ggtts_core::planning::{flow_step_s, frame_stream_fits, Objectives};
    let capture: serde_json::Value =
        serde_json::from_str(include_str!("../../../docs/android/data/voxcpm-fold3-calibration.json")).unwrap();
    let fit = &capture["fit"];
    let term = |key: &str| fit[key].as_f64().unwrap();
    let components = &fit["component_ms_per_patch"];
    let other = components["lm_step"].as_f64().unwrap() + components["local_encoder"].as_f64().unwrap();
    let step = flow_step_s(other, term("flow_ms_per_eval"), term("flow_evals_per_patch") as u32);
    assert!((step - term("recurring_ms_per_patch")).abs() < 1e-6);
    let rate = StreamRate {
        steps_per_char: term("patches_per_spoken_char"),
        step_audio_s: term("step_audio_s"),
        chunk_s: term("prefill_ms_per_chunk") / 1000.0,
        solo_step_s: step / 1000.0,
        pass_step_s: step / 1000.0,
        decode_s_per_audio_s: term("decode_ms_per_patch") / 1000.0 / term("step_audio_s"),
        ..StreamRate::UNKNOWN
    };
    assert!(rate.is_known());
    let opener = [Piece {
        chars: 15,
        pause_s: 0.0,
        hold_cap_s: 0.0,
    }];
    assert!(!frame_stream_fits(&opener, &rate, 1, &Objectives::DEFAULT));
}
