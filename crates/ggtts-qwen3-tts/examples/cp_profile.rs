//! Where one code-predictor frame's time goes, on the engine's own graphs (#585):
//!
//! ```text
//! cp_profile <talker.gguf> [--threads N] [--iters N] [--observed N] [--frame F]
//! ```
//!
//! It renders a line until frame `F` (default 12), so the predictor works from a real talker state, and there:
//!
//! 1. **Replayed frame:** times the default predictor (the 15 graphs built once per load and replayed), `--iters`
//!    times. This is what a render pays.
//! 2. **Scheduled steps:** runs the same 15 steps through the scheduler, one graph built and allocated per step (the
//!    prefill, then codebooks 1 to 14 one row at a time), `--iters` times, and prints each step's median. The
//!    difference from (1) is what building and scheduling a graph per step costs.
//! 3. **Observed nodes:** the same scheduled steps `--observed` times with the scheduler's evaluation callback on, so
//!    every node runs on its own and is timed from start to end. Nodes are grouped: the layers' products (attention
//!    Q/K/V/O and FFN), the heads, the 1.7B's projection into the predictor, the attention over the cache (its
//!    products, softmax and the cache write), the embedding lookups, and the rest (norms, RoPE, adds, SiLU). The
//!    attention is also given per step, which is how the cache's growth shows. Observing every node adds a fixed cost
//!    per node, so the groups' sum is above (2); the shares are what this part is for.
use std::collections::BTreeMap;
use std::ffi::CStr;
use std::path::Path;
use std::sync::Mutex;
use std::time::Instant;

use ggtts_ggml_sys as g;
use ggtts_qwen3_tts::talker::{language_id, CodePredictor, GraphCodePredictor, Philox, Sampling, Talker, TalkerModel};

const LINE: &str = "今日天氣好好，我哋一齊去海邊行下，順便食個午餐，然後返屋企休息一陣先。";
const SEED: u64 = 20261129;
const STEPS: usize = 15;

#[derive(Default)]
struct Observed {
    on: bool,
    step: usize,
    started: Option<Instant>,
    /// group -> ns
    groups: BTreeMap<&'static str, u128>,
    /// group -> nodes
    nodes: BTreeMap<&'static str, u64>,
    /// step -> attention ns
    attention: [u128; STEPS],
}

static OBS: Mutex<Option<Observed>> = Mutex::new(None);

unsafe fn name(t: *mut g::ggml_tensor) -> String {
    if t.is_null() {
        return String::new();
    }
    CStr::from_ptr(g::ggml_get_name(t)).to_string_lossy().into_owned()
}

unsafe fn group(t: *mut g::ggml_tensor) -> &'static str {
    let op = (*t).op;
    if op == g::GGML_OP_MUL_MAT {
        let w = name((*t).src[0]);
        return if w.contains("lm_head") {
            "heads"
        } else if w.contains("mtp_proj") || w.contains("small_to_mtp") {
            "projection into the predictor"
        } else if w.contains("attn_") {
            "layers: attention Q/K/V/O products"
        } else if w.contains("ffn_") {
            "layers: FFN products"
        } else {
            "attention over the cache"
        };
    }
    if op == g::GGML_OP_SOFT_MAX || op == g::GGML_OP_CPY || op == g::GGML_OP_SET_ROWS || op == g::GGML_OP_FLASH_ATTN_EXT
    {
        return "attention over the cache";
    }
    if op == g::GGML_OP_GET_ROWS {
        return "embedding lookups";
    }
    if op == g::GGML_OP_VIEW || op == g::GGML_OP_RESHAPE || op == g::GGML_OP_PERMUTE || op == g::GGML_OP_TRANSPOSE {
        return "views (no work)";
    }
    "other ops (norms, RoPE, adds, SiLU, concat)"
}

unsafe extern "C" fn observe(t: *mut g::ggml_tensor, ask: bool, _user: *mut std::os::raw::c_void) -> bool {
    let mut guard = OBS.lock().unwrap();
    let Some(o) = guard.as_mut() else { return true };
    if !o.on {
        return !ask;
    }
    if ask {
        o.started = Some(Instant::now());
        return true;
    }
    if let Some(t0) = o.started.take() {
        let ns = t0.elapsed().as_nanos();
        let gr = group(t);
        *o.groups.entry(gr).or_default() += ns;
        *o.nodes.entry(gr).or_default() += 1;
        if gr == "attention over the cache" {
            o.attention[o.step] += ns;
        }
    }
    true
}

fn median(mut v: Vec<f64>) -> f64 {
    v.sort_by(|a, b| a.partial_cmp(b).unwrap());
    if v.is_empty() {
        f64::NAN
    } else {
        v[v.len() / 2]
    }
}

struct Profile {
    frame: usize,
    seen: usize,
    iters: usize,
    observed: usize,
}

impl Profile {
    /// The 15 steps through the scheduler: the prefill, then codebooks 1 to 14 one row each. Returns each step's ms.
    fn scheduled(model: &mut TalkerModel, hidden: &[f32], cb0: i32, codes: &[i32]) -> Vec<f64> {
        let mut ms = Vec::with_capacity(STEPS);
        let t = Instant::now();
        model.cp_prefill_with_hidden(hidden, cb0).unwrap();
        ms.push(t.elapsed().as_secs_f64() * 1e3);
        for j in 1..STEPS {
            if let Some(o) = OBS.lock().unwrap().as_mut() {
                o.step = j;
            }
            let t = Instant::now();
            model.cp_verify(j, &[codes[j - 1]]).unwrap();
            ms.push(t.elapsed().as_secs_f64() * 1e3);
        }
        if let Some(o) = OBS.lock().unwrap().as_mut() {
            o.step = 0;
        }
        ms
    }
}

