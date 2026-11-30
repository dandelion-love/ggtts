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

/// What a streaming case's samples must be against the batch decode's.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Expect {
    /// Equal bit for bit: an exact frame decoder.
    Identical,
    /// Within this many LSB at 16 bits, the difference reported: a decoder whose class is not exact (#597's
    /// carried state, `unmeasured`).
    Within(i32),
    /// A planted fault: different, and by more than this many LSB, so the check sees it beyond the tolerance a
    /// non-exact decoder is given. `0` asks only that it differ. Only the `plant` feature has planted cases.
    #[cfg_attr(not(feature = "plant"), allow(dead_code))]
    Beyond(i32),
    /// Measured and printed, asserting nothing about the difference: a control the tolerances are read against.
    Control,
}

/// One streaming case of [`the_stream_is_the_batch_decode_on_the_tiny_model`]: the context, `every` and `hold`, and
/// what its samples must be.
type StreamCase = (ggtts_qwen3_tts::stream::Context, usize, usize, Expect);

/// The tolerance of the carried stream against the batch decode on the tiny model's codes, at 16 bits (2^13). Its
/// class is `unmeasured`: ggml reduces the attention over another key length than the batch decode (`stream.rs`).
///
/// How large that effect is depends on the codes. The one-layer model's babble draws it out further than speech: on
/// these codes (64 frames, the 8 texts, blocks of 1, 4 and 12) the carried stream measured up to 6,375 LSB, against
/// 505 on the 8 CPU golden fixtures. The control is the prefix stream that ships today with its hold removed, which
/// reduces over other key lengths too; it runs beside the carried rows here (the `Control` rows), so every CI log
/// re-measures it. Measured: it reaches the same 6,375 LSB (park) on these codes, and the same maximum as the carried
/// stream on 5 of the 8 texts. On the other 3 it is smaller (dinner 169 against 2,003, first-meeting 841 against 1,471,
/// beach 497 against 954), so the control bounds the size of the effect on these codes, not each text's value
/// (`records/carried-stream-identity-cpu.log`). The tolerance sits above that size, and below every planted reset of
/// the carried state at its seams (17,287 LSB and up on the same codes), which must land beyond it. It is loose at a
/// carried-state fault's scale: the tighter guard is the golden-fixture check below
/// ([`the_carried_stream_is_within_the_golden_tolerance`], 1,024 LSB).
const CARRIED_TOLERANCE_LSB: i32 = 8192;

/// The cases the streaming check runs. A new frame decoder adds its rows here, with the identity its class declares.
fn stream_cases() -> Vec<StreamCase> {
    use ggtts_qwen3_tts::stream::{Context, DEFAULT_EVERY, DEFAULT_HOLD};
    let mut cases = vec![(Context::Prefix, DEFAULT_EVERY, DEFAULT_HOLD, Expect::Identical)];
    // #597: the carried state, each frame decoded once, at blocks of 1, 4 and 12. No hold: its samples are final.
    // Beside each, the control: the prefix stream with no hold, whose difference is the reduction length's alone.
    for block in [1, 4, DEFAULT_EVERY] {
        cases.push((Context::Prefix, block, 0, Expect::Control));
        cases.push((Context::Carried, block, 0, Expect::Within(CARRIED_TOLERANCE_LSB)));
    }
    // Planted: no left context at any seam. It must differ on every text, or the check cannot see a seam.
    #[cfg(feature = "plant")]
    cases.push((Context::NewFramesOnly, DEFAULT_EVERY, DEFAULT_HOLD, Expect::Beyond(0)));
    // Planted: the carried state reset at every seam. It must land beyond the carried stream's tolerance.
    #[cfg(feature = "plant")]
    cases.push((
        Context::CarriedReset,
        DEFAULT_EVERY,
        0,
        Expect::Beyond(CARRIED_TOLERANCE_LSB),
    ));
    cases
}

/// The largest difference between two sample runs at 16 bits; `i32::MAX` for runs of different lengths.
fn max_lsb(a: &[f32], b: &[f32]) -> i32 {
    use ggtts_core::flac::to_i16;
    if a.len() != b.len() {
        return i32::MAX;
    }
    a.iter()
        .zip(b)
        .map(|(&x, &y)| (i32::from(to_i16(x)) - i32::from(to_i16(y))).abs())
        .max()
        .unwrap_or(0)
}

