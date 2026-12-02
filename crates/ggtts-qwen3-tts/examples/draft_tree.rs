//! Drafter acceptance offline, from `cp_dump` output (#724): the paper's per-distance offsets, the trees a node budget
//! buys, and the codes per pass each drafter and tree gives on held-out frames.
//!
//! ```text
//! draft_tree train-bias <train-dump> <out.safetensors> [--distances D] [--frames N] [--epochs E] [--lr X] [--threads T]
//! draft_tree measure <calibration-dump> <heldout-dump> <out-dir> [--offsets FILE] [--name NAME] [--depth D]
//!            [--budgets 4,8,16,32] [--frames N] [--threads T]
//! draft_tree stamp <dump> <offsets.safetensors> <out.safetensors>
//! ```
//!
//! **`stamp`** copies an offsets file trained before offsets recorded their talker, adding the dump's `head_probe` to
//! its metadata so the engine will load it against that talker.
//!
//! **`train-bias`** fits the drafter of position-aware RVQ speculation (arXiv 2609.37007): one constant vector `b_d`
//! per draft distance `d`, shared by every code, so the head of code `j` drafts from `h_{j-d} + b_d`. Trained as the
//! paper trains it, by cross-entropy of the frozen head's softmax against the dump's codes, with Adam. Written as
//! `draft.{j}.{d}.bias` tensors with the talker's `head_probe` in the metadata, so the engine loads it as drafter
//! offsets (`load.subtalker_draft_offsets`).
//!
//! **`measure`** reads, for every held-out frame and every pass start `s`, where the frame's own code at each draft
//! depth `d` ranks among the drafter's candidates (the head of code `s - 1 + d` on the row that gave code `s - 1`,
//! moved by the offsets if given). A tree verify samples each code from the predictor with the default predictor's own
//! uniform and descends while the sample is a drafted child ([`ggtts_qwen3_tts::talker::TreeShape`]), so a pass
//! commits its first code and then one more per matched depth, and the codes are the default predictor's. The frame's
//! codes in the dump are those samples, so walking them down a tree gives the codes per pass the engine would get with
//! the same drafter (the heads here are the dump's f32 copy of the engine's q8 heads, so a near tie can rank
//! differently). Sampled schemes use the dump's teacher distributions: a sampled tree's codes per pass come from the
//! probability that multi-round speculative sampling accepts one of `m` drafts per node, and its branching per budget
//! is written as `sampled-tree-<N>.json`, the shape `load.subtalker_draft_tree` reads. Ranked trees are grown from the
//! calibration dump's rank statistics: each budget `N` keeps the `N` paths of highest estimated probability, depth at
//! most `D`. Written to `<out-dir>`: `tree-<N>.json` and `sampled-tree-<N>.json` per budget (the shapes the engine
//! reads) and `report.json`, the table below as numbers.
//!
//! Codes per pass counts the prefill's code as its own pass, as `SpeculativeStats::codes_per_pass` does:
//! `15 × frames / (passes + frames)`. A chain of `K - 1` top-1 drafts is the tree `[[0], [0, 0], ...]`.
// Frames, pass starts and depths index fixed-size tables, which index arithmetic reads more plainly than iterators.
#![allow(clippy::needless_range_loop)]

use std::collections::{BinaryHeap, HashSet};
use std::fs::File;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use ggtts_qwen3_tts::talker::DraftOffsets;

/// Residual codes per frame (`out[0]` to `out[14]`).
const N: usize = 15;
/// Ranks at or past this are a miss: no budget here spends that many nodes on one depth.
const MAX_RANK: u8 = 64;
/// Teacher slots per code in `teacher.bin`.
const SLOTS: usize = 64;
/// Sampled drafts per node the sampled tree considers: `alpha[m - 1]` is the acceptance with `m`.
const MAX_SAMPLED: usize = 8;

struct Dump {
    frames: usize,
    hidden: usize,
    vocab: usize,
    /// `[frame][row 0..15][hidden]`, f16 as written.
    rows: Vec<u16>,
    /// `[frame][16]`: codebook 0, then `out[0..15]`.
    codes: Vec<i32>,
    /// `[head][hidden][vocab]`: head `j` applied to each basis vector.
    heads: Vec<f32>,
    /// `[frame][code][slot]`: the sub-talker's filtered distribution for each code, as `(index, p)`, largest first.
    teacher: Vec<(i32, f32)>,
    temperature: f32,
    top_k: usize,
}

