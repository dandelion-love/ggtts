//! A read with no speaker anchors its voice on its first chunk long enough (`render.anchor`), through every
//! scheduler, on the latent fake declaring the chunk reference capability ([`LatentFake::anchored`]):
//!
//! * chunks up to the one that sets the voice carry no reference, and every later chunk carries that chunk's kept
//!   audio, its first [`ANCHOR_S`] seconds; a request that carries it cannot have been made before that chunk was
//!   kept;
//! * a first chunk too short to take a voice from is kept as it is, and the next one anchors;
//! * every scheduler gives the same read; `render.anchor` off, or an engine without the capability, draws as before.

use ggtts_core::engine::Engine;
use ggtts_core::hooks::Hooks;
use ggtts_core::pipeline::{
    plan_story, render_plan, DurationJudge, Observers, Output, Read, RenderError, RenderOptions, StorySeeds,
    StreamMode, StreamPiece, ANCHOR_MIN_S, ANCHOR_S,
};
use ggtts_core::text::PlannedChunk;
use ggtts_core::trace::NullEvents;
use ggtts_fake::latent::{LatentFake, SAMPLE_RATE};

fn story() -> Vec<String> {
    vec![
        "今日天氣好好，我哋一齊去公園散步啦。".into(),
        "公園入面有好多人，有啲喺度跑步，有啲喺度打太極。".into(),
        "行咗一陣，我哋坐低飲杯茶，傾吓偈，再去睇吓個湖。".into(),
        "湖邊有好多雀仔，飛嚟飛去，好似喺度唱歌咁。".into(),
    ]
}

fn opts(engine: &LatentFake, scheduler: &str) -> RenderOptions {
    let mut opts = RenderOptions::for_profile(engine.profile());
    opts.scheduler = scheduler.into();
    // Unlevelled, so the read's first samples are the first chunk's kept samples.
    opts.level = false;
    opts
}

fn render_chunks(engine: &mut LatentFake, chunks: &[PlannedChunk], opts: &RenderOptions) -> Result<Read, RenderError> {
    let seeds = StorySeeds {
        story_id: "anchor",
        salt: "",
    };
    let (mut events, mut hooks) = (NullEvents, Hooks::new());
    let obs = &mut Observers::new(&mut events, &mut hooks);
    render_plan(engine, chunks, &seeds, &mut DurationJudge, opts, obs, Output::Whole)
}

fn render(engine: &mut LatentFake, opts: &RenderOptions) -> Read {
    let chunks = plan_story(engine.profile(), &story()).unwrap();
    render_chunks(engine, &chunks, opts).unwrap()
}

/// The reference every draw after the anchoring chunk `at` carries: the first `ANCHOR_S` seconds of the read from
/// that chunk's start (`start` samples in).
fn check_anchored(engine: &LatentFake, read: &Read, at: usize, start: usize, what: &str) {
    let refs = &engine.generator.references;
    assert_eq!(refs.len(), engine.generator.calls.len());
    let chunks = read.chunks.len();
    assert!(chunks > at + 1, "{what}: {chunks} chunks");
    assert!(
        refs[..=at].iter().all(Option::is_none),
        "{what}: no chunk up to the anchor carries a reference"
    );
    let (samples, rate) = refs[at + 1].clone().expect("the chunk after the anchor carries it");
    assert_eq!(rate, SAMPLE_RATE);
    assert!(
        samples.len() as f64 >= ANCHOR_MIN_S * f64::from(rate) && samples.len() as f64 <= ANCHOR_S * f64::from(rate),
        "{what}: {} samples",
        samples.len()
    );
    assert_eq!(
        samples[..],
        read.samples[start..start + samples.len()],
        "{what}: the reference is the anchoring chunk's kept audio"
    );
    assert!(
        refs[at + 1..]
            .iter()
            .all(|r| r.as_ref() == Some(&(samples.clone(), rate))),
        "{what}: every later chunk carries the same reference"
    );
}

#[test]
fn every_scheduler_anchors_the_read_on_its_first_chunk_and_reads_the_same() {
    let mut seq = LatentFake::new(1).anchored();
    let o = opts(&seq, "sequential");
    let sequential = render(&mut seq, &o);
    check_anchored(&seq, &sequential, 0, 0, "sequential");

    let mut over = LatentFake::new(1).anchored();
    let o = opts(&over, "overlapped");
    let overlapped = render(&mut over, &o);
    check_anchored(&over, &overlapped, 0, 0, "overlapped");
    assert_eq!(overlapped.samples, sequential.samples, "overlapped");

    for (carried, name) in [(false, "whole"), (true, "carried")] {
        let mut batch = LatentFake::new(3).anchored();
        batch.decoder.carried = carried;
        let mut o = opts(&batch, "batched");
        o.batch_decode = name.into();
        let batched = render(&mut batch, &o);
        check_anchored(&batch, &batched, 0, 0, name);
        assert_eq!(batched.samples, sequential.samples, "batched, decoding {name}");
        assert!(
            batch.generator.batches.iter().any(|&n| n > 1),
            "the chunks after the anchor still batch: {:?}",
            batch.generator.batches
        );
    }

    let mut auto = LatentFake::new(3).anchored();
    let o = opts(&auto, "auto");
    let automatic = render(&mut auto, &o);
    check_anchored(&auto, &automatic, 0, 0, "auto");
    assert_eq!(automatic.samples, sequential.samples, "auto");

    // Off, or on an engine that cannot clone a chunk, nothing carries a reference and the read is another voice.
    let mut off = LatentFake::new(1).anchored();
    let mut o = opts(&off, "sequential");
    o.anchor = false;
    let unanchored = render(&mut off, &o);
    assert!(off.generator.references.iter().all(Option::is_none));
    assert_ne!(
        unanchored.samples, sequential.samples,
        "the anchor changes the later chunks' voice"
    );
    let mut plain = LatentFake::new(1);
    let o = opts(&plain, "sequential");
    let before = render(&mut plain, &o);
    assert!(plain.generator.references.iter().all(Option::is_none));
    assert_eq!(
        before.samples, unanchored.samples,
        "an engine without the capability draws as before"
    );
    // The first chunk is drawn the same either way: only the chunks after it are cloned.
    assert_eq!(off.generator.calls[0], seq.generator.calls[0]);
}

