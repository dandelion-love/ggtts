//! A profile may redraw only some of the verdicts its judge gives (`Profile::redraw_on`). The VoxCPM profile redraws
//! a draw judged silent up to twice, at the chunk's next seeds, and keeps a runaway draw as it keeps every draw at
//! redraw 0. A chunk whose kept draw is still silent is named in the read, so its text is known not to be spoken. A
//! render that sets `render.redraw` itself redraws every rejection, as before.
//!
//! The draws are planted through the fake engine's script (speech seconds per draw, the last repeating) and judged by
//! the duration judge: on a four-character chunk 0.1 s is silent (under 0.07 s a character), 1.2 s is clean and
//! 4.0 s is a runaway (over 0.60).

use std::collections::HashMap;

use ggtts_core::audio::Verdict;
use ggtts_core::engine::Engine;
use ggtts_core::engines::VOXCPM_PROFILE;
use ggtts_core::options::Options;
use ggtts_core::pipeline::{render_story, Read, RenderOptions};
use ggtts_core::text::PlannedChunk;
use ggtts_core::trace::{emit_header, parse, replay, Header, JsonlEvents};
use ggtts_fake::FakeEngine;

const SILENT: f64 = 0.1;
const CLEAN: f64 = 1.2;
const RUNAWAY: f64 = 4.0;

const TEXTS: [&str; 3] = ["一二三四。", "五六七八。", "九十百千。"];

fn plan() -> Vec<PlannedChunk> {
    TEXTS
        .iter()
        .enumerate()
        .map(|(i, t)| PlannedChunk {
            para: 0,
            text: (*t).to_string(),
            punct: "。".into(),
            last_in_para: i + 1 == TEXTS.len(),
        })
        .collect()
}

/// The fake engine declaring the VoxCPM profile, with each chunk's draws planted as `draws[i]`.
fn engine(draws: [&[f64]; 3]) -> FakeEngine {
    let script: HashMap<String, Vec<f64>> = TEXTS
        .iter()
        .zip(draws)
        .map(|(t, d)| (t.to_string(), d.to_vec()))
        .collect();
    FakeEngine::with_profile(VOXCPM_PROFILE, script, HashMap::new())
}

fn story(e: &mut FakeEngine, opts: &RenderOptions) -> Read {
    render_story(e, "redraw-on", &plan(), opts).unwrap()
}

/// The planted lengths land where the judge's bars say, so the tests below see the verdicts they plant.
#[test]
fn the_planted_draws_are_judged_as_planted() {
    let mut e = engine([&[SILENT], &[CLEAN], &[RUNAWAY]]);
    let opts = RenderOptions {
        redraw: 0,
        ..RenderOptions::for_profile(e.profile())
    };
    let read = story(&mut e, &opts);
    let got: Vec<_> = read.chunks.iter().map(|c| c.first_draw_defect).collect();
    assert_eq!(got, vec![Some(Verdict::Silent), None, Some(Verdict::Runaway)]);
}

/// The VoxCPM profile redraws a silent draw up to twice and no other verdict; every other profile redraws whatever its
/// judge rejects.
#[test]
fn the_voxcpm_profile_redraws_silent_draws_twice() {
    assert_eq!(VOXCPM_PROFILE.redraw, 2);
    assert_eq!(VOXCPM_PROFILE.redraw_on, Some(&[Verdict::Silent][..]));
    assert_eq!(ggtts_qwen3_tts::PROFILE.redraw_on, None);
    let o = RenderOptions::for_profile(&VOXCPM_PROFILE);
    assert!(o.redraws(Some(Verdict::Silent)));
    for v in [
        None,
        Some(Verdict::Runaway),
        Some(Verdict::LostText),
        Some(Verdict::RepeatedText),
    ] {
        assert!(!o.redraws(v), "{v:?}");
    }
}