/// #613 (contract C8): frame-level streaming at the defaults hands back the batch decode's samples bit for bit, on
/// the tiny model's codes for every fixture text (capped at [`STREAM_FRAMES`] frames).
///
/// It cannot pass by decoding everything at the end: every text must run longer than `DEFAULT_HOLD + DEFAULT_EVERY`
/// frames, and some `push` must hand samples back before `finish`, so the held prefix decodes are compared too. With
/// the `plant` feature, the planted `Context::NewFramesOnly` must differ on every text, and the test fails naming any
/// text where it does not.
///
/// #597: the carried stream (`Context::Carried`, blocks of 1, 4 and 12) is not exact, so it is held to
/// [`CARRIED_TOLERANCE_LSB`] and its largest difference is reported; its planted fault (`Context::CarriedReset`, the
/// state reset at every seam) must land beyond that tolerance.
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
        for (context, every, hold, expect) in stream_cases() {
            let (streamed, steps) = stream_codes(&mut dec, &codes, every, hold, context).unwrap();
            let early: usize = steps[..steps.len() - 1].iter().sum();
            let same = same_bits(&streamed, &batch);
            let lsb = max_lsb(&streamed, &batch);
            println!(
                "{name:<14} {n} frames, {context:?} every={every} hold={hold}: {early} of {} samples before finish; {} \
                 (max {lsb} LSB at 16 bits)",
                batch.len(),
                if same { "IDENTICAL" } else { "DIFFERS" }
            );
            if early == 0 {
                failures.push(format!(
                    "{name} {context:?}: no push handed samples back before finish, so no held decode was compared"
                ));
            }
            let case = format!("{name} {context:?} every={every} hold={hold}");
            match expect {
                Expect::Identical if !same => {
                    failures.push(format!("{case}: the stream differs from the batch decode, {lsb} LSB"))
                }
                Expect::Within(bound) if lsb > bound => failures.push(format!(
                    "{case}: {lsb} LSB from the batch decode, beyond its tolerance of {bound}"
                )),
                Expect::Beyond(bound) if same || lsb <= bound => failures.push(format!(
                    "{case}: the planted fault is {lsb} LSB from the batch decode, not beyond {bound}, so the check \
                     is blind"
                )),
                _ => {}
            }
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// The carried stream's tolerance on the 8 CPU golden fixtures (speech), at 16 bits: far tighter than the tiny model's
/// ([`CARRIED_TOLERANCE_LSB`]), so a carried-state fault smaller than the tiny model's attention noise is still caught.
/// Measured: at most 505 LSB at blocks of 1, 4 and 12, and the planted reset 7,389 LSB and up
/// (`records/carried-stream-identity-cpu.log`).
const GOLDEN_TOLERANCE_LSB: i32 = 1024;

/// The CPU golden fixtures, recorded with the same codec this job pins (refused otherwise).
fn golden_fixtures() -> Vec<ggtts_qwen3_tts::fixtures::Golden> {
    let goldens = ggtts_qwen3_tts::fixtures::Golden::load_all(&here().join("fixtures/cpu")).unwrap();
    assert!(!goldens.is_empty());
    let codec = source("CODEC_SHA256");
    for g in &goldens {
        assert_eq!(g.codec_sha256, codec, "{}: recorded with another codec", g.name);
    }
    goldens
}

/// #597 AC2, in CI: the carried stream at blocks of 1, 4 and 12 is within [`GOLDEN_TOLERANCE_LSB`] of the batch decode on
/// every golden fixture, and (with `plant`) the carried state reset at every seam lands beyond it. The tiny model's
/// looser check above cannot see a fault this small; this one can.
#[test]
#[ignore = "needs GGTTS_CODEC (scripts/tiny_fixture.sh)"]
fn the_carried_stream_is_within_the_golden_tolerance() {
    use ggtts_qwen3_tts::codec::Decoder;
    use ggtts_qwen3_tts::stream::{stream_codes, Context};
    let mut dec = Decoder::load(&codec_path(), 4).unwrap();
    let mut failures = Vec::new();
    let mut worst = 0;
    for gold in golden_fixtures() {
        let batch = dec.decode(&gold.codes).unwrap().samples;
        #[allow(unused_mut)]
        let mut cases = vec![
            (Context::Carried, 1, Expect::Within(GOLDEN_TOLERANCE_LSB)),
            (Context::Carried, 4, Expect::Within(GOLDEN_TOLERANCE_LSB)),
            (Context::Carried, 12, Expect::Within(GOLDEN_TOLERANCE_LSB)),
        ];
        #[cfg(feature = "plant")]
        cases.push((Context::CarriedReset, 12, Expect::Beyond(GOLDEN_TOLERANCE_LSB)));
        for (context, every, expect) in cases {
            let (got, _) = stream_codes(&mut dec, &gold.codes, every, 0, context).unwrap();
            let lsb = max_lsb(&got, &batch);
            println!(
                "{:<14} {} frames, golden, {context:?} every={every}: max {lsb} LSB at 16 bits",
                gold.name,
                gold.frames()
            );
            match expect {
                Expect::Within(bound) if lsb > bound => failures.push(format!(
                    "{} {context:?} every={every}: {lsb} LSB, beyond {bound}",
                    gold.name
                )),
                Expect::Within(_) => worst = worst.max(lsb),
                Expect::Beyond(bound) if lsb <= bound => failures.push(format!(
                    "{} {context:?}: the planted reset is {lsb} LSB, not beyond {bound}, so the check is blind",
                    gold.name
                )),
                _ => {}
            }
        }
    }
    println!("carried stream on the golden fixtures: at most {worst} LSB (tolerance {GOLDEN_TOLERANCE_LSB})");
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// #597 AC1: the carried stream decodes each frame exactly once, in `ceil(n / every)` decodes, at blocks of 1, 4 and
/// 12, counted by [`CarriedDecoder`](ggtts_qwen3_tts::stream::CarriedDecoder) itself.
#[test]
#[ignore = "needs GGTTS_CODEC (scripts/tiny_fixture.sh)"]
fn the_carried_stream_decodes_each_frame_once() {
    use ggtts_qwen3_tts::codec::Decoder;
    use ggtts_qwen3_tts::stream::{CarriedDecoder, FrameDecoder};
    let mut dec = Decoder::load(&codec_path(), 4).unwrap();
    let nc = dec.config.n_codebooks as usize;
    let gold = golden_fixtures().into_iter().min_by_key(|g| g.frames()).unwrap();
    let n = gold.frames();
    for every in [1usize, 4, 12] {
        let mut s = CarriedDecoder::new(&mut dec, every);
        let mut samples = 0;
        for f in gold.codes.chunks_exact(nc) {
            samples += s.push(f).unwrap().map_or(0, |v| v.len());
        }
        samples += s.finish().unwrap().len();
        println!(
            "{}: {n} frames, every={every}: {} frames decoded in {} decodes, {samples} samples",
            gold.name, s.frames_decoded, s.decodes
        );
        assert_eq!(s.frames_decoded, n, "every={every}: a frame decoded other than once");
        assert_eq!(s.decodes, n.div_ceil(every), "every={every}");
        assert_eq!(s.frames(), n);
        assert_eq!(
            samples, gold.sample_count,
            "every={every}: not the batch decode's length"
        );
    }
}

/// #597 AC5: a codec that cannot carry its state across a block seam (planted: its transposed convs overhang more than
/// one block) refuses the carried stream before any frame is decoded, and the block decode refuses too; the prefix
/// stream still decodes it.
#[test]
#[cfg(feature = "plant")]
#[ignore = "needs GGTTS_CODEC (scripts/tiny_fixture.sh)"]
fn a_codec_that_cannot_carry_state_refuses_the_carried_stream() {
    use ggtts_qwen3_tts::codec::{Carry, CodecDecoder, Decoder, Plant};
    use ggtts_qwen3_tts::cpu::Device;
    use ggtts_qwen3_tts::stream::{stream_codes, Context};
    let mut dec = Decoder::load_planted(&codec_path(), 4, Device::Cpu, Plant::OverhangBeyondOneBlock).unwrap();
    assert!(!dec.streams_with_carried_state());
    let gold = golden_fixtures().into_iter().min_by_key(|g| g.frames()).unwrap();
    let e = match dec.stream_in(4, 0, Context::Carried) {
        Ok(_) => panic!("the carried stream was opened on a codec that cannot carry its state"),
        Err(e) => e.0,
    };
    assert!(e.contains("cannot stream with carried state"), "{e}");
    let mut carry = Carry::default();
    let e = dec.decode_block(&gold.codes[..16 * 4], &mut carry).unwrap_err().0;
    assert!(e.contains("overhang spans more than one block"), "{e}");
    assert_eq!(carry.frames(), 0, "the refused block moved the stream on");
    let (samples, _) = stream_codes(&mut dec, &gold.codes, 4, 32, Context::Prefix).unwrap();
    assert_eq!(
        samples.len(),
        gold.sample_count,
        "the prefix stream no longer decodes this codec"
    );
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
