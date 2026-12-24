//! `render.stream_unit` `frame` (#626) on a test engine that splits and decodes frames as they arrive: the plan's
//! first chunk reaches the output while its frames are still being generated, it is drawn once whatever the judge
//! says and is not trimmed, later chunks are judged, redrawn and trimmed as by chunk, and the streamed pieces are the
//! read. An engine that does not stream by frame, and a stream that carries evidence, are refused before anything is
//! drawn.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use ggtts_core::audio::{Judgement, Verdict};
use ggtts_core::cancel::{CancelOutcome, CancelSignal};
use ggtts_core::capabilities::Capabilities;
use ggtts_core::engine::{
    ChunkDecoder, ChunkGenerator, ChunkRequest, Codes, Engine, EngineError, EngineInfo, FrameStream, Generated, Pcm,
    Split, Stop, Units, UnitsRef,
};
use ggtts_core::hooks::Hooks;
use ggtts_core::pipeline::{render_plan, Judge, Observers, Output, RenderError, RenderOptions, StorySeeds, StreamMode};
use ggtts_core::profile::Profile;
use ggtts_core::text::PlannedChunk;
use ggtts_core::trace::{Events, NullEvents};
use ggtts_fake::FakeEngine;

/// Samples a frame decodes to.
const PER_FRAME: usize = 4;
/// Frames the test frame decoder takes before it hands out their samples.
const BLOCK: usize = 3;

/// What happened, in order: each frame generated and each piece handed to the output.
#[derive(Debug, Clone, PartialEq)]
enum Seen {
    Frame,
    Piece(usize),
}

type Log = Rc<RefCell<Vec<Seen>>>;

/// Frames from a seed: `12 + seed % 5` of them, two codebooks, each frame's samples loud enough to be speech.
fn frames_of(seed: u64) -> Vec<u16> {
    let n = 12 + (seed % 5) as usize;
    (0..n).flat_map(|f| [f as u16 + 1, (seed % 7) as u16]).collect()
}

fn samples_of(frame: &[u16]) -> Vec<f32> {
    vec![0.05 * f32::from(frame[0]) / 16.0 + 0.1; PER_FRAME]
}

struct Generator(Log);
struct Decoder;

impl ChunkGenerator for Generator {
    fn family(&self) -> &str {
        "framer"
    }
    fn generate(&mut self, req: &ChunkRequest<'_>) -> Result<Generated, EngineError> {
        Ok(Generated {
            units: Units::Codes(Codes {
                codebooks: 2,
                frames: frames_of(req.seed),
            }),
            stop: Stop::Eos,
        })
    }
    fn generate_framed(
        &mut self,
        req: &ChunkRequest<'_>,
        _events: &mut dyn Events,
        _hooks: &mut Hooks,
        _cancel: Option<&CancelSignal>,
        on_frame: &mut dyn FnMut(UnitsRef<'_>),
    ) -> Result<CancelOutcome<Generated>, EngineError> {
        let g = self.generate(req)?;
        for frame in g.expect_codes().frames.chunks(2) {
            self.0.borrow_mut().push(Seen::Frame);
            on_frame(UnitsRef::code_frame(frame));
        }
        Ok(CancelOutcome::Completed(g))
    }
}

impl ChunkDecoder for Decoder {
    fn decode(&mut self, req: &ggtts_core::engine::DecodeRequest<'_>) -> Result<Pcm, EngineError> {
        let codes = req.units;
        let codes = codes.codes_for("this decoder")?;
        Ok(Pcm {
            samples: codes.frames.chunks(2).flat_map(samples_of).collect(),
            sample_rate: 400,
        })
    }
    fn contract(&mut self) -> ggtts_core::engine::DecodeContract {
        ggtts_core::engine::DecodeContract::each_frame(400)
    }
    fn has_native_frame_stream(&self) -> bool {
        true
    }
    fn native_frame_stream(&mut self, _seed: u64) -> Option<Result<Box<dyn FrameStream + '_>, EngineError>> {
        Some(Ok(Box::new(Blocks(Vec::new()))))
    }
}

/// Hands out every [`BLOCK`] frames' samples, as the batch decode gives them.
struct Blocks(Vec<f32>);

impl FrameStream for Blocks {
    fn sample_rate(&self) -> u32 {
        400
    }
    fn push(&mut self, frame: UnitsRef<'_>) -> Result<Vec<f32>, EngineError> {
        let frame = frame.codes_for("this frame decoder")?;
        self.0.extend(samples_of(frame));
        Ok(if self.0.len() >= BLOCK * PER_FRAME {
            std::mem::take(&mut self.0)
        } else {
            Vec::new()
        })
    }
    fn finish(&mut self) -> Result<Vec<f32>, EngineError> {
        Ok(std::mem::take(&mut self.0))
    }
}

/// The test engine: the fake engine's profile and info, its own halves, and capabilities that stream by frame.
struct Framer {
    fake: FakeEngine,
    generator: Generator,
    decoder: Decoder,
}

impl Framer {
    fn new(log: &Log) -> Self {
        Self {
            fake: FakeEngine::new(HashMap::new(), HashMap::new()),
            generator: Generator(log.clone()),
            decoder: Decoder,
        }
    }
}

