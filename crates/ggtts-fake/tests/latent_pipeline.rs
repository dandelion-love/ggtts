//! A story rendered in latent frames ([`ggtts_fake::latent`]) through every scheduler and through frame streaming:
//! the units between an engine's halves need not be codec tokens.
//!
//! * `sequential`, `overlapped`, `batched` decoding whole and `batched` decoding carried blocks give the same read,
//!   at the latent engine's own sample rate;
//! * `frame` and `frame_all` hand the output a chunk in pieces as its steps are generated, and the pieces are the read;
//! * a decoder handed the other kind of units, or latents of another dimension, refuses and names what it takes;
//! * the codes observer, which writes codec tokens, refuses a latent draw rather than mislabel it.

use ggtts_core::engine::{
    ChunkDecoder, ChunkRequest, Codes, DecodeContract, DecodeRequest, Engine, FrameStream, Latents, UnitKind, Units,
    UnitsRef,
};
use ggtts_core::hooks::Hooks;
use ggtts_core::pipeline::{
    plan_story, render_plan, DrawRecord, DurationJudge, Observers, Output, Read, RenderError, RenderOptions,
    StorySeeds, StreamMode,
};
use ggtts_core::trace::NullEvents;
use ggtts_fake::latent::{
    latents_of, samples_in_context, samples_of, LatentFake, BLOCK_FRAMES, DIM, FRAMES_PER_STEP, SAMPLES_PER_FRAME,
    SAMPLE_RATE,
};
use ggtts_fake::FakeEngine;

fn story() -> Vec<String> {
    vec![
        "今日天氣好好，我哋一齊去公園散步啦。".into(),
        "公園入面有好多人，有啲喺度跑步，有啲喺度打太極。".into(),
        "行咗一陣，我哋坐低飲杯茶，傾吓偈。".into(),
        "好。".into(),
    ]
}

fn opts(engine: &LatentFake, scheduler: &str) -> RenderOptions {
    let mut opts = RenderOptions::for_profile(engine.profile());
    opts.scheduler = scheduler.into();
    opts
}

fn render(engine: &mut LatentFake, opts: &RenderOptions) -> Result<Read, RenderError> {
    let chunks = plan_story(engine.profile(), &story()).unwrap();
    let seeds = StorySeeds {
        story_id: "latents",
        salt: "",
    };
    let (mut events, mut hooks) = (NullEvents, Hooks::new());
    let obs = &mut Observers::new(&mut events, &mut hooks);
    render_plan(engine, &chunks, &seeds, &mut DurationJudge, opts, obs, Output::Whole)
}

#[test]
fn the_engines_declare_their_units() {
    let latent = LatentFake::default().unit_format().unwrap();
    assert_eq!(
        (latent.kind, latent.width, latent.frames_per_step),
        (UnitKind::Latents, DIM, FRAMES_PER_STEP)
    );
    assert_eq!(latent.sample_rate, SAMPLE_RATE);
    assert_ne!(
        latent.sample_rate,
        ggtts_fake::SAMPLE_RATE,
        "not the codec engines' rate"
    );
    assert_eq!(
        (latent.step_audio_s * f64::from(latent.sample_rate)).round() as usize,
        usize::from(FRAMES_PER_STEP) * SAMPLES_PER_FRAME
    );
    let codes = FakeEngine::default().unit_format().unwrap();
    assert_eq!(
        (codes.kind, codes.width, codes.frames_per_step),
        (UnitKind::Codes, 16, 1)
    );
}