#[test]
fn a_first_chunk_too_short_for_a_voice_is_kept_and_the_next_anchors() {
    let chunk = |text: &str, last: bool| PlannedChunk {
        para: 0,
        text: text.into(),
        punct: "。".into(),
        last_in_para: last,
    };
    let chunks = vec![
        chunk("一。", false),
        chunk("今日天氣好好，我哋一齊去公園散步啦。", false),
        chunk("公園入面有好多人，有啲喺度跑步。", false),
        chunk("行咗一陣，我哋坐低飲杯茶。", true),
    ];
    for scheduler in ["sequential", "overlapped", "batched"] {
        let mut e = LatentFake::new(3).anchored();
        let o = opts(&e, scheduler);
        let read = render_chunks(&mut e, &chunks, &o).unwrap();
        let (a, b) = read.chunks[0].span;
        let first_len = b - a;
        assert!(
            (first_len as f64) < ANCHOR_MIN_S * f64::from(SAMPLE_RATE),
            "{scheduler}: the title is {first_len} samples"
        );
        // The second chunk starts after the first and its pause.
        let start = read.chunks[1].span.0;
        check_anchored(&e, &read, 1, start, scheduler);
    }
}

#[test]
fn a_long_first_chunk_anchors_on_its_first_ten_seconds() {
    let long = "今日天氣好好我哋一齊去公園散步啦公園入面有好多人有啲喺度跑步有啲喺度打太極行咗一陣我哋坐低飲杯茶。";
    let chunks = vec![
        PlannedChunk {
            para: 0,
            text: long.into(),
            punct: "。".into(),
            last_in_para: false,
        },
        PlannedChunk {
            para: 0,
            text: "傾吓偈，再去睇吓個湖。".into(),
            punct: "。".into(),
            last_in_para: true,
        },
    ];
    let mut e = LatentFake::new(1).anchored();
    let o = opts(&e, "sequential");
    let read = render_chunks(&mut e, &chunks, &o).unwrap();
    let (a, b) = read.chunks[0].span;
    assert!(
        (b - a) as f64 > ANCHOR_S * f64::from(SAMPLE_RATE),
        "the first chunk is longer than the anchor: {} samples",
        b - a
    );
    let (samples, _) = e.generator.references[1].clone().unwrap();
    assert_eq!(samples.len(), (ANCHOR_S * f64::from(SAMPLE_RATE)) as usize);
    assert_eq!(samples[..], read.samples[..samples.len()]);
}

/// Streamed by frame, the first chunk is heard as it is generated and kept untrimmed: it anchors the read, and
/// `overlapped` and `batched` draw ahead only after it, as without frame streaming.
#[test]
fn a_frame_streamed_first_chunk_anchors_the_read_in_every_scheduler() {
    let mut reads = Vec::new();
    for (scheduler, rows) in [("sequential", 1), ("overlapped", 1), ("batched", 3)] {
        let mut e = LatentFake::new(rows).anchored();
        let chunks = plan_story(e.profile(), &story()).unwrap();
        let mut o = opts(&e, scheduler);
        o.stream_unit = "frame".into();
        let mut pieces = 0usize;
        let mut sink = |_: StreamPiece<'_>| {
            pieces += 1;
            Ok(())
        };
        let seeds = StorySeeds {
            story_id: "anchor",
            salt: "",
        };
        let (mut events, mut hooks) = (NullEvents, Hooks::new());
        let obs = &mut Observers::new(&mut events, &mut hooks);
        let output = Output::Stream {
            sink: &mut sink,
            level: StreamMode::Raw,
        };
        let read = render_plan(&mut e, &chunks, &seeds, &mut DurationJudge, &o, obs, output).unwrap();
        assert!(pieces > read.chunks.len(), "{scheduler}: the first chunk came by frame");
        check_anchored(&e, &read, 0, 0, scheduler);
        reads.push(read.samples);
    }
    assert!(
        reads.iter().all(|r| *r == reads[0]),
        "every scheduler gives the same read"
    );
}
