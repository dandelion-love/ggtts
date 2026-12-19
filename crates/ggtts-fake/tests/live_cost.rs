//! #1158: a read someone hears as it is made is planned against a step cost the engine supplies from its load.
//!
//! The latent test engine computes its rate from its flow settings ([`LatentFake::paced`]), so the same text is
//! planned differently when the solve is cheaper. An engine that declares no rate keeps the balanced plan. The
//! planner hands a first chunk to the output as it is made (`render.stream_unit` `auto`) only when the rate predicts
//! the read stays ahead of playback.

use ggtts_core::engine::Engine;
use ggtts_core::hooks::Hooks;
use ggtts_core::options::Options;
use ggtts_core::pipeline::{
    auto_stream_unit, render_plan, DurationJudge, Observers, Output, RenderOptions, StorySeeds, StreamMode, StreamPiece,
};
use ggtts_core::planning::{best_playback_with, Piece, PlanningMode, PlaybackPrediction, StreamRate};
use ggtts_core::profile::Profile;
use ggtts_core::text::{plan, PlannedChunk};
use ggtts_core::trace::NullEvents;
use ggtts_fake::latent::{stream_rate, LatentFake, FLOW};
use ggtts_fake::FakeEngine;

const ROWS: usize = 4;

fn story() -> Vec<String> {
    vec![
        "今日天氣好好，我哋一齊去公園散步啦。公園入面有好多人，有啲喺度跑步，有啲喺度打太極。".into(),
        "行咗一陣，我哋坐低飲杯茶，傾吓偈，睇住啲細路喺草地度放紙鳶。".into(),
    ]
}

fn live_opts() -> Options {
    let mut o = Options::default();
    o.render.live_plan = Some(true);
    o
}

/// The plan a read of the story gets from `base` under `mode`, with the profile it was planned by.
fn planned(base: &Profile, mode: PlanningMode) -> (Profile, Vec<PlannedChunk>) {
    let profile = live_opts().chunk_profile_for(base, mode);
    let chunks = plan(&profile, &story(), profile.story_ceiling).unwrap();
    (profile, chunks)
}

/// The live plan of the story on `engine`, and the playback its own rate predicts.
fn live(engine: &LatentFake) -> (Vec<PlannedChunk>, PlaybackPrediction) {
    let (profile, chunks) = planned(engine.profile(), PlanningMode::Playback);
    assert!(profile.stream_rate.is_known(), "a paced engine's rate reaches the plan");
    let p = best_playback_with(
        &Piece::of_plan(&profile, &chunks),
        &profile.stream_rate,
        profile.balance_rows,
        &profile.objectives,
    );
    (chunks, p)
}

/// Everything a plan holds: before first audio, and at its marks.
fn held_s(p: &PlaybackPrediction) -> f64 {
    p.start_hold_s + p.held_s()
}

#[test]
fn the_rate_is_computed_from_the_loads_flow_settings() {
    let own = LatentFake::new(ROWS).paced();
    let half = LatentFake::new(ROWS)
        .paced()
        .flow(Some(FLOW.default_steps as i32 / 2), None);
    let unguided = LatentFake::new(ROWS).flow(None, Some(0.0)).paced();
    assert_eq!(own.profile().stream_rate, stream_rate(FLOW.default_steps * 2));
    assert_eq!(half.profile().stream_rate, stream_rate(FLOW.default_steps));
    // Guidance off halves the solver's evaluations, as half the steps does; the order of the setters does not matter.
    assert_eq!(unguided.profile().stream_rate, half.profile().stream_rate);
    assert!(half.profile().stream_rate.solo_step_s < own.profile().stream_rate.solo_step_s);
    // A step makes the same audio whatever it costs.
    assert_eq!(
        half.profile().stream_rate.step_audio_s,
        own.profile().stream_rate.step_audio_s
    );
}

#[test]
fn halving_the_flow_steps_shortens_the_planned_holds() {
    let own = LatentFake::new(ROWS).paced();
    let half = LatentFake::new(ROWS)
        .paced()
        .flow(Some(FLOW.default_steps as i32 / 2), None);
    let (own_plan, own_p) = live(&own);
    let (half_plan, half_p) = live(&half);
    eprintln!(
        "own steps:  {} chunks, held {:.2} s, first audio {:.2} s, RTF {:.2}",
        own_plan.len(),
        held_s(&own_p),
        own_p.first_audio_s(),
        own_p.rtf()
    );
    eprintln!(
        "half steps: {} chunks, held {:.2} s, first audio {:.2} s, RTF {:.2}",
        half_plan.len(),
        held_s(&half_p),
        half_p.first_audio_s(),
        half_p.rtf()
    );
    assert!(
        held_s(&own_p) > 0.0,
        "at its own flow steps a step costs more than it plays, so the plan holds"
    );
    assert!(
        held_s(&half_p) < held_s(&own_p),
        "half the flow steps: {:.3} s held against {:.3} s",
        held_s(&half_p),
        held_s(&own_p)
    );
    assert!(half_p.first_audio_s() < own_p.first_audio_s());
    assert!(half_p.rtf() < own_p.rtf());
    // Both plans read the same text.
    let text = |c: &[PlannedChunk]| c.iter().map(|c| format!("{}{}", c.text, c.punct)).collect::<String>();
    assert_eq!(text(&own_plan), text(&half_plan));
}

