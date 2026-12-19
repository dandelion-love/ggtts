//! Time batched generation against drawing alone, and say how far each row sits from its solo draw:
//! `voxcpm_rows MODEL.gguf TEXTS.txt [--rows 1,2,4] [--patches N] [--threads T]`.
//!
//! `TEXTS.txt` holds one text a line; the first four non-empty lines are used. Every draw is capped at `--patches`
//! patches (default 24) and the model's stop is not obeyed, so every row count does the same work: four texts of
//! that many patches each. For each row count it prints the time of one pass and of one row's share of it, by
//! component, and the largest difference of any row's latents from the same text drawn alone.

use std::path::Path;
use std::process::ExitCode;
use std::time::Instant;

use ggtts_core::cancel::CancelSignal;
use ggtts_voxcpm::backend::Backend;
use ggtts_voxcpm::generator::{Model, Output, Request, Settings};
use ggtts_voxcpm::noise::{Noise, Seeded};
use ggtts_voxcpm::tokenizer::Tokenizer;

const TEXTS: usize = 4;

fn run() -> Result<(), String> {
    let mut args = std::env::args().skip(1);
    let usage = "usage: voxcpm_rows MODEL.gguf TEXTS.txt [--rows 1,2,4] [--patches N] [--threads T]";
    let (Some(model_path), Some(texts_path)) = (args.next(), args.next()) else {
        return Err(usage.into());
    };
    let (mut rows, mut patches) = (vec![1usize, 2, 4], 24usize);
    let mut threads = std::thread::available_parallelism().map_or(4, |n| n.get() / 2).max(1);
    while let Some(flag) = args.next() {
        let value = args.next().ok_or(usage)?;
        let number = |v: &str| v.parse::<usize>().map_err(|_| format!("{flag}: {v} is not a number"));
        match flag.as_str() {
            "--rows" => rows = value.split(',').map(number).collect::<Result<_, _>>()?,
            "--patches" => patches = number(&value)?,
            "--threads" => threads = number(&value)?,
            _ => return Err(usage.into()),
        }
    }
    let header = ggtts_core::gguf_meta::header(Path::new(&model_path)).map_err(|e| format!("{model_path}: {e}"))?;
    let tokenizer = Tokenizer::from_header(&header).map_err(|e| e.to_string())?;
    let texts = std::fs::read_to_string(&texts_path).map_err(|e| format!("{texts_path}: {e}"))?;
    let tokens: Vec<Vec<u32>> = texts
        .lines()
        .filter(|l| !l.trim().is_empty())
        .take(TEXTS)
        .map(|l| tokenizer.request(l))
        .collect();
    if tokens.len() < TEXTS {
        return Err(format!(
            "{texts_path} holds {} texts and {TEXTS} are needed",
            tokens.len()
        ));
    }
    let model = Model::load(Path::new(&model_path), Backend::cpu(threads)?)?;
    let config = &model.config;
    let settings: Vec<Settings> = tokens
        .iter()
        .map(|t| Settings {
            // The stop is not obeyed, so every draw is exactly the cap.
            min_patches: usize::MAX,
            max_patches: patches,
            ..Settings::for_text(config, t.len())
        })
        .collect();
    let requests: Vec<Request<'_>> = tokens
        .iter()
        .zip(&settings)
        .map(|(tokens, settings)| Request {
            tokens,
            settings,
            prompt: None,
            primed: None,
        })
        .collect();
    let draw = |rows: usize| -> Result<(Vec<Output>, f64), String> {
        let mut seeded: Vec<Seeded> = (0..TEXTS).map(|i| Seeded(20261218 + i as u64)).collect();
        let mut noises: Vec<&mut dyn Noise> = seeded.iter_mut().map(|s| s as &mut dyn Noise).collect();
        let started = Instant::now();
        let outs = model
            .generate_rows(
                &requests,
                rows,
                &mut noises,
                &CancelSignal::new(),
                &mut |_, _, _| {},
                &mut |_, _| {},
            )?
            .ok_or("the draw was cancelled")?;
        Ok((outs, started.elapsed().as_secs_f64()))
    };
    println!(
        "{model_path}: {} threads, {TEXTS} texts of {patches} patches, {} flow steps at guidance {}",
        threads, settings[0].steps, settings[0].guidance
    );
    let audio_s = (TEXTS * patches) as f64 * config.seconds_per_patch();
    println!();
    println!(
        "| Rows | Flow head, a pass (ms) | a row | Language models, a pass (ms) | a row | Local encoder, a pass (ms) \
         | a row | All four texts (s) | Time / audio | Worst difference from solo |"
    );
    println!("|---|---|---|---|---|---|---|---|---|---|");
    let mut solo: Option<Vec<Output>> = None;
    for r in rows {
        let (outs, wall) = draw(r)?;
        // Each output's timings are its row's share of every pass it was in; a pass is a patch of every live row.
        let made = (TEXTS * patches) as f64;
        let steps = (TEXTS * (patches - 1)) as f64;
        let ms = |f: fn(&Output) -> std::time::Duration, n: f64| {
            outs.iter().map(|o| f(o).as_secs_f64()).sum::<f64>() * 1e3 / n
        };
        let (flow, lm, enc) = (
            ms(|o| o.timings.flow, made),
            ms(|o| o.timings.lm_step, steps),
            ms(|o| o.timings.encoder, steps),
        );
        let worst = match &solo {
            None => 0.0,
            Some(solo) => outs
                .iter()
                .zip(solo)
                .flat_map(|(a, b)| a.latents.iter().zip(&b.latents))
                .map(|(x, y)| (x - y).abs())
                .fold(0.0, f32::max),
        };
        let rf = r.min(TEXTS) as f64;
        println!(
            "| {r} | {:.1} | {:.1} | {:.1} | {:.1} | {:.1} | {:.1} | {:.2} | {:.2} | {} |",
            flow * rf,
            flow,
            lm * rf,
            lm,
            enc * rf,
            enc,
            wall,
            wall / audio_s,
            match solo {
                None => "the solo draw".to_string(),
                Some(_) => format!("{worst:.1e}"),
            }
        );
        if solo.is_none() {
            solo = Some(outs);
        }
    }
    Ok(())
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("voxcpm_rows: {e}");
            ExitCode::FAILURE
        }
    }
}
