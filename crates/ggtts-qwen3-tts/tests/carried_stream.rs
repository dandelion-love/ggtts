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
//! * the carried stream at blocks of 1, 4 and 12 is within `GOLDEN_TOLERANCE_LSB` (1,024) of the batch decode on every
//!   fixture: tighter than the tiny model's tolerance, so a carried-state fault smaller than the tiny model's
//!   attention noise still shows on speech;
//! * the planted `Context::CarriedReset`, which resets the carried state at every seam, lands beyond that tolerance
//!   on every fixture, at every block size (with the `plant` feature).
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

/// #597 AC5: the carried stream refuses a frame with the wrong number of codes, and one holding a code outside the
/// codebook, in the words the prefix stream and the batch decode use, and the refusal leaves its state unchanged:
/// the stream that went on after the two refusals is, bit for bit, the stream that never saw them.
#[test]
#[ignore = "needs GGTTS_CODEC, the published codec GGUF"]
fn the_carried_stream_refuses_a_bad_frame_and_keeps_its_state() {
    use ggtts_qwen3_tts::codec::CodecDecoder;
    let codec = PathBuf::from(std::env::var("GGTTS_CODEC").expect("set GGTTS_CODEC to the codec GGUF"));
    let goldens = Golden::load_all(&Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/cpu")).unwrap();
    let gold = goldens.iter().min_by_key(|g| g.frames()).unwrap();
    let mut dec = Decoder::load(&codec, 4).unwrap();
    let nc = dec.config.n_codebooks as usize;
    let limit = dec.config.codebook_size;
    let frames: Vec<&[i32]> = gold.codes.chunks_exact(nc).collect();
    let (plain, _) = stream_codes(&mut dec, &gold.codes, 4, 0, Context::Carried).unwrap();

    // The prefix stream's and the batch decode's words, for the same two faults.
    let short = &frames[0][..nc - 1];
    let mut out_of_range = frames[0].to_vec();
    out_of_range[3] = limit + 7;
    let prefix_short = dec.stream_in(4, 0, Context::Prefix).unwrap().push(short).unwrap_err().0;
    let batch_range = dec.decode(&out_of_range).unwrap_err().0;

    let mut s = dec.stream_in(4, 0, Context::Carried).unwrap();
    let mut got = Vec::new();
    let half = frames.len() / 2;
    for f in &frames[..half] {
        got.extend(s.push(f).unwrap().unwrap_or_default());
    }
    let before = s.frames();
    assert_eq!(s.push(short).unwrap_err().0, prefix_short);
    assert_eq!(s.push(&out_of_range).unwrap_err().0, batch_range);
    assert_eq!(s.frames(), before, "a refused frame was counted");
    for f in &frames[half..] {
        got.extend(s.push(f).unwrap().unwrap_or_default());
    }
    got.extend(s.finish().unwrap());
    println!(
        "{}: refused \"{prefix_short}\" and \"{batch_range}\" at frame {half}; the stream after them is {}",
        gold.name,
        if first_sample_diff(&got, &plain).is_none() {
            "IDENTICAL"
        } else {
            "DIFFERENT"
        }
    );
    assert!(
        first_sample_diff(&got, &plain).is_none() && got.len() == plain.len(),
        "a refused frame changed the stream"
    );
}

/// One stream of `codes` in `context`: its total decoder time and the time from the first frame pushed to the first
/// samples handed back, in ms. Frames are pushed as fast as the decoder takes them, so both are decoder work alone.
fn timed_stream(dec: &mut Decoder, codes: &[i32], every: usize, hold: usize, context: Context) -> (f64, f64) {
    use ggtts_qwen3_tts::codec::CodecDecoder;
    let nc = dec.config.n_codebooks as usize;
    let t = Instant::now();
    let mut s = dec.stream_in(every, hold, context).unwrap();
    let mut first = None;
    for f in codes.chunks_exact(nc) {
        if s.push(f).unwrap().is_some_and(|out| !out.is_empty()) && first.is_none() {
            first = Some(t.elapsed().as_secs_f64() * 1e3);
        }
    }
    let tail = s.finish().unwrap();
    let total = t.elapsed().as_secs_f64() * 1e3;
    (total, first.unwrap_or(if tail.is_empty() { f64::NAN } else { total }))
}

fn median(mut v: Vec<f64>) -> f64 {
    v.sort_by(f64::total_cmp);
    v[v.len() / 2]
}

/// #597 AC4, decoder only: the prefix stream (`every = 12, hold = 32`, today's default) against the carried stream
/// (blocks of 12) on every CPU fixture's codes, in alternating repeats so drift in the machine's load hits both
/// alike. Reports the medians: decoder ms per 10 s of audio, and ms from the first frame pushed to the first samples
/// handed back. Asserts nothing; its output is `records/carried-stream-ab-cpu.log`.
#[test]
#[ignore = "needs GGTTS_CODEC, the published codec GGUF; a measurement"]
fn the_carried_stream_against_the_prefix_stream_ab() {
    const REPEATS: usize = 3;
    let codec = PathBuf::from(std::env::var("GGTTS_CODEC").expect("set GGTTS_CODEC to the codec GGUF"));
    let goldens = Golden::load_all(&Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/cpu")).unwrap();
    let mut dec = Decoder::load(&codec, 4).unwrap();
    let rate = f64::from(dec.config.sample_rate);
    println!("fixture        frames  audio_s | prefix ms/10s  first ms | carried ms/10s  first ms | work ratio");
    let (mut sum_prefix, mut sum_carried, mut sum_audio) = (0.0, 0.0, 0.0);
    for gold in &goldens {
        let samples = dec.decode(&gold.codes).unwrap().samples.len();
        let audio_s = samples as f64 / rate;
        let (mut prefix, mut carried) = (Vec::new(), Vec::new());
        for _ in 0..REPEATS {
            prefix.push(timed_stream(
                &mut dec,
                &gold.codes,
                DEFAULT_EVERY,
                DEFAULT_HOLD,
                Context::Prefix,
            ));
            carried.push(timed_stream(&mut dec, &gold.codes, DEFAULT_EVERY, 0, Context::Carried));
        }
        let per10 = |runs: &[(f64, f64)]| median(runs.iter().map(|r| r.0).collect()) * 10.0 / audio_s;
        let first = |runs: &[(f64, f64)]| median(runs.iter().map(|r| r.1).collect());
        let (p, c) = (per10(&prefix), per10(&carried));
        sum_prefix += p * audio_s / 10.0;
        sum_carried += c * audio_s / 10.0;
        sum_audio += audio_s;
        println!(
            "{:<14} {:>6} {:>8.2} | {p:>13.0} {:>9.0} | {c:>14.0} {:>9.0} | {:>9.2}x",
            gold.name,
            gold.frames(),
            audio_s,
            first(&prefix),
            first(&carried),
            p / c
        );
    }
    println!(
        "all fixtures: prefix {:.0} ms per 10 s, carried {:.0} ms per 10 s ({:.2}x less decoder work), {REPEATS} \
         alternating repeats, medians",
        sum_prefix * 10.0 / sum_audio,
        sum_carried * 10.0 / sum_audio,
        sum_prefix / sum_carried
    );
}

/// The carried stream's tolerance against the batch decode on the 8 CPU golden fixtures (speech), at 16 bits: tighter
/// than the tiny model's (`tests/tiny_model.rs`, 8,192), where the one-layer babble draws the attention's
/// reduction-length effect out to 6,375 LSB. Measured here: at most 505 LSB at blocks of 1, 4 and 12, and every planted
/// reset 7,389 LSB and up. A real carried-state fault smaller than the tiny model's tolerance would show here.
const GOLDEN_TOLERANCE_LSB: i32 = 1024;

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
                if lsb > GOLDEN_TOLERANCE_LSB {
                    failures.push(format!(
                        "{} block={every}: {lsb} LSB from the batch decode, beyond the golden tolerance of \
                         {GOLDEN_TOLERANCE_LSB}",
                        gold.name
                    ));
                }
            }
            #[cfg(feature = "plant")]
            if every < n {
                let (forgot, _) = stream_codes(&mut dec, &gold.codes, every, 0, Context::CarriedReset).unwrap();
                let pdiff = first_sample_diff(&forgot, &batch);
                let plsb = max_lsb(&forgot, &batch);
                println!(
                    "{:<14} n={n:<4} block={every:<4} planted forgetting: {}  max {plsb} LSB",
                    gold.name,
                    match pdiff {
                        None => "IDENTICAL".to_string(),
                        Some(i) => format!("DIFFERS at sample {i} (frame {})", i / spf),
                    },
                );
                if plsb <= GOLDEN_TOLERANCE_LSB {
                    failures.push(format!(
                        "{} block={every}: the planted reset is {plsb} LSB from the batch decode, not beyond the \
                         golden tolerance of {GOLDEN_TOLERANCE_LSB}, so the check is blind to a lost seam",
                        gold.name
                    ));
                }
            }
        }
    }
    println!("carried stream: largest difference from the batch decode at blocks 1, 4 and 12: {worst} LSB at 16 bits");
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}
