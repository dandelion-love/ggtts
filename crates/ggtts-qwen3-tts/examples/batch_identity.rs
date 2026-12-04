//! Does a batch change a chunk's codes on this machine (#353)? Every line is generated alone with
//! [`Talker::generate`], then in batches of `--rows` in file order with [`Talker::generate_batch`], at the same seed
//! (`--seed` plus the line's index), and the two codes are compared. Codes decide the audio, so equal codes mean the
//! batch changes no sample.
//!
//! ```text
//! batch_identity <talker.gguf> <lines.tsv> [--threads N] [--cp-threads N] [--rows N] [--frames N] [--seed S] [--n N]
//! ```
//!
//! `lines.tsv` is tab-separated, the text in the last column. One line per input line is printed:
//! `id  frames-alone  frames-batched  same|differs  first-differing-frame`, then a count.
use std::path::Path;

use ggtts_core::cancel::CancelOutcome;
use ggtts_qwen3_tts::talker::{language_id, BatchChunk, Sampling, Talker};

fn main() {
    let all: Vec<String> = std::env::args().collect();
    let (mut threads, mut cp_threads, mut rows, mut frames, mut seed, mut n) =
        (4, 1, 4usize, 400i32, 20260905u64, usize::MAX);
    let mut args = Vec::new();
    let mut rest = all[1..].iter();
    while let Some(a) = rest.next() {
        let mut val = || rest.next().expect("a value").clone();
        match a.as_str() {
            "--threads" => threads = val().parse().unwrap(),
            "--cp-threads" => cp_threads = val().parse().unwrap(),
            "--rows" => rows = val().parse().unwrap(),
            "--frames" => frames = val().parse().unwrap(),
            "--seed" => seed = val().parse().unwrap(),
            "--n" => n = val().parse().unwrap(),
            _ => args.push(a.clone()),
        }
    }
    assert!(args.len() == 2, "usage: see the file's header");
    let lines: Vec<(String, String)> = std::fs::read_to_string(&args[1])
        .unwrap()
        .lines()
        .filter(|l| !l.trim().is_empty())
        .take(n)
        .map(|l| {
            let cols: Vec<&str> = l.split('\t').collect();
            (cols[0].to_string(), cols[cols.len() - 1].to_string())
        })
        .collect();
    let mut t = Talker::load(Path::new(&args[0]), threads).unwrap();
    t.set_cp_threads(Some(cp_threads));
    let speaker = t.default_speaker().unwrap();
    let lang = language_id("zh").unwrap();
    let ncb = t.config.n_codebooks as usize;
    println!(
        "batch_identity: {} lines, talker {threads} threads, code predictor {cp_threads}, {rows} rows, cap {frames}, \
         seed {seed}+i, cpu {}",
        lines.len(),
        ggtts_ggml_sys::cpu_variant()
    );
    let chunks: Vec<BatchChunk<'_>> = lines
        .iter()
        .enumerate()
        .map(|(i, (_, text))| BatchChunk {
            text,
            instruction: None,
            seed: seed + i as u64,
        })
        .collect();
    let alone: Vec<Vec<i32>> = chunks
        .iter()
        .map(|c| {
            t.generate(c.text, None, &speaker, lang, c.seed, frames, Sampling::default())
                .unwrap()
                .codes
        })
        .collect();
    let mut batched: Vec<Vec<i32>> = Vec::new();
    for group in chunks.chunks(rows) {
        let out = t
            .generate_batch(
                group,
                &speaker,
                lang,
                frames,
                Sampling::default(),
                rows,
                &mut |_, _| {},
                &mut |_, _| {},
                None,
            )
            .unwrap();
        let CancelOutcome::Completed(gs) = out else {
            panic!("not cancelled, yet stopped")
        };
        batched.extend(gs.into_iter().map(|g| g.codes));
    }
    let mut same = 0;
    for (i, (id, _)) in lines.iter().enumerate() {
        let (a, b) = (&alone[i], &batched[i]);
        let first = a
            .chunks(ncb)
            .zip(b.chunks(ncb))
            .position(|(x, y)| x != y)
            .or_else(|| (a.len() != b.len()).then(|| a.len().min(b.len()) / ncb));
        match first {
            None => {
                same += 1;
                println!("{id}\t{}\t{}\tsame\t-", a.len() / ncb, b.len() / ncb);
            }
            Some(f) => println!("{id}\t{}\t{}\tdiffers\t{f}", a.len() / ncb, b.len() / ncb),
        }
    }
    println!("identical: {same} of {} lines", lines.len());
}