fn f16_to_f32(h: u16) -> f32 {
    let sign = ((h as u32) & 0x8000) << 16;
    let exp = ((h >> 10) & 0x1f) as u32;
    let man = (h & 0x3ff) as u32;
    let bits = match (exp, man) {
        (0, 0) => sign,
        (0, m) => {
            let mut e = 113u32;
            let mut m = m;
            while m & 0x400 == 0 {
                m <<= 1;
                e -= 1;
            }
            sign | (e << 23) | ((m & 0x3ff) << 13)
        }
        (31, 0) => sign | 0x7f80_0000,
        (31, m) => sign | 0x7f80_0000 | (m << 13),
        (e, m) => sign | ((e + 112) << 23) | (m << 13),
    };
    f32::from_bits(bits)
}

fn read_prefix(path: &Path, bytes: usize) -> Vec<u8> {
    let mut f = File::open(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    let mut v = vec![0u8; bytes];
    f.read_exact(&mut v)
        .unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    v
}

impl Dump {
    /// The first `limit` frames of the dump in `dir` (all of them when `None`).
    fn load(dir: &Path, limit: Option<usize>) -> Self {
        let meta: serde_json::Value =
            serde_json::from_slice(&std::fs::read(dir.join("meta.json")).expect("meta.json")).expect("meta.json");
        let all = meta["frames"].as_u64().unwrap() as usize;
        let hidden = meta["hidden"].as_u64().unwrap() as usize;
        let vocab = meta["vocab"].as_u64().unwrap() as usize;
        let frames = limit.map_or(all, |l| l.min(all));
        let rows = read_prefix(&dir.join("hidden.f16"), frames * N * hidden * 2)
            .chunks_exact(2)
            .map(|b| u16::from_le_bytes([b[0], b[1]]))
            .collect();
        let codes = read_prefix(&dir.join("codes.i32"), frames * 16 * 4)
            .chunks_exact(4)
            .map(|b| i32::from_le_bytes(b.try_into().unwrap()))
            .collect();
        let heads = std::fs::read(dir.join("heads.f32"))
            .expect("heads.f32")
            .chunks_exact(4)
            .map(|b| f32::from_le_bytes(b.try_into().unwrap()))
            .collect::<Vec<f32>>();
        assert_eq!(
            heads.len(),
            N * hidden * vocab,
            "heads.f32 is not 15 heads of {hidden} by {vocab}"
        );
        let slots = meta["teacher_slots"].as_u64().unwrap_or(64) as usize;
        assert_eq!(
            slots, SLOTS,
            "teacher.bin has {slots} slots per code, this tool reads {SLOTS}"
        );
        let teacher = read_prefix(&dir.join("teacher.bin"), frames * N * SLOTS * 8)
            .chunks_exact(8)
            .map(|b| {
                (
                    i32::from_le_bytes(b[..4].try_into().unwrap()),
                    f32::from_le_bytes(b[4..].try_into().unwrap()),
                )
            })
            .collect();
        assert!(
            meta["top_p"].as_f64().unwrap_or(1.0) >= 1.0,
            "the dump's sampler uses top-p, which this tool's q does not apply"
        );
        Dump {
            frames,
            hidden,
            vocab,
            rows,
            codes,
            heads,
            teacher,
            temperature: meta["temperature"].as_f64().unwrap() as f32,
            top_k: meta["top_k"].as_u64().unwrap() as usize,
        }
    }

    fn row(&self, f: usize, r: usize) -> Vec<f32> {
        let at = (f * N + r) * self.hidden;
        self.rows[at..at + self.hidden].iter().map(|&h| f16_to_f32(h)).collect()
    }

    fn out(&self, f: usize, i: usize) -> i32 {
        self.codes[f * 16 + 1 + i]
    }

    /// Head `j`'s logits on `x`.
    fn logits(&self, j: usize, x: &[f32]) -> Vec<f32> {
        let (hs, v) = (self.hidden, self.vocab);
        let m = &self.heads[j * hs * v..(j + 1) * hs * v];
        let mut l = vec![0f32; v];
        for (i, &xi) in x.iter().enumerate() {
            if xi != 0.0 {
                for (o, &w) in l.iter_mut().zip(&m[i * v..(i + 1) * v]) {
                    *o += xi * w;
                }
            }
        }
        l
    }

    /// The sub-talker's filtered distribution for `out[i]` of frame `f`, as the dump recorded it.
    fn teacher(&self, f: usize, i: usize) -> &[(i32, f32)] {
        let at = (f * N + i) * SLOTS;
        let t = &self.teacher[at..at + SLOTS];
        let n = t.iter().position(|&(idx, _)| idx < 0).unwrap_or(SLOTS);
        &t[..n]
    }

    /// `q`, the sampler's filtered distribution over `logits` (temperature, then top-k), as `(index, q)`.
    fn filtered(&self, logits: &[f32]) -> Vec<(usize, f32)> {
        let mut idx: Vec<usize> = (0..logits.len()).collect();
        let k = self.top_k.min(idx.len()).max(1);
        idx.select_nth_unstable_by(k - 1, |a, b| logits[*b].total_cmp(&logits[*a]));
        idx.truncate(k);
        let max = idx.iter().map(|&i| logits[i]).fold(f32::NEG_INFINITY, f32::max);
        let w: Vec<f32> = idx
            .iter()
            .map(|&i| ((logits[i] - max) / self.temperature).exp())
            .collect();
        let z: f32 = w.iter().sum();
        idx.into_iter().zip(w).map(|(i, x)| (i, x / z)).collect()
    }

    /// The talker identity the engine checks offsets against: each head on the first basis vector, summed.
    fn head_probe(&self) -> Vec<f32> {
        let (hs, v) = (self.hidden, self.vocab);
        (0..N)
            .map(|j| self.heads[j * hs * v..j * hs * v + v].iter().sum())
            .collect()
    }
}

/// Where `code` ranks among `logits`, highest first, a lower index first among equals: the order the engine takes
/// candidates in.
fn rank_of(logits: &[f32], code: i32) -> u8 {
    let c = code as usize;
    let x = logits[c];
    let r = logits
        .iter()
        .enumerate()
        .filter(|&(i, &y)| y > x || (y == x && i < c))
        .count();
    r.min(MAX_RANK as usize) as u8
}

fn arg<T: std::str::FromStr>(args: &[String], flag: &str, default: T) -> T {
    args.iter()
        .position(|a| a == flag)
        .and_then(|i| args.get(i + 1))
        .map(|v| v.parse().ok().unwrap_or_else(|| panic!("{flag}: {v}")))
        .unwrap_or(default)
}

fn opt(args: &[String], flag: &str) -> Option<String> {
    args.iter()
        .position(|a| a == flag)
        .and_then(|i| args.get(i + 1))
        .cloned()
}

/// Run `work(i)` for `i` in `0..n` on `threads` threads, in contiguous blocks; the results in order.
fn parallel<R: Send>(n: usize, threads: usize, work: impl Fn(usize) -> R + Sync) -> Vec<R> {
    let per = n.div_ceil(threads.max(1)).max(1);
    std::thread::scope(|sc| {
        let hs: Vec<_> = (0..n)
            .step_by(per)
            .map(|lo| {
                let work = &work;
                sc.spawn(move || (lo..(lo + per).min(n)).map(work).collect::<Vec<R>>())
            })
            .collect();
        hs.into_iter().flat_map(|h| h.join().unwrap()).collect()
    })
}

// ── train-bias ──

fn train_bias(args: &[String]) {
    let (dump, out) = (PathBuf::from(&args[0]), PathBuf::from(&args[1]));
    let depth: usize = arg(args, "--distances", 4);
    let frames: usize = arg(args, "--frames", 6000);
    let epochs: usize = arg(args, "--epochs", 3);
    let lr: f32 = arg(args, "--lr", 1e-3);
    let threads: usize = arg(args, "--threads", 8);
    let batch: usize = arg(args, "--batch", 256);
    assert!((1..=7).contains(&depth), "--distances is 1 to 7");
    let d = Dump::load(&dump, Some(frames));
    let (hs, v) = (d.hidden, d.vocab);
    // Every (frame, row, distance) whose code is a residual code 1 to 14: the samples, in a fixed shuffled order.
    let mut samples: Vec<(u32, u8, u8)> = Vec::new();
    for f in 0..d.frames {
        for r in 0..N {
            for dd in 1..=depth {
                let j = r + dd;
                if (1..N).contains(&j) {
                    samples.push((f as u32, r as u8, dd as u8));
                }
            }
        }
    }
    let mut state = 0x9e37_79b9_7f4a_7c15u64;
    for i in (1..samples.len()).rev() {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        samples.swap(i, (state % (i as u64 + 1)) as usize);
    }
    println!(
        "train-bias: {} frames, {} samples, distances 1 to {depth}, hidden {hs}, vocab {v}",
        d.frames,
        samples.len()
    );
    let mut b = vec![vec![0f32; hs]; depth + 1];
    let (mut m1, mut m2) = (vec![vec![0f32; hs]; depth + 1], vec![vec![0f32; hs]; depth + 1]);
    let (beta1, beta2, eps) = (0.9f32, 0.999f32, 1e-8f32);
    let mut step = 0i32;
    for epoch in 0..epochs {
        let (mut loss_sum, mut count) = (0f64, 0usize);
        for chunk in samples.chunks(batch) {
            // Per thread: the softmax-minus-target sums per (code, distance), and the loss.
            let parts = parallel(threads, threads, |t| {
                let mut acc = vec![0f32; N * (depth + 1) * v];
                let mut loss = 0f64;
                for &(f, r, dd) in chunk.iter().skip(t).step_by(threads) {
                    let (f, r, dd) = (f as usize, r as usize, dd as usize);
                    let j = r + dd;
                    let x: Vec<f32> = d.row(f, r).iter().zip(&b[dd]).map(|(a, c)| a + c).collect();
                    let l = d.logits(j, &x);
                    let max = l.iter().copied().fold(f32::NEG_INFINITY, f32::max);
                    let z: f32 = l.iter().map(|y| (y - max).exp()).sum();
                    let y = d.out(f, j) as usize;
                    loss += (z.ln() + max - l[y]) as f64;
                    let a = &mut acc[(j * (depth + 1) + dd) * v..(j * (depth + 1) + dd + 1) * v];
                    for (k, (o, &li)) in a.iter_mut().zip(&l).enumerate() {
                        *o += (li - max).exp() / z - if k == y { 1.0 } else { 0.0 };
                    }
                }
                (acc, loss)
            });
            let mut acc = vec![0f32; N * (depth + 1) * v];
            for (a, l) in &parts {
                loss_sum += l;
                acc.iter_mut().zip(a).for_each(|(o, x)| *o += x);
            }
            count += chunk.len();
            // The gradient of each b_d: sum over codes j of head j times its accumulated (softmax - target).
            let scale = 1.0 / chunk.len() as f32;
            let grads = parallel(depth, threads.min(depth), |k| {
                let dd = k + 1;
                let mut g = vec![0f32; hs];
                for j in 1..N {
                    let a = &acc[(j * (depth + 1) + dd) * v..(j * (depth + 1) + dd + 1) * v];
                    if a.iter().all(|&x| x == 0.0) {
                        continue;
                    }
                    let m = &d.heads[j * hs * v..(j + 1) * hs * v];
                    for (i, gi) in g.iter_mut().enumerate() {
                        *gi += m[i * v..(i + 1) * v].iter().zip(a).map(|(w, x)| w * x).sum::<f32>() * scale;
                    }
                }
                g
            });
            step += 1;
            for (k, g) in grads.iter().enumerate() {
                let dd = k + 1;
                for i in 0..hs {
                    m1[dd][i] = beta1 * m1[dd][i] + (1.0 - beta1) * g[i];
                    m2[dd][i] = beta2 * m2[dd][i] + (1.0 - beta2) * g[i] * g[i];
                    let mh = m1[dd][i] / (1.0 - beta1.powi(step));
                    let vh = m2[dd][i] / (1.0 - beta2.powi(step));
                    b[dd][i] -= lr * mh / (vh.sqrt() + eps);
                }
            }
        }
        let norms: Vec<String> = (1..=depth)
            .map(|dd| format!("{:.3}", b[dd].iter().map(|x| x * x).sum::<f32>().sqrt()))
            .collect();
        println!(
            "epoch {epoch}: mean cross-entropy {:.4}, |b_d| {}",
            loss_sum / count as f64,
            norms.join(" ")
        );
    }
    // One bias tensor per (code, distance), each distance's vector shared by every code.
    let mut header = serde_json::Map::new();
    let mut data: Vec<u8> = Vec::new();
    for j in 1..N {
        for dd in 1..=depth.min(j) {
            let off = data.len();
            data.extend(b[dd].iter().flat_map(|x| x.to_le_bytes()));
            header.insert(
                format!("draft.{j}.{dd}.bias"),
                serde_json::json!({"dtype": "F32", "shape": [hs], "data_offsets": [off, data.len()]}),
            );
        }
    }
    header.insert(
        "__metadata__".into(),
        serde_json::json!({
            "head_probe": serde_json::to_string(&d.head_probe()).unwrap(),
            "drafter": "per-distance bias (arXiv 2609.37007)",
            "distances": depth.to_string(),
            "frames": d.frames.to_string(),
            "epochs": epochs.to_string(),
            "lr": lr.to_string(),
        }),
    );
    let h = serde_json::to_vec(&serde_json::Value::Object(header)).unwrap();
    let mut f = File::create(&out).unwrap();
    f.write_all(&(h.len() as u64).to_le_bytes()).unwrap();
    f.write_all(&h).unwrap();
    f.write_all(&data).unwrap();
    println!("wrote {}", out.display());
}

// ── measure ──

/// Ranks of a frame's own codes, `[s][d]` for pass start `s` (1 to 14) and depth `d` (1 to `depth`, with `s + d` at
/// most 14 so the node's row is used); `MAX_RANK` where not reached or missed.
type Ranks = Vec<[[u8; 8]; N]>;

/// Per frame, `[s][d][m - 1]`: the probability that speculative sampling accepts one of `m` drafts drawn from the
/// drafter's filtered `q` for that code, against the sub-talker's filtered `p` (multi-round rejection, each round
/// against the residual of the last; `m = 1` is the chain's `sum min(p, q)`).
type Accept = Vec<[[[f32; MAX_SAMPLED]; 8]; N]>;

/// Acceptance with 1 to `MAX_SAMPLED` drafts from `q`, against `p` (both `(index, mass)`, `p` sparse).
fn sampled_acceptance(p: &[(i32, f32)], q: &[(usize, f32)], vocab: usize) -> [f32; MAX_SAMPLED] {
    let mut r = vec![0f32; vocab];
    for &(i, x) in p {
        r[i as usize] = x;
    }
    let mut qv = vec![0f32; vocab];
    for &(i, x) in q {
        qv[i] = x;
    }
    let mut out = [0f32; MAX_SAMPLED];
    let mut reject_all = 1f32;
    for slot in out.iter_mut() {
        let a: f32 = r.iter().zip(&qv).map(|(x, y)| x.min(*y)).sum();
        reject_all *= 1.0 - a.min(1.0);
        *slot = 1.0 - reject_all;
        let rest = 1.0 - a;
        if rest <= 1e-9 {
            continue;
        }
        r.iter_mut().zip(&qv).for_each(|(x, y)| *x = (*x - y).max(0.0) / rest);
    }
    out
}

fn ranks(d: &Dump, offsets: Option<&DraftOffsets>, depth: usize, threads: usize) -> (Ranks, Accept) {
    let both = parallel(d.frames, threads, |f| {
        let mut r = [[MAX_RANK; 8]; N];
        let mut a = [[[0f32; MAX_SAMPLED]; 8]; N];
        for s in 1..N {
            let h = d.row(f, s - 1);
            let anchor = d.out(f, s - 1);
            for dd in 1..=depth {
                if s + dd > N - 1 {
                    break;
                }
                let j = s - 1 + dd;
                let prev = d.out(f, j - 1);
                let x = match offsets {
                    Some(o) => o.apply(j, dd, &h, anchor, prev),
                    None => h.clone(),
                };
                let logits = d.logits(j, &x);
                r[s][dd] = rank_of(&logits, d.out(f, j));
                a[s][dd] = sampled_acceptance(d.teacher(f, j), &d.filtered(&logits), d.vocab);
            }
        }
        (r, a)
    });
    both.into_iter().unzip()
}

/// Codes per pass on `test` with sampled drafts, `branch[d - 1]` per node at depth `d`: each depth is accepted with
/// its sampled acceptance, drawn `repeats` times from a fixed stream.
fn simulate_sampled(test: &Accept, branch: &[usize], repeats: u32) -> f64 {
    let mut state = 0x2545_f491_4f6c_dd1du64;
    let mut uniform = || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        (state >> 11) as f32 / (1u64 << 53) as f32
    };
    let mut passes = 0u64;
    for _ in 0..repeats {
        for frame in test {
            let mut s = 1;
            while s < N {
                passes += 1;
                let mut matched = 0;
                for (k, &b) in branch.iter().enumerate() {
                    let dd = k + 1;
                    if s + dd > N - 1 || uniform() >= frame[s][dd][b - 1] {
                        break;
                    }
                    matched += 1;
                }
                s += 1 + matched;
            }
        }
    }
    let frames = test.len() as f64 * repeats as f64;
    15.0 * frames / (passes as f64 + frames)
}