/// AC1, a story: chunk 0's first draw is silent and is redrawn once, at its next seed, and the redraw is kept; chunk
/// 2's first draw is a runaway and is kept as it is. Red without the change: the profile redrew nothing, so chunk 0
/// kept its silent draw.
#[test]
fn a_story_redraws_a_silent_draw_and_keeps_a_runaway() {
    let mut e = engine([&[SILENT, CLEAN], &[CLEAN], &[RUNAWAY, CLEAN]]);
    let opts = RenderOptions::for_profile(e.profile());
    let read = story(&mut e, &opts);
    let c = &read.chunks;
    assert_eq!(
        (c[0].redraws, c[0].first_draw_defect, c[0].final_defect),
        (1, Some(Verdict::Silent), None)
    );
    assert_eq!((c[1].redraws, c[1].final_defect), (0, None));
    assert_eq!(
        (c[2].redraws, c[2].final_defect),
        (0, Some(Verdict::Runaway)),
        "a runaway is kept, not redrawn"
    );
    assert_eq!(read.not_spoken().count(), 0);
}

/// AC1 and AC3: a chunk silent on every draw takes its two redraws and keeps the last, and the read names it and its
/// text as not spoken.
#[test]
fn a_chunk_silent_on_every_draw_is_named_as_not_spoken() {
    let mut e = engine([&[CLEAN], &[SILENT], &[CLEAN]]);
    let opts = RenderOptions::for_profile(e.profile());
    let read = story(&mut e, &opts);
    let c = &read.chunks[1];
    assert_eq!((c.redraws, c.final_defect), (2, Some(Verdict::Silent)));
    let named: Vec<_> = read.not_spoken().map(|c| (c.i, c.text.as_str())).collect();
    assert_eq!(named, vec![(1, TEXTS[1])]);
}

