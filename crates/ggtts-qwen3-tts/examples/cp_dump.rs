//! The code predictor's per-position hidden rows and filtered distributions, for training a drafter offline:
//! `cp_dump <talker.gguf> <lines.tsv> <out-dir> [--speaker NAME] [--threads N] [--max-frames N] [--check]`.
//!
//! `lines.tsv` holds `id<TAB>seed<TAB>text` per line. Each line is generated once with the default sampler and
//! the speaker given (the model's first speaker by default), through a code predictor that runs the speculative predictor's `k = 1` path one row
//! at a time ([`TalkerModel::cp_prefill_with_hidden`], then [`TalkerModel::cp_verify`] with one row), drawing every
//! codebook at its own subsequence as [`GraphCodePredictor`] does, so the codes are the default predictor's.
//! `--check` proves that on the first line before dumping: the default predictor and the capture predictor must give
//! the same codes, or nothing is written.
//!
//! Written to `<out-dir>`, little-endian, one record per frame in generation order:
//! * `hidden.f16`: 15 rows of `cp_hidden_size` (row `j` is the hidden state, after the output norm, that gave
//!   residual code `j`'s logits; code 0 is codebook 1);
//! * `codes.i32`: codebook 0, then the 15 residual codes;
//! * `teacher.bin`: per residual code, the sub-talker's filtered distribution as 64 `(i32 index, f32 p)` pairs, the
//!   largest first, index -1 past the last nonzero entry;
//! * `heads.f32`: each of the 15 heads applied to each basis vector, `[head][hidden][vocab]`, so a trainer can apply
//!   them in f32 (the engine applies them to an 8-bit quantized row, so expect small differences);
//! * `lines.tsv`: `id<TAB>first frame<TAB>frames`, and `meta.json`.
use std::cell::RefCell;
use std::fs::File;
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Instant;

use ggtts_qwen3_tts::talker::{
    language_id, sample_top_k_p, CodePredictor, GraphCodePredictor, Philox, Sampling, Talker, TalkerModel,
};

const TEACHER_SLOTS: usize = 64;

#[derive(Default)]
struct Sink {
    hidden: Vec<u16>,
    codes: Vec<i32>,
    teacher: Vec<u8>,
    frames: usize,
    heads: Option<PathBuf>,
    dims: Option<(usize, usize)>,
}

struct Capture(Rc<RefCell<Sink>>);

fn f16(x: f32) -> u16 {
    let b = x.to_bits();
    let sign = ((b >> 16) & 0x8000) as u16;
    let exp = ((b >> 23) & 0xff) as i32;
    let man = b & 0x7f_ffff;
    if exp == 255 {
        return sign | 0x7c00 | if man != 0 { 0x200 } else { 0 };
    }
    let e = exp - 127 + 15;
    if e >= 31 {
        return sign | 0x7c00;
    }
    if e <= 0 {
        if e < -10 {
            return sign;
        }
        let m = man | 0x80_0000;
        let shift = (14 - e) as u32;
        let half = 1u32 << (shift - 1);
        let (mut r, rem) = (m >> shift, m & ((1 << shift) - 1));
        if rem > half || (rem == half && r & 1 == 1) {
            r += 1;
        }
        return sign | r as u16;
    }
    let mut r = ((e as u32) << 10) | (man >> 13);
    let rem = man & 0x1fff;
    if rem > 0x1000 || (rem == 0x1000 && r & 1 == 1) {
        r += 1;
    }
    sign | r as u16
}

/// The sampler's filtered distribution, as the verifier computes it: the probability of each index under a draw.
fn filtered(logits: &[f32], s: Sampling) -> Vec<(i32, f32)> {
    // sample_top_k_p's weights are exp(logit / t - max) over the top-k (and top-p) survivors; recompute them here
    // the same way: temperature, then the k-th largest as the threshold, then a softmax over the survivors.
    let inv = 1.0f32 / s.temperature;
    let mut w: Vec<f32> = logits.iter().map(|x| x * inv).collect();
    if s.top_k > 0 && (s.top_k as usize) < w.len() {
        let mut sorted = w.clone();
        sorted.sort_by(|a, b| b.partial_cmp(a).unwrap());
        let t = sorted[s.top_k as usize - 1];
        w.iter_mut().filter(|x| **x < t).for_each(|x| *x = f32::NEG_INFINITY);
    }
    assert!(
        s.top_p >= 1.0 || s.top_p <= 0.0,
        "cp_dump records top-k only; top-p {} is not supported",
        s.top_p
    );
    let max = w.iter().cloned().fold(f32::NEG_INFINITY, f32::max);
    let mut p: Vec<(i32, f32)> = w
        .iter()
        .enumerate()
        .filter(|(_, x)| x.is_finite())
        .map(|(i, x)| (i as i32, (x - max).exp()))
        .collect();
    let sum: f32 = p.iter().map(|x| x.1).sum();
    p.iter_mut().for_each(|x| x.1 /= sum);
    p.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap());
    p
}