/// The nodes a sampled tree of `branch` spends: `b1 + b1 b2 + ...`.
fn sampled_nodes(branch: &[usize]) -> usize {
    let mut width = 1;
    branch
        .iter()
        .map(|&b| {
            width *= b;
            width
        })
        .sum()
}

/// Every branching vector up to `depth` deep with at most `budget` nodes.
fn branchings(depth: usize, budget: usize) -> Vec<Vec<usize>> {
    let mut out = Vec::new();
    let mut stack: Vec<Vec<usize>> = (1..=MAX_SAMPLED).map(|b| vec![b]).collect();
    while let Some(v) = stack.pop() {
        if sampled_nodes(&v) > budget {
            continue;
        }
        if v.len() < depth {
            for b in 1..=MAX_SAMPLED {
                let mut w = v.clone();
                w.push(b);
                stack.push(w);
            }
        }
        out.push(v);
    }
    out
}

/// Paths of ranks: the tree's nodes, each a candidate's rank at each depth from the root.
type Tree = Vec<Vec<u8>>;

/// The `budget` paths of highest estimated probability, at most `depth` deep: each depth's rank distribution from
/// the calibration ranks, conditioned on the depths above it matching, multiplied along the path.
fn grow(cal: &Ranks, depth: usize, budget: usize) -> Tree {
    // p[d][r]: of the passes that matched depths 1 to d - 1 by a top-ranked enough candidate (any rank), the share
    // whose depth-d code ranks r.
    let mut counts = vec![vec![0f64; MAX_RANK as usize]; depth + 1];
    let mut totals = vec![0f64; depth + 1];
    for frame in cal {
        for s in 1..N {
            for dd in 1..=depth {
                if s + dd > N - 1 {
                    break;
                }
                let r = frame[s][dd];
                totals[dd] += 1.0;
                if r < MAX_RANK {
                    counts[dd][r as usize] += 1.0;
                } else {
                    break;
                }
            }
        }
    }
    let p = |dd: usize, r: u8| counts[dd][r as usize] / totals[dd].max(1.0);
    #[derive(PartialEq)]
    struct Cand(f64, Vec<u8>);
    impl Eq for Cand {}
    impl PartialOrd for Cand {
        fn partial_cmp(&self, o: &Self) -> Option<std::cmp::Ordering> {
            Some(self.cmp(o))
        }
    }
    impl Ord for Cand {
        fn cmp(&self, o: &Self) -> std::cmp::Ordering {
            self.0.total_cmp(&o.0).then_with(|| o.1.cmp(&self.1))
        }
    }
    let mut heap = BinaryHeap::new();
    heap.push(Cand(p(1, 0), vec![0]));
    let mut tree: Tree = Vec::new();
    while tree.len() < budget {
        let Some(Cand(pr, path)) = heap.pop() else { break };
        // A path's next sibling, and its first child.
        let last = *path.last().unwrap();
        if last + 1 < MAX_RANK {
            let mut sib = path.clone();
            *sib.last_mut().unwrap() = last + 1;
            let parent = pr / p(path.len(), last).max(1e-300);
            heap.push(Cand(parent * p(path.len(), last + 1), sib));
        }
        if path.len() < depth {
            let mut child = path.clone();
            child.push(0);
            heap.push(Cand(pr * p(path.len() + 1, 0), child));
        }
        tree.push(path);
    }
    tree.sort();
    tree
}

