//! A voice to clone, on tiny synthetic models of both versions: what the engine is given and how it is used, that
//! a clip is prepared once and read back after, what is refused and why, and that a loaded voice is in every draw.

mod common;

use std::path::{Path, PathBuf};

use common::{roomy, speaking};
use ggtts_core::engine::{ChunkRequest, Engine};
use ggtts_voxcpm::engine::{Settings, VoxCpm};
use ggtts_voxcpm::layout::{self, Version};
use ggtts_voxcpm::reference::{
    frames_to_patches, model_key, pad_to_patches, prepare, prepared_path, Mode, Voice, MAX_CLIP_S, MIN_CLIP_S,
    RECORD_FORMAT,
};

const VERSIONS: [Version; 2] = [Version::One, Version::Two];
const SAID: &str = "你好";
const TEXT: &str = "唔該借借";

fn dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("ggtts-voxcpm-voice-{}-{name}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// A made-up clip: two tones that drift, 16-bit mono at `rate`.
fn clip(at: &Path, rate: u32, seconds: f64, pitch: f64) {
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
        let x = 0.4 * (std::f64::consts::TAU * pitch * t * (1.0 + 0.1 * t)).sin()
            + 0.2 * (std::f64::consts::TAU * pitch * 2.7 * t).sin();
        bytes.extend(((x * 32767.0) as i16).to_le_bytes());
    }
    std::fs::write(at, bytes).unwrap();
}

/// A voice record beside its clip.
fn record(dir: &Path, clip: &str, transcript: Option<&str>) -> PathBuf {
    let at = dir.join("voice.json");
    let v = serde_json::json!({"format": RECORD_FORMAT, "clip": clip, "transcript": transcript});
    std::fs::write(&at, v.to_string()).unwrap();
    at
}

fn config(model: &Path) -> layout::Config {
    layout::inspect(model).unwrap().config
}

fn req(text: &str, seed: u64) -> ChunkRequest<'_> {
    ChunkRequest {
        text,
        seed,
        chunk: 0,
        draw: 0,
        instruction: None,
        steer: None,
    }
}

fn quick() -> Settings {
    Settings {
        flow_steps: Some(2),
        max_frames: Some(8),
        ..Settings::default()
    }
}

fn frames(e: &mut VoxCpm, seed: u64) -> Vec<f32> {
    e.generate(&req(TEXT, seed))
        .unwrap()
        .units
        .as_latents()
        .unwrap()
        .frames
        .clone()
}

