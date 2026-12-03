//! The code predictor's k-row verify pass, timed against one row (#722), and where a speculative frame's time goes:
//!
//! ```text
//! cp_verify_bench <talker.gguf> [--threads N] [--iters N] [--rows 1,2,4,8] [--dump FILE]
//! cp_verify_bench <talker.gguf> --spec K [--offsets FILE] [--threads N]
//! ```
//!
//! **Rows mode** loads the talker, generates one frame to reach a real code-predictor state, then times
//! [`TalkerModel::cp_verify`] at each row count from that state, `--iters` times each, interleaving the counts so
//! drift hits every count alike. It prints the median ms of each count and its ratio to one row: the cost of a k-row
//! pass in one-row passes. `--dump` writes the largest count's rows (f32 logits) from the same state, for comparing
//! kernels' outputs.
//!
//! **Spec mode** renders one line with the default predictor (replayed graphs), then with the speculative predictor
//! at `K` (with `--offsets`, the head drafter's trained offsets), and prints the default's code-predictor ms per
//! frame beside the speculative one's, split into prefill, draft, verify and accept ([`SpeculativeTimes`]).
//!
//! Repack (`GGTTS_CPU_REPACK=0`), the CPU variant (`GGTTS_CPU_VARIANT`), the extra buffer type
//! (`GGTTS_CPU_EXTRA_BUFT`) and the repack prefix (`GGTTS_CPU_REPACK_PREFIX`) are the engine's own switches, so the
//! same binary measures each placement.
use std::cell::RefCell;
use std::path::Path;
use std::rc::Rc;
use std::time::Instant;

use ggtts_qwen3_tts::talker::{
    language_id, CodePredictor, GraphCodePredictor, HeadDrafter, Philox, Sampling, SpeculativeCodePredictor,
    SpeculativeTimes, Talker, TalkerModel,
};

const LINE: &str = "今日天氣好好，我哋一齊去海邊行下，順便食個午餐，然後返屋企休息一陣先。";
const SEED: u64 = 20261129;

struct Bench {
    rows: Vec<usize>,
    iters: usize,
    done: bool,
    out: Rc<RefCell<Vec<(usize, f64)>>>,
    dump: Option<String>,
}

fn median(mut v: Vec<f64>) -> f64 {
    v.sort_by(|a, b| a.partial_cmp(b).unwrap());
    v[v.len() / 2]
}

impl CodePredictor for Bench {
    fn predict(
        &mut self,
        model: &mut TalkerModel,
        hidden: &[f32],
        cb0: i32,
        sampling: Sampling,
        rng: &mut Philox,
        cancel: Option<&ggtts_core::cancel::CancelSignal>,
    ) -> Result<Option<Vec<i32>>, ggtts_core::engine::EngineError> {
        if !self.done {
            self.done = true;
            let mut times: Vec<Vec<f64>> = vec![Vec::new(); self.rows.len()];
            // Warm up every count once, then interleave.
            for round in 0..=self.iters {
                for (i, &k) in self.rows.iter().enumerate() {
                    model.cp_prefill_with_hidden(hidden, cb0)?;
                    let inputs: Vec<i32> = (0..k as i32).collect();
                    let t = Instant::now();
                    let (rows, _) = model.cp_verify(1, &inputs)?;
                    let ms = t.elapsed().as_secs_f64() * 1e3;
                    assert_eq!(rows.len(), k);
                    if round > 0 {
                        times[i].push(ms);
                    }
                }
            }
            if let Some(path) = &self.dump {
                let k = *self.rows.iter().max().unwrap();
                model.cp_prefill_with_hidden(hidden, cb0)?;
                let (rows, _) = model.cp_verify(1, &(0..k as i32).collect::<Vec<_>>())?;
                let bytes: Vec<u8> = rows.iter().flatten().flat_map(|x| x.to_le_bytes()).collect();
                std::fs::write(path, bytes).unwrap();
            }
            let mut out = self.out.borrow_mut();
            for (i, &k) in self.rows.iter().enumerate() {
                out.push((k, median(times[i].clone())));
            }
        }
        GraphCodePredictor.predict(model, hidden, cb0, sampling, rng, cancel)
    }
}

