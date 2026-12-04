//! What a batch of N chunks costs per step, against one chunk (#353): the talker's forward and one code-predictor
//! pass at 1..N rows on the loaded weights, warm, the row counts interleaved so drift hits each alike.
//!
//! ```text
//! rows_bench <talker.gguf> [--threads N] [--cp-threads N] [--iters N] [--rows 1,2,3,4]
//! ```
//!
//! **Talker:** [`TalkerModel::prefill_hidden`] of N identical rows from position 0, the step's weight products at N
//! rows. Its attention covers N positions, not a real step's context; on the code predictor that part is about 2% of
//! a pass. **Code predictor:** [`TalkerModel::cp_verify`] of N rows from a real state after one generated frame, as
//! `cp_verify_bench` times it. Rows are copies of one input: this measures cost, not output.
use std::cell::RefCell;
use std::path::Path;
use std::rc::Rc;
use std::time::Instant;

use ggtts_qwen3_tts::talker::{language_id, CodePredictor, GraphCodePredictor, Philox, Sampling, Talker, TalkerModel};

const LINE: &str = "今日天氣好好，我哋一齊去海邊行下，順便食個午餐，然後返屋企休息一陣先。";

fn median(mut v: Vec<f64>) -> f64 {
    v.sort_by(|a, b| a.partial_cmp(b).unwrap());
    v[v.len() / 2]
}

struct CpBench {
    rows: Vec<usize>,
    iters: usize,
    done: bool,
    out: Rc<RefCell<Vec<Vec<f64>>>>,
}

impl CodePredictor for CpBench {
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
            let mut times = vec![Vec::new(); self.rows.len()];
            for round in 0..=self.iters {
                for (i, &k) in self.rows.iter().enumerate() {
                    model.cp_prefill_with_hidden(hidden, cb0)?;
                    let inputs = vec![7i32; k];
                    let t = Instant::now();
                    let (rows, _) = model.cp_verify(1, &inputs)?;
                    let ms = t.elapsed().as_secs_f64() * 1e3;
                    assert_eq!(rows.len(), k);
                    if round > 0 {
                        times[i].push(ms);
                    }
                }
            }
            *self.out.borrow_mut() = times;
        }
        GraphCodePredictor.predict(model, hidden, cb0, sampling, rng, cancel)
    }
}

fn report(what: &str, rows: &[usize], times: &[Vec<f64>]) {
    let one = median(times[0].clone());
    for (i, &k) in rows.iter().enumerate() {
        let m = median(times[i].clone());
        let mut s = times[i].clone();
        s.sort_by(|a, b| a.partial_cmp(b).unwrap());
        println!(
            "{what}\trows={k}\tmedian {m:.3} ms\tp10 {:.3}\tp90 {:.3}\t{:.2}x one row\t{:.3} ms per row",
            s[s.len() / 10],
            s[s.len() * 9 / 10],
            m / one,
            m / k as f64
        );
    }
}

fn main() {
    let all: Vec<String> = std::env::args().collect();
    let (mut threads, mut cp_threads, mut iters, mut rows) = (4, 1, 30usize, vec![1usize, 2, 3, 4]);
    let mut args = Vec::new();
    let mut rest = all[1..].iter();
    while let Some(a) = rest.next() {
        match a.as_str() {
            "--threads" => threads = rest.next().unwrap().parse().unwrap(),
            "--cp-threads" => cp_threads = rest.next().unwrap().parse().unwrap(),
            "--iters" => iters = rest.next().unwrap().parse().unwrap(),
            "--rows" => rows = rest.next().unwrap().split(',').map(|r| r.parse().unwrap()).collect(),
            _ => args.push(a.clone()),
        }
    }
    assert!(
        args.len() == 1 && rows[0] == 1,
        "usage: see the file's header; --rows starts at 1"
    );
    let mut talker = Talker::load(Path::new(&args[0]), threads).unwrap();
    talker.set_cp_threads(Some(cp_threads));
    println!(
        "rows_bench: talker {threads} threads, code predictor {cp_threads}, cpu {}, repack {}",
        ggtts_ggml_sys::cpu_variant(),
        std::env::var("GGTTS_CPU_REPACK").unwrap_or_else(|_| "default".into())
    );
    let speaker = talker.speaker_names()[0].clone();
    // Code predictor first, from a real state.
    let out = Rc::new(RefCell::new(Vec::new()));
    talker.set_code_predictor(Box::new(CpBench {
        rows: rows.clone(),
        iters,
        done: false,
        out: out.clone(),
    }));
    talker
        .generate(
            LINE,
            None,
            &speaker,
            language_id("zh").unwrap(),
            20261129,
            2,
            Sampling::default(),
        )
        .unwrap();
    report("cp", &rows, &out.borrow());
    // Talker forward at N rows.
    let h = talker.config.hidden_size as usize;
    let base: Vec<f32> = (0..h)
        .map(|i| ((i * 7919 % 1000) as f32 / 1000.0 - 0.5) * 0.1)
        .collect();
    let mut times = vec![Vec::new(); rows.len()];
    for round in 0..=iters {
        for (i, &k) in rows.iter().enumerate() {
            let embd: Vec<f32> = (0..k).flat_map(|_| base.iter().copied()).collect();
            let t = Instant::now();
            let out = talker.prefill_hidden(&embd, k, None).unwrap();
            let ms = t.elapsed().as_secs_f64() * 1e3;
            assert_eq!(out.len(), k * h);
            if round > 0 {
                times[i].push(ms);
            }
        }
    }
    report("talker", &rows, &times);
}