#[test]
fn what_is_given_says_how_the_clip_is_used() {
    let d = dir("given");
    clip(&d.join("me.wav"), 16_000, 1.2, 180.0);
    // A clip alone: a reference on VoxCPM2, and nothing VoxCPM 1.5 can use, which says what would be.
    let alone = Voice::read(&d.join("me.wav")).unwrap();
    assert_eq!(
        (alone.clip.as_path(), &alone.transcript),
        (d.join("me.wav").as_path(), &None)
    );
    assert_eq!(alone.mode(Version::Two).unwrap(), Mode::Reference);
    let err = alone.mode(Version::One).unwrap_err();
    assert!(
        err.contains("has no transcript") && err.contains("VoxCPM 1.5") && err.contains(RECORD_FORMAT),
        "{err}"
    );
    // A record: the clip is named relative to it, and with a transcript it is continued on both versions.
    let with = Voice::read(&record(&d, "me.wav", Some(&format!("  {SAID} ")))).unwrap();
    assert_eq!(with.clip, d.join("me.wav"));
    assert_eq!(with.transcript.as_deref(), Some(SAID));
    for version in VERSIONS {
        assert_eq!(with.mode(version).unwrap(), Mode::Continuation);
    }
    // A record with no transcript, or an empty one, is the clip alone.
    for none in [None, Some("  ")] {
        assert_eq!(Voice::read(&record(&d, "me.wav", none)).unwrap().transcript, None);
    }
    // Records the engine does not read.
    let bad = d.join("bad.json");
    std::fs::write(&bad, r#"{"format": "ggtts-qwen-icl-v1", "codes": []}"#).unwrap();
    let err = Voice::read(&bad).unwrap_err();
    assert!(
        err.contains("ggtts-qwen-icl-v1") && err.contains(RECORD_FORMAT),
        "{err}"
    );
    std::fs::write(&bad, format!(r#"{{"format": "{RECORD_FORMAT}"}}"#)).unwrap();
    assert!(Voice::read(&bad).unwrap_err().contains("names no clip"));
    std::fs::write(
        &bad,
        format!(r#"{{"format": "{RECORD_FORMAT}", "clip": "me.wav", "transcript": 3}}"#),
    )
    .unwrap();
    assert!(Voice::read(&bad).unwrap_err().contains("not text"));
    std::fs::write(&bad, "{ not json").unwrap();
    assert!(Voice::read(&bad).unwrap_err().contains("the voice record"));
    assert!(Voice::read(&d.join("absent.wav")).unwrap_err().contains("absent.wav"));
}

#[test]
fn a_clip_is_padded_to_whole_patches_on_the_side_its_use_needs() {
    let samples = vec![1.0f32; 7];
    // A reference is heard from its start: the padding follows it.
    assert_eq!(
        pad_to_patches(samples.clone(), 4, Mode::Reference),
        [1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 0.0]
    );
    // A clip that is continued ends where the draw begins: the padding comes first.
    assert_eq!(
        pad_to_patches(samples, 4, Mode::Continuation),
        [0.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0]
    );
    // Whole patches are left alone.
    for mode in [Mode::Reference, Mode::Continuation] {
        assert_eq!(pad_to_patches(vec![0.5; 8], 4, mode), [0.5; 8]);
    }
    // Frames of (c0, c1, c2) become patches channel by channel.
    let frames: Vec<f32> = (0..12).map(|i| i as f32).collect();
    assert_eq!(
        frames_to_patches(&frames, 3, 2),
        [0.0, 3.0, 1.0, 4.0, 2.0, 5.0, 6.0, 9.0, 7.0, 10.0, 8.0, 11.0]
    );
}

#[test]
fn a_clip_is_prepared_once_and_read_back_after() {
    for version in VERSIONS {
        let model = roomy(version);
        let c = config(&model);
        let d = dir(&format!("once-{}", version.name()));
        // 1.21 s at another rate than the encoder's 16 kHz: 19360 samples there, which is 484 patches of 40.
        clip(&d.join("me.wav"), 24_000, 1.21, 180.0);
        let voice = Voice::read(&record(&d, "me.wav", Some(SAID))).unwrap();
        let key = model_key(&model).unwrap();
        let first = prepare(&voice, &model, &c, 2).unwrap();
        assert!(!first.cached);
        assert_eq!(first.mode, Mode::Continuation);
        assert_eq!(first.transcript.as_deref(), Some(SAID));
        assert!((first.clip_s - 1.21).abs() < 1e-3);
        let per_patch = (c.feat_dim * c.patch_size) as usize;
        assert_eq!(first.patches.len(), 484 * per_patch);
        assert!(first.patches.iter().any(|x| *x != 0.0));
        // The prepared file is beside the clip, named for the clip, the model and the use.
        let files = |d: &Path| {
            let mut names: Vec<String> = std::fs::read_dir(d)
                .unwrap()
                .map(|e| e.unwrap().file_name().into_string().unwrap())
                .filter(|n| n.ends_with(".voxcpm"))
                .collect();
            names.sort();
            names
        };
        let names = files(&d);
        assert_eq!(names.len(), 1, "{names:?}");
        assert!(
            names[0].starts_with("me.wav.")
                && names[0].contains(&key[..12])
                && names[0].ends_with("-continuation.voxcpm"),
            "{names:?}"
        );
        // The second load reads it: the same patches to the bit, and no encoder is loaded.
        let second = prepare(&voice, &model, &c, 2).unwrap();
        assert!(second.cached);
        assert_eq!(second.clip_s, first.clip_s);
        assert!(first
            .patches
            .iter()
            .zip(&second.patches)
            .all(|(a, b)| a.to_bits() == b.to_bits()));
        assert_eq!(first.patches.len(), second.patches.len());
        eprintln!(
            "{}: prepared in {:.1} ms, read back in {:.1} ms",
            version.name(),
            first.took.as_secs_f64() * 1e3,
            second.took.as_secs_f64() * 1e3
        );
        // A prepared file that was cut short is not read: the clip is prepared again and the file replaced.
        let at = d.join(&names[0]);
        let whole = std::fs::read(&at).unwrap();
        std::fs::write(&at, &whole[..whole.len() - 5]).unwrap();
        let again = prepare(&voice, &model, &c, 2).unwrap();
        assert!(!again.cached);
        assert_eq!(again.patches, first.patches);
        assert_eq!(std::fs::read(&at).unwrap(), whole);
        // Another clip under the same name is another voice: prepared anew, under another file.
        clip(&d.join("me.wav"), 24_000, 1.21, 233.0);
        let other = prepare(&voice, &model, &c, 2).unwrap();
        assert!(!other.cached);
        assert_ne!(other.patches, first.patches);
        assert_eq!(files(&d).len(), 2);
        // Another model reads none of them: the same clip is prepared for it.
        let small = speaking(version);
        assert_ne!(model_key(&small).unwrap(), key);
        assert!(!prepare(&voice, &small, &config(&small), 2).unwrap().cached);
        if version == Version::Two {
            // The clip alone is a reference: padded after its end, so prepared apart from the continued one.
            let alone = Voice {
                transcript: None,
                ..voice.clone()
            };
            let reference = prepare(&alone, &model, &c, 2).unwrap();
            assert!(!reference.cached && reference.mode == Mode::Reference);
            assert_eq!(reference.patches.len(), other.patches.len());
            assert!(reference.prompt().continuation.is_empty() && !reference.prompt().reference.is_empty());
            assert!(prepare(&alone, &model, &c, 2).unwrap().cached);
            let sha = names[0].split('.').nth(2).unwrap().split('-').next().unwrap();
            assert_eq!(
                prepared_path(&d.join("me.wav"), &format!("{sha}0000"), &key, Mode::Reference)
                    .file_name()
                    .unwrap()
                    .to_str()
                    .unwrap(),
                format!("me.wav.{sha}-{}-reference.voxcpm", &key[..12])
            );
        }
    }
}

#[test]
fn a_clip_that_cannot_be_a_voice_is_refused_saying_why() {
    for version in VERSIONS {
        let model = roomy(version);
        let c = config(&model);
        let d = dir(&format!("refused-{}", version.name()));
        let voice = |name: &str, transcript: Option<&str>| Voice {
            clip: d.join(name),
            transcript: transcript.map(String::from),
        };
        // Too short, then too long, each with its length and the limit.
        clip(&d.join("short.wav"), 16_000, 0.5, 180.0);
        let err = prepare(&voice("short.wav", Some(SAID)), &model, &c, 2).unwrap_err();
        assert!(
            err.contains("0.50 s long") && err.contains(&format!("at least {MIN_CLIP_S} s")),
            "{err}"
        );
        clip(&d.join("long.wav"), 8_000, 31.0, 180.0);
        let err = prepare(&voice("long.wav", Some(SAID)), &model, &c, 2).unwrap_err();
        assert!(
            err.contains("31.0 s long") && err.contains(&format!("at most {MAX_CLIP_S} s")),
            "{err}"
        );
        // Not audio, and not there.
        std::fs::write(d.join("notes.wav"), "not a recording").unwrap();
        let err = prepare(&voice("notes.wav", Some(SAID)), &model, &c, 2).unwrap_err();
        assert!(
            err.contains("the voice clip cannot be read") && err.contains("notes.wav"),
            "{err}"
        );
        let err = prepare(&voice("absent.wav", Some(SAID)), &model, &c, 2).unwrap_err();
        assert!(err.contains("the voice clip") && err.contains("absent.wav"), "{err}");
        // Nothing was written for a clip that was refused.
        assert!(std::fs::read_dir(&d)
            .unwrap()
            .all(|e| !e.unwrap().file_name().to_str().unwrap().ends_with(".voxcpm")));
    }
    // VoxCPM 1.5 with no transcript is refused when the engine is opened, before any text is read.
    let d = dir("refused-open");
    clip(&d.join("me.wav"), 16_000, 1.2, 180.0);
    let err = VoxCpm::open_in_voice(&roomy(Version::One), Some(&d.join("me.wav")), 2, quick())
        .err()
        .unwrap();
    assert!(err.contains("has no transcript") && err.contains("VoxCPM 1.5"), "{err}");
    let err = VoxCpm::open_in_voice(&roomy(Version::Two), Some(&d.join("gone.wav")), 2, quick())
        .err()
        .unwrap();
    assert!(err.contains("gone.wav"), "{err}");
}

#[test]
fn a_loaded_voice_is_in_every_draw() {
    for version in VERSIONS {
        let model = roomy(version);
        let d = dir(&format!("drawn-{}", version.name()));
        clip(&d.join("me.wav"), 16_000, 1.2, 180.0);
        let said = record(&d, "me.wav", Some(SAID));
        let mut plain = VoxCpm::open(&model, 2, quick()).unwrap();
        assert!(plain.generator().voice().is_none());
        let mut voiced = VoxCpm::open_in_voice(&model, Some(&said), 2, quick()).unwrap();
        let prepared = voiced.generator().voice().unwrap().clone();
        assert!(!prepared.cached && prepared.mode == Mode::Continuation);
        let (a, b) = (frames(&mut plain, 7), frames(&mut voiced, 7));
        assert!(!b.is_empty() && b.iter().all(|x| x.is_finite()));
        assert_ne!(a, b, "the voice changes the draw");
        // Opened again, the voice is read as it was prepared, and the draw is the same to the bit.
        let mut again = VoxCpm::open_in_voice(&model, Some(&said), 2, quick()).unwrap();
        assert!(again.generator().voice().unwrap().cached);
        let c = frames(&mut again, 7);
        assert!(b.len() == c.len() && b.iter().zip(&c).all(|(x, y)| x.to_bits() == y.to_bits()));
        // Another voice is another draw.
        clip(&d.join("you.wav"), 16_000, 1.2, 233.0);
        std::fs::write(
            d.join("you.json"),
            serde_json::json!({"format": RECORD_FORMAT, "clip": "you.wav", "transcript": SAID}).to_string(),
        )
        .unwrap();
        let mut other = VoxCpm::open_in_voice(&model, Some(&d.join("you.json")), 2, quick()).unwrap();
        assert_ne!(frames(&mut other, 7), b);
        if version == Version::Two {
            // The clip alone, as a reference: a third draw.
            let mut reference = VoxCpm::open_in_voice(&model, Some(&d.join("me.wav")), 2, quick()).unwrap();
            assert_eq!(reference.generator().voice().unwrap().mode, Mode::Reference);
            let r = frames(&mut reference, 7);
            assert!(r != a && r != b);
        }
        // A clip that leaves the text no room is refused when the text is read, naming both.
        let mut cramped = VoxCpm::open_in_voice(&speaking(version), Some(&said), 2, quick()).unwrap();
        let err = cramped.generate(&req(TEXT, 7)).unwrap_err().0;
        assert!(
            err.contains("the voice's clip 480 positions")
                && err.contains("at most 64 positions")
                && err.contains("a shorter clip"),
            "{err}"
        );
    }
}