impl Engine for Framer {
    fn info(&self) -> &EngineInfo {
        self.fake.info()
    }
    fn profile(&self) -> &Profile {
        self.fake.profile()
    }
    fn capabilities(&self) -> Capabilities {
        Capabilities {
            stream_units: vec!["chunk", "frame", "frame_all"],
            ..self.fake.capabilities()
        }
    }
    fn generate(&mut self, req: &ChunkRequest<'_>) -> Result<Generated, EngineError> {
        self.generator.generate(req)
    }
    fn decode(&mut self, req: &ggtts_core::engine::DecodeRequest<'_>) -> Result<Pcm, EngineError> {
        self.decoder.decode(req)
    }
    fn split(&mut self) -> Option<Split<'_>> {
        Some(Split {
            generator: &mut self.generator,
            decoder: &mut self.decoder,
        })
    }
}

/// Rejects every draw, so a chunk that can be redrawn is redrawn to its limit.
struct RejectAll;

impl Judge for RejectAll {
    fn judge(&mut self, _profile: &Profile, _samples: &[f32], _rate: u32, _text: &str) -> Judgement {
        Judgement {
            verdict: Some(Verdict::Runaway),
            s_per_char: 9.0,
        }
    }
}

fn plan() -> Vec<PlannedChunk> {
    ["一二三。", "四五六。", "七八九。"]
        .iter()
        .enumerate()
        .map(|(i, t)| PlannedChunk {
            para: 0,
            text: (*t).to_string(),
            punct: "。".into(),
            last_in_para: i == 2,
        })
        .collect()
}

fn opts(profile: &Profile, unit: &str) -> RenderOptions {
    RenderOptions {
        redraw: 2,
        level: false,
        stream_unit: unit.into(),
        ..RenderOptions::for_profile(profile)
    }
}

/// AC2 and the judge rule (C6): with `frame`, the first chunk's samples reach the sink before its last frame is
/// generated, in more than one piece; it is drawn once though the judge rejects it, and kept untrimmed. The later
/// chunks are redrawn to the limit, as by chunk. The raw pieces, concatenated, are the read.
#[test]
fn the_first_chunk_streams_by_frame_and_is_drawn_once() {
    let log: Log = Rc::new(RefCell::new(Vec::new()));
    let mut engine = Framer::new(&log);
    let profile = *engine.profile();
    let chunks = plan();
    let seeds = StorySeeds {
        story_id: "frames",
        salt: "",
    };
    let o = opts(&profile, "frame");
    let mut streamed: Vec<(usize, usize, Vec<f32>)> = Vec::new();
    let mut sink = |p: ggtts_core::pipeline::StreamPiece<'_>| {
        log.borrow_mut().push(Seen::Piece(p.chunk));
        streamed.push((p.chunk, p.start, p.samples.to_vec()));
        Ok(())
    };
    let (mut events, mut hooks) = (NullEvents, Hooks::new());
    let obs = &mut Observers::new(&mut events, &mut hooks);
    let output = Output::Stream {
        sink: &mut sink,
        level: StreamMode::Raw,
    };
    let read = render_plan(&mut engine, &chunks, &seeds, &mut RejectAll, &o, obs, output).unwrap();

    // The first chunk's pieces came while its frames were being generated, not after the last one.
    let log = log.borrow().clone();
    let first_piece = log.iter().position(|s| *s == Seen::Piece(0)).unwrap();
    let frames_0 = frames_of(read.chunks[0].seed).len() / 2;
    let frames_before = log[..first_piece].iter().filter(|s| **s == Seen::Frame).count();
    assert_eq!(
        frames_before, BLOCK,
        "the first piece follows the first block of frames: {log:?}"
    );
    assert!(
        frames_before < frames_0,
        "the first piece came before the chunk's last frame"
    );
    assert!(
        streamed.iter().filter(|p| p.0 == 0).count() > 1,
        "the first chunk came in pieces"
    );

    // Drawn once and untrimmed; the later chunks redrawn to the limit.
    assert_eq!(
        read.chunks[0].redraws, 0,
        "a chunk heard as it is generated is never redrawn"
    );
    let c0 = &read.chunks[0];
    assert_eq!(
        c0.span.1 - c0.span.0,
        c0.decoded_samples,
        "the first chunk is not trimmed"
    );
    for c in &read.chunks[1..] {
        assert_eq!(c.redraws, o.redraw, "chunk {} is judged and redrawn as by chunk", c.i);
    }

    // The pieces are the read, each at its place.
    let mut joined = Vec::new();
    for (_, start, s) in &streamed {
        assert_eq!(*start, joined.len(), "a piece starts where the last ended");
        joined.extend_from_slice(s);
    }
    assert_eq!(joined, read.samples, "the raw pieces are the read");
}