/// Codes per pass on `test` with `tree`, and the mean matched depth.
fn simulate(test: &Ranks, tree: &Tree) -> (f64, f64) {
    let set: HashSet<&[u8]> = tree.iter().map(|p| p.as_slice()).collect();
    let (mut passes, mut matched_total) = (0u64, 0u64);
    for frame in test {
        let mut s = 1;
        while s < N {
            passes += 1;
            let mut path: Vec<u8> = Vec::new();
            let mut matched = 0;
            for dd in 1..8 {
                if s + dd > N - 1 {
                    break;
                }
                path.push(frame[s][dd]);
                if frame[s][dd] >= MAX_RANK || !set.contains(path.as_slice()) {
                    break;
                }
                matched += 1;
            }
            matched_total += matched as u64;
            s += 1 + matched;
        }
    }
    let frames = test.len() as f64;
    (
        15.0 * frames / (passes as f64 + frames),
        matched_total as f64 / passes.max(1) as f64,
    )
}

fn measure(args: &[String]) {
    let (cal_dir, test_dir, out) = (
        PathBuf::from(&args[0]),
        PathBuf::from(&args[1]),
        PathBuf::from(&args[2]),
    );
    let depth: usize = arg(args, "--depth", 4);
    let threads: usize = arg(args, "--threads", 8);
    let cal_frames: usize = arg(args, "--frames", 4000);
    let budgets: Vec<usize> = opt(args, "--budgets")
        .unwrap_or_else(|| "4,8,16,32".into())
        .split(',')
        .map(|x| x.parse().unwrap())
        .collect();
    let name = opt(args, "--name").unwrap_or_else(|| "heads".into());
    assert!((1..=7).contains(&depth), "--depth is 1 to 7");
    std::fs::create_dir_all(&out).unwrap();
    let cal = Dump::load(&cal_dir, Some(cal_frames));
    let test = Dump::load(&test_dir, None);
    let offsets = opt(args, "--offsets")
        .map(|p| DraftOffsets::load_unchecked(Path::new(&p), test.hidden, test.vocab).expect("offsets"));
    if let Some(o) = &offsets {
        if !o.head_probe().is_empty() {
            let mine = test.head_probe();
            let close = o
                .head_probe()
                .iter()
                .zip(&mine)
                .all(|(a, b)| (a - b).abs() <= 1e-3 * (1.0 + b.abs()));
            assert!(close, "the offsets were trained on another talker than the dump's");
        }
    }
    let t0 = std::time::Instant::now();
    let (cal_ranks, cal_accept) = ranks(&cal, offsets.as_ref(), depth, threads);
    let (test_ranks, test_accept) = ranks(&test, offsets.as_ref(), depth, threads);
    println!(
        "{name}: {} calibration and {} held-out frames ranked in {:.0} s",
        cal.frames,
        test.frames,
        t0.elapsed().as_secs_f64()
    );
    // Per-depth top-1 match rate, given the depths above matched (the chain's acceptance per depth).
    let mut per_depth = Vec::new();
    for dd in 1..=depth {
        let (mut hit, mut tot) = (0u64, 0u64);
        for frame in &test_ranks {
            for s in 1..N {
                if s + dd > N - 1 {
                    continue;
                }
                if (1..dd).all(|e| frame[s][e] == 0) {
                    tot += 1;
                    hit += (frame[s][dd] == 0) as u64;
                }
            }
        }
        per_depth.push(hit as f64 / tot.max(1) as f64);
    }
    let mut rows = Vec::new();
    for k in 2..=depth + 1 {
        let chain: Tree = (1..k).map(|n| vec![0u8; n]).collect();
        let (cpp, m) = simulate(&test_ranks, &chain);
        rows.push(
            serde_json::json!({"kind": "chain", "k": k, "nodes": k - 1, "codes_per_pass": cpp, "mean_matched": m}),
        );
        println!("{name}  chain K={k:<2} nodes {:>2}: {cpp:.3} codes per pass", k - 1);
    }
    // Sampled drafts, accepted by speculative sampling: the chain the engine runs today, and trees of sampled drafts
    // (several per node, multi-round rejection), each branching chosen on the calibration dump.
    for k in 2..=depth + 1 {
        let cpp = simulate_sampled(&test_accept, &vec![1; k - 1], 4);
        rows.push(serde_json::json!({"kind": "sampled-chain", "k": k, "nodes": k - 1, "codes_per_pass": cpp}));
        println!(
            "{name}  sampled chain K={k:<2} nodes {:>2}: {cpp:.3} codes per pass",
            k - 1
        );
    }
    for &n in &budgets {
        let best = branchings(depth, n)
            .into_iter()
            .map(|b| (simulate_sampled(&cal_accept, &b, 1), b))
            .max_by(|a, b| a.0.total_cmp(&b.0))
            .unwrap()
            .1;
        let cpp = simulate_sampled(&test_accept, &best, 4);
        std::fs::write(
            out.join(format!("sampled-tree-{n}.json")),
            serde_json::to_string(&serde_json::json!({"branching": best})).unwrap(),
        )
        .unwrap();
        rows.push(
            serde_json::json!({"kind": "sampled-tree", "budget": n, "nodes": sampled_nodes(&best),
            "branching": best, "codes_per_pass": cpp}),
        );
        println!(
            "{name}  sampled tree N={n:<3} branching {best:?} ({} nodes): {cpp:.3} codes per pass",
            sampled_nodes(&best)
        );
    }
    let mut mean_accept = Vec::new();
    for dd in 1..=depth {
        let (mut sum, mut n) = (0f64, 0u64);
        for frame in &test_accept {
            for s in 1..N {
                if s + dd <= N - 1 {
                    sum += frame[s][dd][0] as f64;
                    n += 1;
                }
            }
        }
        mean_accept.push(sum / n.max(1) as f64);
    }
    println!("{name}: sampled acceptance per depth (one draft) {mean_accept:.3?}");
    for &n in &budgets {
        let tree = grow(&cal_ranks, depth, n);
        let (cpp, m) = simulate(&test_ranks, &tree);
        let deepest = tree.iter().map(|p| p.len()).max().unwrap_or(0);
        std::fs::write(
            out.join(format!("tree-{n}.json")),
            serde_json::to_string(&serde_json::json!({"nodes": tree})).unwrap(),
        )
        .unwrap();
        rows.push(serde_json::json!({"kind": "tree", "budget": n, "depth": deepest, "codes_per_pass": cpp, "mean_matched": m}));
        println!("{name}  tree  N={n:<3} depth {deepest}: {cpp:.3} codes per pass");
    }
    let report = serde_json::json!({
        "drafter": name,
        "offsets": opt(args, "--offsets"),
        "calibration": cal_dir, "calibration_frames": cal.frames,
        "heldout": test_dir, "heldout_frames": test.frames,
        "depth": depth,
        "top1_match_per_depth": per_depth,
        "sampled_acceptance_per_depth": mean_accept,
        "rows": rows,
    });
    std::fs::write(out.join("report.json"), serde_json::to_string_pretty(&report).unwrap()).unwrap();
    println!("{name}: top-1 match per depth {per_depth:.3?}");
}

