//! Decode a file of latent frames with the CPU decoder and say how long it took:
//! `voxcpm_decode MODEL.gguf LATENTS.f32 AUDIO.f32 [--block FRAMES] [--threads T]`.
//!
//! LATENTS.f32 is what `voxcpm_generate --out` writes: little-endian f32, a frame after a frame. AUDIO.f32 gets the
//! samples the same way, at the decoder's rate. `--block` is how many frames are decoded at a time (the state is
//! carried between blocks); every block size gives the same audio to rounding, which is what the reference for
//! another decoder of these weights rests on.

use std::path::Path;
use std::process::ExitCode;

use ggtts_voxcpm::backend::Backend;
use ggtts_voxcpm::vae::{Vae, WHOLE_BLOCK};

fn run() -> Result<(), String> {
    let mut args = std::env::args().skip(1);
    let usage = "usage: voxcpm_decode MODEL.gguf LATENTS.f32 AUDIO.f32 [--block FRAMES] [--threads T]";
    let (Some(model_path), Some(latents_path), Some(out_path)) = (args.next(), args.next(), args.next()) else {
        return Err(usage.into());
    };
    let mut block = WHOLE_BLOCK;
    let mut threads = std::thread::available_parallelism().map_or(4, |n| n.get() / 2).max(1);
    while let Some(flag) = args.next() {
        let value = args.next().ok_or(usage)?;
        let number = value
            .parse::<usize>()
            .ok()
            .filter(|n| *n > 0)
            .ok_or_else(|| format!("{flag}: {value} is not a positive whole number"))?;
        match flag.as_str() {
            "--block" => block = number,
            "--threads" => threads = number,
            _ => return Err(usage.into()),
        }
    }
    let vae = Vae::load(Path::new(&model_path), Backend::cpu(threads)?, None)?;
    let bytes = std::fs::read(&latents_path).map_err(|e| format!("{latents_path}: {e}"))?;
    let channels = vae.latent_dim();
    if bytes.is_empty() || bytes.len() % (4 * channels) != 0 {
        return Err(format!(
            "{latents_path}: {} bytes is not a whole number of frames of {channels} f32 values",
            bytes.len()
        ));
    }
    let latents: Vec<f32> = bytes
        .chunks_exact(4)
        .map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]]))
        .collect();
    let started = std::time::Instant::now();
    let (mut state, mut audio) = (Vec::new(), Vec::new());
    for part in latents.chunks(block * channels) {
        audio.extend(vae.decode_block(part, &mut state)?);
    }
    let took = started.elapsed();
    let seconds = audio.len() as f64 / f64::from(vae.sample_rate());
    let out: Vec<u8> = audio.iter().flat_map(|v| v.to_le_bytes()).collect();
    std::fs::write(&out_path, out).map_err(|e| format!("{out_path}: {e}"))?;
    println!(
        "{} frames in blocks of {block} on {threads} threads -> {seconds:.2} s of audio at {} Hz in {took:.2?} \
         ({:.3} x real time)",
        latents.len() / channels,
        vae.sample_rate(),
        took.as_secs_f64() / seconds.max(1e-9)
    );
    Ok(())
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("voxcpm_decode: {e}");
            ExitCode::from(2)
        }
    }
}
