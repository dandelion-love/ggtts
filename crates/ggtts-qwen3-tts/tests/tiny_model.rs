//! The no-change check on a real engine, in CI: the tiny fixture (the published v0.0.1 talker cut to one talker layer
//! and one code-predictor layer, `fixtures/tiny/`) with the published codec.
//!
//! **Identity only.** A model cut to one layer cannot speak, so nothing here judges audio. What it checks is that an
//! instrument changes nothing on a real graph at a fixed seed:
//! * a quiet frame hook leaves every codec token as it was, and sees exactly the frames returned;
//! * the stop-probability trace (`Voice::trace`) leaves every token and every decoded sample as it was;
//! * the planted `FrameHookDraw` (a hook that draws once from the sampler's stream) turns the first check red, and
//!   is quiet without a hook, so the check is shown to see what it claims to.
//! * the frame-level interfaces (#608): the talker step and the code predictor replaced by wrappers that delegate to
//!   the defaults leave every token as it was and are each called once per frame, so the loop runs through them; a
//!   predictor that draws once more from the shared stream turns the check red.
//! * frame-level streaming (#613, contract C8): the tiny model's codes streamed through the default frame decoder
//!   (`IncrementalDecoder`, `DEFAULT_EVERY` and `DEFAULT_HOLD`) are the batch decode's samples bit for bit; the
//!   planted `Context::NewFramesOnly`, which drops the left context at every seam, turns the check red.
//! * the shared stream's draw order (#612, contract C5): every draw is recorded with its frame, codebook and
//!   subsequence, and must come per frame as codebook 0 then 1 to 15 on consecutive subsequences. The stream starting
//!   late, an observer that draws and a predictor that draws twice each turn it red. It holds no recorded values.
//!
//! Both files are checked against `fixtures/tiny/SOURCE` by sha256 first: a different file fails, never passes.
//! `scripts/tiny_fixture.sh` fetches the published files, cuts the fixture and prints the two variables:
//!
//! ```text
//! eval "$(scripts/tiny_fixture.sh)"
//! cargo test --release -p ggtts-qwen3-tts --features ggml,plant --test tiny_model -- --ignored --nocapture
//! ```
#![cfg(feature = "ggml")]

use std::path::{Path, PathBuf};

use ggtts_core::engine::{ChunkRequest, Engine};
use ggtts_qwen3_tts::engine::{Qwen3Tts, Voice};
#[cfg(feature = "plant")]
use ggtts_qwen3_tts::talker::{language_id, Plant, Sampling, Talker};
use sha2::{Digest, Sha256};

/// Frames per request: enough for the hook, the trace and the sampler to run many steps, and quick on one layer.
const FRAMES: i32 = 24;
const SEED: u64 = 20260905;
/// Frames per request for the streaming check: past the default hold plus several decode steps (44), so samples are
/// handed back before the last frame and the held-back prefix decode is what is compared, not only the final one.
/// The tiny model runs every text to the cap. At 120 frames the check took 20 minutes of the CI job on 4 CPU threads
/// (the prefix stream re-decodes its growing prefix); 64 keeps three decodes before `finish` at about a third of that.
const STREAM_FRAMES: i32 = 64;

/// Whether two sample runs are equal bit for bit (`==` on floats would take -0.0 for 0.0).
fn same_bits(a: &[f32], b: &[f32]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(x, y)| x.to_bits() == y.to_bits())
}

/// The tiny model's codes for `text` at [`SEED`], frame-major, as the decoder reads them.
fn tiny_codes(engine: &mut Qwen3Tts, text: &str) -> Vec<i32> {
    let req = ChunkRequest {
        text,
        seed: SEED,
        chunk: 0,
        draw: 0,
        instruction: None,
        steer: None,
    };
    engine
        .generate(&req)
        .unwrap()
        .codes
        .frames
        .iter()
        .map(|&c| i32::from(c))
        .collect()
}

/// One streaming case of [`the_stream_is_the_batch_decode_on_the_tiny_model`]: the context, `every` and `hold`, and
/// whether its samples must equal the batch decode's (`true`) or must differ from them (a planted fault, `false`).
type StreamCase = (ggtts_qwen3_tts::stream::Context, usize, usize, bool);

