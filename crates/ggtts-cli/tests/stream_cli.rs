//! `ggtts-render --stream`, end to end on the fake engine: the stream on stdout is a valid container holding the
//! story's pieces before the level step, the `--out` FLAC is the levelled batch read, unchanged, and stderr
//! reports the level gain that turns one into the other.

use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use ggtts_core::engine::Engine;
use ggtts_core::flac::to_i16;
use ggtts_core::pipeline::{plan_story, render_story_streamed, RenderOptions};
use ggtts_core::stream::{raw_header, UNKNOWN_LENGTH};
use ggtts_core::text::read_text;
use ggtts_core::trace::NullEvents;
use ggtts_fake::FakeEngine;

const BIN: &str = env!("CARGO_BIN_EXE_ggtts-render");

/// A story file built from the recorded render cases' paragraphs, so no new text enters the tests.
fn story(dir: &Path) -> PathBuf {
    let cases = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/pipeline/render.json");
    let v: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(cases).unwrap()).unwrap();
    let mut paras: Vec<String> = Vec::new();
    for c in v["cases"].as_array().unwrap() {
        for p in c["paragraphs"].as_array().unwrap() {
            paras.push(p.as_str().unwrap().to_string());
        }
    }
    let path = dir.join("story.txt");
    std::fs::write(&path, format!("streamed\n{}\n", paras.join("\n"))).unwrap();
    path
}