/// With `chunk` the same engine and plan stream each kept chunk whole: the first chunk is one piece, after its last
/// frame, and it is redrawn like the others.
#[test]
fn by_chunk_the_first_chunk_is_judged_and_streamed_whole() {
    let log: Log = Rc::new(RefCell::new(Vec::new()));
    let mut engine = Framer::new(&log);
    let profile = *engine.profile();
    let seeds = StorySeeds {
        story_id: "frames",
        salt: "",
    };
    let mut pieces = Vec::new();
    let mut sink = |p: ggtts_core::pipeline::StreamPiece<'_>| {
        pieces.push(p.chunk);
        Ok(())
    };
    let (mut events, mut hooks) = (NullEvents, Hooks::new());
    let obs = &mut Observers::new(&mut events, &mut hooks);
    let output = Output::Stream {
        sink: &mut sink,
        level: StreamMode::Raw,
    };
    let o = opts(&profile, "chunk");
    let read = render_plan(&mut engine, &plan(), &seeds, &mut RejectAll, &o, obs, output).unwrap();
    assert_eq!(pieces, vec![0, 1, 2]);
    assert_eq!(read.chunks[0].redraws, o.redraw);
    assert!(log.borrow().is_empty(), "nothing was generated frame by frame");
}

/// AC3: an engine that does not stream by frame (the fake engine) refuses `frame` under its key before anything is
/// drawn, in its capabilities' words.
#[test]
fn an_engine_without_frame_streaming_refuses_it_before_any_draw() {
    let mut fake = FakeEngine::new(HashMap::new(), HashMap::new());
    let profile = *fake.profile();
    let seeds = StorySeeds {
        story_id: "frames",
        salt: "",
    };
    let (mut events, mut hooks) = (NullEvents, Hooks::new());
    let obs = &mut Observers::new(&mut events, &mut hooks);
    let mut drawn = 0;
    let mut sink = |_: ggtts_core::pipeline::StreamPiece<'_>| {
        drawn += 1;
        Ok(())
    };
    let output = Output::Stream {
        sink: &mut sink,
        level: StreamMode::Raw,
    };
    let e = render_plan(
        &mut fake,
        &plan(),
        &seeds,
        &mut RejectAll,
        &opts(&profile, "frame"),
        obs,
        output,
    )
    .unwrap_err();
    match e {
        RenderError::Refused(r) => {
            assert_eq!(r.key, "render.stream_unit");
            assert_eq!(r, fake.capabilities().refusal("render.stream_unit", Some("frame")));
        }
        other => panic!("{other}"),
    }
    assert_eq!(drawn, 0, "nothing was drawn");
}

/// A stream that carries evidence names each piece's kept draw and why it stopped, which a piece streamed by frame
/// precedes: refused under `render.stream_unit` before anything is drawn.
#[test]
fn a_stream_that_carries_evidence_refuses_frame() {
    let log: Log = Rc::new(RefCell::new(Vec::new()));
    let mut engine = Framer::new(&log);
    let profile = *engine.profile();
    let seeds = StorySeeds {
        story_id: "frames",
        salt: "",
    };
    let (mut events, mut hooks) = (NullEvents, Hooks::new());
    let obs = &mut Observers::new(&mut events, &mut hooks);
    let mut sink = |_: ggtts_core::pipeline::StreamEvidencePiece<'_>| Ok(());
    let output = Output::StreamEvidence {
        sink: &mut sink,
        level: StreamMode::Raw,
    };
    let e = render_plan(
        &mut engine,
        &plan(),
        &seeds,
        &mut RejectAll,
        &opts(&profile, "frame"),
        obs,
        output,
    )
    .unwrap_err();
    match e {
        RenderError::Refused(r) => assert_eq!(r.key, "render.stream_unit"),
        other => panic!("{other}"),
    }
    assert!(log.borrow().is_empty(), "nothing was generated");
}

#[test]
fn boundary_events_keep_frame_pcm_before_completion_and_in_order() {
    use ggtts_core::pipeline::BoundaryStreamEvent;
    let log: Log = Rc::new(RefCell::new(Vec::new()));
    let mut engine = Framer::new(&log);
    let profile = *engine.profile();
    let chunks = plan();
    let seeds = StorySeeds {
        story_id: "frames",
        salt: "",
    };
    let mut events_seen = Vec::new();
    let mut samples = Vec::new();
    let mut sink = |event: BoundaryStreamEvent<'_>| {
        match event {
            BoundaryStreamEvent::Pcm {
                chunk,
                text,
                start,
                samples: pcm,
                provisional,
                ..
            } => {
                assert_eq!(start, samples.len());
                assert_eq!(text, chunks[chunk].text);
                samples.extend_from_slice(pcm);
                events_seen.push((chunk, false, provisional, false));
            }
            BoundaryStreamEvent::ChunkComplete {
                chunk,
                sentence_end,
                paragraph_end,
                end_of_input,
                ..
            } => {
                assert!(sentence_end);
                assert_eq!(paragraph_end, chunk == 2);
                events_seen.push((chunk, true, false, end_of_input));
            }
        }
        Ok(())
    };
    let (mut events, mut hooks) = (NullEvents, Hooks::new());
    let mut obs = Observers::new(&mut events, &mut hooks);
    let read = render_plan(
        &mut engine,
        &chunks,
        &seeds,
        &mut RejectAll,
        &opts(&profile, "frame"),
        &mut obs,
        Output::StreamBoundaries { sink: &mut sink },
    )
    .unwrap();
    assert_eq!(samples, read.samples);
    let first_complete = events_seen.iter().position(|e| e.0 == 0 && e.1).unwrap();
    assert!(events_seen[..first_complete].iter().filter(|e| e.0 == 0 && e.2).count() > 1);
    assert!(events_seen[first_complete + 1..].iter().all(|e| e.0 != 0));
    assert_eq!(events_seen.iter().filter(|e| e.1).count(), 3);
    assert!(events_seen.last().unwrap().3);
}

