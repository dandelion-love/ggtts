//! #672: the cost model a live read is planned against ([`StreamRate`]): how well it fits the measurements it was
//! fitted to, and one check on data it was not fitted to.
//!
//! The first two tests are **fit checks, not validation**: the constants of `BATCH_STREAM_RATE` were chosen from these
//! same numbers, so passing says the model can describe them, not that it predicts anything new.
//!
//! * **Frames (fit).** `edge_frames` and `frames_per_char` were fitted to [`MEASURED_FRAMES`], CLI frame counts on a
//!   Galaxy Tab S9 for the device ladder's six sizes; the model reproduces each within 10%.
//! * **RTF (fit).** `solo_step_s`, `pass_step_s` and `row_step_s` come from the Galaxy Z Fold5's measured step times
//!   (one row 58 to 64 ms, two rows 110 to 117 ms, four rows about 139 ms), and `kept_edge_s` from its trimmed edge
//!   silence; together they reproduce [`MEASURED_RTF`], the app ladder's median RTFs on the Fold5, within 14% per rung
//!   ([`WORST`]) and 8% on average. A padded graph steps every row, so a pass's last live row is costed at a pass
//!   step, not one row's; costing it at one row's step fitted within 10%, but no engine path runs that way.
//! * **Frames (held out).** The frame term against `hk-sizes-frames.json`: the frames each chunk of the 24 independent
//!   `hk-sizes.json` texts took in one CLI render on a desktop CPU, which no constant was fitted to. Frames depend on
//!   the model, voice and seed, not the device, so a desktop render checks the phone's frame term. The per-step
//!   constants have no held-out check here: that needs a second phone run.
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
        let predicted: f64 = Piece::of_plan(&LIVE, &chunks)
            .iter()
            .map(|p| RATE.frames(p.chars))
            .sum();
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
const WORST: f64 = 0.14;

#[test]
fn the_cost_model_fits_the_rtf_it_was_fitted_to_within_fourteen_percent() {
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
    assert!(mean <= 0.08, "mean absolute error {:.1}%", mean * 100.0);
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
        let predicted = RATE.frames(ggtts_core::planning::spoken_chars(&LIVE, &c.text));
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