fn scratch(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("ggtts-stream-cli-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// The story as the core streams it on the fake engine: (pre-level pieces, levelled batch samples, rate, gain).
fn reference(path: &Path) -> (Vec<f32>, Vec<f32>, u32, Option<f64>) {
    let (title, paragraphs) = read_text(&std::fs::read_to_string(path).unwrap());
    let mut engine = FakeEngine::default();
    let profile = *engine.profile();
    let chunks = plan_story(&profile, &paragraphs).unwrap();
    let mut pieces = Vec::new();
    let read = render_story_streamed(
        &mut engine,
        &title,
        &chunks,
        &RenderOptions::for_profile(&profile),
        &mut NullEvents,
        &mut |p| {
            pieces.extend_from_slice(p.samples);
            Ok(())
        },
    )
    .unwrap();
    (pieces, read.samples, read.sample_rate, read.gain)
}

fn run(args: &[&str]) -> (Vec<u8>, String) {
    let mut child = Command::new(BIN)
        .args(args)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut out = Vec::new();
    child.stdout.take().unwrap().read_to_end(&mut out).unwrap();
    let mut err = String::new();
    child.stderr.take().unwrap().read_to_string(&mut err).unwrap();
    assert!(child.wait().unwrap().success(), "ggtts-render failed: {err}");
    (out, err)
}

fn pcm(bytes: &[u8]) -> Vec<i16> {
    bytes
        .chunks_exact(2)
        .map(|b| i16::from_le_bytes([b[0], b[1]]))
        .collect()
}

fn flac_samples(path: &Path) -> Vec<i16> {
    let mut r = claxon::FlacReader::open(path).unwrap();
    r.samples().map(|s| s.unwrap() as i16).collect()
}

#[test]
fn a_wav_stream_on_stdout_and_the_flac_beside_it() {
    let dir = scratch("wav");
    let story = story(&dir);
    let flac = dir.join("out.flac");
    let (out, err) = run(&[
        "--engine",
        "fake",
        "--story",
        story.to_str().unwrap(),
        "--out",
        flac.to_str().unwrap(),
        "--stream",
        "-",
        "--stream-raw",
    ]);
    let (pieces, batch, rate, gain) = reference(&story);

    assert_eq!(&out[0..4], b"RIFF");
    assert_eq!(u32::from_le_bytes(out[4..8].try_into().unwrap()), UNKNOWN_LENGTH);
    assert_eq!(u32::from_le_bytes(out[24..28].try_into().unwrap()), rate);
    assert_eq!(&out[36..40], b"data");
    let streamed = pcm(&out[44..]);
    let want: Vec<i16> = pieces.iter().map(|&x| to_i16(x)).collect();
    assert_eq!(streamed.len(), want.len());
    assert!(streamed == want, "the stream is the read before its level step");

    let flac = flac_samples(&flac);
    let want_flac: Vec<i16> = batch.iter().map(|&x| to_i16(x)).collect();
    assert!(flac == want_flac, "the FLAC is the levelled batch read");
    assert_ne!(flac, streamed, "this story is levelled, so the two differ by the gain");

    let gain_db = 20.0 * gain.unwrap().log10();
    assert!(
        err.contains(&format!("{gain_db:+.4} dB")),
        "stderr reports the gain: {err}"
    );
    std::fs::remove_dir_all(dir).ok();
}

#[test]
fn a_raw_stream_to_a_file_without_a_flac() {
    let dir = scratch("raw");
    let story = story(&dir);
    let raw = dir.join("out.s16");
    let (out, _) = run(&[
        "--engine",
        "fake",
        "--story",
        story.to_str().unwrap(),
        "--stream",
        raw.to_str().unwrap(),
        "--stream-format",
        "s16le",
        "--stream-raw",
    ]);
    assert!(out.is_empty(), "nothing on stdout when the stream goes to a file");
    let (pieces, _, rate, _) = reference(&story);
    let bytes = std::fs::read(&raw).unwrap();
    let head = raw_header(rate);
    assert!(bytes.starts_with(head.as_bytes()));
    let want: Vec<i16> = pieces.iter().map(|&x| to_i16(x)).collect();
    assert!(pcm(&bytes[head.len()..]) == want);
    assert!(!dir.join("out.flac").exists());
    std::fs::remove_dir_all(dir).ok();
}

/// `--text --stream-raw` is the decoded draw, which is the FLAC (`--text` has no level step on its FLAC); the
/// default `--text` stream is levelled, as a story's is (#294), so it differs.
#[test]
fn a_raw_text_stream_holds_the_flac_samples_and_the_default_is_levelled() {
    let dir = scratch("text");
    let flac = dir.join("one.flac");
    let text_run = |extra: &[&str]| {
        let mut args = vec![
            "--engine",
            "fake",
            "--text",
            "一二三四五六",
            "--out",
            flac.to_str().unwrap(),
            "--stream",
            "-",
        ];
        args.extend(extra);
        run(&args).0
    };
    let raw = text_run(&["--stream-raw"]);
    assert!(
        pcm(&raw[44..]) == flac_samples(&flac),
        "--stream-raw is before the level step, and the --text FLAC has none, so they match"
    );
    let levelled = text_run(&[]);
    assert!(
        pcm(&levelled[44..]) != flac_samples(&flac),
        "the default --text stream is levelled"
    );
    std::fs::remove_dir_all(dir).ok();
}

#[test]
fn stream_flags_are_checked() {
    for args in [
        vec![
            "--engine",
            "fake",
            "--text",
            "一二三四",
            "--stream",
            "-",
            "--stream-format",
            "mp3",
        ],
        vec![
            "--engine",
            "fake",
            "--text",
            "一二三四",
            "--stream-format",
            "wav",
            "--out",
            "x.flac",
        ],
        vec!["--engine", "fake", "--text", "一二三四"],
        vec![
            "--engine",
            "fake",
            "--text",
            "一二三四",
            "--stream-raw",
            "--out",
            "x.flac",
        ],
    ] {
        let o = Command::new(BIN).args(&args).output().unwrap();
        assert!(!o.status.success(), "{args:?} should be refused");
    }
}

#[test]
fn the_default_stream_is_levelled_for_a_listener() {
    let dir = scratch("levelled");
    let story = story(&dir);
    let (out, err) = run(&["--engine", "fake", "--story", story.to_str().unwrap(), "--stream", "-"]);
    let (pieces, _, _, _) = reference(&story);
    // The same pieces, levelled as the binary must have levelled them: one gain, from the default hold.
    let (title, paragraphs) = read_text(&std::fs::read_to_string(&story).unwrap());
    let mut engine = FakeEngine::default();
    let profile = *engine.profile();
    let chunks = plan_story(&profile, &paragraphs).unwrap();
    let mut lv = ggtts_core::stream::StreamLevel::new(&profile, ggtts_core::stream::DEFAULT_HOLD_S);
    let mut want = Vec::new();
    render_story_streamed(
        &mut engine,
        &title,
        &chunks,
        &RenderOptions::for_profile(&profile),
        &mut NullEvents,
        &mut |p| {
            for piece in lv.push(p.samples, p.sample_rate) {
                want.extend(piece.into_iter().map(to_i16));
            }
            Ok(())
        },
    )
    .unwrap();
    for piece in lv.finish() {
        want.extend(piece.into_iter().map(to_i16));
    }
    let got = pcm(&out[44..]);
    assert_eq!(got.len(), pieces.len());
    assert!(got == want, "the default stream is the levelled pieces");
    let raw: Vec<i16> = pieces.iter().map(|&x| to_i16(x)).collect();
    assert!(got != raw, "and not the raw ones");
    assert!(
        err.contains("levelled by the gain of its first"),
        "stderr says which stream: {err}"
    );
    std::fs::remove_dir_all(dir).ok();
}

#[test]
fn stream_level_seconds_is_checked_and_0_is_the_first_chunk() {
    for args in [
        vec![
            "--engine",
            "fake",
            "--text",
            "一二三四",
            "--stream-level-seconds",
            "5",
            "--out",
            "x.flac",
        ],
        vec![
            "--engine",
            "fake",
            "--text",
            "一二三四",
            "--stream",
            "-",
            "--stream-raw",
            "--stream-level-seconds",
            "5",
        ],
        vec![
            "--engine",
            "fake",
            "--text",
            "一二三四",
            "--stream",
            "-",
            "--stream-level-seconds",
            "-1",
        ],
    ] {
        let o = Command::new(BIN).args(&args).output().unwrap();
        assert!(!o.status.success(), "{args:?} should be refused");
    }
    let dir = scratch("level0");
    let story = story(&dir);
    let (out, _) = run(&[
        "--engine",
        "fake",
        "--story",
        story.to_str().unwrap(),
        "--stream",
        "-",
        "--stream-level-seconds",
        "0",
    ]);
    let (title, paragraphs) = read_text(&std::fs::read_to_string(&story).unwrap());
    let mut engine = FakeEngine::default();
    let profile = *engine.profile();
    let chunks = plan_story(&profile, &paragraphs).unwrap();
    let mut lv = ggtts_core::stream::FirstChunkLevel::new(&profile);
    let mut want = Vec::new();
    render_story_streamed(
        &mut engine,
        &title,
        &chunks,
        &RenderOptions::for_profile(&profile),
        &mut NullEvents,
        &mut |p| {
            want.extend(lv.apply(p.samples).into_iter().map(to_i16));
            Ok(())
        },
    )
    .unwrap();
    assert!(
        pcm(&out[44..]) == want,
        "--stream-level-seconds 0 is the first-chunk gain"
    );
    std::fs::remove_dir_all(dir).ok();
}

#[test]
fn invalid_input_does_not_truncate_stream_or_load_model() {
    let dir = scratch("invalid-input");
    let output = dir.join("sentinel.wav");
    for text in ["   ", "？！"] {
        std::fs::write(&output, b"sentinel").unwrap();
        let r = Command::new(BIN)
            .args([
                "--engine",
                "qwen3-tts",
                "--model",
                "missing-model.gguf",
                "--text",
                text,
                "--stream",
                output.to_str().unwrap(),
            ])
            .output()
            .unwrap();
        assert!(!r.status.success());
        let error = String::from_utf8_lossy(&r.stderr);
        assert!(
            error.contains(if text.trim().is_empty() {
                "empty"
            } else {
                "punctuation-only"
            }),
            "{error}"
        );
        assert_eq!(std::fs::read(&output).unwrap(), b"sentinel");
    }
    for text in ["   ", "？！"] {
        std::fs::write(&output, b"sentinel").unwrap();
        let r = Command::new(BIN)
            .args([
                "--engine",
                "auto",
                "--model",
                "missing-model.gguf",
                "--text",
                text,
                "--stream",
                output.to_str().unwrap(),
            ])
            .output()
            .unwrap();
        assert!(!r.status.success());
        let error = String::from_utf8_lossy(&r.stderr);
        assert!(
            error.contains(if text.trim().is_empty() {
                "empty"
            } else {
                "punctuation-only"
            }),
            "{error}"
        );
        assert_eq!(std::fs::read(&output).unwrap(), b"sentinel");
    }
    let auto_story = dir.join("auto-invalid-story.txt");
    std::fs::write(&auto_story, "標題\n好。\n？！\n").unwrap();
    std::fs::write(&output, b"sentinel").unwrap();
    let r = Command::new(BIN)
        .args([
            "--engine",
            "auto",
            "--model",
            "missing-model.gguf",
            "--story",
            auto_story.to_str().unwrap(),
            "--stream",
            output.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(!r.status.success());
    assert!(String::from_utf8_lossy(&r.stderr).contains("punctuation-only"));
    assert_eq!(std::fs::read(&output).unwrap(), b"sentinel");
    let story = dir.join("invalid-story.txt");
    for text in [
        "標題\n好。\n？！\n".to_string(),
        format!("標題\n{}好\n", "！".repeat(46)),
    ] {
        std::fs::write(&story, text).unwrap();
        std::fs::write(&output, b"sentinel").unwrap();
        let r = Command::new(BIN)
            .args([
                "--engine",
                "qwen3-tts",
                "--model",
                "missing-model.gguf",
                "--story",
                story.to_str().unwrap(),
                "--stream",
                output.to_str().unwrap(),
            ])
            .output()
            .unwrap();
        assert!(!r.status.success());
        assert!(String::from_utf8_lossy(&r.stderr).contains("punctuation-only"));
        assert_eq!(std::fs::read(&output).unwrap(), b"sentinel");
    }
}

#[test]
fn conflicting_level_options_preserve_the_existing_stream() {
    let dir = scratch("conflict");
    let output = dir.join("existing.wav");
    std::fs::write(&output, b"previous recording").unwrap();
    let result = Command::new(BIN)
        .args(["--engine", "fake", "--story"])
        .arg(story(&dir))
        .arg("--stream")
        .arg(&output)
        .args(["--stream-raw", "--stream-level-seconds", "5"])
        .output()
        .unwrap();
    let error = String::from_utf8_lossy(&result.stderr);
    assert!(!result.status.success());
    assert!(
        error.contains("--stream-level-seconds") && error.contains("--stream-raw"),
        "{error}"
    );
    assert_eq!(std::fs::read(output).unwrap(), b"previous recording");
    std::fs::remove_dir_all(dir).unwrap();
}
