//! A story through every scheduler, on tiny synthetic models of both versions: the engine's halves run apart, a
//! batch draws each chunk as it would be drawn alone, its rows are decoded as they are made, and a cancelled batch
//! delivers nothing after the pass it was cancelled in.
//!
//! The weights are small pseudo-random numbers, so nothing here is speech. `tests/generate.rs` checks the rows of
//! a batch against solo draws inside the generator; this file checks what the pipeline is handed.

mod common;

use common::speaking;
use ggtts_core::cancel::{CancelOutcome, CancelSignal};
use ggtts_core::engine::{ChunkRequest, DecodeRequest, Engine, Generated, Units, UnitsRef};
use ggtts_core::hooks::Hooks;
use ggtts_core::pipeline::{
    plan_story, render_plan, DurationJudge, Observers, Output, Read, RenderError, RenderOptions, StorySeeds,
    StreamMode, StreamPiece,
};
use ggtts_core::trace::NullEvents;
use ggtts_voxcpm::engine::{Settings, VoxCpm, BATCH_ROWS};
use ggtts_voxcpm::layout::Version;

const VERSIONS: [Version; 2] = [Version::One, Version::Two];

/// Six paragraphs, so a batch of [`BATCH_ROWS`] rows refills.
fn story() -> Vec<String> {
    [
        "今日天氣好好。",
        "我哋一齊去公園散步啦，好唔好？",
        "公園入面有好多人。",
        "有啲喺度跑步，有啲喺度打太極。",
        "行咗一陣，我哋坐低飲杯茶。",
        "好。",
    ]
    .map(String::from)
    .to_vec()
}

/// Two solver steps and draws of at most `frames` latent frames, so a tiny read is quick and every draw ends.
fn open(version: Version, frames: i32) -> VoxCpm {
    let settings = Settings {
        flow_steps: Some(2),
        max_frames: Some(frames),
        ..Settings::default()
    };
    VoxCpm::open(&speaking(version), 2, settings).unwrap()
}

fn opts(engine: &VoxCpm, scheduler: &str, batch_decode: &str) -> RenderOptions {
    let mut opts = RenderOptions::for_profile(engine.profile());
    opts.scheduler = scheduler.into();
    opts.batch_decode = batch_decode.into();
    // The schedulers draw the plain read here; the anchored one is `an_anchored_read_is_the_same_through_every_scheduler`.
    opts.anchor = false;
    opts
}

/// A streamed piece: its chunk, where it starts in the read, its samples.
type Piece = (usize, usize, Vec<f32>);

fn render(
    engine: &mut VoxCpm,
    opts: &RenderOptions,
    cancel: Option<&CancelSignal>,
    on_piece: Option<&mut dyn FnMut(usize)>,
) -> (Result<Read, RenderError>, Vec<Piece>) {
    let chunks = plan_story(engine.profile(), &story()).unwrap();
    let seeds = StorySeeds {
        story_id: "schedulers",
        salt: "",
    };
    let (mut events, mut hooks) = (NullEvents, Hooks::new());
    let mut obs = Observers::new(&mut events, &mut hooks);
    obs.cancel = cancel;
    let mut pieces: Vec<Piece> = Vec::new();
    let read = match on_piece {
        None => render_plan(
            engine,
            &chunks,
            &seeds,
            &mut DurationJudge,
            opts,
            &mut obs,
            Output::Whole,
        ),
        Some(on_piece) => {
            let mut sink = |p: StreamPiece<'_>| {
                pieces.push((p.chunk, p.start, p.samples.to_vec()));
                on_piece(p.chunk);
                Ok(())
            };
            let output = Output::Stream {
                sink: &mut sink,
                level: StreamMode::Raw,
            };
            render_plan(engine, &chunks, &seeds, &mut DurationJudge, opts, &mut obs, output)
        }
    };
    (read, pieces)
}

fn read(version: Version, scheduler: &str, batch_decode: &str) -> Read {
    let mut engine = open(version, 12);
    let o = opts(&engine, scheduler, batch_decode);
    render(&mut engine, &o, None, None).0.unwrap()
}

/// The engine's halves run apart and its decoder may run on another thread: what `overlapped` and `batched` need.
#[test]
fn the_halves_split_and_the_decoder_may_move_threads() {
    for version in VERSIONS {
        let mut e = open(version, 8);
        let split = e.split().expect("the engine splits");
        assert!(split.decoder.contract().sendable);
        assert!(split.decoder.contract().carried_state);
        assert_eq!(split.generator.batch_rows(), BATCH_ROWS);
        assert!(split.generator.batch_refills());
        let drawn = split.generator.generate(&req("唔該借借", 0, 3)).unwrap();
        let decode = |d: &mut dyn ggtts_core::engine::ChunkDecoder| {
            d.decode(&DecodeRequest {
                units: &drawn.units,
                seed: 3,
            })
            .unwrap()
            .samples
        };
        let here = decode(split.decoder);
        let decoder = split.decoder.sendable().expect("a decoder that may move threads");
        // The decoder decodes on another thread while this one still holds the generator.
        let there = std::thread::scope(|s| s.spawn(|| decode(decoder)).join().unwrap());
        assert!(!here.is_empty());
        assert_eq!(here, there);
    }
}