#[test]
fn cancelled_frame_event_never_emits_a_later_piece_or_completion() {
    use ggtts_core::pipeline::BoundaryStreamEvent;
    let log: Log = Rc::new(RefCell::new(Vec::new()));
    let mut engine = Framer::new(&log);
    let profile = *engine.profile();
    let chunks = plan();
    let signal = CancelSignal::new();
    let seeds = StorySeeds {
        story_id: "frames",
        salt: "",
    };
    let mut received = 0;
    let mut sink = |event: BoundaryStreamEvent<'_>| {
        assert!(matches!(event, BoundaryStreamEvent::Pcm { provisional: true, .. }));
        received += 1;
        signal.cancel();
        Ok(())
    };
    let (mut events, mut hooks) = (NullEvents, Hooks::new());
    let mut obs = Observers::new(&mut events, &mut hooks).with_cancel(&signal);
    let result = render_plan(
        &mut engine,
        &chunks,
        &seeds,
        &mut RejectAll,
        &opts(&profile, "frame"),
        &mut obs,
        Output::StreamBoundaries { sink: &mut sink },
    );
    assert!(matches!(result, Err(RenderError::Stopped)));
    assert_eq!(received, 1);
}

/// Every chunk is delivered during its draw, and gap offsets remain contiguous.
#[test]
fn every_chunk_streams_provisionally_without_redraw_or_duplicate_samples() {
    let log: Log = Rc::new(RefCell::new(Vec::new()));
    let mut engine = Framer::new(&log);
    let profile = *engine.profile();
    let chunks = plan();
    let seeds = StorySeeds {
        story_id: "all-frames",
        salt: "",
    };
    let o = opts(&profile, "frame_all");
    let mut pieces = Vec::new();
    let mut sink = |p: ggtts_core::pipeline::StreamPiece<'_>| {
        log.borrow_mut().push(Seen::Piece(p.chunk));
        pieces.push((p.chunk, p.start, p.samples.to_vec()));
        Ok(())
    };
    let (mut events, mut hooks) = (NullEvents, Hooks::new());
    let obs = &mut Observers::new(&mut events, &mut hooks);
    let read = render_plan(
        &mut engine,
        &chunks,
        &seeds,
        &mut RejectAll,
        &o,
        obs,
        Output::Stream {
            sink: &mut sink,
            level: StreamMode::Raw,
        },
    )
    .unwrap();
    for c in &read.chunks {
        assert_eq!(c.redraws, 0);
        assert_eq!(c.span.1 - c.span.0, c.decoded_samples);
        assert!(pieces.iter().filter(|p| p.0 == c.i).count() > 1);
    }
    let observed = log.borrow();
    for i in 0..3 {
        assert!(
            observed.windows(2).any(|pair| pair == [Seen::Piece(i), Seen::Frame]),
            "chunk {i} must deliver a piece before its final generated frame"
        );
    }
    let mut joined = Vec::new();
    for (_, start, samples) in &pieces {
        assert_eq!(*start, joined.len());
        joined.extend_from_slice(samples);
    }
    assert_eq!(joined, read.samples);
}

#[test]
fn all_frame_boundary_events_keep_every_chunk_ordered_and_provisional() {
    use ggtts_core::pipeline::BoundaryStreamEvent;
    let log: Log = Rc::new(RefCell::new(Vec::new()));
    let mut engine = Framer::new(&log);
    let profile = *engine.profile();
    let chunks = plan();
    let seeds = StorySeeds {
        story_id: "frames",
        salt: "",
    };
    let mut events_seen = Vec::new();
    let mut samples = Vec::new();
    let mut sink = |event: BoundaryStreamEvent<'_>| {
        match event {
            BoundaryStreamEvent::Pcm {
                chunk,
                text,
                start,
                samples: pcm,
                provisional,
                ..
            } => {
                assert_eq!(start, samples.len());
                assert_eq!(text, chunks[chunk].text);
                samples.extend_from_slice(pcm);
                events_seen.push((chunk, false, provisional, false));
            }
            BoundaryStreamEvent::ChunkComplete {
                chunk,
                sentence_end,
                paragraph_end,
                end_of_input,
                ..
            } => {
                assert!(sentence_end);
                assert_eq!(paragraph_end, chunk == 2);
                events_seen.push((chunk, true, false, end_of_input));
            }
        }
        Ok(())
    };
    let (mut events, mut hooks) = (NullEvents, Hooks::new());
    let mut obs = Observers::new(&mut events, &mut hooks);
    let read = render_plan(
        &mut engine,
        &chunks,
        &seeds,
        &mut RejectAll,
        &opts(&profile, "frame_all"),
        &mut obs,
        Output::StreamBoundaries { sink: &mut sink },
    )
    .unwrap();
    assert_eq!(samples, read.samples);
    let first_complete = events_seen.iter().position(|e| e.0 == 0 && e.1).unwrap();
    assert!(events_seen[..first_complete].iter().filter(|e| e.0 == 0 && e.2).count() > 1);
    assert!(events_seen[first_complete + 1..].iter().all(|e| e.0 != 0));
    for chunk in 0..3 {
        let end = events_seen.iter().position(|e| e.0 == chunk && e.1).unwrap();
        assert!(events_seen[..end].iter().filter(|e| e.0 == chunk && e.2).count() > 1);
        assert!(events_seen[end + 1..].iter().all(|e| e.0 != chunk));
    }
    assert_eq!(events_seen.iter().filter(|e| e.1).count(), 3);
    assert!(events_seen.last().unwrap().3);
}

