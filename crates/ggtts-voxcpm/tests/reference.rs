//! A voice to clone, on tiny synthetic models of both versions: what the engine is given and how it is used, that
//! a clip is prepared once and read back after, what is refused and why, and that a loaded voice is in every draw.

mod common;

use std::path::{Path, PathBuf};

use common::{roomy, speaking};
use ggtts_core::engine::{ChunkReference, ChunkRequest, Engine};
use ggtts_voxcpm::engine::{Settings, VoxCpm};
use ggtts_voxcpm::layout::{self, Version};
use ggtts_voxcpm::reference::{
    frames_to_patches, model_key, pad_to_patches, prepare, prepare_samples, prepared_path, Mode, Use, Voice,
    MAX_CLIP_S, MIN_CLIP_S, RECORD_FORMAT,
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
        reference: None,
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
    assert_eq!(alone.uses(Version::Two).unwrap(), Use::Reference);
    let err = alone.uses(Version::One).unwrap_err();
    assert!(
        err.contains("has no transcript") && err.contains("VoxCPM 1.5") && err.contains(RECORD_FORMAT),
        "{err}"
    );
    // A record: the clip is named relative to it, and with a transcript it is continued on both versions.
    let with = Voice::read(&record(&d, "me.wav", Some(&format!("  {SAID} ")))).unwrap();
    assert_eq!(with.clip, d.join("me.wav"));
    assert_eq!(with.transcript.as_deref(), Some(SAID));
    for version in VERSIONS {
        assert_eq!(with.uses(version).unwrap(), Use::Continuation);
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
        assert_eq!(first.uses, Use::Continuation);
        assert!(first.reference.is_empty());
        assert_eq!(first.transcript.as_deref(), Some(SAID));
        assert!((first.clip_s - 1.21).abs() < 1e-3);
        let per_patch = (c.feat_dim * c.patch_size) as usize;
        assert_eq!(first.continuation.len(), 484 * per_patch);
        assert!(first.continuation.iter().any(|x| *x != 0.0));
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
            .continuation
            .iter()
            .zip(&second.continuation)
            .all(|(a, b)| a.to_bits() == b.to_bits()));
        assert_eq!(first.continuation.len(), second.continuation.len());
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
        assert_eq!(again.continuation, first.continuation);
        assert_eq!(std::fs::read(&at).unwrap(), whole);
        // Another clip under the same name is another voice: prepared anew, under another file.
        clip(&d.join("me.wav"), 24_000, 1.21, 233.0);
        let other = prepare(&voice, &model, &c, 2).unwrap();
        assert!(!other.cached);
        assert_ne!(other.continuation, first.continuation);
        assert_eq!(files(&d).len(), 2);
        // Another model reads none of them: the same clip is prepared for it.
        let small = speaking(version);
        assert_ne!(model_key(&small).unwrap(), key);
        assert!(!prepare(&voice, &small, &config(&small), 2).unwrap().cached);
        if version == Version::Two {
            // The clip alone is a reference: padded after its end, so prepared apart from the continued one.
            let alone = Voice {
                transcript: None,
                uses: None,
                ..voice.clone()
            };
            let reference = prepare(&alone, &model, &c, 2).unwrap();
            assert!(!reference.cached && reference.uses == Use::Reference);
            assert_eq!(reference.reference.len(), other.continuation.len());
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
            uses: None,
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
        assert!(!prepared.cached && prepared.uses == Use::Continuation);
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
            assert_eq!(reference.generator().voice().unwrap().uses, Use::Reference);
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

/// A record with a use: each use's refusal on each version, and an unknown one listing the three.
#[test]
fn a_record_says_how_its_clip_is_used_and_a_use_that_cannot_be_served_is_refused() {
    let d = dir("uses");
    clip(&d.join("me.wav"), 16_000, 1.2, 180.0);
    let with_use = |uses: &str, transcript: Option<&str>| {
        let at = d.join(format!("{uses}-{}.json", transcript.is_some()));
        let v = serde_json::json!({"format": RECORD_FORMAT, "clip": "me.wav", "transcript": transcript, "use": uses});
        std::fs::write(&at, v.to_string()).unwrap();
        Voice::read(&at)
    };
    for (name, uses) in [
        ("reference", Use::Reference),
        ("continuation", Use::Continuation),
        ("both", Use::Both),
    ] {
        let voice = with_use(name, Some(SAID)).unwrap();
        assert_eq!((voice.uses, uses.name()), (Some(uses), name));
        // VoxCPM2 serves every use given a transcript.
        assert_eq!(voice.uses(Version::Two).unwrap(), uses);
        // VoxCPM 1.5 hears no reference: it serves only continuation, and says what it would take.
        match voice.uses(Version::One) {
            Ok(got) => assert_eq!(got, Use::Continuation),
            Err(err) => assert!(
                err.contains(&format!("use \"{name}\"")) && err.contains("VoxCPM 1.5 hears no reference clip"),
                "{err}"
            ),
        }
        // A use that continues the clip needs its transcript, on either version.
        let bare = with_use(name, None).unwrap();
        for version in VERSIONS {
            let got = bare.uses(version);
            if uses == Use::Reference && version == Version::Two {
                assert_eq!(got.unwrap(), Use::Reference);
            } else if uses != Use::Reference {
                let err = got.unwrap_err();
                assert!(err.contains("gives no transcript") && err.contains(name), "{err}");
            } else {
                assert!(got.is_err());
            }
        }
    }
    // A reference keeps no transcript to read ahead of the text.
    let voice = with_use("reference", Some(SAID)).unwrap();
    let model = roomy(Version::Two);
    let prepared = prepare(&voice, &model, &config(&model), 2).unwrap();
    assert!(prepared.transcript.is_none() && prepared.continuation.is_empty() && !prepared.reference.is_empty());
    // A use not among the three is refused naming them.
    let err = with_use("echo", Some(SAID)).unwrap_err();
    assert!(err.contains("reference, continuation, both"), "{err}");
}

/// A clip used both ways is encoded once for each padding, into two files, and read back from both after.
#[test]
fn a_clip_used_both_ways_is_prepared_once_for_each_padding() {
    let model = roomy(Version::Two);
    let c = config(&model);
    let d = dir("both");
    // 19221 samples at the encoder's 16 kHz: not whole patches of 40, so the two uses pad it on opposite sides.
    clip(&d.join("me.wav"), 16_000, 19_221.0 / 16_000.0, 180.0);
    let record = d.join("voice.json");
    std::fs::write(
        &record,
        serde_json::json!({"format": RECORD_FORMAT, "clip": "me.wav", "transcript": SAID, "use": "both"}).to_string(),
    )
    .unwrap();
    let voice = Voice::read(&record).unwrap();
    let names = || {
        let mut n: Vec<String> = std::fs::read_dir(&d)
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .filter(|n| n.ends_with(".voxcpm"))
            .collect();
        n.sort();
        n
    };
    let first = prepare(&voice, &model, &c, 2).unwrap();
    assert!(!first.cached && first.uses == Use::Both);
    assert_eq!(first.transcript.as_deref(), Some(SAID));
    assert!(!first.reference.is_empty() && !first.continuation.is_empty());
    // The two are padded on opposite sides, so they are two encodings of one clip.
    assert_eq!(first.reference.len(), first.continuation.len());
    assert_ne!(first.reference, first.continuation);
    let files = names();
    assert_eq!(files.len(), 2, "{files:?}");
    assert!(
        files[0].ends_with("-continuation.voxcpm") && files[1].ends_with("-reference.voxcpm"),
        "{files:?}"
    );
    // Each matches what preparing that use alone gives, and that use alone reads its file back.
    for (uses, patches) in [("reference", &first.reference), ("continuation", &first.continuation)] {
        let one = Voice {
            uses: Some(if uses == "reference" {
                Use::Reference
            } else {
                Use::Continuation
            }),
            ..voice.clone()
        };
        let alone = prepare(&one, &model, &c, 2).unwrap();
        assert!(alone.cached, "{uses}");
        let got = if uses == "reference" {
            &alone.reference
        } else {
            &alone.continuation
        };
        assert!(got.iter().zip(patches).all(|(a, b)| a.to_bits() == b.to_bits()) && got.len() == patches.len());
    }
    // A later load reads both files, and the prompt carries both.
    let again = prepare(&voice, &model, &c, 2).unwrap();
    assert!(again.cached);
    assert_eq!(
        (&again.reference, &again.continuation),
        (&first.reference, &first.continuation)
    );
    let prompt = again.prompt();
    assert_eq!(
        (prompt.reference.len(), prompt.continuation.len()),
        (first.reference.len(), first.continuation.len())
    );
    // With one file gone, only that padding is encoded again, and the load is not cached.
    std::fs::remove_file(d.join(&files[1])).unwrap();
    let mended = prepare(&voice, &model, &c, 2).unwrap();
    assert!(!mended.cached);
    assert_eq!(names(), files);
    assert_eq!(mended.reference, first.reference);
    // A model given the voice draws with both.
    let mut e = VoxCpm::open_in_voice(&model, Some(&record), 2, quick()).unwrap();
    let f = frames(&mut e, 7);
    assert!(!f.is_empty() && f.iter().all(|x| x.is_finite()));
}

fn same_bits(a: &[f32], b: &[f32]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(x, y)| x.to_bits() == y.to_bits())
}

fn assert_reference_timing(e: &mut VoxCpm, expected: [u64; 4]) {
    let times = e.split().unwrap().generator.take_component_times().unwrap();
    let stages = times.trace_stages();
    for (name, calls) in [
        "reference_encode",
        "reference_prime",
        "reference_cache_hit",
        "reference_cache_miss",
    ]
    .into_iter()
    .zip(expected)
    {
        let timing = times.named.iter().flatten().find(|t| t.name == name).unwrap();
        assert_eq!(timing.calls, calls, "{name}");
        // A short lookup may finish within the clock resolution.
        if calls == 0 {
            assert_eq!(timing.ns, 0, "{name}");
        }
        assert!(stages.contains(&(name, (timing.ns / 1_000_000) as u64, calls)));
    }
}

/// Audio handed with a chunk request is the chunk's voice, heard as a reference exactly as a load naming the same clip
/// hears it; the same audio again is not encoded again; and what cannot be served is refused, saying why.
#[test]
fn a_chunk_reference_clones_the_chunk_and_is_encoded_once() {
    let model = roomy(Version::Two);
    let d = dir("chunk-reference");
    clip(&d.join("me.wav"), 16_000, 1.2, 180.0);
    clip(&d.join("you.wav"), 16_000, 1.2, 233.0);
    let (me, rate) = ggtts_core::clip::read_wav(&d.join("me.wav")).unwrap();
    let (you, _) = ggtts_core::clip::read_wav(&d.join("you.wav")).unwrap();

    let mut loaded = VoxCpm::open_in_voice(&model, Some(&d.join("me.wav")), 2, quick()).unwrap();
    assert_eq!(loaded.generator().voice().unwrap().uses, Use::Reference);
    let want = frames(&mut loaded, 7);

    let mut e = VoxCpm::open(&model, 2, quick()).unwrap();
    assert!(e.capabilities().chunk_reference, "VoxCPM2 declares it");
    let plain = frames(&mut e, 7);
    assert_reference_timing(&mut e, [0, 0, 0, 0]);
    let mut r = req(TEXT, 7);
    r.reference = Some(ChunkReference {
        samples: &me,
        sample_rate: rate,
    });
    let draw = |e: &mut VoxCpm, r: &ChunkRequest<'_>| e.generate(r).unwrap().units.as_latents().unwrap().frames.clone();
    let got = draw(&mut e, &r);
    assert_reference_timing(&mut e, [1, 1, 0, 1]);
    assert!(
        same_bits(&got, &want),
        "a chunk reference is heard as a loaded reference clip is"
    );
    assert_ne!(got, plain, "the reference changes the draw");
    assert_eq!(e.generator().reference_encodes(), 1);
    // The next chunk with the same audio encodes nothing; another audio is encoded once, and the first is still kept.
    r.seed = 8;
    let at8 = draw(&mut e, &r);
    assert_reference_timing(&mut e, [0, 0, 1, 0]);
    assert_eq!(e.generator().reference_encodes(), 1);
    let mut other = r;
    other.reference = Some(ChunkReference {
        samples: &you,
        sample_rate: rate,
    });
    assert_ne!(draw(&mut e, &other), draw(&mut e, &r));
    assert_eq!(e.generator().reference_encodes(), 2);
    assert_reference_timing(&mut e, [1, 1, 1, 1]);
    // A batch of chunks carrying it encodes nothing more.
    let reqs = [r, other];
    {
        let split = e.split().unwrap();
        let out = split
            .generator
            .generate_batch(&reqs, None, &mut |_, _| {}, &mut |_, _| {})
            .unwrap();
        let ggtts_core::cancel::CancelOutcome::Completed(batch) = out else {
            panic!("a batch nobody cancelled stopped");
        };
        assert_eq!(batch.len(), 2);
    }
    assert_reference_timing(&mut e, [0, 0, 2, 0]);
    assert_eq!(e.generator().reference_encodes(), 2);
    // A batch of three different references is refused, never drawn with one of them pushed out into no voice.
    clip(&d.join("them.wav"), 16_000, 1.2, 151.0);
    let (them, _) = ggtts_core::clip::read_wav(&d.join("them.wav")).unwrap();
    let mut third = r;
    third.reference = Some(ChunkReference {
        samples: &them,
        sample_rate: rate,
    });
    {
        let split = e.split().unwrap();
        let err = match split
            .generator
            .generate_batch(&[r, other, third], None, &mut |_, _| {}, &mut |_, _| {})
        {
            Err(e) => e.0,
            Ok(_) => panic!("three references in one batch are refused"),
        };
        assert!(
            err.contains("3 different chunk references") && err.contains("keeps 2"),
            "{err}"
        );
    }
    // Drawn one by one, three references each take their own voice.
    let (a, b, c) = (draw(&mut e, &r), draw(&mut e, &other), draw(&mut e, &third));
    assert!(a != b && b != c && a != c);
    // The first was pushed out by the third and encoded again: the same voice to the bit.
    assert!(same_bits(&a, &at8), "a reference encoded again draws as before");

    // Refused: on VoxCPM 1.5, on a load that names a voice, and audio too short to take a voice from.
    let mut one = VoxCpm::open(&roomy(Version::One), 2, quick()).unwrap();
    assert!(!one.capabilities().chunk_reference);
    let err = one.generate(&r).unwrap_err().0;
    assert!(err.contains("VoxCPM 1.5 takes no chunk reference"), "{err}");
    assert!(
        !loaded.capabilities().chunk_reference,
        "a voiced load does not declare it"
    );
    let err = loaded.generate(&r).unwrap_err().0;
    assert!(err.contains("names a voice"), "{err}");
    let short = &me[..(rate as usize / 2)];
    let mut brief = r;
    brief.reference = Some(ChunkReference {
        samples: short,
        sample_rate: rate,
    });
    let err = e.generate(&brief).unwrap_err().0;
    assert!(err.contains("0.50 s long") && err.contains("at least"), "{err}");
}

/// Audio longer than the engine takes is trimmed to its first [`MAX_CLIP_S`] seconds, never refused.
#[test]
fn a_long_chunk_reference_is_trimmed_to_the_longest_clip() {
    let model = roomy(Version::Two);
    let rate = 8_000u32;
    let long: Vec<f32> = (0..(rate as usize * 31))
        .map(|i| 0.3 * (i as f32 * 0.07).sin())
        .collect();
    let p = prepare_samples(&long, rate, &model, &config(&model), 2).unwrap();
    assert_eq!((p.uses, p.clip_s), (Use::Reference, MAX_CLIP_S));
    let trimmed = prepare_samples(&long[..rate as usize * 30], rate, &model, &config(&model), 2).unwrap();
    assert_eq!(p.reference, trimmed.reference);
}

/// A voice description is taken as upstream VoxCPM2 takes its control instruction: `(description)` in front of the
/// text, alone, with a reference voice and with a chunk reference, single and batched; the cap follows the text; and a
/// continued clip and VoxCPM 1.5 refuse one, saying why, before anything is drawn.
#[test]
fn a_description_goes_in_front_of_the_text_where_upstream_takes_one() {
    const CALM: &str = "一位語速較慢、聲音溫和嘅中年男人";
    let model = roomy(Version::Two);
    let d = dir("described");
    clip(&d.join("me.wav"), 16_000, 1.2, 180.0);
    let said = record(&d, "me.wav", Some(SAID));
    let described = |seed| ChunkRequest {
        instruction: Some(CALM),
        ..req(TEXT, seed)
    };
    let draw = |e: &mut VoxCpm, r: &ChunkRequest<'_>| e.generate(r).unwrap().units.as_latents().unwrap().frames.clone();

    // No voice: the description is in front of the text, the cap still the text's, and the draw changes.
    let mut e = VoxCpm::open(&model, 2, quick()).unwrap();
    let caps = e.capabilities();
    assert!(caps.instruction && caps.no_instruction_why.is_none());
    caps.check_instruction(Some(CALM)).unwrap();
    let g = e.generator();
    let (tokens, own) = g.tokens_for(TEXT, Some(CALM));
    assert_eq!(tokens, g.tokens_for(&format!("({CALM}){TEXT}"), None).0);
    assert_eq!(
        own,
        g.tokens_for(TEXT, None).1,
        "the cap follows the text, not the description"
    );
    assert!(tokens.len() > own);
    let plain = frames(&mut e, 7);
    let calm = draw(&mut e, &described(7));
    assert_ne!(calm, plain, "the description changes the draw");
    assert!(
        same_bits(&draw(&mut e, &described(7)), &calm),
        "and the same request draws the same"
    );
    let other = ChunkRequest {
        instruction: Some("a bright young woman"),
        ..req(TEXT, 7)
    };
    assert_ne!(draw(&mut e, &other), calm, "another description, another draw");
    let empty = ChunkRequest {
        instruction: Some(""),
        ..req(TEXT, 7)
    };
    assert!(same_bits(&draw(&mut e, &empty), &plain), "an empty description is none");

    // A chunk reference (a read's anchor) with a description: upstream's controllable cloning. Batched rows draw as
    // they would alone.
    let (me, rate) = ggtts_core::clip::read_wav(&d.join("me.wav")).unwrap();
    let mut anchored = described(7);
    anchored.reference = Some(ChunkReference {
        samples: &me,
        sample_rate: rate,
    });
    let mut bare = anchored;
    bare.instruction = None;
    let alone = (draw(&mut e, &anchored), draw(&mut e, &bare));
    assert_ne!(alone.0, alone.1, "the description changes an anchored draw");
    {
        let split = e.split().unwrap();
        let out = split
            .generator
            .generate_batch(&[anchored, bare], None, &mut |_, _| {}, &mut |_, _| {})
            .unwrap();
        let ggtts_core::cancel::CancelOutcome::Completed(batch) = out else {
            panic!("a batch nobody cancelled stopped");
        };
        let rows: Vec<&Vec<f32>> = batch.iter().map(|g| &g.units.as_latents().unwrap().frames).collect();
        assert_ne!(rows[0], rows[1], "a batched row carries its own description");
    }

    // A loaded reference clip takes one too.
    let mut reference = VoxCpm::open_in_voice(&model, Some(&d.join("me.wav")), 2, quick()).unwrap();
    assert!(reference.capabilities().instruction);
    assert_ne!(draw(&mut reference, &described(7)), frames(&mut reference, 7));

    // A continued clip refuses one, as upstream refuses a control instruction beside a prompt's transcript.
    let mut continued = VoxCpm::open_in_voice(&model, Some(&said), 2, quick()).unwrap();
    let caps = continued.capabilities();
    let why = caps.no_instruction_why.clone().expect("a continued clip says why");
    assert!(
        !caps.instruction && why.contains("continues a clip with its transcript"),
        "{why}"
    );
    assert_eq!(caps.check_instruction(Some(CALM)).unwrap_err().message, why);
    assert_eq!(continued.generate(&described(7)).unwrap_err().0, why);
    assert!(continued.generate(&empty).is_ok(), "an empty description is none");

    // VoxCPM 1.5 takes none.
    let mut one = VoxCpm::open(&roomy(Version::One), 2, quick()).unwrap();
    let why = one.capabilities().no_instruction_why.expect("VoxCPM 1.5 says why");
    assert!(!one.capabilities().instruction && why.contains("VoxCPM2 only"), "{why}");
    assert_eq!(one.generate(&described(7)).unwrap_err().0, why);
}