/// The cases the streaming check runs. A new frame decoder (#597's carried state) adds its rows here, with the
/// identity its class declares.
fn stream_cases() -> Vec<StreamCase> {
    use ggtts_qwen3_tts::stream::{Context, DEFAULT_EVERY, DEFAULT_HOLD};
    #[allow(unused_mut)]
    let mut cases = vec![(Context::Prefix, DEFAULT_EVERY, DEFAULT_HOLD, true)];
    // Planted: no left context at any seam. It must differ on every text, or the check cannot see a seam.
    #[cfg(feature = "plant")]
    cases.push((Context::NewFramesOnly, DEFAULT_EVERY, DEFAULT_HOLD, false));
    cases
}

/// #613 (contract C8): frame-level streaming at the defaults hands back the batch decode's samples bit for bit, on
/// the tiny model's codes for every fixture text (capped at [`STREAM_FRAMES`] frames).
///
/// It cannot pass by decoding everything at the end: every text must run longer than `DEFAULT_HOLD + DEFAULT_EVERY`
/// frames, and some `push` must hand samples back before `finish`, so the held prefix decodes are compared too. With
/// the `plant` feature, the planted `Context::NewFramesOnly` must differ on every text, and the test fails naming any
/// text where it does not.
#[test]
#[ignore = "needs GGTTS_TINY_TALKER and GGTTS_CODEC (scripts/tiny_fixture.sh)"]
fn the_stream_is_the_batch_decode_on_the_tiny_model() {
    use ggtts_qwen3_tts::codec::Decoder;
    use ggtts_qwen3_tts::stream::{stream_codes, DEFAULT_EVERY, DEFAULT_HOLD};
    let (talker, codec) = (talker_path(), codec_path());
    let voice = Voice {
        max_frames: STREAM_FRAMES,
        ..Default::default()
    };
    let mut engine = Qwen3Tts::load(&talker, &codec, 4, voice).unwrap();
    let mut dec = Decoder::load(&codec, 4).unwrap();
    let nc = dec.config.n_codebooks as usize;
    let mut failures = Vec::new();
    for (name, text) in texts() {
        let codes = tiny_codes(&mut engine, &text);
        let n = codes.len() / nc;
        if n <= DEFAULT_HOLD + DEFAULT_EVERY {
            failures.push(format!(
                "{name}: {n} frames is no more than the hold and one step ({}), so the stream would decode it all at \
                 the end",
                DEFAULT_HOLD + DEFAULT_EVERY
            ));
            continue;
        }
        let batch = dec.decode(&codes).unwrap().samples;
        for (context, every, hold, identical) in stream_cases() {
            let (streamed, steps) = stream_codes(&mut dec, &codes, every, hold, context).unwrap();
            let early: usize = steps[..steps.len() - 1].iter().sum();
            let same = same_bits(&streamed, &batch);
            println!(
                "{name:<14} {n} frames, {context:?} every={every} hold={hold}: {early} of {} samples before finish; {}",
                batch.len(),
                if same { "IDENTICAL" } else { "DIFFERS" }
            );
            if early == 0 {
                failures.push(format!(
                    "{name} {context:?}: no push handed samples back before finish, so no held decode was compared"
                ));
            }
            if same != identical {
                failures.push(if identical {
                    format!("{name} {context:?} every={every} hold={hold}: the stream differs from the batch decode")
                } else {
                    format!("{name} {context:?}: the planted fault matches the batch decode, so the check is blind")
                });
            }
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

fn here() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

/// `KEY=VALUE` lines from `fixtures/tiny/SOURCE`.
fn source(key: &str) -> String {
    let text = std::fs::read_to_string(here().join("fixtures/tiny/SOURCE")).unwrap();
    text.lines()
        .find_map(|l| l.strip_prefix(&format!("{key}=")))
        .unwrap_or_else(|| panic!("fixtures/tiny/SOURCE has no {key}"))
        .trim()
        .to_string()
}

fn sha256(path: &Path) -> String {
    let bytes = std::fs::read(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    Sha256::digest(&bytes).iter().map(|b| format!("{b:02x}")).collect()
}

/// A file named by `var`, refused unless its sha256 is `want`: a check on the wrong file must fail, not pass.
fn pinned(var: &str, want: &str) -> PathBuf {
    let p = PathBuf::from(std::env::var(var).unwrap_or_else(|_| panic!("set {var} (see scripts/tiny_fixture.sh)")));
    let got = sha256(&p);
    assert_eq!(got, want, "{var}={} is not the pinned file", p.display());
    p
}

fn talker_path() -> PathBuf {
    pinned("GGTTS_TINY_TALKER", &source("CUT_SHA256"))
}

fn codec_path() -> PathBuf {
    pinned("GGTTS_CODEC", &source("CODEC_SHA256"))
}

/// The CPU fixtures' texts, written for the purpose.
fn texts() -> Vec<(String, String)> {
    std::fs::read_to_string(here().join("fixtures/cpu/texts.tsv"))
        .unwrap()
        .lines()
        .filter_map(|l| l.split_once('\t'))
        .map(|(n, t)| (n.to_string(), t.to_string()))
        .collect()
}

#[test]
#[ignore = "needs GGTTS_TINY_TALKER and GGTTS_CODEC (scripts/tiny_fixture.sh)"]
fn the_trace_changes_no_token_and_no_sample_on_the_tiny_model() {
    let (talker, codec) = (talker_path(), codec_path());
    let scratch = std::env::temp_dir().join(format!("ggtts-tiny-{}", std::process::id()));
    std::fs::create_dir_all(&scratch).unwrap();
    let voice = |trace: Option<PathBuf>| Voice {
        max_frames: FRAMES,
        trace,
        ..Default::default()
    };
    let mut plain = Qwen3Tts::load(&talker, &codec, 4, voice(None)).unwrap();
    let mut traced = Qwen3Tts::load(&talker, &codec, 4, voice(Some(scratch.join("trace.jsonl")))).unwrap();
    let mut failures = Vec::new();
    for (name, text) in texts() {
        let req = ChunkRequest {
            text: &text,
            seed: SEED,
            chunk: 0,
            draw: 0,
            instruction: None,
            steer: None,
        };
        let a = plain.generate(&req).unwrap();
        let pa = plain.decode(&a.codes).unwrap();
        let b = traced.generate(&req).unwrap();
        let pb = traced.decode(&b.codes).unwrap();
        let tokens = a.codes == b.codes;
        let samples = pa.samples == pb.samples && pa.sample_rate == pb.sample_rate;
        println!(
            "{name:<14} {} frames, {} samples: tokens {}, samples {}",
            a.codes.n_frames(),
            pa.samples.len(),
            if tokens { "identical" } else { "DIFFER" },
            if samples { "identical" } else { "DIFFER" },
        );
        if !(tokens && samples && a.codes.n_frames() > 0) {
            failures.push(name);
        }
    }
    let lines = std::fs::read_to_string(scratch.join("trace.jsonl")).unwrap_or_default();
    let _ = std::fs::remove_dir_all(&scratch);
    assert!(
        !lines.trim().is_empty(),
        "the trace was not written, so it was not exercised"
    );
    assert!(failures.is_empty(), "the trace changed the output on {failures:?}");
}

/// Generate one text with a frame hook (or none): the codes and the frames the hook saw.
#[cfg(feature = "plant")]
fn run(talker: &mut Talker, text: &str, hook: bool) -> (Vec<i32>, Vec<i32>) {
    let mut seen = Vec::new();
    let mut f = |codes: &[i32]| seen.extend_from_slice(codes);
    let g = talker
        .generate_streamed(
            text,
            None,
            "hk_cantonese_speaker",
            language_id("zh").unwrap(),
            SEED,
            FRAMES,
            Sampling::default(),
            None,
            if hook { Some(&mut f) } else { None },
        )
        .unwrap();
    (g.codes, seen)
}

#[test]
#[cfg(feature = "plant")]
#[ignore = "needs GGTTS_TINY_TALKER (scripts/tiny_fixture.sh)"]
fn a_quiet_hook_changes_no_token_and_a_drawing_hook_is_red_on_the_tiny_model() {
    let path = talker_path();
    let mut talker = Talker::load(&path, 4).unwrap();
    let mut planted = Talker::load_planted(&path, 4, Default::default(), Plant::FrameHookDraw).unwrap();
    let mut failures = Vec::new();
    for (name, text) in texts() {
        let (bare, _) = run(&mut talker, &text, false);
        let (hooked, seen) = run(&mut talker, &text, true);
        let quiet = hooked == bare && seen == hooked;
        let (planted_hooked, _) = run(&mut planted, &text, true);
        let red = planted_hooked != bare;
        let (planted_bare, _) = run(&mut planted, &text, false);
        let off = planted_bare == bare;
        println!(
            "{name:<14} {} codes: quiet hook {}, hook saw the returned frames {}; planted hook {}; plant without a \
             hook {}",
            bare.len(),
            if hooked == bare { "identical" } else { "DIFFERS" },
            seen == hooked,
            if red { "red" } else { "NOT SEEN" },
            if off { "identical" } else { "DIFFERS" },
        );
        if !(quiet && red && off) {
            failures.push(name);
        }
    }
    assert!(failures.is_empty(), "the no-change check failed on {failures:?}");
}

// ── the shared stream's draw order (#612, contract C5) ──

/// The first draw out of C5's order, or `None`. Per frame: codebook 0, then codebooks 1 to 15, one draw each, the
/// draws on consecutive subsequences of the stream from 0. Only the last frame may end after codebook 0 (the draw
/// that sampled its stop). It holds no recorded token or value, so it holds on any CPU.
#[cfg(feature = "plant")]
fn first_out_of_order(draws: &[ggtts_qwen3_tts::talker::draws::Draw]) -> Option<String> {
    for (i, d) in draws.iter().enumerate() {
        if d.subseq != i as i64 {
            return Some(format!(
                "draw {i} (frame {}, codebook {}) at subsequence {}, where {i} was due",
                d.frame, d.codebook, d.subseq
            ));
        }
        let due = match i.checked_sub(1).map(|p| draws[p]) {
            None => (0, 0),
            Some(p) if p.codebook == 15 => (p.frame + 1, 0),
            Some(p) => (p.frame, p.codebook + 1),
        };
        if (d.frame, d.codebook) != due {
            return Some(format!(
                "draw {i} at subsequence {} was frame {}, codebook {}, where frame {}, codebook {} was due",
                d.subseq, d.frame, d.codebook, due.0, due.1
            ));
        }
    }
    match draws.last() {
        Some(l) if l.codebook != 0 && l.codebook != 15 => Some(format!(
            "the last frame ({}) stopped after codebook {}",
            l.frame, l.codebook
        )),
        _ => None,
    }
}

/// #612: on a real graph, the talker's and the code predictor's draws from their shared stream come in C5's order for
/// every fixture text, with and without a quiet frame hook, and three plants that move a draw are each red, naming the
/// text and the first draw out of order: the stream starting one draw late (`SamplerOffByOne`), an observer that draws
/// (`FrameHookDraw`), and a code predictor that draws twice for one codebook.
#[test]
#[cfg(feature = "plant")]
#[ignore = "needs GGTTS_TINY_TALKER (scripts/tiny_fixture.sh)"]
fn the_shared_stream_draws_in_c5_order_and_three_plants_are_red_on_the_tiny_model() {
    use components::CountedPredictor;
    use ggtts_qwen3_tts::talker::{draws, GraphCodePredictor};

    const CAP: i32 = 120;
    let path = talker_path();
    let record = |talker: &mut Talker, text: &str, hook: bool| -> Vec<draws::Draw> {
        let mut quiet = |_: &[i32]| {};
        draws::start();
        talker
            .generate_streamed(
                text,
                None,
                "hk_cantonese_speaker",
                language_id("zh").unwrap(),
                SEED,
                CAP,
                Sampling::default(),
                None,
                if hook { Some(&mut quiet) } else { None },
            )
            .unwrap();
        draws::take()
    };
    let mut talker = Talker::load(&path, 4).unwrap();
    let mut late = Talker::load_planted(&path, 4, Default::default(), Plant::SamplerOffByOne).unwrap();
    let mut observer = Talker::load_planted(&path, 4, Default::default(), Plant::FrameHookDraw).unwrap();
    let mut failures = Vec::new();
    for (name, text) in texts() {
        for hook in [false, true] {
            let d = record(&mut talker, &text, hook);
            let frames = d.last().map_or(0, |l| l.frame + 1);
            let verdict = first_out_of_order(&d);
            println!(
                "{name:<14} hook {hook:<5}: {} draws over {frames} frames: {}",
                d.len(),
                verdict.as_deref().unwrap_or("in C5 order")
            );
            // At least one whole frame and the next codebook 0, so the order was exercised and not vacuous.
            if verdict.is_some() || d.len() < 17 {
                failures.push(format!("{name}, hook {hook}: {verdict:?}, {} draws", d.len()));
            }
        }
        talker.set_code_predictor(Box::new(CountedPredictor {
            calls: std::rc::Rc::new(std::cell::Cell::new(0)),
            extra_draw: true,
        }));
        let twice = record(&mut talker, &text, false);
        talker.set_code_predictor(Box::new(GraphCodePredictor));
        for (plant, d) in [
            ("SamplerOffByOne", record(&mut late, &text, false)),
            ("FrameHookDraw", record(&mut observer, &text, true)),
            ("a predictor drawing twice", twice),
        ] {
            match first_out_of_order(&d) {
                Some(why) => println!("{name:<14} plant {plant}: red, first out of order: {why}"),
                None => failures.push(format!("{name}: plant {plant} NOT SEEN")),
            }
        }
    }
    assert!(failures.is_empty(), "the draw-order check failed: {failures:?}");
}

// ── the frame-level interfaces (#608) ──

#[cfg(feature = "plant")]
mod components {
    use std::cell::Cell;
    use std::rc::Rc;

    use ggtts_core::cancel::CancelSignal;
    use ggtts_core::engine::EngineError;
    use ggtts_qwen3_tts::talker::{
        CodePredictor, GraphCodePredictor, GraphTalkerStep, Philox, Sampling, TalkerModel, TalkerOutput, TalkerStep,
    };

    /// Today's talker step, counted.
    pub struct CountedStep(pub Rc<Cell<usize>>);

    impl TalkerStep for CountedStep {
        fn step(
            &mut self,
            model: &mut TalkerModel,
            codes: &[i32],
            overlay: &[f32],
            n_past: i64,
            steer: &[(usize, Vec<f32>)],
            layer_indices: &[usize],
        ) -> Result<TalkerOutput, EngineError> {
            self.0.set(self.0.get() + 1);
            GraphTalkerStep.step(model, codes, overlay, n_past, steer, layer_indices)
        }
    }

    /// Today's code predictor, counted; with `extra_draw`, it draws once more from the shared stream after each
    /// frame, so every later token moves.
    pub struct CountedPredictor {
        pub calls: Rc<Cell<usize>>,
        pub extra_draw: bool,
    }

    impl CodePredictor for CountedPredictor {
        fn predict(
            &mut self,
            model: &mut TalkerModel,
            hidden: &[f32],
            cb0: i32,
            sampling: Sampling,
            rng: &mut Philox,
            cancel: Option<&CancelSignal>,
        ) -> Result<Option<Vec<i32>>, EngineError> {
            self.calls.set(self.calls.get() + 1);
            let out = GraphCodePredictor.predict(model, hidden, cb0, sampling, rng, cancel);
            if self.extra_draw {
                rng.next_uniform();
            }
            out
        }
    }

    /// Another code predictor, slowed by a fixed sleep per call: the planted delay of the timers' check.
    /// `observed` sums each call's own wall time, sleep included, as the predictor itself saw it.
    pub struct SleepyPredictor {
        pub inner: Box<dyn CodePredictor>,
        pub sleep: std::time::Duration,
        pub observed: Rc<Cell<u128>>,
    }

    impl CodePredictor for SleepyPredictor {
        fn predict(
            &mut self,
            model: &mut TalkerModel,
            hidden: &[f32],
            cb0: i32,
            sampling: Sampling,
            rng: &mut Philox,
            cancel: Option<&CancelSignal>,
        ) -> Result<Option<Vec<i32>>, EngineError> {
            let start = std::time::Instant::now();
            std::thread::sleep(self.sleep);
            let out = self.inner.predict(model, hidden, cb0, sampling, rng, cancel);
            self.observed.set(self.observed.get() + start.elapsed().as_nanos());
            out
        }
    }
}

/// #610 AC3: a planted sleep of `N` ms per code-predictor call is charged to the code predictor and to nothing else.
///
/// * The predictor's time is at least what the slowed predictor measured of its own calls, which is at least `N`
///   ms per call: the timer encloses the whole call. Comparing against a separate unslowed run instead would race
///   the predictor's own compute, whose run-to-run spread on a shared CPU was measured larger than a 5 ms plant.
/// * The talker's prefill and steps, and the default predictor's prefill, each move by less than half the planted
///   total against the unslowed run.
/// * The codes are unchanged, so the sleep is the only difference.
#[test]
#[cfg(all(feature = "plant", not(feature = "untimed")))]
#[ignore = "needs GGTTS_TINY_TALKER (scripts/tiny_fixture.sh)"]
fn a_planted_predictor_delay_is_charged_to_the_code_predictor_on_the_tiny_model() {
    use components::SleepyPredictor;

    const SLEEP_MS: u64 = 20;
    let path = talker_path();
    let mut talker = Talker::load(&path, 4).unwrap();
    let mut failures = Vec::new();
    for (name, text) in texts() {
        talker.take_component_times();
        let (bare, _) = run(&mut talker, &text, false);
        let before = talker.take_component_times().expect("a timed build reports times");
        let inner = talker.set_code_predictor(Box::new(ggtts_qwen3_tts::talker::GraphCodePredictor));
        let observed = std::rc::Rc::new(std::cell::Cell::new(0u128));
        talker.set_code_predictor(Box::new(SleepyPredictor {
            inner,
            sleep: std::time::Duration::from_millis(SLEEP_MS),
            observed: observed.clone(),
        }));
        let (slept, _) = run(&mut talker, &text, false);
        let after = talker.take_component_times().expect("a timed build reports times");
        talker.set_code_predictor(Box::new(ggtts_qwen3_tts::talker::GraphCodePredictor));
        let calls = after.code_predictor_calls;
        let planted = u128::from(SLEEP_MS) * 1_000_000 * u128::from(calls);
        let bound = planted / 2;
        let moved = |a: u128, b: u128| a.abs_diff(b);
        let charged = observed.get() >= planted && after.code_predictor_ns >= observed.get();
        let others = [
            (
                "talker_prefill",
                moved(after.talker_prefill_ns, before.talker_prefill_ns),
            ),
            ("talker_step", moved(after.talker_step_ns, before.talker_step_ns)),
            (
                "code_predictor_prefill",
                moved(
                    after.code_predictor_prefill_ns.unwrap_or(u128::MAX),
                    before.code_predictor_prefill_ns.unwrap_or(0),
                ),
            ),
        ];
        let spilled: Vec<_> = others.iter().filter(|(_, d)| *d >= bound).map(|(n, _)| *n).collect();
        println!(
            "{name:<14} {calls} predictor calls, {SLEEP_MS} ms planted each ({} ms): code_predictor {} -> {} ms; \
             talker_step {} -> {} ms; talker_prefill {} -> {} ms; codes {}",
            planted / 1_000_000,
            before.code_predictor_ns / 1_000_000,
            after.code_predictor_ns / 1_000_000,
            before.talker_step_ns / 1_000_000,
            after.talker_step_ns / 1_000_000,
            before.talker_prefill_ns / 1_000_000,
            after.talker_prefill_ns / 1_000_000,
            if slept == bare { "identical" } else { "DIFFER" },
        );
        if !(calls > 0 && charged && spilled.is_empty() && slept == bare) {
            failures.push((name, spilled));
        }
    }
    assert!(
        failures.is_empty(),
        "the planted delay was not charged to the code predictor alone: {failures:?}"
    );
}

#[test]
#[cfg(feature = "plant")]
#[ignore = "needs GGTTS_TINY_TALKER (scripts/tiny_fixture.sh)"]
fn the_frame_components_run_through_their_interfaces_and_a_drawing_predictor_is_red_on_the_tiny_model() {
    use components::{CountedPredictor, CountedStep};
    use std::cell::Cell;
    use std::rc::Rc;

    let path = talker_path();
    let mut talker = Talker::load(&path, 4).unwrap();
    let mut failures = Vec::new();
    for (name, text) in texts() {
        let (bare, _) = run(&mut talker, &text, false);
        let steps = Rc::new(Cell::new(0));
        let predictions = Rc::new(Cell::new(0));
        talker.set_talker_step(Box::new(CountedStep(steps.clone())));
        talker.set_code_predictor(Box::new(CountedPredictor {
            calls: predictions.clone(),
            extra_draw: false,
        }));
        let (wrapped, _) = run(&mut talker, &text, false);
        let frames = wrapped.len() / 16;
        let (predicted, stepped) = (predictions.get(), steps.get());
        // A frame is predicted after its codebook 0, and stepped unless it is the last before the cap; a thinking
        // frame is predicted and stepped but not returned.
        let routed = predicted >= frames && frames > 0 && stepped + 1 >= predicted && stepped <= predicted;
        talker.set_code_predictor(Box::new(CountedPredictor {
            calls: Rc::new(Cell::new(0)),
            extra_draw: true,
        }));
        let (drawing, _) = run(&mut talker, &text, false);
        let red = drawing != bare;
        talker.set_talker_step(Box::new(ggtts_qwen3_tts::talker::GraphTalkerStep));
        talker.set_code_predictor(Box::new(ggtts_qwen3_tts::talker::GraphCodePredictor));
        let (restored, _) = run(&mut talker, &text, false);
        println!(
            "{name:<14} {frames} frames: wrapped {}, {} predictions and {} steps; drawing predictor {}; defaults \
             restored {}",
            if wrapped == bare { "identical" } else { "DIFFERS" },
            predicted,
            stepped,
            if red { "red" } else { "NOT SEEN" },
            if restored == bare { "identical" } else { "DIFFERS" },
        );
        if !(wrapped == bare && routed && red && restored == bare) {
            failures.push(name);
        }
    }
    assert!(failures.is_empty(), "the frame-component check failed on {failures:?}");
}

// ── the default speaker (#400) ──

/// AC1's check: an engine loaded with no speaker named renders with `want`, the model's default, and its codes equal
/// the same request with `want` named. `Err` says what failed, so the planted removal can be shown to fail it.
#[cfg(feature = "plant")]
fn default_speaker_check(
    unnamed: Result<Qwen3Tts, ggtts_core::engine::EngineError>,
    named: impl FnOnce() -> Qwen3Tts,
    want: &str,
) -> Result<(), String> {
    let mut unnamed = unnamed.map_err(|e| format!("no speaker named: the load failed: {}", e.0))?;
    if unnamed.speaker() != want {
        return Err(format!(
            "no speaker named: renders with {:?}, not {want:?}",
            unnamed.speaker()
        ));
    }
    let req = ChunkRequest {
        text: "今日天氣好好。",
        seed: SEED,
        chunk: 0,
        draw: 0,
        instruction: None,
        steer: None,
    };
    let a = unnamed.generate(&req).map_err(|e| e.0)?;
    drop(unnamed);
    let mut named = named();
    let b = named.generate(&req).map_err(|e| e.0)?;
    if a.codes != b.codes {
        return Err(format!("no speaker named: the codes differ from {want:?} named"));
    }
    Ok(())
}

#[cfg(feature = "plant")]
fn voice(speaker: &str) -> Voice {
    Voice {
        speaker: speaker.into(),
        max_frames: FRAMES,
        ..Default::default()
    }
}

/// AC1: with no speaker named, the engine resolves the model's default and renders with it. The tiny model has the
/// legacy `hk_cantonese_speaker`; with only `hk_voice_*` speakers (planted, as the released models name theirs) the
/// default is the first alphabetically, `hk_voice_343`. One engine is loaded at a time.
#[test]
#[cfg(feature = "plant")]
#[ignore = "needs GGTTS_TINY_TALKER and GGTTS_CODEC (scripts/tiny_fixture.sh)"]
fn with_no_speaker_named_the_engine_renders_with_the_models_default() {
    let (talker, codec) = (talker_path(), codec_path());
    default_speaker_check(
        Qwen3Tts::load(&talker, &codec, 4, voice("")),
        || Qwen3Tts::load(&talker, &codec, 4, voice("hk_cantonese_speaker")).unwrap(),
        "hk_cantonese_speaker",
    )
    .unwrap();
    let planted = |speaker: &str| Qwen3Tts::load_planted(&talker, &codec, 4, voice(speaker), Plant::VoiceSpeakersOnly);
    default_speaker_check(planted(""), || planted("hk_voice_343").unwrap(), "hk_voice_343").unwrap();
}

/// A story of `paragraphs` rendered on `engine` with the options document `doc` (no redraw): every chunk's kept codec
/// tokens, every chunk's kept seed, and the provenance record.
#[cfg(feature = "plant")]
fn render_story_with(
    engine: &mut Qwen3Tts,
    paragraphs: &[String],
    doc: &str,
) -> (Vec<ggtts_core::engine::Codes>, Vec<u64>, serde_json::Value) {
    use ggtts_core::hooks::Hooks;
    use ggtts_core::options::{record, Options};
    use ggtts_core::pipeline::{plan_story, render_plan, DrawRecord, DurationJudge, Observers, Output, StorySeeds};
    use ggtts_core::trace::NullEvents;
    let o = Options::from_json(doc).unwrap();
    let profile = *engine.profile();
    let chunks = plan_story(&profile, paragraphs).unwrap();
    let mut opts = o.render_options(&profile).unwrap();
    opts.redraw = 0;
    let mut codes = Vec::new();
    let mut keep = |_: usize, _: &DrawRecord, c: &ggtts_core::engine::Codes| codes.push(c.clone());
    let (mut events, mut hooks) = (NullEvents, Hooks::new());
    let mut obs = Observers::new(&mut events, &mut hooks).with_codes(&mut keep);
    let seeds = StorySeeds {
        story_id: "tiny",
        salt: "",
    };
    let read = render_plan(
        engine,
        &chunks,
        &seeds,
        &mut DurationJudge,
        &opts,
        &mut obs,
        Output::Whole,
    )
    .unwrap();
    drop(obs);
    let kept = read.chunks.iter().map(|c| c.seed).collect();
    (codes, kept, record(&o, engine.info()))
}

/// #609 AC3: the planted scheduler variant, selected as data (`render.scheduler` in an options document), draws other
/// tokens than the default at the same story seed on a real engine, and the record names it with the class it
/// declares. The default rendered twice is identical, so the difference is the variant's.
#[test]
#[cfg(feature = "plant")]
#[ignore = "needs GGTTS_TINY_TALKER and GGTTS_CODEC (scripts/tiny_fixture.sh)"]
fn the_planted_scheduler_selected_as_data_draws_other_tokens_and_the_record_names_it() {
    let (talker, codec) = (talker_path(), codec_path());
    let mut engine = Qwen3Tts::load(&talker, &codec, 4, voice("")).unwrap();
    let paragraphs: Vec<String> = texts().into_iter().take(2).map(|(_, t)| t).collect();
    let default = r#"{"render": {"scheduler": "sequential"}}"#;
    let planted = r#"{"render": {"scheduler": "plant-shifted-draws"}}"#;
    let (a, seeds_a, record_a) = render_story_with(&mut engine, &paragraphs, default);
    let (again, _, _) = render_story_with(&mut engine, &paragraphs, default);
    let (b, seeds_b, record_b) = render_story_with(&mut engine, &paragraphs, planted);
    println!(
        "{} chunks: default twice {}, planted {}",
        a.len(),
        if a == again { "identical" } else { "DIFFER" },
        if a == b { "identical" } else { "DIFFERS" }
    );
    assert!(!a.is_empty() && a.iter().all(|c| c.n_frames() > 0));
    assert_eq!(
        a, again,
        "the default is not repeatable, so a difference would not be the variant's"
    );
    assert_ne!(a, b, "the planted variant drew the default's tokens");
    assert_ne!(seeds_a, seeds_b, "the planted variant took the default's seeds");
    assert_eq!(
        record_a["scheduler"],
        serde_json::json!({"name": "sequential", "identity": "exact"})
    );
    assert_eq!(
        record_b["scheduler"],
        serde_json::json!({"name": "plant-shifted-draws", "identity": "distribution"})
    );
}

/// AC2: a model with no named speakers, and no speaker given, is refused by the engine at load, in its own words.
#[test]
#[cfg(feature = "plant")]
#[ignore = "needs GGTTS_TINY_TALKER and GGTTS_CODEC (scripts/tiny_fixture.sh)"]
fn with_no_speaker_named_a_model_with_none_is_refused() {
    let (talker, codec) = (talker_path(), codec_path());
    let e = match Qwen3Tts::load_planted(&talker, &codec, 4, voice(""), Plant::NoSpeakers) {
        Ok(_) => panic!("a model with no named speakers loaded with no speaker"),
        Err(e) => e.0,
    };
    assert_eq!(
        e,
        "the talker has no named speakers, so there is no default speaker to use"
    );
}

/// AC3: with the resolution removed from `with_talker` (planted), AC1's check fails: the unset speaker is looked up
/// as it is and the load is refused. So the check sees the removal.
#[test]
#[cfg(feature = "plant")]
#[ignore = "needs GGTTS_TINY_TALKER and GGTTS_CODEC (scripts/tiny_fixture.sh)"]
fn the_default_speaker_check_fails_with_the_resolution_removed() {
    let (talker, codec) = (talker_path(), codec_path());
    let removed = Qwen3Tts::load_planted(&talker, &codec, 4, voice(""), Plant::NoDefaultSpeaker);
    let e = default_speaker_check(
        removed,
        || Qwen3Tts::load(&talker, &codec, 4, voice("hk_cantonese_speaker")).unwrap(),
        "hk_cantonese_speaker",
    )
    .unwrap_err();
    assert!(e.contains("no speaker named: the load failed"), "{e}");
}