#[test]
fn stopping_on_a_later_frame_never_commits_that_chunk() {
    use ggtts_core::pipeline::BoundaryStreamEvent;
    let log: Log = Rc::new(RefCell::new(Vec::new()));
    let mut engine = Framer::new(&log);
    let profile = *engine.profile();
    let signal = CancelSignal::new();
    let seeds = StorySeeds {
        story_id: "all-frames",
        salt: "",
    };
    let mut complete = Vec::new();
    let mut saw_later = false;
    let mut sink = |event: BoundaryStreamEvent<'_>| {
        match event {
            BoundaryStreamEvent::Pcm {
                chunk: 1,
                provisional: true,
                ..
            } => {
                saw_later = true;
                signal.cancel();
            }
            BoundaryStreamEvent::ChunkComplete { chunk, .. } => complete.push(chunk),
            _ => {}
        }
        Ok(())
    };
    let (mut events, mut hooks) = (NullEvents, Hooks::new());
    let mut obs = Observers::new(&mut events, &mut hooks).with_cancel(&signal);
    let result = render_plan(
        &mut engine,
        &plan(),
        &seeds,
        &mut RejectAll,
        &opts(&profile, "frame_all"),
        &mut obs,
        Output::StreamBoundaries { sink: &mut sink },
    );
    assert!(matches!(result, Err(RenderError::Stopped)));
    assert!(saw_later);
    assert_eq!(complete, vec![0]);
}

#[test]
fn later_frame_sink_failure_never_commits_that_chunk() {
    use ggtts_core::pipeline::BoundaryStreamEvent;
    let log: Log = Rc::new(RefCell::new(Vec::new()));
    let mut engine = Framer::new(&log);
    let profile = *engine.profile();
    let seeds = StorySeeds {
        story_id: "all-frames",
        salt: "",
    };
    let mut complete = Vec::new();
    let mut sink = |event: BoundaryStreamEvent<'_>| {
        match event {
            BoundaryStreamEvent::Pcm {
                chunk: 1,
                provisional: true,
                ..
            } => return Err("planted sink failure".into()),
            BoundaryStreamEvent::ChunkComplete { chunk, .. } => complete.push(chunk),
            _ => {}
        }
        Ok(())
    };
    let (mut events, mut hooks) = (NullEvents, Hooks::new());
    let mut obs = Observers::new(&mut events, &mut hooks);
    let result = render_plan(
        &mut engine,
        &plan(),
        &seeds,
        &mut RejectAll,
        &opts(&profile, "frame_all"),
        &mut obs,
        Output::StreamBoundaries { sink: &mut sink },
    );
    assert!(result.is_err());
    assert_eq!(complete, vec![0]);
}

#[test]
fn all_frame_requires_raw_output_before_any_frame() {
    let log: Log = Rc::new(RefCell::new(Vec::new()));
    let mut engine = Framer::new(&log);
    let profile = *engine.profile();
    let seeds = StorySeeds {
        story_id: "all-frames",
        salt: "",
    };
    let (mut events, mut hooks) = (NullEvents, Hooks::new());
    let mut obs = Observers::new(&mut events, &mut hooks);
    let result = render_plan(
        &mut engine,
        &plan(),
        &seeds,
        &mut RejectAll,
        &opts(&profile, "frame_all"),
        &mut obs,
        Output::Whole,
    );
    assert!(matches!(result, Err(RenderError::Refused(_))));
    assert!(log.borrow().is_empty());
}

#[test]
fn engines_without_all_frame_capability_refuse_it_before_drawing() {
    let mut engine = FakeEngine::new(HashMap::new(), HashMap::new());
    let profile = *engine.profile();
    let seeds = StorySeeds {
        story_id: "all-frames",
        salt: "",
    };
    let (mut events, mut hooks) = (NullEvents, Hooks::new());
    let mut obs = Observers::new(&mut events, &mut hooks);
    let mut count = 0;
    let mut sink = |_: ggtts_core::pipeline::StreamPiece<'_>| {
        count += 1;
        Ok(())
    };
    let result = render_plan(
        &mut engine,
        &plan(),
        &seeds,
        &mut RejectAll,
        &opts(&profile, "frame_all"),
        &mut obs,
        Output::Stream {
            sink: &mut sink,
            level: StreamMode::Raw,
        },
    );
    assert!(matches!(result, Err(RenderError::Refused(_))));
    assert_eq!(count, 0);
}