/// The same read through every scheduler: the latents cross a thread to the decoder, and cross it in blocks, and
/// come back the samples the sequential decode makes.
#[test]
fn a_story_in_latents_is_the_same_read_through_every_scheduler() {
    let mut plain = LatentFake::new(1);
    let o = opts(&plain, "sequential");
    let sequential = render(&mut plain, &o).unwrap();
    assert_eq!(sequential.sample_rate, SAMPLE_RATE);
    assert!(sequential.chunks.len() >= 4, "{} chunks", sequential.chunks.len());
    assert!(
        sequential.chunks.iter().all(|c| c.redraws == 0),
        "the duration judge keeps every first draw"
    );
    assert!(sequential.frames_generated > 0 && sequential.frames_generated % u64::from(FRAMES_PER_STEP) == 0);

    let mut over = LatentFake::new(1);
    let o = opts(&over, "overlapped");
    let overlapped = render(&mut over, &o).unwrap();
    assert_eq!(overlapped.samples, sequential.samples, "overlapped");
    assert_eq!(
        over.generator.calls, plain.generator.calls,
        "overlapped drew the same draws"
    );

    for (carried, name) in [(false, "whole"), (true, "carried")] {
        let mut batch = LatentFake::new(3);
        batch.decoder.carried = carried;
        let mut o = opts(&batch, "batched");
        o.batch_decode = name.into();
        let batched = render(&mut batch, &o).unwrap();
        assert_eq!(batched.sample_rate, SAMPLE_RATE);
        assert_eq!(batched.samples, sequential.samples, "batched, decoding {name}");
        assert_eq!(batched.batch_decode, Some(name));
        assert!(
            batch.generator.batches.iter().any(|&n| n > 1),
            "a batched pass drew more than one chunk: {:?}",
            batch.generator.batches
        );
        assert_eq!(
            batch.decoder.blocks > 0,
            carried,
            "carried blocks ran only when asked: {} blocks, {} whole decodes",
            batch.decoder.blocks,
            batch.decoder.decodes
        );
    }
}

/// A carried decode asked of a decoder without carried blocks is refused before anything is drawn.
#[test]
fn carried_blocks_are_refused_where_the_decoder_has_none() {
    let mut engine = LatentFake::new(3);
    let mut o = opts(&engine, "batched");
    o.batch_decode = "carried".into();
    match render(&mut engine, &o) {
        Err(RenderError::Refused(r)) => assert_eq!(r.key, "render.batch_decode"),
        other => panic!("not refused: {:?}", other.map(|r| r.samples.len())),
    }
    assert!(engine.generator.calls.is_empty(), "drew before refusing");
}

/// A streamed piece: its chunk, where it starts in the read, its samples.
type Piece = (usize, usize, Vec<f32>);

fn streamed(unit: &str) -> (Read, Vec<Piece>, LatentFake) {
    let mut engine = LatentFake::new(1);
    let chunks = plan_story(engine.profile(), &story()).unwrap();
    let seeds = StorySeeds {
        story_id: "latents",
        salt: "",
    };
    let mut o = opts(&engine, "sequential");
    o.stream_unit = unit.into();
    o.level = false;
    let mut pieces: Vec<Piece> = Vec::new();
    let mut sink = |p: ggtts_core::pipeline::StreamPiece<'_>| {
        pieces.push((p.chunk, p.start, p.samples.to_vec()));
        Ok(())
    };
    let (mut events, mut hooks) = (NullEvents, Hooks::new());
    let obs = &mut Observers::new(&mut events, &mut hooks);
    let output = Output::Stream {
        sink: &mut sink,
        level: StreamMode::Raw,
    };
    let read = render_plan(&mut engine, &chunks, &seeds, &mut DurationJudge, &o, obs, output).unwrap();
    (read, pieces, engine)
}

/// Frame streaming: a step's latent frames reach the decoder as the step is generated, the chunk reaches the output
/// in pieces of one step each, and the pieces are the read.
#[test]
fn latent_steps_stream_to_the_output_as_they_are_generated() {
    for unit in ["frame", "frame_all"] {
        let (read, pieces, engine) = streamed(unit);
        assert_eq!(read.sample_rate, SAMPLE_RATE, "{unit}");
        let first: Vec<_> = pieces.iter().filter(|p| p.0 == 0).collect();
        assert!(
            first.len() > 1,
            "{unit}: the first chunk came in {} piece(s)",
            first.len()
        );
        assert_eq!(
            first[0].2.len(),
            usize::from(FRAMES_PER_STEP) * SAMPLES_PER_FRAME,
            "{unit}: a piece is one step's samples"
        );
        let mut joined = Vec::new();
        for (_, start, s) in &pieces {
            assert_eq!(*start, joined.len(), "{unit}: a piece starts where the last ended");
            joined.extend_from_slice(s);
        }
        assert_eq!(joined, read.samples, "{unit}: the raw pieces are the read");
        // The first chunk is heard as generated: untrimmed, and the whole decode of its latents.
        let c0 = &read.chunks[0];
        assert_eq!(c0.span.1 - c0.span.0, c0.decoded_samples, "{unit}: not trimmed");
        let (text, seed) = &engine.generator.calls[0];
        assert_eq!(
            read.samples[c0.span.0..c0.span.1],
            samples_of(&latents_of(text, *seed).frames)[..],
            "{unit}: the streamed samples are the whole decode's"
        );
    }
}

