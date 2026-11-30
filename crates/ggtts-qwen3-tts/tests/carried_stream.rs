//! The carried-state stream (#597, `stream::CarriedDecoder`) against the batch decode, on every CPU golden fixture's
//! tokens: each frame decoded once, each layer's left context carried from block to block.
//!
//! Measured and reported: the largest difference from the batch decode at 16 bits, at block sizes 1, 4 and 12, and
//! the work (block decodes and wall time) against the batch decode and the prefix stream (`IncrementalDecoder` at
//! `every = 12, hold = 32`).
//!
//! Asserted:
//! * the stream has the batch decode's length;
//! * one block of the whole utterance is the batch decode, bit for bit (no seam, so no carried state: the stream
//!   graph's concatenated zeros are the batch graph's padding);
//! * the planted `Context::CarriedReset`, which resets the carried state at every seam, differs from the batch
//!   decode on every fixture, at every block size (with the `plant` feature).
//!
//! Both streams are taken as a caller takes them, through `CodecDecoder::stream_in` (`stream_codes`).
//!
//! `GGTTS_CODEC=<qwen-tokenizer-12hz-q8_0.gguf> cargo test -p ggtts-qwen3-tts --features ggml,plant --release
//! --test carried_stream -- --ignored --nocapture`.
#![cfg(feature = "ggml")]

use std::path::{Path, PathBuf};
use std::time::Instant;

use ggtts_core::flac::to_i16;
use ggtts_core::stream::first_sample_diff;
use ggtts_qwen3_tts::codec::Decoder;
use ggtts_qwen3_tts::fixtures::Golden;
use ggtts_qwen3_tts::stream::{stream_codes, Context, DEFAULT_EVERY, DEFAULT_HOLD};

fn max_lsb(a: &[f32], b: &[f32]) -> i32 {
    a.iter()
        .zip(b)
        .map(|(&x, &y)| (i32::from(to_i16(x)) - i32::from(to_i16(y))).abs())
        .max()
        .unwrap_or(0)
}

#[test]
#[ignore = "needs GGTTS_CODEC, the published codec GGUF"]
fn the_carried_stream_against_the_batch_decode() {
    let codec = PathBuf::from(std::env::var("GGTTS_CODEC").expect("set GGTTS_CODEC to the codec GGUF"));
    let goldens = Golden::load_all(&Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/cpu")).unwrap();
    assert!(!goldens.is_empty());
    let mut dec = Decoder::load(&codec, 4).unwrap();
    assert!(dec.streams_with_carried_state());
    let mut failures = Vec::new();
    let mut worst = 0;
    for gold in &goldens {
        let n = gold.frames();
        let t = Instant::now();
        let batch = dec.decode(&gold.codes).unwrap().samples;
        let batch_ms = t.elapsed().as_secs_f64() * 1e3;
        let spf = batch.len() / n;
        let t = Instant::now();
        let _ = stream_codes(&mut dec, &gold.codes, DEFAULT_EVERY, DEFAULT_HOLD, Context::Prefix).unwrap();
        let prefix_ms = t.elapsed().as_secs_f64() * 1e3;
        for every in [1, 4, 12, n] {
            let t = Instant::now();
            let (got, steps) = stream_codes(&mut dec, &gold.codes, every, 0, Context::Carried).unwrap();
            let decodes = steps.iter().filter(|&&s| s > 0).count();
            let ms = t.elapsed().as_secs_f64() * 1e3;
            let diff = first_sample_diff(&got, &batch);
            let lsb = max_lsb(&got, &batch);
            println!(
                "{:<14} n={n:<4} block={every:<4} {}  max {lsb} LSB  {decodes} decodes  {ms:.0} ms vs batch {batch_ms:.0} ms, prefix stream {prefix_ms:.0} ms",
                gold.name,
                match diff {
                    None => "IDENTICAL".to_string(),
                    Some(i) => format!("DIFFERS at sample {i} (frame {})", i / spf),
                },
            );
            if got.len() != batch.len() {
                failures.push(format!(
                    "{} block={every}: {} samples, batch {}",
                    gold.name,
                    got.len(),
                    batch.len()
                ));
                continue;
            }
            if every >= n && diff.is_some() {
                failures.push(format!("{} one block: differs at {diff:?}, {lsb} LSB", gold.name));
            }
            if every < n {
                worst = worst.max(lsb);
            }
            #[cfg(feature = "plant")]
            if every < n {
                let (forgot, _) = stream_codes(&mut dec, &gold.codes, every, 0, Context::CarriedReset).unwrap();
                let pdiff = first_sample_diff(&forgot, &batch);
                println!(
                    "{:<14} n={n:<4} block={every:<4} planted forgetting: {}  max {} LSB",
                    gold.name,
                    match pdiff {
                        None => "IDENTICAL".to_string(),
                        Some(i) => format!("DIFFERS at sample {i} (frame {})", i / spf),
                    },
                    max_lsb(&forgot, &batch)
                );
                if pdiff.is_none() {
                    failures.push(format!(
                        "{} block={every}: the planted forgetting stream is identical",
                        gold.name
                    ));
                }
            }
        }
    }
    println!("carried stream: largest difference from the batch decode at blocks 1, 4 and 12: {worst} LSB at 16 bits");
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}
