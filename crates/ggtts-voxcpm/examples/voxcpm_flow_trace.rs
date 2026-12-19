//! Keep every call a render makes of the flow head, for checking another runtime's flow head against this one:
//! `voxcpm_flow_trace MODEL.gguf TEXT TRACE.f32 [--seed S] [--threads T] [--max-calls N]`.
//!
//! One row is rendered at the model's own steps and guidance. The file holds one record for each call, all
//! little-endian f32: the noisy patch, the previous patch, the steering, the time, then the steered velocity, the
//! unsteered velocity, and the steered velocity asked for again on its own (the no-op floor: the same question in a
//! pass of one sequence where the render's pass had two). A patch is frame by frame, each frame its channels.

use std::path::Path;
use std::process::ExitCode;

use ggtts_core::cancel::CancelSignal;
use ggtts_voxcpm::backend::Backend;
use ggtts_voxcpm::generator::{Model, Settings};
use ggtts_voxcpm::noise::Seeded;
use ggtts_voxcpm::tokenizer::Tokenizer;

fn run() -> Result<(), String> {
    let mut args = std::env::args().skip(1);
    let usage = "usage: voxcpm_flow_trace MODEL.gguf TEXT TRACE.f32 [--seed S] [--threads T] [--max-calls N]";
    let (Some(model_path), Some(text), Some(out_path)) = (args.next(), args.next(), args.next()) else {
        return Err(usage.into());
    };
    let (mut seed, mut max_calls) = (20261218u64, usize::MAX);
    let mut threads = std::thread::available_parallelism().map_or(4, |n| n.get() / 2).max(1);
    while let Some(flag) = args.next() {
        let value = args.next().ok_or(usage)?;
        let bad = |e: std::num::ParseIntError| format!("{flag}: {value} is not a number ({e})");
        match flag.as_str() {
            "--seed" => seed = value.parse().map_err(bad)?,
            "--threads" => threads = value.parse().map_err(bad)?,
            "--max-calls" => max_calls = value.parse().map_err(bad)?,
            _ => return Err(usage.into()),
        }
    }
    let header = ggtts_core::gguf_meta::header(Path::new(&model_path)).map_err(|e| format!("{model_path}: {e}"))?;
    let tokens = Tokenizer::from_header(&header)
        .map_err(|e| e.to_string())?
        .request(&text);
    let model = Model::load(Path::new(&model_path), Backend::cpu(threads)?)?;
    let settings = Settings::for_text(&model.config, tokens.len() - 1);
    model.trace_flow();
    let out = model.generate(&tokens, &settings, &mut Seeded(seed), &CancelSignal::new(), |_, _| {})?;
    let calls = model.take_flow_trace();
    let mut bytes = Vec::new();
    let mut kept = 0usize;
    for call in calls.iter().take(max_calls) {
        if !call.both || call.steers.len() != 1 {
            return Err("this trace is of one row under guidance; the render gave something else".into());
        }
        let steers: Vec<&[f32]> = call.steers.iter().map(Vec::as_slice).collect();
        let alone = model.velocity(&call.x, &call.previous, &steers, call.t, false)?;
        let parts: [&[f32]; 7] = [
            &call.x,
            &call.previous,
            &call.steers[0],
            &[call.t],
            &call.velocities[0],
            &call.velocities[1],
            &alone[0],
        ];
        for part in parts {
            bytes.extend(part.iter().flat_map(|v| v.to_le_bytes()));
        }
        kept += 1;
    }
    std::fs::write(&out_path, bytes).map_err(|e| format!("{out_path}: {e}"))?;
    let c = &model.config;
    println!(
        "{} patches, {} flow calls, {kept} kept: patch {} x {}, steering {} values, guidance {}, {} steps",
        out.patches,
        calls.len(),
        c.patch_size,
        c.feat_dim,
        calls.first().map_or(0, |call| call.steers[0].len()),
        settings.guidance,
        settings.steps
    );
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