/// Block by block with carried state, whatever the block's place against the steps, is the whole decode.
#[test]
fn carried_blocks_are_the_whole_decode() {
    let latents = Units::Latents(latents_of("今日天氣好好。", 7));
    let mut decoder = LatentFake::default().carried().decoder;
    let whole = decoder.decode(&DecodeRequest::new(&latents, 7)).unwrap();
    assert_eq!(whole.sample_rate, SAMPLE_RATE);
    let contract = decoder.contract();
    assert_eq!(
        contract,
        DecodeContract::carried(BLOCK_FRAMES, SAMPLE_RATE).on_another_thread()
    );
    let block = contract.block_frames;
    let mut state = Vec::new();
    let mut joined = Vec::new();
    for at in (0..latents.n_frames()).step_by(block) {
        joined.extend(
            decoder
                .carried_block(&mut state, &latents.slice(at..at + block), at)
                .unwrap(),
        );
    }
    assert_eq!(joined, whole.samples);
    // A block out of place is refused, so a lost block cannot pass as audio.
    let e = decoder
        .carried_block(&mut state, &latents.slice(0..block), 0)
        .unwrap_err();
    assert!(e.0.contains("frame 0"), "{e}");
}

#[test]
fn a_decoder_handed_the_wrong_units_names_what_it_takes() {
    let mut latent = LatentFake::default();
    let codes = Units::Codes(Codes {
        codebooks: 16,
        frames: vec![0; 32],
    });
    let e = latent.decode(&DecodeRequest::new(&codes, 0)).unwrap_err();
    assert_eq!(
        e.0,
        "the fake latent decoder takes latent frames and was handed codec tokens"
    );
    let narrow = Units::Latents(Latents {
        dim: 4,
        frames: vec![0.0; 8],
    });
    let e = latent.decode(&DecodeRequest::new(&narrow, 0)).unwrap_err();
    assert!(e.0.contains("dimension 8") && e.0.contains("dimension 4"), "{e}");
    let e = latent.decoder.carried_block(&mut Vec::new(), &codes, 0).unwrap_err();
    assert!(e.0.contains("takes latent frames"), "{e}");
    let mut stream = ggtts_core::pipeline::frame_stream(&mut latent.decoder, 0).unwrap();
    let e = stream.push(UnitsRef::code_frame(&[1, 2])).unwrap_err();
    assert!(
        e.0.contains("takes latent frames") && e.0.contains("codec tokens"),
        "{e}"
    );
    drop(stream);

    // And the token engine, handed latents.
    let mut fake = FakeEngine::default();
    let req = ChunkRequest {
        text: "好。",
        seed: 1,
        chunk: 0,
        draw: 0,
        instruction: None,
        steer: None,
        reference: None,
    };
    fake.generate(&req).unwrap();
    let e = fake
        .decode(&DecodeRequest::new(&Units::Latents(latents_of("好。", 1)), 1))
        .unwrap_err();
    assert_eq!(
        e.0,
        "the fake engine's decoder takes codec tokens and was handed latent frames"
    );
}

/// The codes observer writes codec tokens. A latent draw is refused there, not written as tokens.
#[test]
fn the_codes_observer_refuses_a_latent_draw() {
    let mut engine = LatentFake::default();
    let chunks = plan_story(engine.profile(), &story()).unwrap();
    let seeds = StorySeeds {
        story_id: "latents",
        salt: "",
    };
    let mut seen = 0;
    let mut keep = |_: usize, _: &DrawRecord, _: &Codes| seen += 1;
    let (mut events, mut hooks) = (NullEvents, Hooks::new());
    let obs = &mut Observers::new(&mut events, &mut hooks).with_codes(&mut keep);
    let o = opts(&engine, "sequential");
    let e = render_plan(&mut engine, &chunks, &seeds, &mut DurationJudge, &o, obs, Output::Whole)
        .unwrap_err()
        .to_string();
    assert!(
        e.contains("the codes observer takes codec tokens and was handed latent frames"),
        "{e}"
    );
    assert_eq!(seen, 0);
}