/// A render that sets `render.redraw` redraws every rejection, as it did before profiles could choose: here the
/// runaway is redrawn. Unset, the profile's choice stands.
#[test]
fn a_render_that_sets_redraw_redraws_every_verdict() {
    let set = Options::from_render_json(r#"{"render": {"redraw": 2}}"#).unwrap();
    let o = set.render_options(&VOXCPM_PROFILE).unwrap();
    assert_eq!((o.redraw, o.redraw_on), (2, None));
    let mut e = engine([&[CLEAN], &[CLEAN], &[RUNAWAY, CLEAN]]);
    let read = story(&mut e, &o);
    assert_eq!((read.chunks[2].redraws, read.chunks[2].final_defect), (1, None));

    let unset = Options::from_render_json("{}")
        .unwrap()
        .render_options(&VOXCPM_PROFILE)
        .unwrap();
    assert_eq!((unset.redraw, unset.redraw_on), (2, VOXCPM_PROFILE.redraw_on));
}

/// A VoxCPM render traced at level 1, as a file would hold it.
fn traced(e: &mut FakeEngine, opts: &RenderOptions) -> String {
    let mut w = JsonlEvents::new(Vec::new(), 1);
    emit_header(&mut w, &Header::for_engine(e, 1));
    ggtts_core::pipeline::render_story_traced(e, "redraw-on", &plan(), opts, &mut w).unwrap();
    String::from_utf8(w.finish().unwrap()).unwrap()
}

/// A render that set `render.redraw` redrew a runaway; replay makes the same draws, though the profile alone would
/// keep the runaway.
#[test]
fn a_trace_that_redrew_a_runaway_replays() {
    let draws: [&[f64]; 3] = [&[CLEAN], &[RUNAWAY, CLEAN], &[CLEAN]];
    let opts = Options::from_json(r#"{"render": {"redraw": 2}}"#)
        .unwrap()
        .render_options(&VOXCPM_PROFILE)
        .unwrap();
    let text = traced(&mut engine(draws), &opts);
    let report = replay(&mut engine(draws), &parse(&text).unwrap()).unwrap();
    assert_eq!(report.draws, 4);
    assert_eq!(report.mismatch, None);
}

/// A default VoxCPM render kept a runaway at its first draw; replay makes that one draw.
#[test]
fn a_default_trace_that_kept_a_runaway_replays() {
    let draws: [&[f64]; 3] = [&[CLEAN], &[RUNAWAY, CLEAN], &[CLEAN]];
    let opts = RenderOptions::for_profile(&VOXCPM_PROFILE);
    let text = traced(&mut engine(draws), &opts);
    let report = replay(&mut engine(draws), &parse(&text).unwrap()).unwrap();
    assert_eq!(report.draws, 3);
    assert_eq!(report.mismatch, None);
}

/// A trace recorded before the silence floor keeps replaying: here the floor would call every draw silent, and the
/// recording holds the span judge's verdicts.
#[test]
fn a_trace_recorded_before_the_silence_floor_replays() {
    use ggtts_core::audio::SilenceFloor;
    use ggtts_core::profile::Profile;
    let draws: [&[f64]; 3] = [&[CLEAN], &[RUNAWAY], &[CLEAN]];
    let with = |silence_floor| {
        let script = TEXTS
            .iter()
            .zip(draws)
            .map(|(t, d)| (t.to_string(), d.to_vec()))
            .collect();
        FakeEngine::with_profile(
            Profile {
                silence_floor,
                ..VOXCPM_PROFILE
            },
            script,
            HashMap::new(),
        )
    };
    let mut before = with(None);
    let opts = RenderOptions::for_profile(before.profile());
    let text = traced(&mut before, &opts);
    let mut after = with(Some(SilenceFloor { dbfs: 0.0, spc: 0.01 }));
    let report = replay(&mut after, &parse(&text).unwrap()).unwrap();
    assert_eq!(report.draws, 3);
    assert_eq!(report.mismatch, None);
}

/// A trace recorded before the silence floor, by a render whose text judge marked a quiet draw `lost-text`, keeps
/// replaying: the floor would call the draw silent, the span judge passes it, and the recorded text verdict stands.
#[test]
fn a_pre_floor_trace_with_a_text_verdict_replays() {
    use ggtts_core::audio::{judge_f32, Judgement, SilenceFloor};
    use ggtts_core::hooks::Hooks;
    use ggtts_core::pipeline::{render_plan, Judge, Observers, Output, StorySeeds};
    use ggtts_core::profile::Profile;
    /// The duration judge, with the first draw's text read as lost.
    struct FirstLost(bool);
    impl Judge for FirstLost {
        fn judge(&mut self, profile: &Profile, samples: &[f32], sample_rate: u32, text: &str) -> Judgement {
            let mut j = judge_f32(profile, samples, sample_rate, text);
            if !self.0 {
                self.0 = true;
                j.verdict = Some(Verdict::LostText);
            }
            j
        }
    }
    let draws: [&[f64]; 3] = [&[CLEAN], &[CLEAN], &[CLEAN]];
    let with = |silence_floor| {
        let script = TEXTS
            .iter()
            .zip(draws)
            .map(|(t, d)| (t.to_string(), d.to_vec()))
            .collect();
        FakeEngine::with_profile(
            Profile {
                silence_floor,
                ..VOXCPM_PROFILE
            },
            script,
            HashMap::new(),
        )
    };
    let mut before = with(None);
    let opts = RenderOptions::for_profile(before.profile());
    let mut w = JsonlEvents::new(Vec::new(), 1);
    emit_header(&mut w, &Header::for_engine(&before, 1));
    let mut hooks = Hooks::new();
    let seeds = StorySeeds {
        story_id: "redraw-on",
        salt: &opts.seed_salt,
    };
    let read = render_plan(
        &mut before,
        &plan(),
        &seeds,
        &mut FirstLost(false),
        &opts,
        &mut Observers::new(&mut w, &mut hooks),
        Output::Whole,
    )
    .unwrap();
    assert_eq!(
        read.chunks[0].final_defect,
        Some(Verdict::LostText),
        "the plant is kept"
    );
    let text = String::from_utf8(w.finish().unwrap()).unwrap();
    assert!(text.contains("lost-text"));
    let mut after = with(Some(SilenceFloor { dbfs: 0.0, spc: 0.01 }));
    let report = replay(&mut after, &parse(&text).unwrap()).unwrap();
    assert_eq!(report.draws, 3);
    assert_eq!(report.mismatch, None);
}
