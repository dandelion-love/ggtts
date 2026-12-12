//! What a batch of chunks buys end to end (#353): four chunks rendered one after another with [`Talker::generate`],
//! against the same four in one [`Talker::generate_batch`], and one chunk alone in a padded batch. Wall time per
//! generated frame, warm, the arms interleaved so drift hits each alike.
//!
//! ```text
//! batch_bench <talker.gguf> [--threads N] [--cp-threads N] [--iters N] [--frames N] [--rows N]
//! ```
//!
//! A chunk that ends early still waits in the batch for the longest, so the batch arm's time per frame includes the
//! dead rows it carried. The per-frame figure divides by frames generated, not by frames the batch ran.
//!
//! With `--rows` below four the batch arm draws the four chunks in groups of `rows` (`groups`), so `--rows 1` times
//! each chunk alone on a one-row graph against the same chunk through `Talker::generate` (#672: a live read draws its
//! first chunks alone). A graph takes at most `rows` chunks, so four in one call would be refused.
use std::ops::Range;
use std::path::Path;
use std::time::Instant;

use ggtts_core::cancel::CancelOutcome;
use ggtts_qwen3_tts::talker::{language_id, BatchChunk, Sampling, Talker};

const LINES: [&str; 4] = [
    "今日天氣好好，我哋一齊去海邊行下，順便食個午餐。",
    "呢間茶餐廳嘅奶茶好出名，排隊都要排成半個鐘。",
    "佢話聽日要早啲起身，趕第一班車返公司開會。",
    "落雨嘅時候，我最鍾意喺屋企睇書飲杯熱朱古力。",
];
const SEED: u64 = 20261204;

/// The slices of `chunks` chunks the batch arm draws, one `generate_batch` call each: groups of `rows`, in order.
fn groups(chunks: usize, rows: usize) -> Vec<Range<usize>> {
    assert!(rows > 0, "--rows must be at least 1");
    (0..chunks).step_by(rows).map(|i| i..(i + rows).min(chunks)).collect()
}

fn median(mut v: Vec<f64>) -> f64 {
    v.sort_by(|a, b| a.partial_cmp(b).unwrap());
    v[v.len() / 2]
}

fn main() {
    let all: Vec<String> = std::env::args().collect();
    let (mut threads, mut cp_threads, mut iters, mut frames, mut rows) = (4, 1, 3usize, 60i32, 4usize);
    let mut args = Vec::new();
    let mut rest = all[1..].iter();
    while let Some(a) = rest.next() {
        match a.as_str() {
            "--threads" => threads = rest.next().unwrap().parse().unwrap(),
            "--cp-threads" => cp_threads = rest.next().unwrap().parse().unwrap(),
            "--iters" => iters = rest.next().unwrap().parse().unwrap(),
            "--frames" => frames = rest.next().unwrap().parse().unwrap(),
            "--rows" => rows = rest.next().unwrap().parse().unwrap(),
            _ => args.push(a.clone()),
        }
    }
    assert!(args.len() == 1, "usage: see the file's header");
    let mut t = Talker::load(Path::new(&args[0]), threads).unwrap();
    t.set_cp_threads(Some(cp_threads));
    let speaker = t.default_speaker().unwrap();
    let lang = language_id("zh").unwrap();
    let ncb = t.config.n_codebooks as usize;
    println!(
        "batch_bench: talker {threads} threads, code predictor {cp_threads}, {rows} rows, {frames} frames cap, cpu {}",
        ggtts_ggml_sys::cpu_variant()
    );
    let chunks: Vec<BatchChunk<'_>> = LINES
        .iter()
        .enumerate()
        .map(|(i, l)| BatchChunk {
            text: l,
            instruction: None,
            seed: SEED + i as u64,
        })
        .collect();
    let (mut seq, mut bat, mut pad) = (Vec::new(), Vec::new(), Vec::new());
    for round in 0..=iters {
        let w = Instant::now();
        let mut n = 0;
        for c in &chunks {
            let g = t
                .generate(c.text, None, &speaker, lang, c.seed, frames, Sampling::default())
                .unwrap();
            n += g.codes.len() / ncb;
        }
        let s = w.elapsed().as_secs_f64() * 1e3;
        let w = Instant::now();
        let mut gs = Vec::new();
        for group in groups(chunks.len(), rows) {
            let out = t
                .generate_batch(
                    &chunks[group],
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
            let CancelOutcome::Completed(g) = out else { panic!() };
            gs.extend(g);
        }
        let b = w.elapsed().as_secs_f64() * 1e3;
        let nb: usize = gs.iter().map(|g| g.codes.len() / ncb).sum();
        let w = Instant::now();
        let out = t
            .generate_batch(
                &chunks[..1],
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
        let p = w.elapsed().as_secs_f64() * 1e3;
        let CancelOutcome::Completed(gp) = out else { panic!() };
        let np = gp[0].codes.len() / ncb;
        println!(
            "round {round}: one by one {n} frames {s:.0} ms ({:.1} ms/frame); batch {nb} frames {b:.0} ms ({:.1} \
             ms/frame, longest {}); padded single {np} frames {p:.0} ms ({:.1} ms/frame)",
            s / n as f64,
            b / nb as f64,
            gs.iter().map(|g| g.codes.len() / ncb).max().unwrap(),
            p / np as f64
        );
        if round > 0 {
            seq.push(s / n as f64);
            bat.push(b / nb as f64);
            pad.push(p / np as f64);
        }
    }
    let (s, b, p) = (median(seq), median(bat), median(pad));
    println!(
        "median ms/frame: one by one {s:.1}, batch {b:.1} ({:.2}x faster), padded single {p:.1} ({:.2}x one by one)",
        s / b,
        p / s
    );
}

#[cfg(test)]
mod tests {
    use super::groups;

    #[test]
    fn the_batch_arm_draws_the_chunks_in_groups_of_rows() {
        assert_eq!(groups(4, 4), vec![0..4]);
        assert_eq!(groups(4, 16), vec![0..4]);
        assert_eq!(groups(4, 1), vec![0..1, 1..2, 2..3, 3..4]);
        assert_eq!(groups(4, 3), vec![0..3, 3..4]);
        // Every group fits a graph of `rows` and every chunk is drawn once, in order.
        for rows in 1..=8 {
            let g = groups(4, rows);
            assert!(g.iter().all(|r| !r.is_empty() && r.len() <= rows), "{rows}");
            assert_eq!(g.into_iter().flatten().collect::<Vec<_>>(), vec![0, 1, 2, 3], "{rows}");
        }
    }
}