/// The contract each mode of the decoder declares, and the token fake's: a whole chunk on the generating thread.
#[test]
fn each_decoder_declares_its_contract() {
    let each = LatentFake::default().decoder.contract();
    assert_eq!(each, DecodeContract::each_frame(SAMPLE_RATE).on_another_thread());
    assert!(each.streams_by_frame() && !each.carried_state);
    let lookahead = LatentFake::default().lookahead(3).decoder.contract();
    assert_eq!((lookahead.lookahead_frames, lookahead.left_context_frames), (3, 0));
    let left = LatentFake::default().left_context(12).decoder.contract();
    assert_eq!(
        (left.lookahead_frames, left.left_context_frames, left.carried_state),
        (0, 12, false)
    );
    let whole = LatentFake::default().whole_chunk().decoder.contract();
    assert!(!whole.streams_by_frame() && !whole.carried_state && whole.sendable);
    // A contract's `sendable` is what the decoder hands out.
    for mut engine in [
        LatentFake::default(),
        LatentFake::default().carried(),
        LatentFake::default().lookahead(3),
    ] {
        assert_eq!(engine.decoder.contract().sendable, engine.decoder.sendable().is_some());
        assert_eq!(engine.decode_contract(), engine.decoder.contract());
    }
    let mut fake = FakeEngine::default();
    let joined = fake.decode_contract();
    assert!(!joined.streams_by_frame() && !joined.carried_state && !joined.sendable);
}

/// One draw streamed frame by frame through the stream a contract describes, joined.
fn streamed_draw(engine: &mut LatentFake, latents: &Units, seed: u64) -> Vec<f32> {
    let mut stream = ggtts_core::pipeline::frame_stream(&mut engine.decoder, seed).unwrap();
    let mut joined = Vec::new();
    let (w, per_step) = (usize::from(DIM), usize::from(FRAMES_PER_STEP));
    let frames = &latents.as_latents().unwrap().frames;
    for step in frames.chunks(w * per_step) {
        joined.extend(stream.push(UnitsRef::Latents { dim: DIM, frames: step }).unwrap());
    }
    joined.extend(stream.finish().unwrap());
    assert_eq!(stream.sample_rate(), SAMPLE_RATE);
    joined
}

/// A decoder with a lookahead of 3 frames, and one that re-reads 12 frames of left context and carries no state,
/// each stream a draw whose joined audio is the whole-chunk decode. Their samples depend on those neighbours, so a
/// window one frame short is a different sound.
#[test]
fn a_lookahead_and_a_left_context_stream_the_whole_decode() {
    let latents = Units::Latents(latents_of("今日天氣好好，我哋去公園散步。", 11));
    assert!(latents.n_frames() > 40, "the draw must be longer than both windows");
    let plain = LatentFake::default()
        .decoder
        .decode(&DecodeRequest::new(&latents, 11))
        .unwrap();
    for (name, mut engine) in [
        ("lookahead 3", LatentFake::default().lookahead(3)),
        ("left context 12", LatentFake::default().left_context(12)),
        ("both", LatentFake::default().lookahead(3).left_context(12)),
        ("each frame", LatentFake::default()),
        ("carried", LatentFake::default().carried()),
    ] {
        let whole = engine.decoder.decode(&DecodeRequest::new(&latents, 11)).unwrap();
        if name != "each frame" && name != "carried" {
            assert_ne!(whole.samples, plain.samples, "{name}: the neighbours must be heard");
        }
        let before = engine.decoder.decodes;
        let joined = streamed_draw(&mut engine, &latents, 11);
        assert_eq!(joined.len(), whole.samples.len(), "{name}");
        assert_eq!(joined, whole.samples, "{name}: streamed is not the whole decode");
        if name == "carried" {
            assert!(engine.decoder.blocks > 1 && engine.decoder.decodes == before, "{name}");
        } else {
            assert!(engine.decoder.decodes - before > 1, "{name}: it streamed in one piece");
        }
    }
    // The control: the lookahead decoder streamed as if it had none is a different sound.
    let mut short = LatentFake::default().lookahead(3);
    let whole = short.decoder.decode(&DecodeRequest::new(&latents, 11)).unwrap();
    let mut wrong = DecodeContract::each_frame(SAMPLE_RATE);
    wrong.sendable = true;
    let mut stream = ggtts_core::pipeline::ContractStream::new(&mut short.decoder, wrong, 11);
    let mut joined = Vec::new();
    for frame in latents.as_latents().unwrap().frames.chunks(usize::from(DIM)) {
        joined.extend(
            stream
                .push(UnitsRef::Latents {
                    dim: DIM,
                    frames: frame,
                })
                .unwrap(),
        );
    }
    joined.extend(stream.finish().unwrap());
    assert_eq!(joined.len(), whole.samples.len());
    assert_ne!(joined, whole.samples, "a stream without the lookahead must differ");
}

