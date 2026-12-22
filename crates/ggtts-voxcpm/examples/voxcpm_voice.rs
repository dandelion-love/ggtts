//! Render a text with VoxCPM, in a cloned voice when one is given, and time what the voice costs:
//! `voxcpm_voice MODEL.gguf TEXT OUT.flac [--voice CLIP_OR_RECORD] [--seed N] [--threads T] [--max-s S]`.
//!
//! Prints how the voice was prepared (encoded, or read back as it was prepared before) and how long that took,
//! how long priming took, and the time the language models spend reading a chunk's prefix with the voice primed
//! and with it read afresh.

use std::path::Path;
use std::process::ExitCode;
use std::time::Instant;

use ggtts_core::cancel::CancelSignal;
use ggtts_core::engine::{ChunkRequest, DecodeRequest, Engine};
use ggtts_voxcpm::backend::Backend;
use ggtts_voxcpm::engine::{Settings, VoxCpm};
use ggtts_voxcpm::generator::{self, Model, Request};
use ggtts_voxcpm::noise::Seeded;
use ggtts_voxcpm::tokenizer::Tokenizer;

fn run() -> Result<(), String> {
    let mut args = std::env::args().skip(1);
    let usage = "usage: voxcpm_voice MODEL.gguf TEXT OUT.flac [--voice CLIP_OR_RECORD] [--seed N] [--threads T] \
                 [--max-s S]";
    let (Some(model), Some(text), Some(out)) = (args.next(), args.next(), args.next()) else {
        return Err(usage.into());
    };
    let (mut voice, mut seed, mut max_s) = (None, 20261219u64, 30.0f64);
    let mut threads = std::thread::available_parallelism().map_or(4, |n| n.get() / 2).max(1);
    while let Some(flag) = args.next() {
        let value = args.next().ok_or(usage)?;
        let bad = || format!("{flag}: {value} is not a number");
        match flag.as_str() {
            "--voice" => voice = Some(value),
            "--seed" => seed = value.parse().map_err(|_| bad())?,
            "--threads" => threads = value.parse().map_err(|_| bad())?,
            "--max-s" => max_s = value.parse().map_err(|_| bad())?,
            _ => return Err(usage.into()),
        }
    }
    let settings = Settings {
        max_audio_s: Some(max_s),
        ..Settings::default()
    };
    let started = Instant::now();
    let mut engine = VoxCpm::open_in_voice(Path::new(&model), voice.as_deref().map(Path::new), threads, settings)?;
    println!(
        "opened in {:.2} s on {threads} threads",
        started.elapsed().as_secs_f64()
    );
    if let Some(v) = engine.generator().voice() {
        println!(
            "voice: {:.2} s of clip, used as {}, {} in {:.1} ms",
            v.clip_s,
            v.uses.name(),
            if v.cached { "read back as prepared" } else { "encoded" },
            v.took.as_secs_f64() * 1e3
        );
    }
    let started = Instant::now();
    let drawn = engine
        .generate(&ChunkRequest {
            text: &text,
            seed,
            chunk: 0,
            draw: 0,
            instruction: None,
            steer: None,
            reference: None,
        })
        .map_err(|e| e.0)?;
    let drew = started.elapsed().as_secs_f64();
    let pcm = engine
        .decode(&DecodeRequest::new(&drawn.units, seed))
        .map_err(|e| e.0)?;
    let audio_s = pcm.samples.len() as f64 / f64::from(pcm.sample_rate);
    ggtts_core::flac::write_flac(Path::new(&out), &pcm.samples, pcm.sample_rate).map_err(|e| format!("{out}: {e}"))?;
    println!(
        "{out}: {audio_s:.2} s of audio at {} Hz, drawn in {drew:.2} s ({:.2} of its length), stop: {:?}",
        pcm.sample_rate,
        drew / audio_s,
        drawn.stop
    );
    let Some(prepared) = engine.generator().voice().cloned() else {
        return Ok(());
    };
    drop(engine);

    // What the voice costs each chunk's prefix: primed once, and read afresh.
    let header = ggtts_core::gguf_meta::header(Path::new(&model)).map_err(|e| format!("{model}: {e}"))?;
    let tokenizer = Tokenizer::from_header(&header).map_err(|e| e.to_string())?;
    let model = Model::load(Path::new(&model), Backend::cpu(threads)?)?;
    let said = prepared.transcript.clone().unwrap_or_default();
    let tokens = tokenizer.request(&format!("{said}{text}"));
    let one = generator::Settings {
        min_patches: 0,
        max_patches: 1,
        ..generator::Settings::for_text(&model.config, tokens.len())
    };
    let prompt = prepared.prompt();
    let primed = model.prime(&prompt)?;
    println!(
        "primed in {:.1} ms: {} of the prompt's {} positions are kept for every chunk",
        primed.took.as_secs_f64() * 1e3,
        primed.positions_kept(),
        prompt.positions((model.config.feat_dim * model.config.patch_size) as usize)
    );
    for round in 0..3 {
        let mut prefill = [0f64; 2];
        for (i, request) in [
            Request {
                tokens: &tokens,
                settings: &one,
                prompt: None,
                primed: Some(&primed),
            },
            Request {
                tokens: &tokens,
                settings: &one,
                prompt: Some(&prompt),
                primed: None,
            },
        ]
        .into_iter()
        .enumerate()
        {
            let o = model.generate_one(request, &mut Seeded(seed), &CancelSignal::new(), |_, _| {})?;
            prefill[i] = o.timings.prefill.as_secs_f64() * 1e3;
        }
        println!(
            "prefix of {} tokens, round {round}: {:.1} ms primed, {:.1} ms with the voice read afresh",
            tokens.len(),
            prefill[0],
            prefill[1]
        );
    }
    Ok(())
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("voxcpm_voice: {e}");
            ExitCode::FAILURE
        }
    }
}