fn req(text: &str, chunk: u32, seed: u64) -> ChunkRequest<'_> {
    ChunkRequest {
        text,
        seed,
        chunk,
        draw: 0,
        instruction: None,
        steer: None,
        reference: None,
    }
}

fn frames(units: &Units) -> &[f32] {
    &units.as_latents().expect("the engine draws latent frames").frames
}

/// Six chunks through the generator's batch call, [`BATCH_ROWS`] rows at a time: each comes back the draw it is
/// alone, its frames are handed out as they are made, and its end is told once, with the whole draw.
#[test]
fn a_batch_is_each_chunk_drawn_alone_and_says_so_as_it_goes() {
    for version in VERSIONS {
        let mut e = open(version, 12);
        let texts = story();
        let reqs: Vec<ChunkRequest<'_>> = texts
            .iter()
            .enumerate()
            .map(|(i, t)| req(t, i as u32, 100 + i as u64))
            .collect();
        let solo: Vec<Generated> = reqs.iter().map(|r| Engine::generate(&mut e, r).unwrap()).collect();
        let split = e.split().unwrap();
        let _ = split.generator.take_component_times();

        let mut handed: Vec<Vec<f32>> = vec![Vec::new(); reqs.len()];
        let mut ended: Vec<(usize, Vec<f32>, usize)> = Vec::new();
        let mut seen_at_end: Vec<usize> = Vec::new();
        let out = split
            .generator
            .generate_batch(
                &reqs,
                None,
                &mut |i, units| match units {
                    UnitsRef::Latents { frames, .. } => handed[i].extend_from_slice(frames),
                    _ => panic!("the engine hands out latent frames"),
                },
                &mut |i, g| {
                    seen_at_end.push(i);
                    ended.push((i, frames(&g.units).to_vec(), 0));
                },
            )
            .unwrap();
        let CancelOutcome::Completed(batch) = out else {
            panic!("a batch nobody cancelled stopped");
        };
        assert_eq!(batch.len(), reqs.len());
        for (i, (b, s)) in batch.iter().zip(&solo).enumerate() {
            let (b, s) = (frames(&b.units), frames(&s.units));
            assert_eq!(b.len(), s.len(), "chunk {i}");
            let worst = b.iter().zip(s).map(|(x, y)| (x - y).abs()).fold(0.0, f32::max);
            assert!(worst <= 1e-5, "chunk {i} in a batch is {worst} from the chunk alone");
            // What was handed out patch by patch is the draw.
            assert_eq!(handed[i], b, "chunk {i}");
        }
        // Every chunk's end is told once, with the draw the call then returns.
        let mut order = seen_at_end.clone();
        order.sort_unstable();
        assert_eq!(order, (0..reqs.len()).collect::<Vec<_>>());
        for (i, f, _) in &ended {
            assert_eq!(f.as_slice(), frames(&batch[*i].units), "chunk {i} at its end");
        }
        // Every generation stage ran. This batch has no reference to prepare or look up.
        let times = split.generator.take_component_times().expect("a batch is timed");
        for part in times.components() {
            assert_eq!(
                part.calls.unwrap() > 0,
                !part.name.starts_with("reference_"),
                "{}",
                part.name
            );
        }
    }
}

/// The same read whichever scheduler makes it: on another thread, in batches decoded whole, and in batches decoded
/// block by block as the rows are made.
#[test]
fn a_story_is_the_same_read_through_every_scheduler() {
    for version in VERSIONS {
        let sequential = read(version, "sequential", "auto");
        assert_eq!(sequential.chunks.len(), story().len());
        assert!(!sequential.samples.is_empty());

        let overlapped = read(version, "overlapped", "auto");
        assert_eq!(overlapped.samples, sequential.samples, "overlapped");
        assert_eq!(overlapped.frames_generated, sequential.frames_generated);

        for name in ["whole", "carried"] {
            let batched = read(version, "batched", name);
            assert_eq!(batched.batch_decode, Some(name));
            assert_eq!(
                batched.frames_generated, sequential.frames_generated,
                "batched, decoding {name}"
            );
            assert_eq!(
                batched.samples.len(),
                sequential.samples.len(),
                "batched, decoding {name}"
            );
            let worst = batched
                .samples
                .iter()
                .zip(&sequential.samples)
                .map(|(x, y)| (x - y).abs())
                .fold(0.0, f32::max);
            assert!(
                worst <= 1e-4,
                "batched, decoding {name}, is {worst} from the sequential read"
            );
        }
    }
}

