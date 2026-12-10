//! #672: the cost model a live read is planned against ([`StreamRate`]) is checked against what was measured on a
//! Galaxy Z Fold5 before the planner relies on it.
//!
//! * **Frames.** The frames it predicts for each size of the device ladder, on the plan the measurement used, are
//!   within 10% of the frames the engine generated.
//! * **RTF.** The RTF it predicts for each rung of the app's size ladder, on the plan the app draws, is within 10% of
//!   the median measured in the app ([`WORST`]), and within 6% on average.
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
fn the_cost_model_predicts_the_frames_of_the_device_ladder_within_ten_percent() {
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
/// (the 30-character rung read 0.56 to 0.68 over five rounds), so 10% is about as close as one draw can check.
const WORST: f64 = 0.10;

#[test]
fn the_cost_model_predicts_the_rtf_of_the_app_ladder_within_ten_percent() {
    let profile = Options::default().chunk_profile_for(&LIVE, PlanningMode::Offline);
    let mut off = Vec::new();
    let mut errs = Vec::new();
    for ((size, paragraphs), (m_size, measured)) in ladder().into_iter().zip(MEASURED_RTF) {
        assert_eq!(size, m_size);
        let chunks = plan(&profile, &paragraphs, profile.story_ceiling).unwrap();
        let pieces = Piece::of_plan(&LIVE, &chunks);
        // The scheduler's full-speed rule: the opener alone when the plan is longer than a pass.
        let p = predict_playback(&pieces, &RATE, 4, pieces.len() > 4);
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
    assert!(mean <= 0.06, "mean absolute error {:.1}%", mean * 100.0);
    assert!(off.is_empty(), "{off:?}");
}
