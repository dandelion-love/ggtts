//! Decoder benchmark: MODEL CODES.json OUTPUT.f32 [gpu|fp16|cpu|ggml] [REPEATS].
#[cfg(unix)]
use ggtts_qwen3_tts::codec::{CodecDecoder, Config, Decoder};
#[cfg(unix)]
use ggtts_qwen3_tts::fixtures::read_codes_json;
#[cfg(unix)]
use ggtts_qwen3_tts::litert::{Accel, LiteRtDecoder};
#[cfg(unix)]
use ggtts_qwen3_tts::stream::{Context, DEFAULT_EVERY};
#[cfg(unix)]
use std::{io::Write, path::Path, time::Instant};
#[cfg(not(unix))]
fn main() {
    eprintln!("the LiteRT decoder requires Unix");
}

#[cfg(unix)]
fn main() {
    let args: Vec<_> = std::env::args().collect();
    let (_, codes) = read_codes_json(&std::fs::read_to_string(&args[2]).unwrap()).unwrap();
    let mode = args.get(4).map(String::as_str).unwrap_or("cpu");
    let load = Instant::now();
    let mut d: Box<dyn CodecDecoder> = match mode {
        "ggml" => Box::new(Decoder::load(Path::new(&args[1]), 4).unwrap()),
        _ => Box::new(
            LiteRtDecoder::load(
                Path::new(&args[1]),
                Config::of_defaults(),
                match mode {
                    "gpu" | "gpu-stream" => Accel::Gpu,
                    "fp16" => Accel::GpuFp16,
                    _ => Accel::Cpu,
                },
                4,
                None,
            )
            .unwrap(),
        ),
    };
    println!("load_ms={}", load.elapsed().as_millis());
    let repeats: usize = args.get(5).map_or(1, |s| s.parse().unwrap());
    let mut previous = None;
    for round in 0..repeats {
        let start = Instant::now();
        let samples = if mode == "ggml" || mode == "gpu-stream" {
            let mut stream = d.stream_in(DEFAULT_EVERY, 0, Context::Carried).unwrap();
            if mode == "gpu-stream" {
                assert!(stream.push(&[]).is_err());
                assert!(stream.push(&[-1; 16]).is_err());
                assert_eq!(stream.frames(), 0);
            }
            let mut output = Vec::new();
            for (i, frame) in codes.chunks(16).enumerate() {
                if mode == "gpu-stream" && i == 7 {
                    assert!(stream.push(&[-1; 16]).is_err());
                    assert_eq!(stream.frames(), i);
                }
                if let Some(s) = stream.push(frame).unwrap() {
                    output.extend(s);
                }
            }
            output.extend(stream.finish().unwrap());
            if mode == "gpu-stream" {
                assert!(stream.finish().unwrap().is_empty());
                assert!(stream.push(&[0; 16]).is_err());
                assert_eq!(stream.frames(), codes.len() / 16);
            }
            output
        } else {
            d.decode(&codes).unwrap().samples
        };
        println!(
            "round={round} frames={} samples={} ms={}",
            codes.len() / 16,
            samples.len(),
            start.elapsed().as_millis()
        );
        if let Some(ref old) = previous {
            assert_eq!(old, &samples, "state was not reset between utterances");
        }
        previous = Some(samples.clone());
        let mut f = std::fs::File::create(&args[3]).unwrap();
        for s in samples {
            f.write_all(&s.to_le_bytes()).unwrap();
        }
    }
}
