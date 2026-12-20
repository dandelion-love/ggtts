//! A voice to clone reaches VoxCPM through both of the loader's entry points: `load`, its own, and `binding::open`,
//! which the C ABI, Python and Kotlin call (`ggtts-render` builds its own engine and has its own test in
//! `ggtts-cli`). On tiny synthetic models: the same
//! clip gives the same draw through each, a draw the unvoiced model does not make, and what cannot be used is
//! refused through each in the same words.

#[path = "../../ggtts-voxcpm/tests/common/mod.rs"]
mod common;

use std::path::{Path, PathBuf};

use ggtts_core::engine::{ChunkRequest, Engine};
use ggtts_load::binding::{self, Device, FileChecks, Wording};
use ggtts_load::{load, Request, Tuning};
use ggtts_voxcpm::layout::Version;

const TEXT: &str = "唔該借借";

const WORDING: Wording = Wording {
    choose_speaker: "",
    device_setting: "device",
    cpu_only: |engine, _| format!("the {engine} engine runs on the CPU only"),
    no_engines_for_defaults: "",
    offline_hint: "",
    file_checks: FileChecks::InTurn,
};

fn dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("ggtts-load-voxcpm-voice-{}-{name}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// A made-up clip: a drifting tone, 16-bit mono at 16 kHz.
fn clip(at: &Path, seconds: f64) {
    let rate = 16_000u32;
    let n = (seconds * f64::from(rate)).round() as usize;
    let mut bytes = Vec::with_capacity(44 + n * 2);
    bytes.extend(b"RIFF");
    bytes.extend((36 + n as u32 * 2).to_le_bytes());
    bytes.extend(b"WAVEfmt ");
    bytes.extend(16u32.to_le_bytes());
    bytes.extend(1u16.to_le_bytes());
    bytes.extend(1u16.to_le_bytes());
    bytes.extend(rate.to_le_bytes());
    bytes.extend((rate * 2).to_le_bytes());
    bytes.extend(2u16.to_le_bytes());
    bytes.extend(16u16.to_le_bytes());
    bytes.extend(b"data");
    bytes.extend((n as u32 * 2).to_le_bytes());
    for i in 0..n {
        let t = i as f64 / f64::from(rate);
        let x = 0.5 * (std::f64::consts::TAU * 190.0 * t * (1.0 + 0.1 * t)).sin();
        bytes.extend(((x * 32767.0) as i16).to_le_bytes());
    }
    std::fs::write(at, bytes).unwrap();
}

fn tuning() -> Tuning {
    Tuning {
        flow_steps: Some(2),
        max_frames: Some(8),
        ..Tuning::default()
    }
}

fn by_load(model: &Path, voice: Option<&Path>) -> Result<Box<dyn Engine>, String> {
    let t = tuning();
    load(&Request {
        engine: "voxcpm".into(),
        model: Some(model.to_path_buf()),
        voice: voice.map(Path::to_path_buf),
        flow_steps: t.flow_steps,
        max_frames: t.max_frames,
        ..Default::default()
    })
}

fn by_binding(model: &Path, voice: Option<&Path>) -> Result<binding::Opened, String> {
    binding::open(
        binding::Request {
            engine: "voxcpm",
            model: Some(model.to_path_buf()),
            codec: None,
            voice: voice.map(Path::to_path_buf),
            speaker: None,
            instruction: None,
            device: Device::Cpu,
            threads: 1,
            models: None,
            tuning: tuning(),
        },
        &WORDING,
        &mut |_| {},
    )
    .map_err(|fail| fail.1)
}

fn draw(e: &mut dyn Engine) -> Vec<f32> {
    e.generate(&ChunkRequest {
        text: TEXT,
        seed: 7,
        chunk: 0,
        draw: 0,
        instruction: None,
        steer: None,
        reference: None,
    })
    .unwrap()
    .units
    .as_latents()
    .unwrap()
    .frames
    .clone()
}

fn draw_held(opened: binding::Opened) -> Vec<f32> {
    let slot = binding::slot(opened.held);
    let drawn = binding::with_engine(&slot, |_| panic!("the engine is not usable"), || {}, |e, _| Ok(draw(e)));
    match drawn {
        Ok(frames) => frames,
        Err(fail) => panic!("{}", fail.1),
    }
}

#[test]
fn a_clip_given_to_either_entry_point_is_the_voice_of_the_draw() {
    let d = dir("carried");
    let me = d.join("me.wav");
    clip(&me, 1.2);
    let model = common::roomy(Version::Two);

    let mut plain = by_load(&model, None).unwrap();
    let mut loaded = by_load(&model, Some(&me)).unwrap();
    let reference = loaded.capabilities().reference.expect("VoxCPM takes a clip");
    assert_eq!(reference.transcript, "optional");
    assert!(reference.sample_rate.is_some());
    let (unvoiced, voiced) = (draw(plain.as_mut()), draw(loaded.as_mut()));
    assert_ne!(unvoiced, voiced, "the clip did not reach the draw");

    let opened = by_binding(&model, Some(&me)).unwrap();
    assert_eq!(
        opened.held.engine().capabilities().reference.map(|r| r.transcript),
        Some("optional")
    );
    assert_eq!(draw_held(opened), voiced, "the two entry points drew differently");
    assert_eq!(draw_held(by_binding(&model, None).unwrap()), unvoiced);
}

#[test]
fn a_voice_that_cannot_be_used_is_refused_alike_by_both() {
    let d = dir("refused");
    let me = d.join("me.wav");
    clip(&me, 1.2);
    let brief = d.join("brief.wav");
    clip(&brief, 0.3);
    let missing = d.join("nobody.wav");

    // VoxCPM 1.5 continues a clip and so needs what is said in it.
    let one = common::roomy(Version::One);
    let two = common::roomy(Version::Two);
    for (model, voice, expect) in [
        (&one, &me, "has no transcript"),
        (&two, &brief, "at least"),
        (&two, &missing, "nobody.wav"),
    ] {
        let a = by_load(model, Some(voice)).err().expect("refused by load");
        let b = by_binding(model, Some(voice)).err().expect("refused by the binding");
        assert!(a.contains(expect), "{a}");
        assert!(b.contains(expect), "{b}");
        assert_eq!(a, b);
    }
    assert_eq!(
        by_load(&one, None)
            .unwrap()
            .capabilities()
            .reference
            .unwrap()
            .transcript,
        "required"
    );
}
