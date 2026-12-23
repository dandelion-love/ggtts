//! The VoxCPM profile's redraws and not-spoken flags are the same through every scheduler. One story, with a silent
//! first draw (redrawn), a runaway first draw (kept), a chunk silent on every draw (kept and named) and a clean chunk,
//! is rendered `sequential`, `overlapped`, `batched` (whole and carried decodes) and incrementally. Each gives the
//! same kept draws, verdicts, samples and not-spoken chunks as `sequential`.

use ggtts_core::audio::Verdict;
use ggtts_core::engine::Engine;
use ggtts_core::engines::VOXCPM_PROFILE;
use ggtts_core::hooks::Hooks;
use ggtts_core::incremental::render_incremental;
use ggtts_core::pipeline::{
    plan_story, render_plan, render_story_streamed, BoundaryStreamEvent, DurationJudge, Observers, Output, Read,
    RenderOptions, StorySeeds,
};
use ggtts_core::planning::PlanningChoice;
use ggtts_core::profile::Profile;
use ggtts_core::trace::NullEvents;
use ggtts_fake::latent::{LatentFake, Plant};

const PARAS: [&str; 4] = [
    "今日天氣好好，我哋去公園。",
    "公園入面有好多人喺度跑步。",
    "行咗一陣，我哋坐低飲杯茶。",
    "跟住就返屋企食飯。",
];

fn story() -> Vec<String> {
    PARAS.iter().map(|s| s.to_string()).collect()
}

/// The VoxCPM profile with no batch balancing, so every scheduler plans one chunk a paragraph.
fn profile() -> Profile {
    VOXCPM_PROFILE
}

fn engine(rows: usize) -> LatentFake {
    LatentFake::new(rows).with_profile(profile()).planted(&[
        (PARAS[0], &[Plant::Silent, Plant::Clean]),
        (PARAS[1], &[Plant::Runaway, Plant::Clean]),
        (PARAS[2], &[Plant::Silent]),
    ])
}

fn render(e: &mut LatentFake, scheduler: &str, batch_decode: &str) -> Read {
    let chunks = plan_story(e.profile(), &story()).unwrap();
    assert_eq!(chunks.len(), PARAS.len(), "one chunk a paragraph");
    let mut opts = RenderOptions::for_profile(e.profile());
    opts.scheduler = scheduler.into();
    opts.batch_decode = batch_decode.into();
    let seeds = StorySeeds {
        story_id: "redraws",
        salt: "",
    };
    let (mut events, mut hooks) = (NullEvents, Hooks::new());
    let obs = &mut Observers::new(&mut events, &mut hooks);
    render_plan(e, &chunks, &seeds, &mut DurationJudge, &opts, obs, Output::Whole).unwrap()
}

/// What a scheduler must agree on, chunk by chunk: redraws, the first and final verdicts, and the samples.
fn outcome(r: &Read) -> Vec<(u32, Option<Verdict>, Option<Verdict>)> {
    r.chunks
        .iter()
        .map(|c| (c.redraws, c.first_draw_defect, c.final_defect))
        .collect()
}

fn bits(s: &[f32]) -> Vec<u32> {
    s.iter().map(|x| x.to_bits()).collect()
}

#[test]
fn every_scheduler_redraws_and_names_the_same_chunks() {
    let sequential = render(&mut engine(1), "sequential", "auto");
    assert_eq!(
        outcome(&sequential),
        vec![
            (1, Some(Verdict::Silent), None),
            (0, Some(Verdict::Runaway), Some(Verdict::Runaway)),
            (2, Some(Verdict::Silent), Some(Verdict::Silent)),
            (0, None, None),
        ],
        "the plants land as planted"
    );
    assert_eq!(sequential.not_spoken().map(|c| c.i).collect::<Vec<_>>(), vec![2]);
    for (scheduler, decode, rows) in [
        ("overlapped", "auto", 1),
        ("batched", "whole", 3),
        ("batched", "carried", 3),
    ] {
        let mut e = engine(rows);
        e.decoder.carried = decode == "carried";
        let r = render(&mut e, scheduler, decode);
        let what = format!("{scheduler} {decode}");
        assert_eq!(outcome(&r), outcome(&sequential), "{what}");
        assert_eq!(bits(&r.samples), bits(&sequential.samples), "{what}");
        assert_eq!(r.not_spoken().map(|c| c.i).collect::<Vec<_>>(), vec![2], "{what}");
    }
}

#[test]
fn an_incremental_read_streams_and_flags_what_a_sequential_one_does() {
    let mut reference = engine(1);
    let plan = plan_story(reference.profile(), &story()).unwrap();
    let opts = RenderOptions::for_profile(reference.profile());
    let mut expected = Vec::new();
    render_story_streamed(&mut reference, "redraws", &plan, &opts, &mut NullEvents, &mut |piece| {
        expected.extend_from_slice(piece.samples);
        Ok(())
    })
    .unwrap();
    let mut e = engine(1);
    let (mut events, mut hooks) = (NullEvents, Hooks::new());
    let mut obs = Observers::new(&mut events, &mut hooks);
    let seeds = StorySeeds {
        story_id: "redraws",
        salt: &opts.seed_salt,
    };
    let (mut pcm, mut flags) = (Vec::new(), Vec::new());
    render_incremental(
        &mut e,
        &story().join("\n"),
        &profile(),
        &seeds,
        &mut DurationJudge,
        &opts,
        &mut obs,
        &mut |_| PlanningChoice {
            ceiling: 45,
            opening_ceiling: None,
        },
        &mut |event| {
            match event {
                BoundaryStreamEvent::Pcm { samples, .. } => pcm.extend_from_slice(samples),
                BoundaryStreamEvent::ChunkComplete { not_spoken, .. } => flags.push(not_spoken),
            }
            Ok(())
        },
    )
    .unwrap();
    assert_eq!(flags, vec![false, false, true, false]);
    assert_eq!(bits(&pcm), bits(&expected));
}
