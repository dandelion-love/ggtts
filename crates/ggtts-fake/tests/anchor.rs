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
    plan_story, render_plan, Anchor, DurationJudge, Observers, Output, Read, RenderError, RenderOptions, StorySeeds,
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

fn render_observed(engine: &mut LatentFake, opts: &RenderOptions, set: &mut Vec<(usize, Anchor)>) -> Read {
    let chunks = plan_story(engine.profile(), &story()).unwrap();
    let seeds = StorySeeds {
        story_id: "anchor",
        salt: "",
    };
    let (mut events, mut hooks) = (NullEvents, Hooks::new());
    let mut on_anchor = |i: usize, a: &Anchor| {
        set.push((i, a.clone()));
        Ok(())
    };
    let obs = &mut Observers::new(&mut events, &mut hooks).with_on_anchor(&mut on_anchor);
    render_plan(engine, &chunks, &seeds, &mut DurationJudge, opts, obs, Output::Whole).unwrap()
}

const SCHEDULERS: [(&str, usize); 4] = [("sequential", 1), ("overlapped", 1), ("batched", 3), ("auto", 3)];

/// A read returns the anchor its first chunk set (`Read::anchor`), and hands it to `on_anchor` once, with the
/// chunk's index, before any later chunk is drawn: what every later request carries.
#[test]
fn a_read_returns_the_anchor_it_set_and_hands_it_over_once() {
    for (scheduler, rows) in SCHEDULERS {
        let mut e = LatentFake::new(rows).anchored();
        let o = opts(&e, scheduler);
        let mut set = Vec::new();
        let read = render_observed(&mut e, &o, &mut set);
        let (samples, rate) = e.generator.references[1].clone().unwrap();
        let carried = Anchor {
            samples,
            sample_rate: rate,
        };
        assert_eq!(read.anchor.as_ref(), Some(&carried), "{scheduler}");
        assert_eq!(set, [(0, carried)], "{scheduler}: handed over once, for chunk 0");
        // Off, nothing is set or returned.
        let mut off = LatentFake::new(rows).anchored();
        let mut o = opts(&off, scheduler);
        o.anchor = false;
        let mut none = Vec::new();
        assert_eq!(render_observed(&mut off, &o, &mut none).anchor, None, "{scheduler}");
        assert!(none.is_empty());
    }
}

/// A voice that is not this read's own, 1.5 s of a 220 Hz tone.
fn given() -> Anchor {
    let n = (1.5 * f64::from(SAMPLE_RATE)) as usize;
    Anchor {
        samples: (0..n)
            .map(|i| 0.3 * (2.0 * std::f32::consts::PI * 220.0 * i as f32 / SAMPLE_RATE as f32).sin())
            .collect(),
        sample_rate: SAMPLE_RATE,
    }
}

/// Given an anchor (`RenderOptions::anchor_clip`), as a resume or a later chapter is, every chunk from the first is
/// cloned from it and no new one is set, through every scheduler; a chunk drawn alone (`render_chunk`) carries it
/// too, and the kept-chunk path returns it. On an engine that does not anchor, or with `render.anchor` off, it is
/// not used.
#[test]
fn a_given_anchor_is_carried_by_every_chunk_and_none_is_set() {
    let g = given();
    let mut reads = Vec::new();
    for (scheduler, rows) in SCHEDULERS {
        let mut e = LatentFake::new(rows).anchored();
        let mut o = opts(&e, scheduler);
        o.anchor_clip = Some(std::sync::Arc::new(g.clone()));
        let mut set = Vec::new();
        let read = render_observed(&mut e, &o, &mut set);
        assert!(
            e.generator
                .references
                .iter()
                .all(|r| r.as_ref() == Some(&(g.samples.clone(), g.sample_rate))),
            "{scheduler}: every request carries the given anchor"
        );
        assert!(set.is_empty(), "{scheduler}: no anchor is set");
        assert_eq!(read.anchor.as_ref(), Some(&g), "{scheduler}");
        reads.push(read.samples);
    }
    assert!(
        reads.iter().all(|r| *r == reads[0]),
        "every scheduler gives the same read"
    );

    // A chunk drawn alone carries it.
    let mut e = LatentFake::new(1).anchored();
    let mut o = opts(&e, "sequential");
    o.anchor_clip = Some(std::sync::Arc::new(g.clone()));
    let seeds = StorySeeds {
        story_id: "anchor",
        salt: "",
    };
    let (mut events, mut hooks) = (NullEvents, Hooks::new());
    let obs = &mut Observers::new(&mut events, &mut hooks);
    ggtts_core::pipeline::render_chunk(&mut e, "公園入面有好多人。", 2, &seeds, &mut DurationJudge, &o, obs).unwrap();
    assert_eq!(e.generator.references, [Some((g.samples.clone(), g.sample_rate))]);

    // The kept-chunk path returns the anchor it used: the given one, or the one it set.
    for given in [Some(g.clone()), None] {
        let mut e = LatentFake::new(1).anchored();
        let mut o = opts(&e, "sequential");
        o.anchor_clip = given.clone().map(std::sync::Arc::new);
        let chunks = plan_story(e.profile(), &story()).unwrap();
        let (mut events, mut hooks) = (NullEvents, Hooks::new());
        let obs = &mut Observers::new(&mut events, &mut hooks);
        let returned = ggtts_core::pipeline::render_kept_plan(
            &mut e,
            &chunks,
            &seeds,
            &mut DurationJudge,
            &o,
            obs,
            &mut |_, _| Ok(()),
        )
        .unwrap();
        let expected = given.unwrap_or_else(|| {
            let (samples, sample_rate) = e.generator.references[1].clone().unwrap();
            Anchor { samples, sample_rate }
        });
        assert_eq!(returned, Some(expected));
    }

    // Not used where the read does not anchor.
    for (anchored, on) in [(false, true), (true, false)] {
        let mut e = if anchored {
            LatentFake::new(1).anchored()
        } else {
            LatentFake::new(1)
        };
        let mut o = opts(&e, "sequential");
        o.anchor = on;
        o.anchor_clip = Some(std::sync::Arc::new(g.clone()));
        let read = render(&mut e, &o);
        assert!(e.generator.references.iter().all(Option::is_none));
        assert_eq!(read.anchor, None);
    }
}