impl Capture {
    fn record(&self, hidden: &[f32], logits: &[f32], sub: Sampling) {
        let mut s = self.0.borrow_mut();
        assert!(
            hidden.iter().chain(logits).all(|x| x.is_finite()),
            "a non-finite hidden row or logit"
        );
        s.hidden.extend(hidden.iter().map(|&x| f16(x)));
        let p = filtered(logits, sub);
        assert!(
            p.len() <= TEACHER_SLOTS,
            "{} survivors exceed {TEACHER_SLOTS} slots",
            p.len()
        );
        for slot in 0..TEACHER_SLOTS {
            let (i, q) = p.get(slot).copied().unwrap_or((-1, 0.0));
            s.teacher.extend(i.to_le_bytes());
            s.teacher.extend(q.to_le_bytes());
        }
    }

    fn dump_heads(&self, model: &mut TalkerModel, path: &Path) {
        let hs = model.config.cp_hidden_size as usize;
        let n = (model.config.n_codebooks - 1) as usize;
        let vocab = model.config.cp_vocab_size as usize;
        let mut cols = vec![vec![0f32; hs * vocab]; n];
        let mut e = vec![0f32; hs];
        for i in 0..hs {
            e.iter_mut().for_each(|x| *x = 0.0);
            e[i] = 1.0;
            let rows = model.cp_heads_on(&e, 0, n).unwrap();
            for (j, r) in rows.iter().enumerate() {
                cols[j][i * vocab..(i + 1) * vocab].copy_from_slice(r);
            }
        }
        let mut f = BufWriter::new(File::create(path).unwrap());
        for c in &cols {
            for x in c {
                f.write_all(&x.to_le_bytes()).unwrap();
            }
        }
        self.0.borrow_mut().dims = Some((hs, vocab));
    }
}

impl CodePredictor for Capture {
    fn predict(
        &mut self,
        model: &mut TalkerModel,
        hidden: &[f32],
        cb0: i32,
        sampling: Sampling,
        rng: &mut Philox,
        cancel: Option<&ggtts_core::cancel::CancelSignal>,
    ) -> Result<Option<Vec<i32>>, ggtts_core::engine::EngineError> {
        let heads = self.0.borrow_mut().heads.take();
        if let Some(path) = heads {
            self.dump_heads(model, &path);
        }
        if cancel.is_some_and(|c| c.is_cancelled()) {
            return Ok(None);
        }
        let n = (model.config.n_codebooks - 1) as usize;
        let sub = sampling.subtalker();
        let (seed, base) = (rng.seed, rng.subseq);
        let slot = |j: usize| Philox {
            seed,
            subseq: base + j as i64 - 1,
        };
        let mut out = vec![0i32; n];
        let (mut logits, h) = model.cp_prefill_with_hidden(hidden, cb0)?;
        self.record(&h, &logits, sub);
        out[0] = sample_top_k_p(&mut logits, sub, &mut slot(1));
        for s in 1..n {
            let (mut rows, hiddens) = model.cp_verify(s, &[out[s - 1]])?;
            self.record(&hiddens[0], &rows[0], sub);
            out[s] = sample_top_k_p(&mut rows[0], sub, &mut slot(s + 1));
        }
        rng.subseq = base + n as i64;
        let mut sink = self.0.borrow_mut();
        sink.codes.push(cb0);
        sink.codes.extend(&out);
        sink.frames += 1;
        Ok(Some(out))
    }
}

fn generate(talker: &mut Talker, speaker: &str, text: &str, seed: u64, max_frames: i32) -> Vec<i32> {
    talker
        .generate(
            text,
            None,
            speaker,
            language_id("zh").unwrap(),
            seed,
            max_frames,
            Sampling::default(),
        )
        .unwrap()
        .codes
}