// ── stamp ──

fn stamp(args: &[String]) {
    let d = Dump::load(Path::new(&args[0]), Some(1));
    let bytes = std::fs::read(&args[1]).expect("offsets");
    let n = u64::from_le_bytes(bytes[..8].try_into().unwrap()) as usize;
    let mut header: serde_json::Map<String, serde_json::Value> = serde_json::from_slice(&bytes[8..8 + n]).unwrap();
    let meta = header
        .entry("__metadata__")
        .or_insert_with(|| serde_json::json!({}))
        .as_object_mut()
        .unwrap();
    meta.insert(
        "head_probe".into(),
        serde_json::to_string(&d.head_probe()).unwrap().into(),
    );
    let h = serde_json::to_vec(&serde_json::Value::Object(header)).unwrap();
    let mut f = File::create(&args[2]).unwrap();
    f.write_all(&(h.len() as u64).to_le_bytes()).unwrap();
    f.write_all(&h).unwrap();
    f.write_all(&bytes[8 + n..]).unwrap();
    println!("wrote {} with the dump's head_probe", args[2]);
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("train-bias") if args.len() >= 3 => train_bias(&args[1..]),
        Some("measure") if args.len() >= 4 => measure(&args[1..]),
        Some("stamp") if args.len() >= 4 => stamp(&args[1..]),
        _ => {
            eprintln!(
                "usage: draft_tree train-bias <train-dump> <out.safetensors> [--distances D] [--frames N] \
                 [--epochs E] [--lr X] [--threads T]\n       draft_tree measure <calibration-dump> <heldout-dump> \
                 <out-dir> [--offsets FILE] [--name NAME] [--depth D] [--budgets 4,8,16,32] [--frames N] [--threads T]"
            );
            std::process::exit(2);
        }
    }
}