/// Render the line once and return (frames, code-predictor ms per frame by the engine's own timer).
fn render(talker: &mut Talker, speaker: &str) -> (u64, f64) {
    talker.take_component_times();
    let g = talker
        .generate(
            LINE,
            None,
            speaker,
            language_id("zh").unwrap(),
            SEED,
            600,
            Sampling::default(),
        )
        .unwrap();
    let frames = (g.codes.len() / 16) as u64;
    let ct = talker.take_component_times().unwrap();
    (frames, ct.code_predictor_ns as f64 / 1e6 / frames as f64)
}

fn spec_mode(talker: &mut Talker, speaker: &str, k: usize, offsets: Option<String>) {
    let offsets = offsets.map(|p| Rc::new(talker.load_draft_offsets(Path::new(&p)).unwrap()));
    let (f0, ms0) = render(talker, speaker);
    println!("default: {f0} frames, code predictor {ms0:.3} ms per frame");
    let pred = SpeculativeCodePredictor::new(k, Box::new(HeadDrafter { greedy: false, offsets }));
    let (stats, times) = (pred.stats.clone(), pred.times.clone());
    talker.set_code_predictor(Box::new(pred));
    let (f, ms) = render(talker, speaker);
    talker.set_code_predictor(Box::new(GraphCodePredictor));
    let (s, tm): (_, SpeculativeTimes) = (stats.borrow().clone(), *times.borrow());
    let per = |x: u64| x as f64 / 1e6 / f as f64;
    println!(
        "spec K={k}: {f} frames, {:.3} codes per pass, {:.2} passes per frame, code predictor {ms:.3} ms per frame ({:.3}x default)",
        s.codes_per_pass().unwrap_or(0.0),
        s.passes as f64 / f as f64,
        ms / ms0
    );
    println!(
        "ms per frame: prefill {:.3}  draft {:.3}  verify {:.3} ({:.3} per pass)  accept {:.3}",
        per(tm.prefill_ns),
        per(tm.draft_ns),
        per(tm.verify_ns),
        tm.verify_ns as f64 / 1e6 / s.passes as f64,
        per(tm.accept_ns)
    );
}

fn main() {
    let all: Vec<String> = std::env::args().collect();
    let (mut threads, mut iters, mut rows, mut dump) = (4, 30usize, vec![1usize, 2, 4, 8], None);
    let (mut spec, mut offsets): (Option<usize>, Option<String>) = (None, None);
    let mut args = Vec::new();
    let mut rest = all[1..].iter();
    while let Some(a) = rest.next() {
        match a.as_str() {
            "--threads" => threads = rest.next().unwrap().parse().unwrap(),
            "--iters" => iters = rest.next().unwrap().parse().unwrap(),
            "--rows" => rows = rest.next().unwrap().split(',').map(|r| r.parse().unwrap()).collect(),
            "--dump" => dump = rest.next().cloned(),
            "--spec" => spec = rest.next().map(|k| k.parse().unwrap()),
            "--offsets" => offsets = rest.next().cloned(),
            _ => args.push(a.clone()),
        }
    }
    assert!(args.len() == 1, "usage: see the file's header");
    assert!(rows.iter().all(|&k| (1..=14).contains(&k)), "rows are 1 to 14");
    let mut talker = Talker::load(Path::new(&args[0]), threads).unwrap();
    let speaker = talker.speaker_names()[0].clone();
    println!(
        "cp_verify_bench: {threads} threads, cpu {}, repack {}",
        ggtts_ggml_sys::cpu_variant(),
        std::env::var("GGTTS_CPU_REPACK").unwrap_or_else(|_| "default".into())
    );
    if let Some(k) = spec {
        spec_mode(&mut talker, &speaker, k, offsets);
        return;
    }
    let out = Rc::new(RefCell::new(Vec::new()));
    talker.set_code_predictor(Box::new(Bench {
        rows,
        iters,
        done: false,
        out: out.clone(),
        dump,
    }));
    talker
        .generate(
            LINE,
            None,
            &speaker,
            language_id("zh").unwrap(),
            SEED,
            2,
            Sampling::default(),
        )
        .unwrap();
    let out = out.borrow();
    let one = out.iter().find(|(k, _)| *k == 1).map(|(_, ms)| *ms);
    for (k, ms) in out.iter() {
        let ratio = one.map_or(String::from("-"), |o| format!("{:.2}", ms / o));
        println!("k={k}\t{ms:.3} ms\t{ratio} one-row passes (median of {iters})");
    }
}