fn main() {
    let all: Vec<String> = std::env::args().collect();
    let mut args = Vec::new();
    let (mut threads, mut max_frames, mut check, mut speaker) = (4, 600i32, false, None::<String>);
    let mut rest = all[1..].iter();
    while let Some(a) = rest.next() {
        match a.as_str() {
            "--threads" => threads = rest.next().unwrap().parse().unwrap(),
            "--max-frames" => max_frames = rest.next().unwrap().parse().unwrap(),
            "--check" => check = true,
            "--speaker" => speaker = rest.next().cloned(),
            _ => args.push(a.clone()),
        }
    }
    if args.len() != 3 {
        eprintln!("usage: cp_dump <talker.gguf> <lines.tsv> <out-dir> [--threads N] [--max-frames N] [--check]");
        std::process::exit(2);
    }
    let out = PathBuf::from(&args[2]);
    std::fs::create_dir_all(&out).unwrap();
    let lines: Vec<(String, u64, String)> = std::fs::read_to_string(&args[1])
        .unwrap()
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| {
            let mut f = l.splitn(3, '\t');
            let id = f.next().unwrap().to_string();
            let seed = f.next().unwrap().parse().unwrap();
            (id, seed, f.next().unwrap().to_string())
        })
        .collect();
    let mut talker = Talker::load(Path::new(&args[0]), threads).unwrap();
    let speaker = speaker.unwrap_or_else(|| talker.speaker_names()[0].clone());
    eprintln!("speaker {speaker} of {:?}", talker.speaker_names());
    let sink = Rc::new(RefCell::new(Sink {
        heads: Some(out.join("heads.f32")),
        ..Default::default()
    }));
    if check {
        let (_, seed, text) = &lines[0];
        let reference = generate(&mut talker, &speaker, text, *seed, max_frames);
        talker.set_code_predictor(Box::new(Capture(sink.clone())));
        let captured = generate(&mut talker, &speaker, text, *seed, max_frames);
        talker.set_code_predictor(Box::new(GraphCodePredictor::default()));
        assert_eq!(
            reference, captured,
            "the capture predictor's codes differ from the default predictor's"
        );
        eprintln!("check: {} codes identical to the default predictor's", reference.len());
        // The check's own frames are not part of the dump; the heads it wrote are.
        let mut s = sink.borrow_mut();
        let dims = s.dims;
        *s = Sink {
            dims,
            ..Default::default()
        };
    }
    talker.set_code_predictor(Box::new(Capture(sink.clone())));
    let mut hidden = BufWriter::new(File::create(out.join("hidden.f16")).unwrap());
    let mut codes = BufWriter::new(File::create(out.join("codes.i32")).unwrap());
    let mut teacher = BufWriter::new(File::create(out.join("teacher.bin")).unwrap());
    let mut index = BufWriter::new(File::create(out.join("lines.tsv")).unwrap());
    let (mut first, t) = (0usize, Instant::now());
    for (n, (id, seed, text)) in lines.iter().enumerate() {
        generate(&mut talker, &speaker, text, *seed, max_frames);
        let mut s = sink.borrow_mut();
        for x in s.hidden.drain(..) {
            hidden.write_all(&x.to_le_bytes()).unwrap();
        }
        for x in s.codes.drain(..) {
            codes.write_all(&x.to_le_bytes()).unwrap();
        }
        teacher.write_all(&s.teacher).unwrap();
        s.teacher.clear();
        writeln!(index, "{id}\t{first}\t{}", s.frames).unwrap();
        first += s.frames;
        s.frames = 0;
        if n % 20 == 0 {
            eprintln!(
                "{} / {} lines, {first} frames, {:.0} s",
                n + 1,
                lines.len(),
                t.elapsed().as_secs_f64()
            );
        }
    }
    let (hs, vocab) = sink.borrow().dims.unwrap();
    let sub = Sampling::default().subtalker();
    std::fs::write(
        out.join("meta.json"),
        format!(
            "{{\"frames\": {first}, \"positions\": 15, \"hidden\": {hs}, \"vocab\": {vocab}, \"teacher_slots\": \
             {TEACHER_SLOTS}, \"temperature\": {}, \"top_k\": {}, \"top_p\": {}, \"lines\": {}}}\n",
            sub.temperature,
            sub.top_k,
            sub.top_p,
            lines.len()
        ),
    )
    .unwrap();
    eprintln!(
        "cp_dump: {} lines, {first} frames, {:.0} s",
        lines.len(),
        t.elapsed().as_secs_f64()
    );
}
