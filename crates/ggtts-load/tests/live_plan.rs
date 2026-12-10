//! #672: a binding plans a read from the path it takes. A read handed to a sink piece by piece (the app's reader, the
//! Android TTS service, a Python `render_stream`) is heard as it is made, so it gets the plan that plays without gaps.
//! A read returned whole gets the full-speed balanced plan. Every binding renders through `binding::render_document*`,
//! so this is where the goal is decided for all of them.

use ggtts_core::options::Options;
use ggtts_core::planning::PlanningMode;
use ggtts_core::profile::Profile;
use ggtts_core::text::plan;
use ggtts_fake::FakeEngine;
use ggtts_load::binding;

/// A batching Qwen3-TTS voice's profile on a phone, with the rate its plan is made against.
const LIVE: Profile = Profile {
    balance_rows: 4,
    balance_opening: 12,
    stream_rate: ggtts_qwen3_tts::BATCH_STREAM_RATE,
    ..ggtts_qwen3_tts::PROFILE
};

fn story() -> String {
    include_str!("../../ggtts-qwen3-tts/fixtures/story/outing.txt").to_string()
}

/// The chunk texts `mode`'s plan gives the story.
fn planned(mode: PlanningMode) -> Vec<String> {
    let paragraphs: Vec<String> = story()
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .map(String::from)
        .collect();
    let profile = Options::default().chunk_profile_for(&LIVE, mode);
    plan(&profile, &paragraphs, profile.story_ceiling)
        .unwrap()
        .into_iter()
        .map(|c| c.text)
        .collect()
}

/// The chunk texts the engine was asked to read, first draws only.
fn drawn(engine: &FakeEngine) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for c in &engine.calls {
        if out.last() != Some(&c.text) {
            out.push(c.text.clone());
        }
    }
    out
}

#[test]
fn a_streamed_read_gets_the_live_plan_and_a_whole_read_the_balanced_plan() {
    let live = planned(PlanningMode::Playback);
    let balanced = planned(PlanningMode::Offline);
    assert_ne!(
        live, balanced,
        "the story's two plans differ, so the test can tell them apart"
    );

    let mut streamed = FakeEngine::with_profile(LIVE, Default::default(), Default::default());
    let mut pieces = 0;
    let mut sink = |_: &[f32], _: u32| {
        pieces += 1;
        true
    };
    binding::render_document(&mut streamed, &story(), &Options::default(), Some(&mut sink)).unwrap();
    assert_eq!(
        drawn(&streamed),
        live,
        "a read handed to a sink is planned to play without gaps"
    );
    assert_eq!(pieces, live.len());

    let mut whole = FakeEngine::with_profile(LIVE, Default::default(), Default::default());
    binding::render_document(&mut whole, &story(), &Options::default(), None).unwrap();
    assert_eq!(
        drawn(&whole),
        balanced,
        "a read returned whole keeps the full-speed plan"
    );

    // The evidence stream is live too.
    let mut evidence = FakeEngine::with_profile(LIVE, Default::default(), Default::default());
    let mut keep = |_: ggtts_core::pipeline::StreamEvidencePiece<'_>| true;
    binding::render_document_evidence(&mut evidence, &story(), &Options::default(), &mut keep).unwrap();
    assert_eq!(drawn(&evidence), live);
}
