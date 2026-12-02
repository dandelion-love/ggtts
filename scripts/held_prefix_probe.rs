//! Local/hosted diagnostic only: compare the actual emitted prefix intervals.
//! Does not replace the strict tiny-model CI test.
#![cfg(all(feature = "ggml", feature = "plant"))]

use ggtts_core::engine::{ChunkRequest, Engine};
use ggtts_core::flac::to_i16;
use ggtts_qwen3_tts::codec::Decoder;
use ggtts_qwen3_tts::engine::{Qwen3Tts, Voice};
use ggtts_qwen3_tts::stream::{stream_codes, Context};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};

fn pinned(key: &str, source_key: &str) -> PathBuf {
    let p = PathBuf::from(std::env::var(key).expect("fixture environment variable"));
    let source = std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/tiny/SOURCE")).unwrap();
    let expected = source
        .lines()
        .find_map(|line| line.strip_prefix(&format!("{source_key}=")))
        .unwrap()
        .trim();
    let actual = format!("{:x}", Sha256::digest(std::fs::read(&p).unwrap()));
    assert_eq!(actual, expected, "incorrect {key} fixture");
    p
}

fn report(label: &str, reference: &[f32], actual: &[f32], samples_per_frame: usize) -> bool {
    assert_eq!(reference.len(), actual.len(), "{label} length");
    let first = reference
        .iter()
        .zip(actual)
        .position(|(a, b)| a.to_bits() != b.to_bits());
    let max = reference
        .iter()
        .zip(actual)
        .map(|(&a, &b)| (i32::from(to_i16(a)) - i32::from(to_i16(b))).abs())
        .max()
        .unwrap_or(0);
    println!(
        "{label}: first_sample={first:?} first_frame_in_interval={:?} max_lsb={max}",
        first.map(|i| i / samples_per_frame)
    );
    first.is_some()
}

#[test]
fn comparison_detects_bit_difference_even_when_lsb_matches() {
    assert!(!report("equal", &[0.0], &[0.0], 1));
    assert!(report("signed-zero plant", &[0.0], &[-0.0], 1));
}

#[test]
#[ignore = "diagnostic needs pinned tiny and codec fixtures"]
fn held_prefix_intervals_and_controls() {
    let talker = pinned("GGTTS_TINY_TALKER", "CUT_SHA256");
    let codec = pinned("GGTTS_CODEC", "CODEC_SHA256");
    let codes: Vec<i32> = if let Some(path) = std::env::var_os("GGTTS_PROBE_INPUT_CODES") {
        let bytes = std::fs::read(path).unwrap();
        assert_eq!(bytes.len() % 4, 0);
        bytes
            .chunks_exact(4)
            .map(|b| i32::from_le_bytes(b.try_into().unwrap()))
            .collect()
    } else {
        let texts =
            std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/cpu/texts.tsv")).unwrap();
        let text = texts
            .lines()
            .find_map(|l| l.split_once('\t').filter(|(n, _)| *n == "bus").map(|(_, t)| t))
            .expect("bus fixture");
        let mut engine = Qwen3Tts::load(
            &talker,
            &codec,
            4,
            Voice {
                max_frames: 64,
                ..Default::default()
            },
        )
        .unwrap();
        engine
            .generate(&ChunkRequest {
                text,
                seed: 20260905,
                chunk: 0,
                draw: 0,
                instruction: None,
                steer: None,
            })
            .unwrap()
            .codes
            .frames
            .into_iter()
            .map(i32::from)
            .collect()
    };
    let bytes: Vec<u8> = codes.iter().flat_map(|c| c.to_le_bytes()).collect();
    println!("codes_sha256={:x} codes={}", Sha256::digest(&bytes), codes.len());
    if let Some(path) = std::env::var_os("GGTTS_PROBE_SAVE_CODES") {
        std::fs::write(path, &bytes).unwrap();
    }
    let mut decoder = Decoder::load(&codec, 4).unwrap();
    let nc = decoder.config.n_codebooks as usize;
    assert_eq!(codes.len(), 64 * nc, "the probe needs exactly 64 complete frames");
    let batch = decoder.decode(&codes).unwrap().samples;
    let repeat = decoder.decode(&codes).unwrap().samples;
    assert_eq!(batch.len() % 64, 0);
    let spf = batch.len() / 64;
    assert!(!report("batch repeat", &batch, &repeat, spf), "batch is not repeatable");
    // Same graph shape, same first 48 frames, different future codes. This is
    // a causality control, not proof that graph-length differences are numeric.
    let mut altered_future = codes.clone();
    for token in &mut altered_future[48 * nc..] {
        *token = (*token + 1) % decoder.config.codebook_size;
    }
    assert_ne!(&codes[48 * nc..], &altered_future[48 * nc..]);
    let altered = decoder.decode(&altered_future).unwrap().samples;
    assert!(
        !report("same-shape changed-future frames 0..28", &batch[..28 * spf], &altered[..28 * spf], spf),
        "earlier output changed when only future codes changed"
    );
    let mut held_differs = false;
    for (n, start, end) in [(36, 0, 4), (48, 4, 16), (60, 16, 28)] {
        let prefix = decoder.decode(&codes[..n * nc]).unwrap().samples;
        let again = decoder.decode(&codes[..n * nc]).unwrap().samples;
        assert!(
            !report(&format!("prefix {n} repeat"), &prefix, &again, spf),
            "prefix is not repeatable"
        );
        held_differs |= report(
            &format!("prefix {n} emitted frames {start}..{end}"),
            &batch[start * spf..end * spf],
            &prefix[start * spf..end * spf],
            spf,
        );
    }
    let (short, _) = stream_codes(&mut decoder, &codes, 12, 8, Context::Prefix).unwrap();
    let (lost, _) = stream_codes(&mut decoder, &codes, 12, 32, Context::NewFramesOnly).unwrap();
    assert!(report("short-hold negative control", &batch, &short, spf));
    assert!(report("lost-context negative control", &batch, &lost, spf));
    assert!(
        !held_differs,
        "held-prefix output differs from the batch in an emitted interval"
    );
}
