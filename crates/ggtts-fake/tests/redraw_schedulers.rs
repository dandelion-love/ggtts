//! The VoxCPM profile's redraws and not-spoken flags are the same through every scheduler. A story of four
//! paragraphs carries four planted chunks: a silent first draw (redrawn), a runaway first draw (kept), a chunk silent
//! on every draw (kept and named) and a clean chunk. The plan is rotated through all four orders, so each plant meets
//! the first chunk, the last and a batch boundary. Each order is rendered `sequential`, `overlapped`, `batched` (whole
//! and carried decodes), and incrementally both sequential and batched. Each gives the kept draws, verdicts and
//! not-spoken chunks the plants call for, and the samples `sequential` gives.
//!
//! A pass of 2 rows leaves a chunk over, drawn alone; a pass of 3 does not. A last test plants runaways on the first two
//! rows of a three-row pass, so rows that stop before the third, with a verdict the profile does not redraw, are settled
//! as `sequential` settles them.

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
use ggtts_core::trace::NullEvents;
use ggtts_fake::latent::{LatentFake, Plant};

const PARAS: [&str; 4] = [
    "今日天氣好好，我哋去公園。",
    "公園入面有好多人喺度跑步。",
    "行咗一陣，我哋坐低飲杯茶。",
    "跟住就返屋企食飯。",
];

/// The plants, and what each chunk must come out as: redraws, the first draw's verdict, the kept draw's verdict.
const PLANTS: [&[Plant]; 4] = [
    &[Plant::Silent, Plant::Clean],
    &[Plant::Runaway, Plant::Clean],
    &[Plant::Silent],
    &[Plant::Clean],
];
type Outcome = (u32, Option<Verdict>, Option<Verdict>);
const OUTCOMES: [Outcome; 4] = [
    (1, Some(Verdict::Silent), None),
    (0, Some(Verdict::Runaway), Some(Verdict::Runaway)),
    (2, Some(Verdict::Silent), Some(Verdict::Silent)),
    (0, None, None),
];
/// The plant that is silent on every draw.
const NEVER_SPOKEN: usize = 2;

fn story() -> Vec<String> {
    PARAS.iter().map(|s| s.to_string()).collect()
}

/// Paragraph `i` of order `r` carries plant `(i + r) % 4`.
fn plant_of(r: usize, i: usize) -> usize {
    (i + r) % PLANTS.len()
}

fn engine(r: usize, rows: usize) -> LatentFake {
    let plants: Vec<(&str, &[Plant])> = (0..PARAS.len()).map(|i| (PARAS[i], PLANTS[plant_of(r, i)])).collect();
    LatentFake::new(rows).with_profile(VOXCPM_PROFILE).planted(&plants)
}

