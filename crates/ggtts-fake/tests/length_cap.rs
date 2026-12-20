//! A cap on a draw's length, in frames or in seconds of audio, on the token fake and the latent fake: the draw stops
//! at the cap and says so.

use ggtts_core::engine::{ChunkRequest, DecodeRequest, Engine, Stop};
use ggtts_fake::latent::{LatentFake, FRAMES_PER_STEP, FRAME_RATE as LATENT_FRAME_RATE};
use ggtts_fake::{scripted_capped, FakeEngine, FRAME_RATE};

const TEXT: &str = "今日天氣好好，我哋一齊去公園散步啦。";

fn req() -> ChunkRequest<'static> {
    ChunkRequest {
        text: TEXT,
        seed: 3,
        chunk: 0,
        draw: 0,
        instruction: None,
        steer: None,
        reference: None,
    }
}

#[test]
fn the_token_fake_stops_a_draw_at_its_cap() {
    let mut plain = FakeEngine::default();
    let whole = plain.generate(&req()).unwrap();
    assert_eq!(whole.stop, Stop::Eos);
    let whole_audio = plain.decode(&DecodeRequest::new(&whole.units, 3)).unwrap();
    assert!(whole.units.n_frames() > 20, "{} frames", whole.units.n_frames());

    // In frames, and the same cap in seconds of audio.
    let frames = 10;
    let seconds = frames as f64 / FRAME_RATE;
    for (name, engine) in [
        ("frames", scripted_capped("fake", Some(frames), None)),
        ("seconds", scripted_capped("fake", None, Some(seconds))),
    ] {
        let mut engine = engine.unwrap();
        let capped = engine.generate(&req()).unwrap();
        assert_eq!(capped.units.n_frames(), frames as usize, "{name}");
        assert_eq!(capped.stop, Stop::Cap, "{name}");
        let audio = engine.decode(&DecodeRequest::new(&capped.units, 3)).unwrap();
        assert!(audio.samples.len() < whole_audio.samples.len(), "{name}");
    }
    // A cap the draw never reaches changes nothing.
    let mut roomy = FakeEngine::default();
    roomy.max_frames = Some(100_000);
    let same = roomy.generate(&req()).unwrap();
    assert_eq!((same.units.n_frames(), same.stop), (whole.units.n_frames(), Stop::Eos));
}

#[test]
fn the_latent_fake_stops_a_draw_at_its_cap() {
    let mut plain = LatentFake::new(1);
    let whole = plain.generate(&req()).unwrap();
    assert_eq!(whole.stop, Stop::Eos);
    assert!(whole.units.n_frames() > 30, "{} frames", whole.units.n_frames());

    // One second of audio at 25 frames a second is 25 frames; the draw keeps its whole steps of 2.
    let mut by_seconds = scripted_capped("fake-latent", None, Some(1.0)).unwrap();
    let capped = by_seconds.generate(&req()).unwrap();
    let step = usize::from(FRAMES_PER_STEP);
    assert_eq!(capped.units.n_frames(), (LATENT_FRAME_RATE as usize / step) * step);
    assert_eq!(capped.stop, Stop::Cap);
    let audio = by_seconds.decode(&DecodeRequest::new(&capped.units, 3)).unwrap();
    assert!(audio.samples.len() as f64 / f64::from(audio.sample_rate) <= 1.0);
    // The capped draw is the start of the whole one.
    let (a, b) = (capped.units.as_latents().unwrap(), whole.units.as_latents().unwrap());
    assert_eq!(a.frames[..], b.frames[..a.frames.len()]);

    let mut by_frames = scripted_capped("fake-latent", Some(12), None).unwrap();
    let capped = by_frames.generate(&req()).unwrap();
    assert_eq!((capped.units.n_frames(), capped.stop), (12, Stop::Cap));

    let mut roomy = LatentFake::new(1).capped(Some(100_000));
    let same = roomy.generate(&req()).unwrap();
    assert_eq!((same.units.n_frames(), same.stop), (whole.units.n_frames(), Stop::Eos));
}