impl CodePredictor for Profile {
    fn predict(
        &mut self,
        model: &mut TalkerModel,
        hidden: &[f32],
        cb0: i32,
        sampling: Sampling,
        rng: &mut Philox,
        cancel: Option<&ggtts_core::cancel::CancelSignal>,
    ) -> Result<Option<Vec<i32>>, ggtts_core::engine::EngineError> {
        self.seen += 1;
        if self.seen != self.frame {
            return GraphCodePredictor.predict(model, hidden, cb0, sampling, rng, cancel);
        }
        // 1. The replayed frame, as a render runs it. One warm-up.
        let mut replayed = Vec::new();
        let mut codes = Vec::new();
        for i in 0..=self.iters {
            let mut r = *rng; // the same draws every time, so every run predicts the same codes
            let t = Instant::now();
            codes = GraphCodePredictor
                .predict(model, hidden, cb0, sampling, &mut r, None)?
                .unwrap();
            if i > 0 {
                replayed.push(t.elapsed().as_secs_f64() * 1e3);
            }
        }
        // 2. The same steps through the scheduler, a graph built per step. One warm-up.
        let mut per_step: Vec<Vec<f64>> = vec![Vec::new(); STEPS];
        for i in 0..=self.iters {
            let ms = Self::scheduled(model, hidden, cb0, &codes);
            if i > 0 {
                for (s, m) in ms.into_iter().enumerate() {
                    per_step[s].push(m);
                }
            }
        }
        // 3. Observed.
        unsafe { g::ggml_backend_sched_set_eval_callback(model.cpu_sched(), Some(observe), std::ptr::null_mut()) };
        *OBS.lock().unwrap() = Some(Observed::default());
        let mut observed_wall = Vec::new();
        for _ in 0..self.observed {
            OBS.lock().unwrap().as_mut().unwrap().on = true;
            let ms = Self::scheduled(model, hidden, cb0, &codes);
            OBS.lock().unwrap().as_mut().unwrap().on = false;
            observed_wall.push(ms.iter().sum::<f64>());
        }
        unsafe { g::ggml_backend_sched_set_eval_callback(model.cpu_sched(), None, std::ptr::null_mut()) };
        let obs = OBS.lock().unwrap().take().unwrap();

        let rep = median(replayed);
        let steps: Vec<f64> = per_step.into_iter().map(median).collect();
        let sched: f64 = steps.iter().sum();
        println!(
            "frame {}: replayed {rep:.2} ms ({:.2} a step)",
            self.frame,
            rep / STEPS as f64
        );
        println!(
            "scheduled, a graph built per step: {sched:.2} ms, so building and scheduling cost {:.2} ms a frame ({:.0}%)",
            sched - rep,
            (sched - rep) / sched * 100.0
        );
        println!(
            "  per step (ms): {}",
            steps.iter().map(|m| format!("{m:.2}")).collect::<Vec<_>>().join(" ")
        );
        let n = self.observed as f64;
        let total: u128 = obs.groups.values().sum();
        println!(
            "observed ({} runs): {:.2} ms a frame of node time, {:.2} ms wall with the observer",
            self.observed,
            total as f64 / 1e6 / n,
            median(observed_wall)
        );
        let mut rows: Vec<_> = obs.groups.iter().collect();
        rows.sort_by(|a, b| b.1.cmp(a.1));
        for (gr, ns) in rows {
            println!(
                "  {:>7.2} ms a frame  {:>5.1}%  {:>5} nodes a frame  {gr}",
                *ns as f64 / 1e6 / n,
                *ns as f64 / total as f64 * 100.0,
                obs.nodes[gr] as f64 / n
            );
        }
        println!(
            "  attention over the cache per step (ms): {}",
            obs.attention
                .iter()
                .map(|ns| format!("{:.3}", *ns as f64 / 1e6 / n))
                .collect::<Vec<_>>()
                .join(" ")
        );
        Ok(Some(codes))
    }
}

fn main() {
    let all: Vec<String> = std::env::args().collect();
    let (mut threads, mut iters, mut observed, mut frame) = (4, 20usize, 5usize, 12usize);
    let mut args = Vec::new();
    let mut rest = all[1..].iter();
    while let Some(a) = rest.next() {
        match a.as_str() {
            "--threads" => threads = rest.next().unwrap().parse().unwrap(),
            "--iters" => iters = rest.next().unwrap().parse().unwrap(),
            "--observed" => observed = rest.next().unwrap().parse().unwrap(),
            "--frame" => frame = rest.next().unwrap().parse().unwrap(),
            _ => args.push(a.clone()),
        }
    }
    assert!(args.len() == 1, "usage: see the file's header");
    let mut talker = Talker::load(Path::new(&args[0]), threads).unwrap();
    let speaker = talker.speaker_names()[0].clone();
    println!(
        "cp_profile: {}, {threads} threads, cpu {}, repack {}",
        args[0],
        g::cpu_variant(),
        std::env::var("GGTTS_CPU_REPACK").unwrap_or_else(|_| "default".into())
    );
    talker.set_code_predictor(Box::new(Profile {
        frame,
        seen: 0,
        iters,
        observed,
    }));
    talker
        .generate(
            LINE,
            None,
            &speaker,
            language_id("zh").unwrap(),
            SEED,
            frame as i32 + 1,
            Sampling::default(),
        )
        .unwrap();
}