fn expected(r: usize) -> (Vec<Outcome>, Vec<bool>) {
    let outcomes = (0..PARAS.len()).map(|i| OUTCOMES[plant_of(r, i)]).collect();
    let flags = (0..PARAS.len()).map(|i| plant_of(r, i) == NEVER_SPOKEN).collect();
    (outcomes, flags)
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

fn outcome(r: &Read) -> Vec<Outcome> {
    r.chunks
        .iter()
        .map(|c| (c.redraws, c.first_draw_defect, c.final_defect))
        .collect()
}

fn flags(r: &Read) -> Vec<bool> {
    let named: Vec<usize> = r.not_spoken().map(|c| c.i).collect();
    (0..r.chunks.len()).map(|i| named.contains(&i)).collect()
}

fn bits(s: &[f32]) -> Vec<u32> {
    s.iter().map(|x| x.to_bits()).collect()
}

#[test]
fn every_scheduler_redraws_and_names_the_same_chunks_in_every_order() {
    for r in 0..PLANTS.len() {
        let (outcomes, named) = expected(r);
        let sequential = render(&mut engine(r, 1), "sequential", "auto");
        assert_eq!(outcome(&sequential), outcomes, "order {r}: the plants land as planted");
        assert_eq!(flags(&sequential), named, "order {r}");
        for (scheduler, decode, rows) in [
            ("overlapped", "auto", 1),
            ("batched", "whole", 2),
            ("batched", "whole", 3),
            ("batched", "carried", 3),
        ] {
            let mut e = engine(r, rows);
            e.decoder.carried = decode == "carried";
            let read = render(&mut e, scheduler, decode);
            let what = format!("order {r}, {scheduler} {decode}");
            assert_eq!(outcome(&read), outcomes, "{what}");
            assert_eq!(bits(&read.samples), bits(&sequential.samples), "{what}");
            assert_eq!(flags(&read), named, "{what}");
        }
    }
}

/// What a live read streams and flags: its PCM and each completion's not-spoken flag.
fn incremental(r: usize, scheduler: &str, rows: usize) -> (Vec<f32>, Vec<bool>) {
    let mut e = engine(r, rows);
    let mut opts = RenderOptions::for_profile(e.profile());
    opts.scheduler = scheduler.into();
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
        &VOXCPM_PROFILE,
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
    (pcm, flags)
}

#[test]
fn an_incremental_read_streams_and_flags_what_a_sequential_one_does_in_every_order() {
    for r in 0..PLANTS.len() {
        let mut reference = engine(r, 1);
        let plan = plan_story(reference.profile(), &story()).unwrap();
        let opts = RenderOptions::for_profile(reference.profile());
        let mut expected_pcm = Vec::new();
        render_story_streamed(&mut reference, "redraws", &plan, &opts, &mut NullEvents, &mut |piece| {
            expected_pcm.extend_from_slice(piece.samples);
            Ok(())
        })
        .unwrap();
        let (_, named) = expected(r);
        for (scheduler, rows) in [("sequential", 1), ("batched", 2), ("batched", 3)] {
            let (pcm, flags) = incremental(r, scheduler, rows);
            let what = format!("order {r}, incremental {scheduler}");
            assert_eq!(flags, named, "{what}");
            assert_eq!(bits(&pcm), bits(&expected_pcm), "{what}");
        }
    }
}

/// A batched pass whose rows stop early with a runaway the profile keeps: an opener, then three chunks in one pass of
/// three rows, the first two planted runaway (kept) then clean (never drawn) and the last clean, so two rows end
/// before the third. The kept draws, verdicts and samples are `sequential`'s.
#[test]
fn a_batched_pass_keeps_the_runaways_sequential_keeps() {
    let story: Vec<String> = [PARAS[0], PARAS[3], PARAS[1], PARAS[2]]
        .iter()
        .map(|s| s.to_string())
        .collect();
    let plants: [(&str, &[Plant]); 2] = [
        (PARAS[3], &[Plant::Runaway, Plant::Clean]),
        (PARAS[1], &[Plant::Runaway, Plant::Clean]),
    ];
    let read = |scheduler: &str, decode: &str, rows: usize| {
        let mut e = LatentFake::new(rows).with_profile(VOXCPM_PROFILE).planted(&plants);
        e.decoder.carried = decode == "carried";
        let chunks = plan_story(e.profile(), &story).unwrap();
        assert_eq!(chunks.len(), 4, "one chunk a paragraph");
        let mut opts = RenderOptions::for_profile(e.profile());
        opts.scheduler = scheduler.into();
        opts.batch_decode = decode.into();
        let seeds = StorySeeds {
            story_id: "redraws",
            salt: "",
        };
        let (mut events, mut hooks) = (NullEvents, Hooks::new());
        let obs = &mut Observers::new(&mut events, &mut hooks);
        render_plan(&mut e, &chunks, &seeds, &mut DurationJudge, &opts, obs, Output::Whole).unwrap()
    };
    let sequential = read("sequential", "auto", 1);
    let kept = (0, Some(Verdict::Runaway), Some(Verdict::Runaway));
    assert_eq!(
        outcome(&sequential),
        vec![(0, None, None), kept, kept, (0, None, None)],
        "the plants land as planted"
    );
    for decode in ["whole", "carried"] {
        let r = read("batched", decode, 3);
        assert_eq!(outcome(&r), outcome(&sequential), "batched {decode}");
        assert_eq!(bits(&r.samples), bits(&sequential.samples), "batched {decode}");
    }
}
