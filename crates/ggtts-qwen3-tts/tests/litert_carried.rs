//! Stateful LiteRT against its own whole-window signatures on the CPU golden
//! codes. Set GGTTS_STATEFUL_WINDOWS to a bN+t64..t192 model and GGTTS_STATEFUL_BLOCK to N,
//! the LiteRT library on LD_LIBRARY_PATH, and --features litert,plant.
#![cfg(all(feature = "litert", feature = "plant", unix))]
use ggtts_core::flac::to_i16;
use ggtts_qwen3_tts::codec::{CodecDecoder, Config};
use ggtts_qwen3_tts::fixtures::Golden;
use ggtts_qwen3_tts::litert::{Accel, LiteRtDecoder};
use ggtts_qwen3_tts::stream::{stream_codes, Context};
use std::path::Path;

fn max_lsb(a: &[f32], b: &[f32]) -> i32 {
    assert_eq!(a.len(), b.len());
    a.iter()
        .zip(b)
        .map(|(&x, &y)| (i32::from(to_i16(x)) - i32::from(to_i16(y))).abs())
        .max()
        .unwrap_or(0)
}

#[test]
#[ignore = "needs GGTTS_STATEFUL_WINDOWS and the LiteRT CPU library"]
fn golden_stream_and_reset_control() {
    let path = std::env::var("GGTTS_STATEFUL_WINDOWS").expect("set model with block and window signatures");
    let mut dec = LiteRtDecoder::load(Path::new(&path), Config::of_defaults(), Accel::Cpu, 4, None).unwrap();
    let fixtures = Golden::load_all(&Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/cpu")).unwrap();
    assert!(!fixtures.is_empty());
    let block: usize = std::env::var("GGTTS_STATEFUL_BLOCK")
        .unwrap_or_else(|_| "16".into())
        .parse()
        .unwrap();
    assert_eq!(dec.carried_block_frames(), Some(block), "wrong stateful model");
    for gold in fixtures {
        let batch = dec.decode(&gold.codes).unwrap().samples;
        {
            let every = block;
            let (out, _) = stream_codes(&mut dec, &gold.codes, every, 0, Context::Carried).unwrap();
            let (reset, _) = stream_codes(&mut dec, &gold.codes, every, 0, Context::CarriedReset).unwrap();
            let ok = max_lsb(&out, &batch);
            let planted = max_lsb(&reset, &batch);
            println!(
                "{} frames={} feed={} expected-block={} normal={} LSB reset={} LSB",
                gold.name,
                gold.frames(),
                every,
                block,
                ok,
                planted
            );
            assert!(ok <= 1024, "{} feed={every}: {ok} LSB", gold.name);
            assert!(planted > 1024, "{} feed={every}: reset only {planted} LSB", gold.name);
        }
    }
}

#[test]
#[ignore = "needs GGTTS_STATEFUL_WINDOWS and the LiteRT CPU library"]
fn rejected_frames_preserve_stream_state() {
    let path = std::env::var("GGTTS_STATEFUL_WINDOWS").expect("set model with block and window signatures");
    let mut dec = LiteRtDecoder::load(Path::new(&path), Config::of_defaults(), Accel::Cpu, 4, None).unwrap();
    let gold = Golden::load_all(&Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/cpu"))
        .unwrap()
        .remove(0);
    let (plain, _) = stream_codes(&mut dec, &gold.codes, 4, 0, Context::Carried).unwrap();
    let frames: Vec<_> = gold.codes.chunks_exact(16).collect();
    let mut stream = dec.stream_in(4, 0, Context::Carried).unwrap();
    let mut actual = Vec::new();
    for frame in &frames[..17] {
        actual.extend(stream.push(frame).unwrap().unwrap_or_default());
    }
    let before = stream.frames();
    assert!(stream.push(&frames[17][..15]).is_err());
    let mut bad = frames[17].to_vec();
    bad[0] = -1;
    assert!(stream.push(&bad).is_err());
    assert_eq!(before, stream.frames());
    for frame in &frames[17..] {
        actual.extend(stream.push(frame).unwrap().unwrap_or_default());
    }
    actual.extend(stream.finish().unwrap());
    assert_eq!(plain, actual);
}

#[test]
#[ignore = "needs GGTTS_WINDOW_ONLY and the LiteRT CPU library"]
fn window_only_file_still_refuses_carried_streaming() {
    let path = std::env::var("GGTTS_WINDOW_ONLY").expect("set window-only model");
    let mut dec = LiteRtDecoder::load(Path::new(&path), Config::of_defaults(), Accel::Cpu, 4, None).unwrap();
    assert_eq!(dec.carried_block_frames(), None);
    match dec.stream_in(4, 0, Context::Carried) {
        Ok(_) => panic!("window-only model accepted carried state"),
        Err(error) => assert!(error.0.contains("the LiteRT decoder cannot stream with carried state")),
    };
}