fn scratch(name: &str) -> std::path::PathBuf {
    let d = std::env::temp_dir().join(format!("ggtts-anchor-files-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// The render options of a render document on `engine`, as every front end builds them.
fn options_of(engine: &LatentFake, doc: serde_json::Value, scheduler: &str) -> RenderOptions {
    let mut o = ggtts_core::options::Options::from_value(doc)
        .unwrap()
        .render_options(engine.profile())
        .unwrap();
    o.scheduler = scheduler.into();
    o.level = false;
    o
}

/// #1323: `render.anchor_out` writes the anchor a read sets, exactly the samples later chunks were cloned from, and a
/// second read given that file as `render.anchor_clip` is cloned from it in every chunk, so its chunks after the
/// anchoring one are the first read's, through every scheduler. Given an anchor, a read writes none.
#[test]
fn an_anchor_written_out_and_given_back_keeps_the_narrator() {
    for (scheduler, rows) in SCHEDULERS {
        let dir = scratch(scheduler);
        let out = dir.join("narrator.wav");
        let mut first = LatentFake::new(rows).anchored();
        let o = options_of(&first, serde_json::json!({"render": {"anchor_out": out}}), scheduler);
        let read = render(&mut first, &o);
        let (samples, rate) = ggtts_core::clip::read_wav(&out).unwrap();
        assert_eq!(
            Some((samples.clone(), rate)),
            first.generator.references[1],
            "{scheduler}: the file holds exactly what chunk 1 was cloned from"
        );
        assert_eq!(
            read.anchor.as_ref().map(|a| (&a.samples, a.sample_rate)),
            Some((&samples, rate))
        );

        let again = dir.join("again.wav");
        let mut second = LatentFake::new(rows).anchored();
        let o = options_of(
            &second,
            serde_json::json!({"render": {"anchor_clip": out, "anchor_out": again}}),
            scheduler,
        );
        let reread = render(&mut second, &o);
        assert!(
            second
                .generator
                .references
                .iter()
                .all(|r| *r == Some((samples.clone(), rate))),
            "{scheduler}: every chunk is cloned from the given narrator"
        );
        assert_eq!(
            read.chunks[1..],
            reread.chunks[1..],
            "{scheduler}: the chunks after the anchor are the same"
        );
        // And so is their audio: the kept samples of chunks 1 on end both reads.
        let tail: usize = read.chunks[1..]
            .iter()
            .map(|c| c.decoded_samples - c.trim_lead_samples - c.trim_tail_samples)
            .sum();
        assert!(tail > 0);
        assert_eq!(
            read.samples[read.samples.len() - tail..],
            reread.samples[reread.samples.len() - tail..],
            "{scheduler}"
        );
        assert!(!again.exists(), "{scheduler}: a given anchor is not written out");
        std::fs::remove_dir_all(&dir).ok();
    }
}

/// #1323 AC3: where the read does not anchor (an engine without the capability, or `render.anchor` off), nothing is
/// written and a given clip is not used. A missing clip and a taken output file are refused by their keys.
#[test]
fn anchor_files_do_nothing_where_the_read_does_not_anchor_and_are_checked() {
    let dir = scratch("plain");
    let clip = dir.join("given.wav");
    ggtts_core::clip::write_float_wav(&clip, &[0.25; 24_000], 24_000).unwrap();
    for (anchored, doc) in [
        (
            false,
            serde_json::json!({"render": {"anchor_clip": clip, "anchor_out": dir.join("a.wav")}}),
        ),
        (
            true,
            serde_json::json!({"render": {"anchor": false, "anchor_clip": clip, "anchor_out": dir.join("b.wav")}}),
        ),
    ] {
        let mut e = if anchored {
            LatentFake::new(1).anchored()
        } else {
            LatentFake::new(1)
        };
        let o = options_of(&e, doc, "sequential");
        let read = render(&mut e, &o);
        assert!(e.generator.references.iter().all(Option::is_none));
        assert_eq!(read.anchor, None);
    }
    assert!(!dir.join("a.wav").exists() && !dir.join("b.wav").exists());

    let e = LatentFake::new(1).anchored();
    let refusal = |doc: serde_json::Value| {
        ggtts_core::options::Options::from_value(doc)
            .unwrap()
            .render_options(e.profile())
            .unwrap_err()
            .to_string()
    };
    let missing = dir.join("missing.wav");
    assert!(refusal(serde_json::json!({"render": {"anchor_clip": missing}})).starts_with("render.anchor_clip: "));
    assert_eq!(
        refusal(serde_json::json!({"render": {"anchor_out": clip}})),
        format!("render.anchor_out: {} exists: give a new file", clip.display())
    );
    std::fs::remove_dir_all(&dir).ok();
}