#[test]
fn all_frame_rejects_scheduler_that_draws_twice_before_keep() {
    use ggtts_core::pipeline::{render_plan_with, Keep, Scheduler, Work};
    struct BadScheduler;
    impl Scheduler for BadScheduler {
        fn name(&self) -> &'static str {
            "sequential"
        }
        fn run<'o>(&mut self, work: &mut Work<'_, 'o>, _keep: &mut Keep<'_, 'o>) -> Result<(), RenderError> {
            let _first = work.render_chunk(0)?;
            let _second = work.render_chunk(0)?;
            Ok(())
        }
    }
    let log: Log = Rc::new(RefCell::new(Vec::new()));
    let mut engine = Framer::new(&log);
    let profile = *engine.profile();
    let seeds = StorySeeds {
        story_id: "all-frames",
        salt: "",
    };
    let (mut events, mut hooks) = (NullEvents, Hooks::new());
    let mut obs = Observers::new(&mut events, &mut hooks);
    let mut sink = |_: ggtts_core::pipeline::StreamPiece<'_>| Ok(());
    let result = render_plan_with(
        &mut BadScheduler,
        &mut engine,
        &plan(),
        &seeds,
        &mut RejectAll,
        &opts(&profile, "frame_all"),
        &mut obs,
        Output::Stream {
            sink: &mut sink,
            level: StreamMode::Raw,
        },
    );
    assert!(result.is_err());
}

#[test]
fn all_frame_is_advertised_only_by_qwen_and_has_unmeasured_identity() {
    let caps = Capabilities::of("qwen3-tts").unwrap();
    assert!(caps.stream_units.contains(&"frame_all"));
    assert!(!Capabilities::of("kitten-tts-2")
        .unwrap()
        .stream_units
        .contains(&"frame_all"));
    assert_eq!(
        ggtts_core::variants::stream_unit("frame_all").unwrap().identity,
        ggtts_core::variants::Identity::Unmeasured
    );
}

#[test]
fn all_frame_rejects_a_changed_later_callback_rate_before_delivery() {
    use std::cell::Cell;
    struct ChangingDecoder(Cell<usize>);
    struct Rated {
        inner: Blocks,
        rate: u32,
    }
    impl FrameStream for Rated {
        fn sample_rate(&self) -> u32 {
            self.rate
        }
        fn push(&mut self, frame: UnitsRef<'_>) -> Result<Vec<f32>, EngineError> {
            self.inner.push(frame)
        }
        fn finish(&mut self) -> Result<Vec<f32>, EngineError> {
            self.inner.finish()
        }
    }
    impl ChunkDecoder for ChangingDecoder {
        fn decode(&mut self, req: &ggtts_core::engine::DecodeRequest<'_>) -> Result<Pcm, EngineError> {
            Decoder.decode(req)
        }
        fn contract(&mut self) -> ggtts_core::engine::DecodeContract {
            ggtts_core::engine::DecodeContract::each_frame(400)
        }
        fn has_native_frame_stream(&self) -> bool {
            true
        }
        fn native_frame_stream(&mut self, _seed: u64) -> Option<Result<Box<dyn FrameStream + '_>, EngineError>> {
            let n = self.0.get();
            self.0.set(n + 1);
            Some(Ok(Box::new(Rated {
                inner: Blocks(Vec::new()),
                rate: if n == 0 { 400 } else { 401 },
            })))
        }
    }
    struct ChangingEngine {
        fake: FakeEngine,
        generator: Generator,
        decoder: ChangingDecoder,
    }
    impl Engine for ChangingEngine {
        fn info(&self) -> &EngineInfo {
            self.fake.info()
        }
        fn profile(&self) -> &Profile {
            self.fake.profile()
        }
        fn capabilities(&self) -> Capabilities {
            Capabilities {
                stream_units: vec!["chunk", "frame", "frame_all"],
                ..self.fake.capabilities()
            }
        }
        fn generate(&mut self, req: &ChunkRequest<'_>) -> Result<Generated, EngineError> {
            self.generator.generate(req)
        }
        fn decode(&mut self, req: &ggtts_core::engine::DecodeRequest<'_>) -> Result<Pcm, EngineError> {
            self.decoder.decode(req)
        }
        fn split(&mut self) -> Option<Split<'_>> {
            Some(Split {
                generator: &mut self.generator,
                decoder: &mut self.decoder,
            })
        }
    }
    use ggtts_core::pipeline::BoundaryStreamEvent;
    let log: Log = Rc::new(RefCell::new(Vec::new()));
    let mut engine = ChangingEngine {
        fake: FakeEngine::new(HashMap::new(), HashMap::new()),
        generator: Generator(log),
        decoder: ChangingDecoder(Cell::new(0)),
    };
    let profile = *engine.profile();
    let seeds = StorySeeds {
        story_id: "all-frames",
        salt: "",
    };
    let mut complete = Vec::new();
    let mut bad_pcm = false;
    let mut sink = |event: BoundaryStreamEvent<'_>| {
        match event {
            BoundaryStreamEvent::Pcm {
                chunk: 1,
                provisional: true,
                ..
            } => bad_pcm = true,
            BoundaryStreamEvent::ChunkComplete { chunk, .. } => complete.push(chunk),
            _ => {}
        }
        Ok(())
    };
    let (mut events, mut hooks) = (NullEvents, Hooks::new());
    let mut obs = Observers::new(&mut events, &mut hooks);
    let result = render_plan(
        &mut engine,
        &plan(),
        &seeds,
        &mut RejectAll,
        &opts(&profile, "frame_all"),
        &mut obs,
        Output::StreamBoundaries { sink: &mut sink },
    );
    assert!(result.is_err());
    assert!(!bad_pcm);
    assert_eq!(complete, vec![0]);
}