/// With `render.anchor` on, VoxCPM2 with no voice declares the chunk reference and every scheduler draws in order
/// until a chunk keeps the 1 s an anchor needs. The tiny model's chunks keep 160 samples, so none does: the read is
/// the plain read through every scheduler, and the anchored draws themselves are `tests/reference.rs` (the engine) and
/// `ggtts-fake`'s `tests/anchor.rs` (the pipeline).
#[test]
fn an_anchored_read_is_the_same_through_every_scheduler() {
    for version in VERSIONS {
        let draw = |scheduler: &str, batch_decode: &str, anchor: bool| {
            let mut engine = open(version, 12);
            assert_eq!(engine.capabilities().chunk_reference, version == Version::Two);
            let mut o = opts(&engine, scheduler, batch_decode);
            o.anchor = anchor;
            render(&mut engine, &o, None, None).0.unwrap()
        };
        let plain = draw("sequential", "auto", false);
        for (scheduler, batch_decode) in [
            ("sequential", "auto"),
            ("overlapped", "auto"),
            ("batched", "whole"),
            ("batched", "carried"),
        ] {
            let other = draw(scheduler, batch_decode, true);
            assert_eq!(other.samples.len(), plain.samples.len(), "{scheduler} {batch_decode}");
            let worst = other
                .samples
                .iter()
                .zip(&plain.samples)
                .map(|(x, y)| (x - y).abs())
                .fold(0.0, f32::max);
            assert!(
                worst <= 1e-4,
                "{version:?} {scheduler} {batch_decode} is {worst} from the plain read"
            );
        }
    }
}

/// A streamed batch hands out every chunk in order, and the pieces are the read; streamed by frame, a chunk comes
/// in a piece a patch.
#[test]
fn a_streamed_read_is_its_pieces_in_batches_and_by_frame() {
    for version in VERSIONS {
        let mut engine = open(version, 12);
        // Unlevelled, so the read is the pieces as they were handed out.
        let mut o = opts(&engine, "batched", "carried");
        o.level = false;
        let (read, pieces) = render(&mut engine, &o, None, Some(&mut |_| {}));
        let read = read.unwrap();
        let chunks: Vec<usize> = pieces.iter().map(|p| p.0).collect();
        assert_eq!(
            chunks,
            (0..story().len()).collect::<Vec<_>>(),
            "one piece a chunk, in order"
        );
        let joined: Vec<f32> = pieces.iter().flat_map(|p| p.2.iter().copied()).collect();
        assert_eq!(joined, read.samples);

        let mut engine = open(version, 12);
        let mut o = opts(&engine, "sequential", "auto");
        o.stream_unit = "frame_all".into();
        o.level = false;
        let (read, pieces) = render(&mut engine, &o, None, Some(&mut |_| {}));
        let read = read.unwrap();
        let patch = engine.unit_format().unwrap().frames_per_step as u64;
        assert!(
            pieces.len() as u64 >= read.frames_generated / patch,
            "{} pieces for {} patches",
            pieces.len(),
            read.frames_generated / patch
        );
        let joined: Vec<f32> = pieces.iter().flat_map(|p| p.2.iter().copied()).collect();
        assert_eq!(joined, read.samples);
    }
}

/// Cancelled before it starts, a batched render draws nothing. Cancelled as its first piece is handed out, it stops
/// and hands out no chunk past the batch that was being drawn.
#[test]
fn a_cancelled_batched_render_stops_and_delivers_nothing_later() {
    for version in VERSIONS {
        let mut engine = open(version, 12);
        let o = opts(&engine, "batched", "carried");
        let signal = CancelSignal::new();
        signal.cancel();
        let (read, pieces) = render(&mut engine, &o, Some(&signal), Some(&mut |_| {}));
        assert!(matches!(read, Err(RenderError::Stopped)), "{:?}", read.err());
        assert!(pieces.is_empty());

        let mut engine = open(version, 12);
        let signal = CancelSignal::new();
        let (read, pieces) = render(&mut engine, &o, Some(&signal), Some(&mut |_| signal.cancel()));
        assert!(matches!(read, Err(RenderError::Stopped)), "{:?}", read.err());
        assert_eq!(
            pieces.iter().map(|p| p.0).collect::<Vec<_>>(),
            [0],
            "nothing after the cancel"
        );

        // The engine is whole afterwards: the next read is the plain one.
        let again = render(&mut engine, &o, None, None).0.unwrap();
        assert_eq!(again.samples.len(), read_len(version));
    }
}

fn read_len(version: Version) -> usize {
    read(version, "sequential", "auto").samples.len()
}
