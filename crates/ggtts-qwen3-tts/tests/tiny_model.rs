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
//! * speculative codebooks (#594): from a fixed frame, the speculative predictor at K = 1 is the default bit for bit,
//!   and at K = 4 its codes have the default's distribution per position; one that accepts every draft does not.
//!
//! Both files are checked against `fixtures/tiny/SOURCE` by sha256 first: a different file fails, never passes.
//! `scripts/tiny_fixture.sh` fetches the published files, cuts the fixture and prints the two variables:
//!
//! ```text
//! eval "$(scripts/tiny_fixture.sh)"
//! cargo test --release -p ggtts-qwen3-tts --features ggml,plant --test tiny_model -- --ignored --nocapture
//! ```
#![cfg(feature = "ggml")]

#[path = "support/early_prefix.rs"]
mod early_prefix;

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
        reference: None,
    };
    engine
        .generate(&req)
        .unwrap()
        .expect_codes()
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
fn stream_cases(extended_controls: bool) -> Vec<StreamCase> {
    use ggtts_qwen3_tts::stream::{Context, DEFAULT_EVERY, DEFAULT_HOLD};
    let mut cases = vec![(Context::Prefix, DEFAULT_EVERY, DEFAULT_HOLD, Expect::Identical)];
    // #597: the carried state, each frame decoded once, at blocks of 1, 4 and 12. No hold: its samples are final.
    // The no-hold prefix control reports the reduction-length effect; extra block sizes are diagnostic.
    for block in [1, 4, DEFAULT_EVERY] {
        // One block-12 control stays beside the asserted rows on every run.
        // Blocks 1 and 4 are expensive quantitative controls, not identity assertions.
        if block == DEFAULT_EVERY || extended_controls {
            cases.push((Context::Prefix, block, 0, Expect::Control));
        }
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
    let extended_controls = std::env::var("GGTTS_EXTENDED_PREFIX_CONTROLS").as_deref() == Ok("1");
    eprintln!(
        "extended no-hold prefix controls: {}",
        if extended_controls { "enabled" } else { "not run" }
    );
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
        if !extended_controls {
            use ggtts_qwen3_tts::codec::CodecDecoder;
            use ggtts_qwen3_tts::stream::Context;
            for block in [1, 4] {
                let mut stream = dec.stream_in(block, 0, Context::Prefix).unwrap();
                if !early_prefix::emits_before_finish(stream.as_mut(), &codes, nc).unwrap() {
                    failures.push(format!(
                        "{name} Prefix every={block} hold=0: no push handed samples back before finish"
                    ));
                }
            }
        }
        for (context, every, hold, expect) in stream_cases(extended_controls) {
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
            reference: None,
        };
        let a = plain.generate(&req).unwrap();
        let pa = plain
            .decode(&ggtts_core::engine::DecodeRequest::new(&a.units, 0))
            .unwrap();
        let b = traced.generate(&req).unwrap();
        let pb = traced
            .decode(&ggtts_core::engine::DecodeRequest::new(&b.units, 0))
            .unwrap();
        let tokens = a.expect_codes() == b.expect_codes();
        let samples = pa.samples == pb.samples && pa.sample_rate == pb.sample_rate;
        println!(
            "{name:<14} {} frames, {} samples: tokens {}, samples {}",
            a.expect_codes().n_frames(),
            pa.samples.len(),
            if tokens { "identical" } else { "DIFFER" },
            if samples { "identical" } else { "DIFFER" },
        );
        if !(tokens && samples && a.expect_codes().n_frames() > 0) {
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
        reference: None,
    };
    let a = unnamed.generate(&req).map_err(|e| e.0)?;
    drop(unnamed);
    let mut named = named();
    let b = named.generate(&req).map_err(|e| e.0)?;
    if a.expect_codes() != b.expect_codes() {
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

// ── the language (#1391) ──

/// A voice that asks for `language` (none: the option unset), on a file the catalogue may know.
fn language_voice(language: Option<&str>, release: Option<ggtts_qwen3_tts::engine::ReleaseLookup>) -> Voice {
    let mut voice = Voice {
        max_frames: FRAMES,
        release,
        ..Default::default()
    };
    if let Some(l) = language {
        voice.language = l.to_string();
    }
    voice
}

/// What the catalogue says of a released Cantonese file: its `chinese` row reads Cantonese.
fn cantonese_release() -> Option<ggtts_qwen3_tts::engine::ReleaseLookup> {
    use ggtts_core::languages::{Identity, Known};
    Some(ggtts_qwen3_tts::engine::ReleaseLookup {
        identify: |_, _, _| {
            Identity::Release(Known {
                model: "a-cantonese-release",
                reads: &[("yue", "chinese")],
            })
        },
        cache_root: None,
    })
}

/// The ways [`draw_every_way`] draws, in its order.
const WAYS: [&str; 5] = ["whole", "stoppable", "streamed", "batched", "render_streamed"];

/// One text's tokens by each way an engine draws them: whole, whole with a stop signal nobody sends, frame by frame as
/// they are handed out, in a batch beside another text, and by [`Qwen3Tts::render_streamed`], which no pipeline calls.
fn draw_every_way(engine: &mut Qwen3Tts, text: &str) -> [Vec<u16>; 5] {
    use ggtts_core::cancel::{CancelOutcome, CancelSignal};
    use ggtts_core::engine::UnitsRef;
    use ggtts_core::{hooks::Hooks, trace::NullEvents};
    use ggtts_qwen3_tts::stream::{DEFAULT_EVERY, DEFAULT_HOLD};
    let req = |text, chunk| ChunkRequest {
        text,
        seed: SEED,
        chunk,
        draw: 0,
        instruction: None,
        steer: None,
        reference: None,
    };
    let whole = engine.generate(&req(text, 0)).unwrap().expect_codes().frames.clone();
    let CancelOutcome::Completed(stoppable) = engine
        .generate_cancellable(&req(text, 0), &CancelSignal::new())
        .unwrap()
    else {
        panic!("nothing stops it")
    };
    let generator = engine.split().unwrap().generator;
    let mut streamed: Vec<u16> = Vec::new();
    let mut on_frame = |frame: UnitsRef<'_>| match frame {
        UnitsRef::Codes { frames, .. } => streamed.extend_from_slice(frames),
        UnitsRef::Latents { .. } => panic!("the talker draws codes"),
    };
    let (events, hooks) = (&mut NullEvents, &mut Hooks::new());
    generator
        .generate_framed(&req(text, 0), events, hooks, None, &mut on_frame)
        .unwrap();
    let rows = [req(text, 0), req("今日好熱，我哋去游水。", 1)];
    let CancelOutcome::Completed(batch) = generator
        .generate_batch(&rows, None, &mut |_, _| {}, &mut |_, _| {})
        .unwrap()
    else {
        panic!("nothing stops it")
    };
    let itself = engine
        .render_streamed(&req(text, 0), DEFAULT_EVERY, DEFAULT_HOLD, &mut |_, _| {})
        .unwrap();
    let codes = |g: &ggtts_core::engine::Generated| g.expect_codes().frames.clone();
    [whole, codes(&stoppable), streamed, codes(&batch[0]), codes(&itself)]
}

/// AC2: on a Cantonese release `zh`, `yue` and no language draw the same tokens in each of the [`WAYS`]. `en` draws others
/// in each, so an equal stream is not one that ignores the language. Without the catalogue's word for the file, `yue` is
/// refused: its table says `chinese`, which does not say which.
#[test]
#[ignore = "needs GGTTS_TINY_TALKER and GGTTS_CODEC (scripts/tiny_fixture.sh)"]
fn zh_yue_and_no_language_draw_the_same_tokens_on_the_tiny_model() {
    let (talker, codec) = (talker_path(), codec_path());
    let load = |language| Qwen3Tts::load(&talker, &codec, 4, language_voice(language, cantonese_release())).unwrap();
    let mut unset = load(None);
    let mut same = [("zh", load(Some("zh"))), ("yue", load(Some("yue")))];
    let mut english = load(Some("en"));
    for (name, text) in texts().into_iter().take(3) {
        let want = draw_every_way(&mut unset, &text);
        assert!(want.iter().all(|codes| codes.len() == FRAMES as usize * 16), "{name}");
        for (language, engine) in &mut same {
            assert!(
                draw_every_way(engine, &text) == want,
                "{name}: {language} drew other tokens"
            );
        }
        let other = draw_every_way(&mut english, &text);
        for (way, (a, b)) in WAYS.iter().zip(other.iter().zip(&want)) {
            assert_ne!(
                a, b,
                "{name}: en drew the same tokens {way}, so the check sees no language"
            );
        }
    }
    let spoken = &unset.languages().languages[0];
    assert_eq!((spoken.code, spoken.default), ("yue", true));

    let refused = match Qwen3Tts::load(&talker, &codec, 4, language_voice(Some("yue"), None)) {
        Ok(_) => panic!("yue was guessed from a chinese row"),
        Err(e) => e.0,
    };
    assert!(
        refused.starts_with("load.language: yue (Cantonese) refused: "),
        "{refused}"
    );
}

/// AC5: a copy of the tiny talker whose own table gives `cmn` a row of its own, and `chinese` another row than the
/// built-in one, is spoken by that table: each name draws what the talker draws when it is handed the row. The rows are
/// the ones the file gives Japanese and Korean, so they hold real weights.
#[test]
#[ignore = "needs GGTTS_TINY_TALKER and GGTTS_CODEC (scripts/tiny_fixture.sh)"]
fn the_files_own_table_decides_the_row_on_the_tiny_model() {
    use ggtts_core::gguf_meta::{rewrite_keys, Kv};
    use ggtts_core::languages::{fixed_row, IDS_KEY, NAMES_KEY};
    use ggtts_qwen3_tts::talker::{Sampling, Talker};
    let (talker, codec) = (talker_path(), codec_path());
    let (japanese, korean) = (fixed_row("ja").unwrap(), fixed_row("ko").unwrap());
    // Beside the fixture: the copy is as large, and the temporary folder may be small.
    let copy = talker.with_file_name(format!("languages-{}.gguf", std::process::id()));
    struct Remove(PathBuf);
    impl Drop for Remove {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(&self.0);
        }
    }
    let _remove = Remove(copy.clone());
    let table = [
        Kv::strings(NAMES_KEY, &["chinese", "Mandarin"]),
        Kv::ints(IDS_KEY, &[japanese, korean]),
    ];
    rewrite_keys(&talker, &copy, &table, &[]).unwrap();

    let text = &texts()[0].1;
    let mut direct = Talker::load(&copy, 4).unwrap();
    let speaker = direct.default_speaker().unwrap();
    let mut by_row = |row: i32| -> Vec<u16> {
        let drawn = direct
            .generate(text, None, &speaker, row, SEED, FRAMES, Sampling::default())
            .unwrap();
        drawn.codes.iter().map(|&c| c as u16).collect()
    };
    let asked = |language| {
        let mut engine = Qwen3Tts::load(&copy, &codec, 4, language_voice(language, None)).unwrap();
        draw_every_way(&mut engine, text)
    };
    let (chinese, mandarin, built_in) = (by_row(japanese), by_row(korean), by_row(fixed_row("zh").unwrap()));
    assert!(
        chinese != mandarin && chinese != built_in && mandarin != built_in,
        "three rows, three draws"
    );
    for (language, want) in [(None, &chinese), (Some("zh"), &chinese), (Some("cmn"), &mandarin)] {
        for (way, got) in WAYS.iter().zip(asked(language)) {
            assert!(got == *want, "{language:?} {way}: not the file's row");
        }
    }
    // One read takes the file's rows as a load does, from what the load kept: the file is gone.
    let mut engine = Qwen3Tts::load(&copy, &codec, 4, language_voice(None, None)).unwrap();
    std::fs::remove_file(&copy).unwrap();
    for (language, want) in [(Some("cmn"), &mandarin), (None, &chinese), (Some("zh"), &chinese)] {
        engine.read_in(language).unwrap();
        for (way, got) in WAYS.iter().zip(draw_every_way(&mut engine, text)) {
            assert!(got == *want, "a read in {language:?} {way}: not the file's row");
        }
    }
}

/// AC6: one loaded engine reads in one language and then in another. A read in `en` draws in each of the [`WAYS`] what an
/// engine loaded in `en` draws, and one that gives none what the load's language draws, also after a refused one. On a
/// Cantonese release `cmn` is refused by name of the model, and `yue` and `zh` are the load's own row.
#[test]
#[ignore = "needs GGTTS_TINY_TALKER and GGTTS_CODEC (scripts/tiny_fixture.sh)"]
fn one_loaded_engine_reads_in_one_language_and_then_another_on_the_tiny_model() {
    let (talker, codec) = (talker_path(), codec_path());
    let load = |language| Qwen3Tts::load(&talker, &codec, 4, language_voice(language, cantonese_release())).unwrap();
    let text = &texts()[0].1;
    let (cantonese, english) = (
        draw_every_way(&mut load(None), text),
        draw_every_way(&mut load(Some("en")), text),
    );
    assert!(
        cantonese.iter().zip(&english).all(|(a, b)| a != b),
        "two languages, two draws"
    );
    for (own, native) in [(None, &cantonese), (Some("en"), &english)] {
        let mut engine = load(own);
        for (asked, want) in [
            (Some("en"), &english),
            (None, native),
            (Some("yue"), &cantonese),
            (Some("en"), &english),
            (Some("zh"), &cantonese),
            (None, native),
        ] {
            engine.read_in(asked).unwrap();
            for (way, (got, want)) in WAYS.iter().zip(draw_every_way(&mut engine, text).iter().zip(want)) {
                assert!(
                    got == want,
                    "loaded in {own:?}, a read in {asked:?} {way}: other tokens"
                );
            }
        }
        engine.read_in(Some("en")).unwrap();
        let why = engine.read_in(Some("cmn")).unwrap_err();
        assert_eq!(
            why,
            "cmn (Mandarin) refused: this model (a-cantonese-release) reads Chinese text in Cantonese and has no \
             Mandarin. Use yue or zh for Cantonese, or load a model whose file declares cmn."
        );
        engine.read_in(None).unwrap();
        assert!(draw_every_way(&mut engine, text) == *native, "after a refused language");
    }
}

/// AC6: a read does not compare a file with a release. The catalogue is asked once, by the load, and a read's `yue` is
/// refused with what to do; `zh` works.
#[test]
#[ignore = "needs GGTTS_TINY_TALKER and GGTTS_CODEC (scripts/tiny_fixture.sh)"]
fn a_read_never_compares_the_file_with_a_release_on_the_tiny_model() {
    use ggtts_core::languages::{Identity, Known};
    use std::sync::atomic::{AtomicUsize, Ordering};
    static ASKED: AtomicUsize = AtomicUsize::new(0);
    let lookup = ggtts_qwen3_tts::engine::ReleaseLookup {
        identify: |_, _, may_hash| {
            assert!(!may_hash, "the file was read whole");
            ASKED.fetch_add(1, Ordering::Relaxed);
            Identity::Unchecked(vec![Known {
                model: "a-cantonese-release",
                reads: &[("yue", "chinese")],
            }])
        },
        cache_root: None,
    };
    let (talker, codec) = (talker_path(), codec_path());
    let mut engine = Qwen3Tts::load(&talker, &codec, 4, language_voice(None, Some(lookup))).unwrap();
    let asked = ASKED.load(Ordering::Relaxed);
    let text = &texts()[0].1;
    let native = draw_every_way(&mut engine, text);
    let why = engine.read_in(Some("yue")).unwrap_err();
    assert!(
        why.starts_with(
            "yue (Cantonese) refused: this model file does not declare it, and when this model was loaded ggtts had not \
             compared the file with a-cantonese-release, "
        ),
        "{why}"
    );
    assert!(
        why.contains("a load with load.language yue does. Use zh for the Chinese it was trained on"),
        "{why}"
    );
    engine.read_in(Some("zh")).unwrap();
    assert!(
        draw_every_way(&mut engine, text) == native,
        "zh is the row an unset load has"
    );
    assert_eq!(ASKED.load(Ordering::Relaxed), asked, "a read asked the catalogue");
}

/// AC6 through the pipeline: a story read in `en` on an engine loaded in none, then the same story with no language, are
/// the reads of two engines loaded so, on every scheduler. A refused language draws nothing, and the next read works.
#[test]
#[cfg(feature = "plant")]
#[ignore = "needs GGTTS_TINY_TALKER and GGTTS_CODEC (scripts/tiny_fixture.sh)"]
fn a_storys_language_is_its_own_on_the_tiny_model() {
    let (talker, codec) = (talker_path(), codec_path());
    let load = |language| Qwen3Tts::load(&talker, &codec, 4, language_voice(language, cantonese_release())).unwrap();
    let paragraphs: Vec<String> = texts().into_iter().take(3).map(|(_, t)| t).collect();
    let (mut one, mut unset, mut english) = (load(None), load(None), load(Some("en")));
    for scheduler in ["sequential", "overlapped", "batched"] {
        let plain = format!(r#"{{"render": {{"scheduler": "{scheduler}"}}}}"#);
        let in_english = format!(r#"{{"render": {{"scheduler": "{scheduler}", "read_language": "en"}}}}"#);
        let want_plain = render_story_with(&mut unset, &paragraphs, &plain);
        let want_english = render_story_with(&mut english, &paragraphs, &plain);
        assert_ne!(want_plain.0, want_english.0, "{scheduler}: en drew the same tokens");
        let read = render_story_with(&mut one, &paragraphs, &in_english);
        assert_eq!(read.0, want_english.0, "{scheduler}: a read in en");
        assert_eq!(read.2["read_language"], "en", "the record says so");
        let read = render_story_with(&mut one, &paragraphs, &plain);
        assert_eq!(read.0, want_plain.0, "{scheduler}: the read after it");
        assert_eq!(read.2, want_plain.2, "and its record names no language");
    }
}

// ── speculative codebooks (#594) ──

#[cfg(feature = "plant")]
mod speculative {
    use std::cell::RefCell;
    use std::rc::Rc;

    use ggtts_core::cancel::CancelSignal;
    use ggtts_core::engine::EngineError;
    use ggtts_qwen3_tts::talker::{
        CodePredictor, Draft, DraftContext, Drafter, GraphCodePredictor, Philox, Sampling, TalkerModel,
    };

    /// Drafts uniformly over the vocabulary, drawing from the predictor's private stream: almost every draft outside
    /// the sampler's top-k is rejected, so it exercises the residual draw.
    pub struct UniformDrafter;

    impl Drafter for UniformDrafter {
        fn draft(
            &mut self,
            model: &mut TalkerModel,
            _ctx: DraftContext<'_>,
            n: usize,
            rng: &mut Philox,
        ) -> Result<Vec<Draft>, EngineError> {
            let v = model.config.cp_vocab_size as usize;
            let q = vec![1.0 / v as f32; v];
            Ok((0..n)
                .map(|_| Draft {
                    code: ((rng.next_uniform() * v as f32) as usize).min(v - 1) as i32,
                    q: Some(q.clone()),
                })
                .collect())
        }
        fn distribution(
            &mut self,
            model: &mut TalkerModel,
            _ctx: DraftContext<'_>,
            _depth: usize,
            _prev: i32,
        ) -> Result<Option<Vec<f32>>, EngineError> {
            let v = model.config.cp_vocab_size as usize;
            Ok(Some(vec![1.0 / v as f32; v]))
        }
    }

    /// Drafts each position from a fixed distribution per position (an empirical histogram of the default predictor,
    /// smoothed over the whole vocabulary): close to the sampler's own, so most drafts are accepted.
    pub struct EmpiricalDrafter(pub Vec<Vec<f32>>);

    impl Drafter for EmpiricalDrafter {
        fn draft(
            &mut self,
            _model: &mut TalkerModel,
            ctx: DraftContext<'_>,
            n: usize,
            rng: &mut Philox,
        ) -> Result<Vec<Draft>, EngineError> {
            Ok((0..n)
                .map(|i| {
                    let q = &self.0[ctx.first + i];
                    let u = rng.next_uniform();
                    let mut acc = 0f32;
                    let code = q
                        .iter()
                        .position(|&x| {
                            acc += x;
                            acc >= u
                        })
                        .unwrap_or(q.len() - 1);
                    Draft {
                        code: code as i32,
                        q: Some(q.clone()),
                    }
                })
                .collect())
        }

        fn distribution(
            &mut self,
            _model: &mut TalkerModel,
            ctx: DraftContext<'_>,
            depth: usize,
            _prev: i32,
        ) -> Result<Option<Vec<f32>>, EngineError> {
            Ok(Some(self.0[ctx.first - 1 + depth].clone()))
        }
    }

    /// Drafts a point mass at the last code drawn, with no draw of its own.
    pub struct RepeatDrafter;

    impl Drafter for RepeatDrafter {
        fn draft(
            &mut self,
            _model: &mut TalkerModel,
            ctx: DraftContext<'_>,
            n: usize,
            _rng: &mut Philox,
        ) -> Result<Vec<Draft>, EngineError> {
            let last = *ctx.codes.last().unwrap();
            Ok((0..n).map(|_| Draft { code: last, q: None }).collect())
        }
    }

    /// One arm's draws: every trial's 15 codes, and the shared stream's position after each.
    pub type Arm = Vec<(Vec<i32>, i64)>;

    /// On its first call, predicts the frame's `(hidden, cb0)` `trials` times under each arm, trial `t` from the
    /// shared stream at seed `1000 + t`, subsequence 0; then, and on every later call, it is the default predictor.
    pub struct Experiment {
        pub trials: usize,
        pub arms: Vec<Box<dyn CodePredictor>>,
        pub results: Rc<RefCell<Vec<Arm>>>,
        /// Whether the arms have run, on the first call.
        pub done: bool,
        /// The code predictor's vocabulary size, read from the model.
        pub vocab: Rc<std::cell::Cell<usize>>,
    }

    impl Experiment {
        pub fn run(
            arm: &mut dyn CodePredictor,
            model: &mut TalkerModel,
            hidden: &[f32],
            cb0: i32,
            sampling: Sampling,
            trials: usize,
        ) -> Result<Arm, EngineError> {
            (0..trials)
                .map(|t| {
                    let mut rng = Philox {
                        seed: 1000 + t as i64,
                        subseq: 0,
                    };
                    let codes = arm.predict(model, hidden, cb0, sampling, &mut rng, None)?.unwrap();
                    Ok((codes, rng.subseq))
                })
                .collect()
        }
    }

    impl CodePredictor for Experiment {
        fn predict(
            &mut self,
            model: &mut TalkerModel,
            hidden: &[f32],
            cb0: i32,
            sampling: Sampling,
            rng: &mut Philox,
            cancel: Option<&CancelSignal>,
        ) -> Result<Option<Vec<i32>>, EngineError> {
            if !self.done {
                self.done = true;
                self.vocab.set(model.config.cp_vocab_size as usize);
                for arm in &mut self.arms {
                    let r = Self::run(arm.as_mut(), model, hidden, cb0, sampling, self.trials)?;
                    self.results.borrow_mut().push(r);
                }
            }
            GraphCodePredictor.predict(model, hidden, cb0, sampling, rng, cancel)
        }
    }

    /// The upper tail of a chi-square distribution with `df` degrees of freedom at `x`, by the Wilson-Hilferty
    /// normal approximation (accurate to a few percent in the tail used here).
    pub fn chi_square_tail(x: f64, df: f64) -> f64 {
        if df <= 0.0 {
            return 1.0;
        }
        let z = ((x / df).cbrt() - (1.0 - 2.0 / (9.0 * df))) / (2.0 / (9.0 * df)).sqrt();
        0.5 * erfc(z / std::f64::consts::SQRT_2)
    }

    fn erfc(x: f64) -> f64 {
        // Numerical Recipes' erfcc: fractional error below 1.2e-7.
        let z = x.abs();
        let t = 1.0 / (1.0 + 0.5 * z);
        let r = t
            * (-z * z - 1.26551223
                + t * (1.00002368
                    + t * (0.37409196
                        + t * (0.09678418
                            + t * (-0.18628806
                                + t * (0.27886807
                                    + t * (-1.13520398 + t * (1.48851587 + t * (-0.82215223 + t * 0.17087277)))))))))
                .exp();
        if x >= 0.0 {
            r
        } else {
            2.0 - r
        }
    }

    /// The two-sample chi-square homogeneity test of position `i`'s codes in two arms: bins whose pooled count is
    /// under 10 are pooled into one. The p-value and the degrees of freedom.
    pub fn homogeneity(a: &Arm, b: &Arm, i: usize, vocab: usize) -> (f64, usize) {
        let mut ca = vec![0f64; vocab];
        let mut cb = vec![0f64; vocab];
        a.iter().for_each(|(c, _)| ca[c[i] as usize] += 1.0);
        b.iter().for_each(|(c, _)| cb[c[i] as usize] += 1.0);
        let (mut bins, mut rest) = (Vec::new(), (0f64, 0f64));
        for (x, y) in ca.into_iter().zip(cb) {
            if x + y >= 10.0 {
                bins.push((x, y));
            } else {
                rest = (rest.0 + x, rest.1 + y);
            }
        }
        if rest.0 + rest.1 > 0.0 {
            bins.push(rest);
        }
        let (na, nb) = (a.len() as f64, b.len() as f64);
        let stat: f64 = bins
            .iter()
            .map(|&(x, y)| {
                let total = x + y;
                let (ea, eb) = (total * na / (na + nb), total * nb / (na + nb));
                (x - ea).powi(2) / ea + (y - eb).powi(2) / eb
            })
            .sum();
        let df = bins.len().saturating_sub(1);
        (chi_square_tail(stat, df as f64).min(mode_share(a, b, i)), df)
    }

    /// The two-sided two-proportion test of how often position `i` takes the first arm's most common code: the
    /// statistic a verifier that over- or under-draws one code moves most, which the omnibus test spreads over every
    /// bin.
    fn mode_share(a: &Arm, b: &Arm, i: usize) -> f64 {
        let mut counts = std::collections::HashMap::new();
        a.iter().for_each(|(c, _)| *counts.entry(c[i]).or_insert(0usize) += 1);
        let Some((&mode, _)) = counts.iter().max_by_key(|(code, n)| (**n, -(**code as i64))) else {
            return 1.0;
        };
        let share = |x: &Arm| x.iter().filter(|(c, _)| c[i] == mode).count() as f64;
        let (na, nb) = (a.len() as f64, b.len() as f64);
        let (pa, pb) = (share(a) / na, share(b) / nb);
        let pooled = (share(a) + share(b)) / (na + nb);
        let se = (pooled * (1.0 - pooled) * (1.0 / na + 1.0 / nb)).sqrt();
        if se == 0.0 {
            return 1.0;
        }
        erfc((pa - pb).abs() / se / std::f64::consts::SQRT_2)
    }

    /// A per-position histogram of an arm, smoothed by a hundredth of a count per code so every code has some mass
    /// while `q` stays close to the histogram (one count per code would put most of the mass on the uniform part over
    /// 2,048 codes and 1,200 draws, and no drafter built from it would be sharp).
    pub fn smoothed(a: &Arm, vocab: usize) -> Vec<Vec<f32>> {
        (0..15)
            .map(|i| {
                let mut h = vec![0.01f32; vocab];
                a.iter().for_each(|(c, _)| h[c[i] as usize] += 1.0);
                let sum: f32 = h.iter().sum();
                h.iter().map(|x| x / sum).collect()
            })
            .collect()
    }

    /// Sharp drafts, clearly not `p`: per position, 90% of the mass on the default's most common code and the rest
    /// spread as [`smoothed`]. A verifier that redraws a rejection from `p` (M1) over-draws that code.
    pub fn mode_heavy(a: &Arm, vocab: usize) -> Vec<Vec<f32>> {
        smoothed(a, vocab)
            .into_iter()
            .map(|q| {
                let mode = argmax(&q);
                let mut h: Vec<f32> = q.iter().map(|x| 0.1 * x).collect();
                h[mode] += 0.9;
                h
            })
            .collect()
    }

    /// Sharp drafts the other way: per position, the default's most common code all but left out (a thousandth of
    /// its mass) and the rest as [`smoothed`]. A verifier that accepts with `p(d)` and ignores `q` (M2) rejects the
    /// well-proposed codes, and its residual piles onto the left-out one.
    pub fn mode_light(a: &Arm, vocab: usize) -> Vec<Vec<f32>> {
        smoothed(a, vocab)
            .into_iter()
            .map(|mut q| {
                let mode = argmax(&q);
                q[mode] *= 1e-3;
                let sum: f32 = q.iter().sum();
                q.iter().map(|x| x / sum).collect()
            })
            .collect()
    }

    fn argmax(q: &[f32]) -> usize {
        (0..q.len()).fold(0, |b, i| if q[i] > q[b] { i } else { b })
    }
}

/// Drafter offset files for the tests (#685): the safetensors layout `DraftOffsets::load` reads.
#[cfg(feature = "plant")]
mod offsets {
    use std::path::Path;

    /// Writes offsets of `rank` for every pair `keep` admits, `down` and `up` filled with a fixed pseudo-random
    /// sequence scaled by `down_scale` and `up_scale` (an `up_scale` of 0 is the no-op offset).
    pub fn write(
        path: &Path,
        probe: &[f32],
        hidden: usize,
        rank: usize,
        down_scale: f32,
        up_scale: f32,
        keep: impl Fn(usize, usize) -> bool,
    ) {
        let mut state = 0x2545_f491_4f6c_dd1du64;
        let mut next = move || {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            (state >> 40) as f32 / (1u64 << 24) as f32 * 2.0 - 1.0
        };
        let mut tensors: Vec<(String, Vec<usize>, Vec<f32>)> = Vec::new();
        for j in 1..15 {
            for d in 1..=7.min(j) {
                if !keep(j, d) {
                    continue;
                }
                let down = (0..rank * hidden).map(|_| next() * down_scale).collect();
                let up = (0..hidden * rank).map(|_| next() * up_scale).collect();
                tensors.push((format!("draft.{j}.{d}.down"), vec![rank, hidden], down));
                tensors.push((format!("draft.{j}.{d}.up"), vec![hidden, rank], up));
            }
        }
        raw(path, &tensors, "F32", Some(probe));
    }

    /// Code-conditioned offsets for every pair, vocabulary 2048, `up` scaled by `up_scale` (0 is the no-op).
    pub fn write_coded(path: &Path, probe: &[f32], hidden: usize, rank: usize, up_scale: f32) {
        let mut tensors: Vec<(String, Vec<usize>, Vec<f32>)> = Vec::new();
        for j in 1..15 {
            for d in 1..=7.min(j) {
                let fill = |n: usize, s: f32| (0..n).map(|i| ((i % 7) as f32 - 3.0) * s).collect();
                tensors.push((
                    format!("draft.{j}.{d}.down"),
                    vec![rank, hidden],
                    fill(rank * hidden, 0.01),
                ));
                tensors.push((
                    format!("draft.{j}.{d}.up"),
                    vec![hidden, rank],
                    fill(hidden * rank, up_scale),
                ));
                tensors.push((
                    format!("draft.{j}.{d}.anchor"),
                    vec![2048, rank],
                    fill(2048 * rank, 0.1),
                ));
                tensors.push((format!("draft.{j}.{d}.prev"), vec![2048, rank], fill(2048 * rank, 0.1)));
            }
        }
        raw(path, &tensors, "F32", Some(probe));
    }

    /// A safetensors file of the given tensors, every one labelled `dtype`.
    pub fn raw(path: &Path, tensors: &[(String, Vec<usize>, Vec<f32>)], dtype: &str, probe: Option<&[f32]>) {
        let mut header = serde_json::Map::new();
        if let Some(p) = probe {
            header.insert(
                "__metadata__".into(),
                serde_json::json!({"head_probe": serde_json::to_string(p).unwrap()}),
            );
        }
        let mut off = 0usize;
        for (name, shape, v) in tensors {
            header.insert(
                name.clone(),
                serde_json::json!({"dtype": dtype, "shape": shape, "data_offsets": [off, off + 4 * v.len()]}),
            );
            off += 4 * v.len();
        }
        let mut h = serde_json::to_vec(&header).unwrap();
        while h.len() % 8 != 0 {
            h.push(b' ');
        }
        let mut bytes = (h.len() as u64).to_le_bytes().to_vec();
        bytes.extend(h);
        for (_, _, v) in tensors {
            bytes.extend(v.iter().flat_map(|x| x.to_le_bytes()));
        }
        std::fs::write(path, bytes).unwrap();
    }
}

/// #685: offsets of zero draft exactly as the untrained head drafter (same codes, same acceptance), offsets that
/// move the rows change what is drafted, and a file that does not fit the talker is refused with the reason.
#[test]
#[cfg(feature = "plant")]
#[ignore = "needs GGTTS_TINY_TALKER (scripts/tiny_fixture.sh)"]
fn drafter_offsets_of_zero_are_the_untrained_drafter_and_a_bad_file_is_refused() {
    use ggtts_qwen3_tts::talker::{HeadDrafter, SpeculativeCodePredictor};
    use std::rc::Rc;
    let mut talker = Talker::load(&talker_path(), 4).unwrap();
    let hs = talker.cp_hidden_size();
    let dir = std::env::temp_dir().join(format!("ggtts-offsets-zero-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = |name: &str| dir.join(name);
    let probe = talker.head_probe().unwrap();
    offsets::write(&file("zero.safetensors"), &probe, hs, 8, 0.05, 0.0, |_, _| true);
    offsets::write(&file("moved.safetensors"), &probe, hs, 8, 0.05, 0.05, |_, _| true);
    offsets::write_coded(&file("zero-coded.safetensors"), &probe, hs, 8, 0.0);
    let text = texts().into_iter().next().unwrap().1;
    let mut run = |o: Option<&str>| {
        let offsets = o.map(|n| Rc::new(talker.load_draft_offsets(&file(n)).unwrap()));
        assert_eq!(offsets.as_ref().map_or(77, |o| o.len()), 77);
        let spec = SpeculativeCodePredictor::new(4, Box::new(HeadDrafter { greedy: false, offsets }));
        let stats = spec.stats.clone();
        talker.set_code_predictor(Box::new(spec));
        let g = talker
            .generate(
                &text,
                None,
                "hk_cantonese_speaker",
                language_id("zh").unwrap(),
                SEED,
                40,
                Sampling::default(),
            )
            .unwrap();
        let s = stats.borrow().clone();
        (g.codes, s)
    };
    let (untrained, s0) = run(None);
    let (zero, s1) = run(Some("zero.safetensors"));
    assert_eq!(
        zero, untrained,
        "zero offsets drew other codes than the untrained drafter"
    );
    assert_eq!(s1, s0, "zero offsets accepted differently from the untrained drafter");
    let (zero_coded, s3) = run(Some("zero-coded.safetensors"));
    assert_eq!(zero_coded, untrained, "zero code-conditioned offsets drew other codes");
    assert_eq!(s3, s0, "zero code-conditioned offsets accepted differently");
    let (_, s2) = run(Some("moved.safetensors"));
    assert_ne!(
        s2.accepted, s0.accepted,
        "offsets that move every row changed no acceptance"
    );
    // Refusals, each with its reason.
    let mut refused_as =
        |name: &str, tensors: Vec<(String, Vec<usize>, Vec<f32>)>, dtype: &str, p: Option<&[f32]>, says: &str| {
            offsets::raw(&file(name), &tensors, dtype, p);
            let e = talker.load_draft_offsets(&file(name)).unwrap_err();
            assert!(e.to_string().contains(says), "{name}: {e}");
        };
    let mut refused = |name: &str, tensors: Vec<(String, Vec<usize>, Vec<f32>)>, dtype: &str, says: &str| {
        refused_as(name, tensors, dtype, Some(&probe), says)
    };
    let pair = |j: usize, d: usize, width: usize| {
        vec![
            (format!("draft.{j}.{d}.down"), vec![2, width], vec![0.0; 2 * width]),
            (format!("draft.{j}.{d}.up"), vec![width, 2], vec![0.0; 2 * width]),
        ]
    };
    refused(
        "width.safetensors",
        pair(3, 1, hs + 1),
        "F32",
        "do not fit a hidden width",
    );
    refused("range.safetensors", pair(15, 1, hs), "F32", "out of range");
    refused("distance.safetensors", pair(2, 3, hs), "F32", "out of range");
    refused("dtype.safetensors", pair(3, 1, hs), "F16", "not F32");
    refused("alone.safetensors", pair(3, 1, hs)[..1].to_vec(), "F32", "has no up");
    let mut half = pair(3, 1, hs);
    half.push(("draft.3.1.anchor".into(), vec![4, 2], vec![0.0; 8]));
    refused("half.safetensors", half, "F32", "come together");
    let mut wrong = pair(3, 1, hs);
    wrong.push(("draft.3.1.anchor".into(), vec![2048, 3], vec![0.0; 2048 * 3]));
    wrong.push(("draft.3.1.prev".into(), vec![2048, 3], vec![0.0; 2048 * 3]));
    refused("rank.safetensors", wrong, "F32", "vocabulary by rank");
    let mut small = pair(3, 1, hs);
    small.push(("draft.3.1.anchor".into(), vec![4, 2], vec![0.0; 8]));
    small.push(("draft.3.1.prev".into(), vec![4, 2], vec![0.0; 8]));
    refused("vocab.safetensors", small, "F32", "code predictor has 2048");
    let other: Vec<f32> = probe.iter().map(|x| x + 1.0).collect();
    refused_as(
        "other.safetensors",
        pair(3, 1, hs),
        "F32",
        Some(&other),
        "trained on another talker",
    );
    refused_as("anonymous.safetensors", pair(3, 1, hs), "F32", None, "names no talker");
    std::fs::write(file("short.safetensors"), b"abc").unwrap();
    assert!(talker.load_draft_offsets(&file("short.safetensors")).is_err());
    assert!(talker.load_draft_offsets(&file("missing.safetensors")).is_err());
}

/// Runs the arms of a speculative experiment on the first frame of one fixture text.
#[cfg(feature = "plant")]
fn speculative_experiment(
    arms: Vec<Box<dyn ggtts_qwen3_tts::talker::CodePredictor>>,
    trials: usize,
) -> (Vec<speculative::Arm>, usize) {
    use std::cell::RefCell;
    use std::rc::Rc;
    let path = talker_path();
    let mut talker = Talker::load(&path, 4).unwrap();
    let results = Rc::new(RefCell::new(Vec::new()));
    let vocab = Rc::new(std::cell::Cell::new(0));
    talker.set_code_predictor(Box::new(speculative::Experiment {
        trials,
        arms,
        results: results.clone(),
        done: false,
        vocab: vocab.clone(),
    }));
    let text = texts().into_iter().next().unwrap().1;
    talker
        .generate_streamed(
            &text,
            None,
            "hk_cantonese_speaker",
            language_id("zh").unwrap(),
            SEED,
            2,
            Sampling::default(),
            None,
            None,
        )
        .unwrap();
    let r = results.borrow().clone();
    (r, vocab.get())
}

/// #594 AC2 and AC3 on a real graph, from fixed hidden states (the first frame of a fixture text, at the tiny model's
/// default sampler): the speculative predictor's codes against the default's.
///
/// * **K = 1 is the default bit for bit**: every trial's 15 codes, and the shared stream's position after them.
/// * **Exactness at K = 4**, with a uniform drafter (mostly rejected: the residual draw), an empirical one (mostly
///   accepted) and two sharp ones whose `q` is clearly not `p` (mode-heavy and mode-light): per position, both the
///   two-sample chi-square homogeneity test against the default (bins pooled below 10) and the two-proportion test of
///   the default's most common code have p at least `P_MIN`, over `TRIALS` draws each.
/// * **Three wrong verifiers fail it**: accepting every draft (uniform drafter), redrawing a rejection from `p`
///   instead of `max(0, p - q)` (M1, mode-heavy drafter), and accepting with `p(d)` while ignoring `q` (M2, mode-light
///   drafter). The uniform and smoothed drafters alone cannot see M1 or M2, since their residual is close to `p`.
/// * **Determinism and the stream position**: the same seeds and K give the same codes twice, and every frame leaves
///   the shared stream at 15, whatever was accepted.
#[test]
#[cfg(feature = "plant")]
#[ignore = "needs GGTTS_TINY_TALKER (scripts/tiny_fixture.sh)"]
fn speculative_codebooks_are_drawn_from_the_default_distribution_on_the_tiny_model() {
    use ggtts_qwen3_tts::talker::{
        CodePredictor, GraphCodePredictor, HeadDrafter, SpeculativeCodePredictor, SpeculativePlant,
    };
    use speculative::{homogeneity, mode_heavy, mode_light, smoothed, EmpiricalDrafter, RepeatDrafter, UniformDrafter};

    const TRIALS: usize = 1200;
    const P_MIN: f64 = 1e-4;
    // The default, then K = 1, then the uniform drafter twice (determinism), the repeat drafter, and the plant.
    let mut planted = SpeculativeCodePredictor::new(4, Box::new(UniformDrafter));
    planted.plant = SpeculativePlant::AcceptEveryDraft;
    // Offsets that move every draft's row (#685): the drafts change, the distribution must not.
    let moved = {
        let mut talker = Talker::load(&talker_path(), 1).unwrap();
        let probe = talker.head_probe().unwrap();
        let dir = std::env::temp_dir().join(format!("ggtts-offsets-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (path, coded) = (dir.join("moved.safetensors"), dir.join("coded.safetensors"));
        offsets::write(&path, &probe, talker.cp_hidden_size(), 8, 0.05, 0.05, |_, _| true);
        offsets::write_coded(&coded, &probe, talker.cp_hidden_size(), 8, 0.05);
        (
            std::rc::Rc::new(talker.load_draft_offsets(&path).unwrap()),
            std::rc::Rc::new(talker.load_draft_offsets(&coded).unwrap()),
        )
    };
    let (moved, coded) = moved;
    let arms: Vec<Box<dyn CodePredictor>> = vec![
        Box::new(GraphCodePredictor),
        Box::new(SpeculativeCodePredictor::new(1, Box::new(UniformDrafter))),
        Box::new(SpeculativeCodePredictor::new(4, Box::new(UniformDrafter))),
        Box::new(SpeculativeCodePredictor::new(4, Box::new(UniformDrafter))),
        Box::new(SpeculativeCodePredictor::new(4, Box::new(RepeatDrafter))),
        Box::new(planted),
        Box::new(SpeculativeCodePredictor::new(4, Box::new(HeadDrafter::default()))),
        Box::new(SpeculativeCodePredictor::new(
            4,
            Box::new(HeadDrafter {
                greedy: true,
                offsets: None,
            }),
        )),
        Box::new(SpeculativeCodePredictor::new(
            4,
            Box::new(HeadDrafter {
                greedy: false,
                offsets: Some(moved),
            }),
        )),
        Box::new(SpeculativeCodePredictor::new(
            4,
            Box::new(HeadDrafter {
                greedy: false,
                offsets: Some(coded),
            }),
        )),
    ];
    let (r, vocab) = speculative_experiment(arms, TRIALS);
    let [default, k1, uniform, uniform_again, repeat, plant, heads, heads_greedy, heads_moved, heads_coded] =
        <[_; 10]>::try_from(r).unwrap();
    assert_ne!(heads_moved, heads, "the offsets did not change a single draft");
    assert_ne!(
        heads_coded, heads,
        "the code-conditioned offsets did not change a single draft"
    );
    assert_eq!(k1, default, "K = 1 is not the default predictor bit for bit");
    assert_eq!(uniform, uniform_again, "the same seeds and K gave other codes");
    for arm in [
        &uniform,
        &repeat,
        &plant,
        &heads,
        &heads_greedy,
        &heads_moved,
        &heads_coded,
    ] {
        assert!(
            arm.iter().all(|(_, s)| *s == 15),
            "a frame left the shared stream away from 15"
        );
    }
    // Drafters built from the default's own histogram, run on the same frame separately: the smoothed one, the two
    // sharp ones, and the two wrong verifiers each sharp drafter exposes.
    let spec = |q: Vec<Vec<f32>>, plant: SpeculativePlant| -> Box<dyn CodePredictor> {
        let mut p = SpeculativeCodePredictor::new(4, Box::new(EmpiricalDrafter(q)));
        p.plant = plant;
        Box::new(p)
    };
    let (heavy, light) = (mode_heavy(&default, vocab), mode_light(&default, vocab));
    let (r2, _) = speculative_experiment(
        vec![
            spec(smoothed(&default, vocab), SpeculativePlant::None),
            spec(heavy.clone(), SpeculativePlant::None),
            spec(light.clone(), SpeculativePlant::None),
            spec(heavy, SpeculativePlant::RedrawFromP),
            spec(light, SpeculativePlant::IgnoreQ),
        ],
        TRIALS,
    );
    let [empirical, sharp_heavy, sharp_light, m1, m2] = <[_; 5]>::try_from(r2).unwrap();
    let mut failures = Vec::new();
    for (name, arm, should_pass) in [
        ("uniform drafter", &uniform, true),
        ("repeat drafter", &repeat, true),
        ("empirical drafter", &empirical, true),
        ("sharp drafter, mode-heavy", &sharp_heavy, true),
        ("sharp drafter, mode-light", &sharp_light, true),
        ("head drafter (#627)", &heads, true),
        ("head drafter, greedy (#627)", &heads_greedy, true),
        ("head drafter, offsets (#685)", &heads_moved, true),
        ("head drafter, code-conditioned offsets (#685)", &heads_coded, true),
        ("planted: accept every draft", &plant, false),
        ("planted M1: redraw from p", &m1, false),
        ("planted M2: ignore q", &m2, false),
    ] {
        let ps: Vec<(f64, usize)> = (0..15).map(|i| homogeneity(&default, arm, i, vocab)).collect();
        let worst = ps.iter().map(|p| p.0).fold(1.0, f64::min);
        let passed = worst >= P_MIN;
        println!(
            "{name:<32} worst p over 15 positions {worst:.2e} (bound {P_MIN:e}, df {:?}): {}",
            ps.iter().map(|p| p.1).collect::<Vec<_>>(),
            if passed { "same distribution" } else { "DIFFERS" }
        );
        if passed != should_pass {
            failures.push(name);
        }
    }
    assert!(failures.is_empty(), "the exactness check was wrong on {failures:?}");
}

/// #626 AC2 on a real graph: `render.stream_unit` `frame` through the shared pipeline hands the first chunk out in
/// pieces as its frames are decoded, the pieces are the read, the read is the carried frame decoder's stream of the
/// kept draw's codes bit for bit, and those codes are the ones `chunk` generates at the same seed (frame streaming
/// changes how the draw is decoded and delivered, never what is drawn).
#[test]
#[ignore = "needs GGTTS_TINY_TALKER and GGTTS_CODEC (scripts/tiny_fixture.sh)"]
fn frame_streaming_hands_out_the_carried_stream_of_the_kept_draw_on_the_tiny_model() {
    use ggtts_core::engine::Codes;
    use ggtts_core::hooks::Hooks;
    use ggtts_core::pipeline::{exact, render_plan, DurationJudge, Observers, Output, RenderOptions, StreamMode};
    use ggtts_core::trace::NullEvents;
    use ggtts_qwen3_tts::codec::Decoder;
    use ggtts_qwen3_tts::stream::{stream_codes, Context, DEFAULT_EVERY, DEFAULT_HOLD};
    let (talker, codec) = (talker_path(), codec_path());
    let voice = Voice {
        max_frames: STREAM_FRAMES,
        ..Default::default()
    };
    let mut engine = Qwen3Tts::load(&talker, &codec, 4, voice).unwrap();
    let mut dec = Decoder::load(&codec, 4).unwrap();
    let (_, text) = texts().into_iter().next().unwrap();
    let chunks = exact::chunks(&text).unwrap();
    let render = |engine: &mut Qwen3Tts, unit: &str| {
        let mut opts = RenderOptions {
            stream_unit: unit.into(),
            ..RenderOptions::for_profile(engine.profile())
        };
        exact::options(&mut opts);
        let mut pieces: Vec<Vec<f32>> = Vec::new();
        let mut sink = |p: ggtts_core::pipeline::StreamPiece<'_>| {
            pieces.push(p.samples.to_vec());
            Ok(())
        };
        let mut kept: Option<Codes> = None;
        let mut on_codes = |_: usize, _: &ggtts_core::pipeline::DrawRecord, c: &Codes| kept = Some(c.clone());
        let (mut events, mut hooks) = (NullEvents, Hooks::new());
        let obs = &mut Observers::new(&mut events, &mut hooks).with_codes(&mut on_codes);
        let output = Output::Stream {
            sink: &mut sink,
            level: StreamMode::Raw,
        };
        let read = render_plan(
            engine,
            &chunks,
            &exact::seeds(7),
            &mut DurationJudge,
            &opts,
            obs,
            output,
        )
        .unwrap();
        (read, pieces, kept.unwrap())
    };
    let (by_chunk, chunk_pieces, chunk_codes) = render(&mut engine, "chunk");
    let (by_frame, frame_pieces, frame_codes) = render(&mut engine, "frame");
    assert_eq!(chunk_codes, frame_codes, "frame streaming drew other codes");
    assert_eq!(chunk_pieces.len(), 1, "by chunk, the one chunk is one piece");
    let n = frame_codes.n_frames();
    assert!(
        n > DEFAULT_EVERY,
        "{n} frames is one block: nothing to stream in pieces"
    );
    assert!(
        frame_pieces.len() > 1,
        "by frame, {n} frames came in {} piece(s)",
        frame_pieces.len()
    );
    let joined: Vec<f32> = frame_pieces.concat();
    assert!(same_bits(&joined, &by_frame.samples), "the pieces are not the read");
    let codes: Vec<i32> = frame_codes.frames.iter().map(|&c| i32::from(c)).collect();
    let (carried, _) = stream_codes(&mut dec, &codes, DEFAULT_EVERY, DEFAULT_HOLD, Context::Carried).unwrap();
    assert!(
        same_bits(&by_frame.samples, &carried),
        "the read is not the carried stream of its codes"
    );
    println!(
        "{n} frames: by chunk 1 piece of {} samples; by frame {} pieces, max {} LSB from the batch decode",
        by_chunk.samples.len(),
        frame_pieces.len(),
        max_lsb(&by_frame.samples, &by_chunk.samples)
    );
}

/// #724 AC2: a tree verify pass draws the default predictor's codes. It samples each code from its own row with the
/// default predictor's uniform and descends while the code drawn is a drafted child, so a correct tree gives the
/// default's codes in (nearly) every trial, the only difference being rounding between a many-row pass and one row at
/// a time, and passes the same distribution test as the chain arms. A planted mask that lets every node see every
/// other node of the pass (siblings included) gives nodes the wrong context, and must fail the same check. Trees of 4
/// and 8 nodes with the untrained head drafter, and of 8 with code-conditioned offsets.
#[test]
#[cfg(feature = "plant")]
#[ignore = "needs GGTTS_TINY_TALKER (scripts/tiny_fixture.sh)"]
fn a_tree_draws_the_default_codes_and_a_sibling_leak_is_red_on_the_tiny_model() {
    use ggtts_qwen3_tts::talker::{
        CodePredictor, GraphCodePredictor, HeadDrafter, SpeculativeCodePredictor, SpeculativePlant, TreeShape,
    };
    use speculative::homogeneity;
    use std::rc::Rc;

    const TRIALS: usize = 1200;
    const P_MIN: f64 = 1e-4;
    /// Trials whose 15 codes must equal the default's for a tree to read as exact.
    const SAME_MIN: f64 = 0.99;
    let small = Rc::new(TreeShape::new(vec![vec![0], vec![1], vec![0, 0], vec![0, 0, 0]]).unwrap());
    let wide = Rc::new(
        TreeShape::new(vec![
            vec![0],
            vec![1],
            vec![2],
            vec![0, 0],
            vec![0, 1],
            vec![1, 0],
            vec![0, 0, 0],
            vec![0, 0, 0, 0],
        ])
        .unwrap(),
    );
    let coded = {
        let mut talker = Talker::load(&talker_path(), 1).unwrap();
        let probe = talker.head_probe().unwrap();
        let dir = std::env::temp_dir().join(format!("ggtts-tree-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("coded.safetensors");
        offsets::write_coded(&path, &probe, talker.cp_hidden_size(), 8, 0.05);
        Rc::new(talker.load_draft_offsets(&path).unwrap())
    };
    let tree = |shape: &Rc<TreeShape>, offsets, plant| -> Box<dyn CodePredictor> {
        let mut p = SpeculativeCodePredictor::new(2, Box::new(HeadDrafter { greedy: false, offsets }));
        p.tree = Some(shape.clone());
        p.plant = plant;
        Box::new(p)
    };
    let arms: Vec<Box<dyn CodePredictor>> = vec![
        Box::new(GraphCodePredictor),
        tree(&small, None, SpeculativePlant::None),
        tree(&wide, None, SpeculativePlant::None),
        tree(&wide, Some(coded), SpeculativePlant::None),
        tree(&wide, None, SpeculativePlant::TreeSiblingLeak),
    ];
    let (r, vocab) = speculative_experiment(arms, TRIALS);
    let [default, t4, t8, t8_coded, leak] = <[_; 5]>::try_from(r).unwrap();
    let mut failures = Vec::new();
    for (name, arm, should_pass) in [
        ("tree, 4 nodes", &t4, true),
        ("tree, 8 nodes", &t8, true),
        ("tree, 8 nodes, code-conditioned offsets", &t8_coded, true),
        ("planted: tree whose nodes see their siblings", &leak, false),
    ] {
        assert!(
            arm.iter().all(|(_, s)| *s == 15),
            "{name}: a frame left the shared stream away from 15"
        );
        let same = arm.iter().zip(&default).filter(|(a, b)| a.0 == b.0).count() as f64 / TRIALS as f64;
        let worst = (0..15)
            .map(|i| homogeneity(&default, arm, i, vocab).0)
            .fold(1.0, f64::min);
        let passed = worst >= P_MIN && same >= SAME_MIN;
        println!(
            "{name:<46} same codes as the default in {:.1}% of trials, worst p {worst:.2e}: {}",
            100.0 * same,
            if passed { "exact" } else { "DIFFERS" }
        );
        if passed != should_pass {
            failures.push(name);
        }
    }
    assert!(
        failures.is_empty(),
        "the tree's exactness check was wrong on {failures:?}"
    );
}

/// #728 AC2: a tree of sampled drafts, verified by multi-round speculative sampling against the residual, draws each
/// code from the default's distribution. The same instrument as the chain's: per position, the chi-square of the code
/// histograms and the two-proportion test of the default's most common code, p at least `P_MIN` over `TRIALS` draws.
/// Trees of [2, 1] and [4, 1, 1] with the untrained head drafter, [2, 1, 1] with code-conditioned offsets, and [3, 1]
/// with a sharp drafter (90% of `q` on the default's mode) must pass. Two wrong verifiers must fail, both with the sharp
/// drafter: one that tests every child against `p`, never updating the residual between rounds, and one that draws a
/// rejected node's code from `p` instead of the residual.
#[test]
#[cfg(feature = "plant")]
#[ignore = "needs GGTTS_TINY_TALKER (scripts/tiny_fixture.sh)"]
fn a_sampled_tree_draws_from_the_default_distribution_and_wrong_verifiers_are_red_on_the_tiny_model() {
    use ggtts_qwen3_tts::talker::{
        CodePredictor, Drafter, GraphCodePredictor, HeadDrafter, SpeculativeCodePredictor, SpeculativePlant, TreeShape,
    };
    use speculative::{homogeneity, mode_heavy, EmpiricalDrafter};
    use std::rc::Rc;

    const TRIALS: usize = 1200;
    const P_MIN: f64 = 1e-4;
    let coded = {
        let mut talker = Talker::load(&talker_path(), 1).unwrap();
        let probe = talker.head_probe().unwrap();
        let dir = std::env::temp_dir().join(format!("ggtts-sampled-tree-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("coded.safetensors");
        offsets::write_coded(&path, &probe, talker.cp_hidden_size(), 8, 0.05);
        Rc::new(talker.load_draft_offsets(&path).unwrap())
    };
    let tree = |branching: &[usize], drafter: Box<dyn Drafter>, plant| -> Box<dyn CodePredictor> {
        let mut p = SpeculativeCodePredictor::new(2, drafter);
        p.tree = Some(Rc::new(TreeShape::sampled(branching.to_vec()).unwrap()));
        p.plant = plant;
        Box::new(p)
    };
    let head = || Box::new(HeadDrafter::default()) as Box<dyn Drafter>;
    let (r, vocab) = speculative_experiment(
        vec![
            Box::new(GraphCodePredictor),
            tree(&[2, 1], head(), SpeculativePlant::None),
            tree(&[2, 1], head(), SpeculativePlant::None),
            tree(&[4, 1, 1], head(), SpeculativePlant::None),
            tree(
                &[2, 1, 1],
                Box::new(HeadDrafter {
                    greedy: false,
                    offsets: Some(coded),
                }),
                SpeculativePlant::None,
            ),
        ],
        TRIALS,
    );
    let [default, t21, t21_again, t411, t211_coded] = <[_; 5]>::try_from(r).unwrap();
    assert_eq!(t21, t21_again, "the same seeds and tree gave other codes");
    let heavy = mode_heavy(&default, vocab);
    let sharp = |plant| tree(&[3, 1], Box::new(EmpiricalDrafter(heavy.clone())), plant);
    let (r2, _) = speculative_experiment(
        vec![
            sharp(SpeculativePlant::None),
            sharp(SpeculativePlant::TreeNoResidual),
            sharp(SpeculativePlant::TreeRedrawFromP),
        ],
        TRIALS,
    );
    let [t31_sharp, no_residual, redraw_p] = <[_; 3]>::try_from(r2).unwrap();
    let mut failures = Vec::new();
    for (name, arm, should_pass) in [
        ("sampled tree [2, 1], head drafter", &t21, true),
        ("sampled tree [4, 1, 1], head drafter", &t411, true),
        ("sampled tree [2, 1, 1], code-conditioned offsets", &t211_coded, true),
        ("sampled tree [3, 1], sharp drafter", &t31_sharp, true),
        ("planted: no residual between rounds", &no_residual, false),
        ("planted: a rejected node drawn from p", &redraw_p, false),
    ] {
        assert!(
            arm.iter().all(|(_, s)| *s == 15),
            "{name}: a frame left the shared stream away from 15"
        );
        let worst = (0..15)
            .map(|i| homogeneity(&default, arm, i, vocab).0)
            .fold(1.0, f64::min);
        let passed = worst >= P_MIN;
        println!(
            "{name:<50} worst p over 15 positions {worst:.2e}: {}",
            if passed { "same distribution" } else { "DIFFERS" }
        );
        if passed != should_pass {
            failures.push(name);
        }
    }
    assert!(
        failures.is_empty(),
        "the sampled tree's check was wrong on {failures:?}"
    );
}

#[test]
fn tiny_stream_case_partition_preserves_asserted_cases() {
    use ggtts_qwen3_tts::stream::Context;
    let required = stream_cases(false);
    let extended = stream_cases(true);
    assert!(required.contains(&(Context::Prefix, 12, 32, Expect::Identical)));
    for block in [1, 4, 12] {
        assert!(required.contains(&(Context::Carried, block, 0, Expect::Within(CARRIED_TOLERANCE_LSB))));
    }
    assert!(required.contains(&(Context::Prefix, 12, 0, Expect::Control)));
    assert!(!required.contains(&(Context::Prefix, 1, 0, Expect::Control)));
    assert!(!required.contains(&(Context::Prefix, 4, 0, Expect::Control)));
    assert!(extended.contains(&(Context::Prefix, 1, 0, Expect::Control)));
    assert!(extended.contains(&(Context::Prefix, 4, 0, Expect::Control)));
    assert!(required.iter().all(|case| extended.contains(case)));
    assert_eq!(extended.len(), required.len() + 2);
    #[cfg(feature = "plant")]
    {
        assert!(required.contains(&(Context::NewFramesOnly, 12, 32, Expect::Beyond(0))));
        assert!(required.contains(&(Context::CarriedReset, 12, 0, Expect::Beyond(CARRIED_TOLERANCE_LSB))));
    }
}