#[test]
fn empty_first_frame_still_establishes_the_rate_before_later_delivery() {
    use std::cell::Cell;
    struct ChangingDecoder(Cell<usize>);
    struct Rated {
        inner: Blocks,
        rate: u32,
        empty: bool,
    }
    impl FrameStream for Rated {
        fn sample_rate(&self) -> u32 {
            self.rate
        }
        fn push(&mut self, frame: UnitsRef<'_>) -> Result<Vec<f32>, EngineError> {
            if self.empty {
                Ok(Vec::new())
            } else {
                self.inner.push(frame)
            }
        }
        fn finish(&mut self) -> Result<Vec<f32>, EngineError> {
            if self.empty {
                Ok(Vec::new())
            } else {
                self.inner.finish()
            }
        }
    }
    impl ChunkDecoder for ChangingDecoder {
        fn decode(&mut self, req: &ggtts_core::engine::DecodeRequest<'_>) -> Result<Pcm, EngineError> {
            Decoder.decode(req)
        }
        fn contract(&mut self) -> ggtts_core::engine::DecodeContract {
            ggtts_core::engine::DecodeContract::each_frame(400)
        }
        fn has_native_frame_stream(&self) -> bool {
            true
        }
        fn native_frame_stream(&mut self, _seed: u64) -> Option<Result<Box<dyn FrameStream + '_>, EngineError>> {
            let n = self.0.get();
            self.0.set(n + 1);
            Some(Ok(Box::new(Rated {
                inner: Blocks(Vec::new()),
                empty: n == 0,
                rate: if n == 0 { 400 } else { 401 },
            })))
        }
    }
    struct ChangingEngine {
        fake: FakeEngine,
        generator: Generator,
        decoder: ChangingDecoder,
    }
    impl Engine for ChangingEngine {
        fn info(&self) -> &EngineInfo {
            self.fake.info()
        }
        fn profile(&self) -> &Profile {
            self.fake.profile()
        }
        fn capabilities(&self) -> Capabilities {
            Capabilities {
                stream_units: vec!["chunk", "frame", "frame_all"],
                ..self.fake.capabilities()
            }
        }
        fn generate(&mut self, req: &ChunkRequest<'_>) -> Result<Generated, EngineError> {
            self.generator.generate(req)
        }
        fn decode(&mut self, req: &ggtts_core::engine::DecodeRequest<'_>) -> Result<Pcm, EngineError> {
            self.decoder.decode(req)
        }
        fn split(&mut self) -> Option<Split<'_>> {
            Some(Split {
                generator: &mut self.generator,
                decoder: &mut self.decoder,
            })
        }
    }
    use ggtts_core::pipeline::BoundaryStreamEvent;
    let log: Log = Rc::new(RefCell::new(Vec::new()));
    let mut engine = ChangingEngine {
        fake: FakeEngine::new(HashMap::new(), HashMap::new()),
        generator: Generator(log),
        decoder: ChangingDecoder(Cell::new(0)),
    };
    let profile = *engine.profile();
    let seeds = StorySeeds {
        story_id: "all-frames",
        salt: "",
    };
    let mut complete = Vec::new();
    let mut bad_pcm = false;
    let mut sink = |event: BoundaryStreamEvent<'_>| {
        match event {
            BoundaryStreamEvent::Pcm {
                chunk: 1,
                provisional: true,
                ..
            } => bad_pcm = true,
            BoundaryStreamEvent::ChunkComplete { chunk, .. } => complete.push(chunk),
            _ => {}
        }
        Ok(())
    };
    let (mut events, mut hooks) = (NullEvents, Hooks::new());
    let mut obs = Observers::new(&mut events, &mut hooks);
    let result = render_plan(
        &mut engine,
        &plan(),
        &seeds,
        &mut RejectAll,
        &opts(&profile, "frame_all"),
        &mut obs,
        Output::StreamBoundaries { sink: &mut sink },
    );
    assert!(result.is_err());
    assert!(!bad_pcm);
    assert_eq!(complete, vec![0]);
}

