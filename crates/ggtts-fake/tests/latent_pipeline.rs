//! A story rendered in latent frames ([`ggtts_fake::latent`]) through every scheduler and through frame streaming:
//! the units between an engine's halves need not be codec tokens.
//!
//! * `sequential`, `overlapped`, `batched` decoding whole and `batched` decoding carried blocks give the same read,
//!   at the latent engine's own sample rate;
//! * `frame` and `frame_all` hand the output a chunk in pieces as its steps are generated, and the pieces are the read;
//! * a decoder handed the other kind of units, or latents of another dimension, refuses and names what it takes;
//! * the codes observer, which writes codec tokens, refuses a latent draw rather than mislabel it.

use ggtts_core::engine::{ChunkDecoder, ChunkRequest, Codes, Engine, Latents, UnitKind, Units, UnitsRef};
use ggtts_core::hooks::Hooks;
use ggtts_core::pipeline::{
    plan_story, render_plan, DrawRecord, DurationJudge, Observers, Output, Read, RenderError, RenderOptions,
    StorySeeds, StreamMode,
};
use ggtts_core::trace::NullEvents;
use ggtts_fake::latent::{
    latents_of, samples_of, LatentFake, BLOCK_FRAMES, DIM, FRAMES_PER_STEP, SAMPLES_PER_FRAME, SAMPLE_RATE,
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
    let whole = decoder.decode(&latents).unwrap();
    assert_eq!(whole.sample_rate, SAMPLE_RATE);
    let (block, rate) = decoder.carried_block_frames().unwrap();
    assert_eq!((block, rate), (BLOCK_FRAMES, SAMPLE_RATE));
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
    let e = latent.decode(&codes).unwrap_err();
    assert_eq!(
        e.0,
        "the fake latent decoder takes latent frames and was handed codec tokens"
    );
    let narrow = Units::Latents(Latents {
        dim: 4,
        frames: vec![0.0; 8],
    });
    let e = latent.decode(&narrow).unwrap_err();
    assert!(e.0.contains("dimension 8") && e.0.contains("dimension 4"), "{e}");
    let e = latent.decoder.carried_block(&mut Vec::new(), &codes, 0).unwrap_err();
    assert!(e.0.contains("takes latent frames"), "{e}");
    let mut stream = latent.decoder.frame_stream().unwrap();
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
    };
    fake.generate(&req).unwrap();
    let e = fake.decode(&Units::Latents(latents_of("好。", 1))).unwrap_err();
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
