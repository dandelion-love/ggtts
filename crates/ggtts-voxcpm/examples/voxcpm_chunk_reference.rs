//! Render two chunks with no voice, the second cloned from the first's audio when `--anchor` is given, and print
//! what that costs: each draw's time and the process's resident memory, peak included.
//! `voxcpm_chunk_reference MODEL.gguf TEXT1 TEXT2 OUT_PREFIX [--anchor] [--threads T] [--seed N]`.
//!
//! Writes `OUT_PREFIX-1.flac` and `OUT_PREFIX-2.flac`. Linux only for the memory lines (`/proc/self/status`).

use std::path::Path;
use std::process::ExitCode;
use std::time::Instant;

use ggtts_core::engine::{ChunkReference, ChunkRequest, DecodeRequest, Engine};
use ggtts_voxcpm::engine::{Settings, VoxCpm};

/// The process's resident memory and its peak, in MiB, where the system says.
fn memory() -> String {
    let status = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
    let field = |name: &str| {
        status
            .lines()
            .find(|l| l.starts_with(name))
            .and_then(|l| l.split_whitespace().nth(1))
            .and_then(|kb| kb.parse::<f64>().ok())
            .map_or("?".to_string(), |kb| format!("{:.0} MiB", kb / 1024.0))
    };
    format!("resident {}, peak {}", field("VmRSS:"), field("VmHWM:"))
}

fn run() -> Result<(), String> {
    let usage = "usage: voxcpm_chunk_reference MODEL.gguf TEXT1 TEXT2 OUT_PREFIX [--anchor] [--threads T] [--seed N]";
    let mut args = std::env::args().skip(1);
    let (Some(model), Some(first), Some(second), Some(out)) = (args.next(), args.next(), args.next(), args.next())
    else {
        return Err(usage.into());
    };
    let (mut anchor, mut seed) = (false, 20261220u64);
    let mut threads = std::thread::available_parallelism().map_or(4, |n| n.get() / 2).max(1);
    while let Some(flag) = args.next() {
        match flag.as_str() {
            "--anchor" => anchor = true,
            "--threads" | "--seed" => {
                let value = args.next().ok_or(usage)?;
                let n: u64 = value.parse().map_err(|_| format!("{flag}: {value} is not a number"))?;
                if flag == "--threads" {
                    threads = n as usize;
                } else {
                    seed = n;
                }
            }
            _ => return Err(usage.into()),
        }
    }
    let mut engine = VoxCpm::open(Path::new(&model), threads, Settings::default())?;
    println!("opened on {threads} threads: {}", memory());
    let mut previous: Option<(Vec<f32>, u32)> = None;
    for (i, text) in [first, second].iter().enumerate() {
        let reference = match (&previous, anchor) {
            (Some((samples, rate)), true) => Some(ChunkReference {
                samples,
                sample_rate: *rate,
            }),
            _ => None,
        };
        let started = Instant::now();
        let drawn = engine
            .generate(&ChunkRequest {
                text,
                seed: seed + i as u64,
                chunk: i as u32,
                draw: 0,
                instruction: None,
                steer: None,
                reference,
            })
            .map_err(|e| e.0)?;
        let drew = started.elapsed().as_secs_f64();
        let pcm = engine
            .decode(&DecodeRequest::new(&drawn.units, seed))
            .map_err(|e| e.0)?;
        let at = format!("{out}-{}.flac", i + 1);
        ggtts_core::flac::write_flac(Path::new(&at), &pcm.samples, pcm.sample_rate)
            .map_err(|e| format!("{at}: {e}"))?;
        println!(
            "chunk {}: {:.2} s of audio, drawn in {drew:.2} s{}; {}",
            i + 1,
            pcm.samples.len() as f64 / f64::from(pcm.sample_rate),
            if reference.is_some() {
                ", cloned from chunk 1"
            } else {
                ""
            },
            memory()
        );
        previous = Some((pcm.samples, pcm.sample_rate));
    }
    println!("chunk references encoded: {}", engine.generator().reference_encodes());
    Ok(())
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("voxcpm_chunk_reference: {e}");
            ExitCode::FAILURE
        }
    }
}