#[test]
fn all_frame_rejects_scheduler_that_skips_the_plan() {
    use ggtts_core::pipeline::{render_plan_with, Keep, Scheduler, Work};
    struct SkipsPlan;
    impl Scheduler for SkipsPlan {
        fn name(&self) -> &'static str {
            "sequential"
        }
        fn run<'o>(&mut self, _work: &mut Work<'_, 'o>, _keep: &mut Keep<'_, 'o>) -> Result<(), RenderError> {
            Ok(())
        }
    }
    let log: Log = Rc::new(RefCell::new(Vec::new()));
    let mut engine = Framer::new(&log);
    let profile = *engine.profile();
    let seeds = StorySeeds {
        story_id: "all-frames",
        salt: "",
    };
    let (mut events, mut hooks) = (NullEvents, Hooks::new());
    let mut obs = Observers::new(&mut events, &mut hooks);
    let mut sink = |_: ggtts_core::pipeline::StreamPiece<'_>| Ok(());
    let result = render_plan_with(
        &mut SkipsPlan,
        &mut engine,
        &plan(),
        &seeds,
        &mut RejectAll,
        &opts(&profile, "frame_all"),
        &mut obs,
        Output::Stream {
            sink: &mut sink,
            level: StreamMode::Raw,
        },
    );
    assert!(result.is_err());
}

/// Judges each text's first draw silent and every later draw clean, and logs each judgement in the render's order.
struct SilentFirst {
    calls: HashMap<String, u32>,
    log: Rc<RefCell<Vec<(String, usize)>>>,
}

impl Judge for SilentFirst {
    fn judge(&mut self, _profile: &Profile, _samples: &[f32], _rate: u32, text: &str) -> Judgement {
        let n = self.calls.entry(text.to_string()).or_default();
        *n += 1;
        self.log.borrow_mut().push(("judge".into(), *n as usize));
        Judgement {
            verdict: (*n == 1).then_some(Verdict::Silent),
            s_per_char: if *n == 1 { 0.01 } else { 0.3 },
        }
    }
}

/// #1399 AC2 and AC3, a live read on the VoxCPM profile: chunk 1's first draw is silent, so it is redrawn before any of
/// its samples reach the output and only the redraw plays; chunk 0 streams by frame, so it is drawn once and kept,
/// and its completion says its text was not spoken. Red without the change: the profile redrew nothing, and the
/// completion carried no such flag.
#[test]
fn a_live_read_redraws_a_silent_chunk_before_it_plays_and_names_a_streamed_one() {
    use ggtts_core::pipeline::BoundaryStreamEvent;
    let log: Log = Rc::new(RefCell::new(Vec::new()));
    let mut engine = Framer::new(&log);
    let chunks = plan();
    let seeds = StorySeeds {
        story_id: "frames",
        salt: "",
    };
    let order: Rc<RefCell<Vec<(String, usize)>>> = Rc::new(RefCell::new(Vec::new()));
    let mut judge = SilentFirst {
        calls: HashMap::new(),
        log: order.clone(),
    };
    let mut not_spoken = Vec::new();
    let sink_order = order.clone();
    let mut sink = |event: BoundaryStreamEvent<'_>| {
        match event {
            BoundaryStreamEvent::Pcm { chunk, .. } => sink_order.borrow_mut().push(("pcm".into(), chunk)),
            BoundaryStreamEvent::ChunkComplete {
                chunk,
                text,
                not_spoken: n,
                ..
            } => {
                if n {
                    not_spoken.push((chunk, text.to_string()));
                }
            }
        }
        Ok(())
    };
    let o = RenderOptions {
        level: false,
        stream_unit: "frame".into(),
        ..RenderOptions::for_profile(&ggtts_core::engines::VOXCPM_PROFILE)
    };
    let (mut events, mut hooks) = (NullEvents, Hooks::new());
    let mut obs = Observers::new(&mut events, &mut hooks);
    let read = render_plan(
        &mut engine,
        &chunks,
        &seeds,
        &mut judge,
        &o,
        &mut obs,
        Output::StreamBoundaries { sink: &mut sink },
    )
    .unwrap();

    // Chunk 0: streamed, drawn once, kept silent, and named.
    assert_eq!(
        (read.chunks[0].redraws, read.chunks[0].final_defect),
        (0, Some(Verdict::Silent))
    );
    assert_eq!(not_spoken, vec![(0, chunks[0].text.clone())]);
    // Chunk 1: its first draw was rejected and its redraw kept; no sample of it reached the output before the second
    // judgement, the one that passed the redraw.
    assert_eq!((read.chunks[1].redraws, read.chunks[1].final_defect), (1, None));
    let order = order.borrow().clone();
    let judged: Vec<usize> = order
        .iter()
        .enumerate()
        .filter(|(_, (what, _))| what == "judge")
        .map(|(at, _)| at)
        .collect();
    // Judgements in order: chunk 0 once, chunk 1 twice, chunk 2 twice.
    assert_eq!(judged.len(), 5, "{order:?}");
    let passed_1 = judged[2];
    let first_pcm_1 = order.iter().position(|e| *e == ("pcm".to_string(), 1)).unwrap();
    assert!(
        first_pcm_1 > passed_1,
        "chunk 1 played before its redraw was judged: {order:?}"
    );
}