#[test]
fn an_engine_that_declares_no_rate_keeps_the_balanced_plan() {
    let latent = LatentFake::new(ROWS);
    let fake = FakeEngine::default();
    let kitten = ggtts_core::engines::row("kitten-tts-2").expect("kitten-tts-2 is a named engine");
    for (name, base) in [
        ("fake-latent", *latent.profile()),
        ("fake", *fake.profile()),
        ("kitten-tts-2", *kitten.profile),
    ] {
        assert_eq!(base.stream_rate, StreamRate::UNKNOWN, "{name} declares no rate");
        let (live_profile, live_plan) = planned(&base, PlanningMode::Playback);
        let (_, whole_plan) = planned(&base, PlanningMode::Offline);
        assert_eq!(live_profile.stream_rate, StreamRate::UNKNOWN, "{name}");
        assert_eq!(
            (live_profile.hold_clause_s, live_profile.hold_sentence_s),
            (0.0, 0.0),
            "{name} holds nothing"
        );
        assert_eq!(
            live_plan, whole_plan,
            "{name}: a live read gets the plan a whole read gets"
        );
    }
}

/// The paced engine at its cheapest solve: one solver step, no guidance.
fn fastest() -> LatentFake {
    LatentFake::new(ROWS).paced().flow(Some(1), Some(0.0))
}

fn unit(engine: &mut LatentFake, frames_ok: bool) -> &'static str {
    let (_, chunks) = planned(engine.profile(), PlanningMode::Playback);
    let opts = RenderOptions::for_profile(engine.profile());
    auto_stream_unit(engine, &opts, &chunks, frames_ok)
}

#[test]
fn the_planner_streams_by_frame_only_when_the_rate_keeps_ahead_of_playback() {
    // Faster than playback: a step costs a fifth of the audio it makes.
    let mut fast = fastest();
    let rate = fast.profile().stream_rate;
    assert!(rate.solo_step_s * 4.0 < rate.step_audio_s);
    assert_eq!(unit(&mut fast, true), "frame");
    // Slower than playback: at its own flow steps a step costs more than it plays.
    let mut slow = LatentFake::new(ROWS).paced();
    let rate = slow.profile().stream_rate;
    assert!(rate.solo_step_s > rate.step_audio_s);
    assert_eq!(unit(&mut slow, true), "chunk");
    // No rate, an output that takes whole chunks, or a decoder that takes a whole chunk: by chunk, however fast.
    assert_eq!(unit(&mut LatentFake::new(ROWS).flow(Some(1), Some(0.0)), true), "chunk");
    assert_eq!(unit(&mut fastest(), false), "chunk");
    assert_eq!(unit(&mut fastest().whole_chunk(), true), "chunk");
}

/// The pieces a raw stream of the story is handed with `render.stream_unit` `auto`, each as (chunk, samples).
fn streamed(engine: &mut LatentFake) -> (usize, Vec<(usize, usize)>) {
    let (_, chunks) = planned(engine.profile(), PlanningMode::Playback);
    let mut opts = RenderOptions::for_profile(engine.profile());
    opts.stream_unit = "auto".into();
    let seeds = StorySeeds {
        story_id: "live-cost",
        salt: "",
    };
    let mut pieces = Vec::new();
    let mut sink = |p: StreamPiece<'_>| {
        pieces.push((p.chunk, p.samples.len()));
        Ok(())
    };
    let (mut events, mut hooks) = (NullEvents, Hooks::new());
    let obs = &mut Observers::new(&mut events, &mut hooks);
    let output = Output::Stream {
        sink: &mut sink,
        level: StreamMode::Raw,
    };
    render_plan(engine, &chunks, &seeds, &mut DurationJudge, &opts, obs, output).unwrap();
    (chunks.len(), pieces)
}

#[test]
fn a_read_with_the_unit_left_to_the_planner_streams_its_first_chunk_by_frame_only_on_the_fast_engine() {
    let (n, pieces) = streamed(&mut fastest());
    let first = pieces.iter().filter(|(chunk, _)| *chunk == 0).count();
    assert!(
        first > 1,
        "the first chunk came in {first} piece(s), not as it was made"
    );
    assert_eq!(pieces.iter().filter(|(chunk, _)| *chunk > 0).count(), n - 1);

    let (n, pieces) = streamed(&mut LatentFake::new(ROWS).paced());
    assert_eq!(
        pieces.iter().map(|(chunk, _)| *chunk).collect::<Vec<_>>(),
        (0..n).collect::<Vec<_>>(),
        "slower than playback, every chunk comes whole"
    );
}