/// A read of the story on `engine`, streamed raw: the read, or the refusal as text.
fn read(engine: &mut LatentFake, scheduler: &str, unit: &str, batch_decode: &str) -> Result<Read, String> {
    let chunks = plan_story(engine.profile(), &story()).unwrap();
    let seeds = StorySeeds {
        story_id: "latents",
        salt: "",
    };
    let mut o = opts(engine, scheduler);
    o.stream_unit = unit.into();
    o.batch_decode = batch_decode.into();
    o.level = false;
    let mut sink = |_: ggtts_core::pipeline::StreamPiece<'_>| Ok(());
    let (mut events, mut hooks) = (NullEvents, Hooks::new());
    let obs = &mut Observers::new(&mut events, &mut hooks);
    let output = Output::Stream {
        sink: &mut sink,
        level: StreamMode::Raw,
    };
    render_plan(engine, &chunks, &seeds, &mut DurationJudge, &o, obs, output).map_err(|e| e.to_string())
}

/// Frame streaming through the pipeline on a decoder with a lookahead and on one with a left context: every chunk
/// streamed by frame is the whole decode of its latents, neighbours included.
#[test]
fn every_streaming_contract_renders_the_whole_decode_by_frame() {
    for (name, left, lookahead) in [("lookahead 3", 0, 3), ("left context 12", 12, 0)] {
        let mut engine = LatentFake::new(1).lookahead(lookahead).left_context(left);
        let read = read(&mut engine, "sequential", "frame_all", "auto").unwrap();
        assert_eq!(
            read.chunks.len(),
            engine.generator.calls.len(),
            "{name}: one draw a chunk"
        );
        for (chunk, (text, seed)) in read.chunks.iter().zip(&engine.generator.calls) {
            assert_eq!(
                read.samples[chunk.span.0..chunk.span.1],
                samples_in_context(&latents_of(text, *seed).frames, left, lookahead)[..],
                "{name}: chunk {:?}",
                chunk.span
            );
        }
    }
}

/// A decoder whose contract takes a whole chunk is refused frame streaming before anything is drawn, with the
/// refusal every engine without frame streaming gives; and carried decode without carried state likewise.
#[test]
fn a_contract_without_frame_streaming_or_carried_state_is_refused_before_a_draw() {
    let mut engine = LatentFake::new(2).whole_chunk();
    for unit in ["frame", "frame_all"] {
        let e = read(&mut engine, "sequential", unit, "auto").unwrap_err();
        assert!(e.contains(&format!("cannot stream by {unit}")), "{e}");
        assert!(
            e.contains("takes a whole chunk at once") && e.ends_with("it streams by chunk"),
            "{e}"
        );
    }
    assert!(
        engine.generator.calls.is_empty(),
        "a refusal drew {:?}",
        engine.generator.calls
    );
    let e = read(&mut engine, "batched", "chunk", "carried").unwrap_err();
    assert!(e.contains("declares carried state"), "{e}");
    assert!(
        engine.generator.calls.is_empty(),
        "a refusal drew {:?}",
        engine.generator.calls
    );
    // It still renders by chunk, on every scheduler.
    let want = read(&mut LatentFake::new(2), "sequential", "chunk", "auto").unwrap();
    for scheduler in ["sequential", "overlapped", "batched"] {
        let mut engine = LatentFake::new(2).whole_chunk();
        let got = read(&mut engine, scheduler, "chunk", "auto").unwrap();
        assert_eq!(got.samples, want.samples, "{scheduler}");
    }
}
