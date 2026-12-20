//! Generate latent patches for a text and say where the time went:
//! `voxcpm_generate MODEL.gguf TEXT [--steps N] [--guidance G] [--seed S] [--threads T] [--out LATENTS.f32]`.
//!
//! The latents are what the VAE decodes; this example stops there.

use std::path::Path;
use std::process::ExitCode;

use ggtts_core::cancel::CancelSignal;
use ggtts_voxcpm::backend::Backend;
use ggtts_voxcpm::generator::{Model, Settings};
use ggtts_voxcpm::noise::Seeded;
use ggtts_voxcpm::tokenizer::Tokenizer;

fn run() -> Result<(), String> {
    let mut args = std::env::args().skip(1);
    let usage =
        "usage: voxcpm_generate MODEL.gguf TEXT [--steps N] [--guidance G] [--seed S] [--threads T] [--out FILE]";
    let (Some(model_path), Some(text)) = (args.next(), args.next()) else {
        return Err(usage.into());
    };
    let (mut steps, mut guidance, mut seed, mut out_path) = (None, None, 20261218u64, None);
    let mut threads = std::thread::available_parallelism().map_or(4, |n| n.get() / 2).max(1);
    while let Some(flag) = args.next() {
        let value = args.next().ok_or(usage)?;
        let bad = |_| format!("{flag}: {value} is not a number");
        match flag.as_str() {
            "--steps" => steps = Some(value.parse::<usize>().map_err(|e| bad(e.to_string()))?),
            "--guidance" => guidance = Some(value.parse::<f32>().map_err(|e| bad(e.to_string()))?),
            "--seed" => seed = value.parse().map_err(|e: std::num::ParseIntError| bad(e.to_string()))?,
            "--threads" => threads = value.parse().map_err(|e: std::num::ParseIntError| bad(e.to_string()))?,
            "--out" => out_path = Some(value),
            _ => return Err(usage.into()),
        }
    }
    let header = ggtts_core::gguf_meta::header(Path::new(&model_path)).map_err(|e| format!("{model_path}: {e}"))?;
    let tokens = Tokenizer::from_header(&header)
        .map_err(|e| e.to_string())?
        .request(&text);
    let started = std::time::Instant::now();
    let model = Model::load(Path::new(&model_path), Backend::cpu(threads)?)?;
    let loaded = started.elapsed();
    let mut settings = Settings::for_text(&model.config, tokens.len() - 1);
    settings.steps = steps.unwrap_or(settings.steps);
    settings.guidance = guidance.unwrap_or(settings.guidance);
    let started = std::time::Instant::now();
    let out = model.generate(&tokens, &settings, &mut Seeded(seed), &CancelSignal::new(), |_, _| {})?;
    let took = started.elapsed();
    let audio = out.patches as f64 * model.config.seconds_per_patch();
    let t = out.timings;
    println!(
        "model: {} on {threads} threads, loaded in {loaded:.2?}",
        model.config.version.name()
    );
    println!(
        "{} tokens -> {} patches ({audio:.2} s of audio), stop: {:?}, {} steps, guidance {}",
        tokens.len(),
        out.patches,
        out.stop,
        settings.steps,
        settings.guidance
    );
    println!(
        "generation {took:.2?} ({:.2} x real time): prefill {:.2?}, flow head {:.2?}, local encoder {:.2?}, LM steps {:.2?}",
        took.as_secs_f64() / audio.max(1e-9),
        t.prefill,
        t.flow,
        t.encoder,
        t.lm_step
    );
    let per = |d: std::time::Duration| d.as_secs_f64() * 1000.0 / out.patches.max(1) as f64;
    println!(
        "a patch: flow head {:.1} ms, local encoder {:.1} ms, LM step {:.1} ms",
        per(t.flow),
        per(t.encoder),
        per(t.lm_step)
    );
    if let Some(path) = out_path {
        let bytes: Vec<u8> = out.latents.iter().flat_map(|v| v.to_le_bytes()).collect();
        std::fs::write(&path, bytes).map_err(|e| format!("{path}: {e}"))?;
        println!("wrote {} latent values to {path}", out.latents.len());
    }
    Ok(())
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{e}");
            ExitCode::FAILURE
        }
    }
}
