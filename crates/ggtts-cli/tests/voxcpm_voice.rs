//! `ggtts-render` gives VoxCPM the voice it is asked to clone. The program builds its engine itself, apart from the
//! loader the bindings share, so this is checked on the program: on a tiny synthetic model, a read with `--voice`
//! differs from one without, the same clip gives the same read, and a clip that cannot be used is refused.

#[path = "../../ggtts-voxcpm/tests/common/mod.rs"]
#[allow(dead_code)]
mod common;

use std::path::{Path, PathBuf};
use std::process::Command;

use ggtts_voxcpm::layout::Version;

const BIN: &str = env!("CARGO_BIN_EXE_ggtts-render");

fn dir() -> PathBuf {
    let dir = std::env::temp_dir().join(format!("ggtts-cli-voxcpm-voice-{}", std::process::id()));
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

/// One read by the program: the file it wrote, or what it said when it refused.
fn read(model: &Path, voice: Option<&Path>, out: &Path) -> Result<Vec<u8>, String> {
    let mut run = Command::new(BIN);
    run.args(["--engine", "voxcpm", "--model"])
        .arg(model)
        .args([
            "--text",
            "唔該借借",
            "--flow-steps",
            "2",
            "--max-frames",
            "8",
            "--seed",
            "7",
            "--out",
        ])
        .arg(out);
    if let Some(voice) = voice {
        run.arg("--voice").arg(voice);
    }
    let o = run.output().unwrap();
    if o.status.success() {
        Ok(std::fs::read(out).unwrap())
    } else {
        Err(String::from_utf8_lossy(&o.stderr).into_owned())
    }
}

#[test]
fn the_program_reads_in_the_voice_it_is_given() {
    let d = dir();
    let me = d.join("me.wav");
    clip(&me, 1.2);
    let brief = d.join("brief.wav");
    clip(&brief, 0.3);
    let model = common::roomy(Version::Two);

    let plain = read(&model, None, &d.join("plain.flac")).unwrap();
    let voiced = read(&model, Some(&me), &d.join("voiced.flac")).unwrap();
    assert_ne!(plain, voiced, "--voice did not reach the read");
    assert_eq!(read(&model, Some(&me), &d.join("again.flac")).unwrap(), voiced);
    assert_eq!(read(&model, None, &d.join("plain-again.flac")).unwrap(), plain);

    let refused = read(&model, Some(&brief), &d.join("brief.flac")).expect_err("a 0.3 s clip is refused");
    assert!(refused.contains("at least"), "{refused}");
    let missing = read(&model, Some(&d.join("nobody.wav")), &d.join("nobody.flac")).expect_err("no such clip");
    assert!(missing.contains("nobody.wav"), "{missing}");
    std::fs::remove_dir_all(&d).ok();
}
