//! Which runtime a fixed-shape part of the model (the decoder, the flow head) runs on, and the rule for falling
//! back to the CPU.
//!
//! Today the engine has one runtime, ggml on the CPU, so [`choose`] always ends there. The rule is here ahead of a
//! second runtime so that one arrives into a path that already refuses it when it is wrong:
//!
//! * A runtime the load **names** is used or refused, never swapped for another.
//! * With **none named**, the runtimes are tried fastest first ([`auto_tries`]) and ggml last. One that does not
//!   load (no usable GPU driver, a missing or unreadable graph), or that loads and fails its load check, is passed
//!   over: the reason is logged as a warning and kept in [`Chosen::passed_over`], and the next is tried.
//! * The **load check** runs the part on fixed input on both the candidate and the CPU ([`check_decoder`] for the
//!   decoder) and refuses a candidate whose answer is not finite, the wrong length, or further than a tolerance
//!   from the CPU's ([`within`]). ggml is the reference and is not checked against itself.
//!
//! Nothing here needs a compute backend.

/// The CPU runtime: every build has it, and it is what the others are held to.
pub const GGML: &str = "ggml";

/// The runtimes an unnamed choice tries before [`GGML`], fastest first: the GPU with 16-bit arithmetic, then the
/// GPU with 32-bit. The names are `load.codec_runtime`'s.
pub const AUTO_ORDER: [&str; 2] = ["litert-gpu-fp16", "litert-gpu"];

/// The runtimes a load may name but an unnamed choice does not try: LiteRT on the CPU, which is not faster than
/// ggml's own CPU decoder.
pub const NAMED_ONLY: [&str; 1] = ["litert-cpu"];

/// The largest sample difference from the CPU decoder a candidate decoder may have on the load check. Provisional:
/// a graph on a desktop CPU is within 2e-3 of the CPU decoder on real lines (`DESIGN.md`), and no phone GPU has
/// been measured, so this allows five times that and is to be set again from the phone runs.
pub const DECODER_TOLERANCE: f32 = 1e-2;

/// The runtimes an unnamed choice tries, in order: [`AUTO_ORDER`] when this build and device can run them at all,
/// then [`GGML`], which always can.
pub fn auto_tries(accelerated: bool) -> Vec<&'static str> {
    let mut tries = if accelerated { AUTO_ORDER.to_vec() } else { Vec::new() };
    tries.push(GGML);
    tries
}

/// A runtime an unnamed choice tried and did not use.
#[derive(Debug, Clone, PartialEq)]
pub struct PassedOver {
    pub runtime: &'static str,
    pub why: String,
}

/// What [`choose`] settled on.
#[derive(Debug)]
pub struct Chosen<T> {
    pub part: T,
    pub runtime: &'static str,
    /// The runtimes tried before it, each with why it was not used; empty when the first one was.
    pub passed_over: Vec<PassedOver>,
}

/// Pick the runtime `what` (the part's name, for messages) runs on.
///
/// `asked` is the runtime the load names, if any; `tries` what to try when it names none. `load` makes the part on
/// a runtime and `check` is that runtime's load check; neither is called for a runtime that is not reached, so the
/// CPU's copy is not loaded when a faster one is used.
pub fn choose<T>(
    what: &str,
    asked: Option<&str>,
    tries: &[&'static str],
    mut load: impl FnMut(&'static str) -> Result<T, String>,
    mut check: impl FnMut(&'static str, &mut T) -> Result<(), String>,
) -> Result<Chosen<T>, String> {
    let mut attempt = |runtime: &'static str| -> Result<T, String> {
        let mut part = load(runtime)?;
        if runtime != GGML {
            check(runtime, &mut part).map_err(|e| format!("it failed its load check: {e}"))?;
        }
        Ok(part)
    };
    if let Some(name) = asked {
        let known = AUTO_ORDER
            .iter()
            .chain(&NAMED_ONLY)
            .chain([&GGML])
            .find(|r| **r == name);
        let Some(runtime) = known else {
            return Err(format!(
                "load.codec_runtime {name}: not a runtime {what} runs ({GGML}, {}, {})",
                NAMED_ONLY.join(", "),
                AUTO_ORDER.join(", ")
            ));
        };
        return match attempt(runtime) {
            Ok(part) => Ok(Chosen {
                part,
                runtime,
                passed_over: Vec::new(),
            }),
            Err(why) => Err(format!("load.codec_runtime {runtime}: {what} is not run on it ({why})")),
        };
    }
    let mut passed_over = Vec::new();
    for (i, runtime) in tries.iter().enumerate() {
        match attempt(runtime) {
            Ok(part) => {
                return Ok(Chosen {
                    part,
                    runtime,
                    passed_over,
                })
            }
            Err(why) => {
                match tries.get(i + 1) {
                    Some(next) => tracing::warn!("{what}: {runtime} is not used ({why}); falling back to {next}"),
                    None => tracing::warn!("{what}: {runtime} is not used ({why}); nothing is left to try"),
                }
                passed_over.push(PassedOver { runtime, why });
            }
        }
    }
    Err(match passed_over.last() {
        Some(last) => format!(
            "{what}: no runtime loaded; the last, {}, said: {}",
            last.runtime, last.why
        ),
        None => format!("{what}: no runtime to try"),
    })
}

/// Whether `got` is `want` to within `tolerance`: the same length, every value finite, and no value further than
/// `tolerance` from its counterpart. The error says which of these failed.
pub fn within(got: &[f32], want: &[f32], tolerance: f32) -> Result<(), String> {
    if got.len() != want.len() {
        return Err(format!("{} values where the CPU gives {}", got.len(), want.len()));
    }
    if let Some(i) = got.iter().position(|v| !v.is_finite()) {
        return Err(format!("value {i} is {}", got[i]));
    }
    let worst = got.iter().zip(want).map(|(a, b)| (a - b).abs()).fold(0f32, f32::max);
    if worst > tolerance {
        return Err(format!(
            "its answer is {worst:.3e} from the CPU's, and {tolerance:.0e} is allowed"
        ));
    }
    Ok(())
}

/// A decoder that takes a chunk's latent frames a block at a time, carrying its state: what the engine's CPU
/// decoder is, and what another runtime's decoder has to be.
pub trait BlockDecoder {
    /// Decode the next frames of a chunk (`frames[f * channels + c]`) and update `state`, empty at a chunk's start.
    fn decode_block(&mut self, latents: &[f32], state: &mut Vec<Vec<f32>>) -> Result<Vec<f32>, String>;
}

/// The fixed latent frames the decoder's load check decodes: `blocks` blocks of `block_frames` frames of
/// `channels` channels, a fixed pattern of about unit size with no two blocks alike.
pub fn check_latents(channels: usize, block_frames: usize, blocks: usize) -> Vec<Vec<f32>> {
    (0..blocks)
        .map(|b| {
            (0..block_frames * channels)
                .map(|i| {
                    let (frame, channel) = ((b * block_frames + i / channels) as f32, (i % channels) as f32);
                    (0.37 * frame + 0.11 * channel).sin() + 0.5 * (0.05 * frame * (channel + 1.0)).cos()
                })
                .collect()
        })
        .collect()
}

/// The decoder's load check: `candidate` decodes three blocks of [`check_latents`] one after another, as
/// `reference` (the CPU decoder) does, and each block's audio must be [`within`] `tolerance` of the reference's.
/// Three blocks, so that a decoder which does not carry its state from block to block is caught on the second.
pub fn check_decoder(
    candidate: &mut dyn BlockDecoder,
    reference: &mut dyn BlockDecoder,
    channels: usize,
    block_frames: usize,
    tolerance: f32,
) -> Result<(), String> {
    let (mut ours, mut theirs) = (Vec::new(), Vec::new());
    for (b, block) in check_latents(channels, block_frames, 3).iter().enumerate() {
        let want = reference
            .decode_block(block, &mut ours)
            .map_err(|e| format!("the CPU decoder failed on the check's block {b}: {e}"))?;
        let got = candidate
            .decode_block(block, &mut theirs)
            .map_err(|e| format!("block {b}: {e}"))?;
        within(&got, &want, tolerance).map_err(|e| format!("block {b}: {e}"))?;
    }
    Ok(())
}

/// The largest velocity difference from the CPU flow head a candidate may have on its load check, set between what a
/// correct export reaches and what a planted fault does (`tests/litert_flow.rs`,
/// `the_tolerance_sits_between_the_spread_and_the_planted_fault`, with the fp16 export and the 279 traced calls,
/// whose velocities peak near 7):
///
/// | | desktop (x86-64) | Galaxy Z Fold3 |
/// |---|---|---|
/// | the export against the trace, worst of 837 answers | 4.97e-3 | 4.97e-3 |
/// | the load check's probe against this machine's ggml flow head (f16) | 2.36e-3 | 2.05e-2 |
/// | the planted wrong time, smallest of 279 calls | 0.769 | 0.769 |
///
/// The phone's probe is larger because its ggml flow head is further from the trace (1.49e-2), not the export. 1e-1
/// is near the band's middle on a log scale: about five times the largest correct figure and about eight times below
/// the smallest planted fault. It still refuses a flow head with other weights (the 4-bit file's, 0.78 to 0.83) and
/// the GPU at fp16 on the Fold3 (1.68).
pub const FLOW_TOLERANCE: f32 = 1e-1;

/// The flow head: the velocity for each row's noisy patch at time `t`, as [`crate::generator::Model::velocity`]
/// takes and gives it. What the engine's CPU flow head is, and what another runtime's has to be.
pub trait FlowHead {
    /// `x` and `previous` hold the rows' patches one after another, frame by frame; `steers` one steering per row.
    /// Gives each row's steered velocity, then (when `both`) its unsteered one.
    fn velocity(
        &self,
        x: &[f32],
        previous: &[f32],
        steers: &[&[f32]],
        t: f32,
        both: bool,
    ) -> Result<Vec<Vec<f32>>, String>;
}

/// A fixed pattern of `n` values of about unit size, different for each `seed`.
fn pattern(n: usize, seed: f32) -> Vec<f32> {
    (0..n)
        .map(|i| (0.37 * i as f32 + seed).sin() + 0.5 * (0.013 * i as f32 * (seed + 1.0)).cos())
        .collect()
}

/// The flow head's load check: `candidate` answers fixed inputs as `reference` (the CPU flow head) does, for one row
/// and for `rows` rows, with guidance and without, at two times; every velocity must be within `tolerance` of the
/// reference's ([`flow_probe`] gives the distance). `patch` is a patch's values (frames times channels) and `steer` a
/// steering's.
pub fn check_flow(
    candidate: &dyn FlowHead,
    reference: &dyn FlowHead,
    patch: usize,
    steer: usize,
    rows: usize,
    tolerance: f32,
) -> Result<(), String> {
    let (worst, at) = flow_probe(candidate, reference, patch, steer, rows)?;
    if worst > tolerance {
        return Err(format!(
            "{at}: its answer is {worst:.3e} from the CPU's, and {tolerance:.0e} is allowed"
        ));
    }
    Ok(())
}

/// The load check's inputs answered by both flow heads: the largest difference of any velocity value, and which
/// answer it is in (the first, of equals). An error when an answer is missing, has the wrong length or is not finite.
pub fn flow_probe(
    candidate: &dyn FlowHead,
    reference: &dyn FlowHead,
    patch: usize,
    steer: usize,
    rows: usize,
) -> Result<(f32, String), String> {
    let (mut worst, mut at) = (0f32, String::new());
    for r in [1, rows.max(1)] {
        let x = pattern(r * patch, 0.3);
        let previous = pattern(r * patch, 1.7);
        let steers: Vec<Vec<f32>> = (0..r).map(|i| pattern(steer, 2.9 + i as f32)).collect();
        let steers: Vec<&[f32]> = steers.iter().map(Vec::as_slice).collect();
        for (t, both) in [(0.9, true), (0.35, false)] {
            let want = reference
                .velocity(&x, &previous, &steers, t, both)
                .map_err(|e| format!("the CPU flow head failed on the check: {e}"))?;
            let got = candidate
                .velocity(&x, &previous, &steers, t, both)
                .map_err(|e| format!("{r} rows at time {t}: {e}"))?;
            if got.len() != want.len() {
                return Err(format!(
                    "{r} rows at time {t}: {} answers where the CPU gives {}",
                    got.len(),
                    want.len()
                ));
            }
            for (i, (g, w)) in got.iter().zip(&want).enumerate() {
                let here = format!("{r} rows at time {t}, answer {i}");
                within(g, w, f32::INFINITY).map_err(|e| format!("{here}: {e}"))?;
                let d = g.iter().zip(w).map(|(a, b)| (a - b).abs()).fold(0f32, f32::max);
                if d > worst || at.is_empty() {
                    (worst, at) = (d, here);
                }
            }
        }
    }
    Ok((worst, at))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    /// A stand-in decoder: a running sum over the frames, so its audio depends on everything before it in the
    /// chunk. `forgets` plants the defect of not carrying state; `off` adds a constant error.
    struct Sum {
        forgets: bool,
        off: f32,
    }

    impl BlockDecoder for Sum {
        fn decode_block(&mut self, latents: &[f32], state: &mut Vec<Vec<f32>>) -> Result<Vec<f32>, String> {
            if state.is_empty() || self.forgets {
                *state = vec![vec![0.0]];
            }
            Ok(latents
                .iter()
                .map(|v| {
                    state[0][0] = 0.9 * state[0][0] + 0.1 * v;
                    state[0][0] + self.off
                })
                .collect())
        }
    }

    fn exact() -> Sum {
        Sum {
            forgets: false,
            off: 0.0,
        }
    }

    #[test]
    fn an_unnamed_choice_takes_the_first_runtime_that_loads_and_never_loads_the_rest() {
        let loaded = RefCell::new(Vec::new());
        let chosen = choose(
            "the decoder",
            None,
            &auto_tries(true),
            |r| {
                loaded.borrow_mut().push(r);
                Ok(r)
            },
            |_, _| Ok(()),
        )
        .unwrap();
        assert_eq!(chosen.runtime, "litert-gpu-fp16");
        assert!(chosen.passed_over.is_empty());
        assert_eq!(*loaded.borrow(), ["litert-gpu-fp16"]);
    }

    #[test]
    fn with_no_gpu_driver_an_unnamed_choice_falls_back_to_the_cpu_and_says_why() {
        // The probe planted to fail: no GPU runtime loads.
        let chosen = choose(
            "the decoder",
            None,
            &auto_tries(true),
            |r| match r {
                GGML => Ok(r),
                _ => Err("LiteRT registered no GPU accelerator".to_string()),
            },
            |_, _| Ok(()),
        )
        .unwrap();
        assert_eq!(chosen.runtime, GGML);
        assert_eq!(
            chosen.passed_over,
            AUTO_ORDER.map(|runtime| PassedOver {
                runtime,
                why: "LiteRT registered no GPU accelerator".into()
            })
        );
    }

    #[test]
    fn a_runtime_that_fails_its_load_check_is_passed_over_and_the_cpu_is_never_checked() {
        let checked = RefCell::new(Vec::new());
        let chosen = choose("the decoder", None, &auto_tries(true), Ok, |r, _| {
            checked.borrow_mut().push(r);
            match r {
                "litert-gpu-fp16" => Err("block 0: its answer is 3.000e-1 from the CPU's".to_string()),
                _ => Ok(()),
            }
        })
        .unwrap();
        assert_eq!(chosen.runtime, "litert-gpu");
        assert_eq!(chosen.passed_over.len(), 1);
        assert_eq!(chosen.passed_over[0].runtime, "litert-gpu-fp16");
        assert!(chosen.passed_over[0]
            .why
            .starts_with("it failed its load check: block 0"));
        // With every GPU check failing, the CPU is used without a check of its own.
        checked.borrow_mut().clear();
        let chosen = choose("the decoder", None, &auto_tries(true), Ok, |r, _| {
            checked.borrow_mut().push(r);
            Err("wrong".to_string())
        })
        .unwrap();
        assert_eq!(chosen.runtime, GGML);
        assert_eq!(*checked.borrow(), AUTO_ORDER);
    }

    #[test]
    fn a_named_runtime_is_used_or_refused_and_never_swapped() {
        let loaded = RefCell::new(Vec::new());
        let refused = choose(
            "the decoder",
            Some("litert-gpu"),
            &auto_tries(true),
            |r| {
                loaded.borrow_mut().push(r);
                Err::<&str, _>("no OpenCL driver".to_string())
            },
            |_, _| Ok(()),
        )
        .unwrap_err();
        assert_eq!(
            refused,
            "load.codec_runtime litert-gpu: the decoder is not run on it (no OpenCL driver)"
        );
        assert_eq!(*loaded.borrow(), ["litert-gpu"]);
        // A named runtime that loads and fails its check is refused too.
        let refused = choose("the decoder", Some("litert-gpu-fp16"), &[], Ok, |_, _| {
            Err("block 1: value 7 is NaN".to_string())
        })
        .unwrap_err();
        assert!(
            refused.contains("it failed its load check: block 1: value 7 is NaN"),
            "{refused}"
        );
        // The CPU, named, is used; an unknown name is refused before anything loads.
        let cpu = choose("the decoder", Some(GGML), &[], Ok, |_, _| Err("never asked".into())).unwrap();
        assert_eq!(cpu.runtime, GGML);
        let unknown = choose("the decoder", Some("vulkan"), &auto_tries(true), Ok, |_, _| Ok(())).unwrap_err();
        assert!(
            unknown.starts_with("load.codec_runtime vulkan: not a runtime"),
            "{unknown}"
        );
    }

    #[test]
    fn when_nothing_loads_the_error_is_the_last_runtimes() {
        let e = choose(
            "the decoder",
            None,
            &auto_tries(false),
            |_| Err::<(), _>("the file ends early".to_string()),
            |_, _| Ok(()),
        )
        .unwrap_err();
        assert_eq!(
            e,
            "the decoder: no runtime loaded; the last, ggml, said: the file ends early"
        );
    }

    #[test]
    fn within_takes_a_no_op_and_refuses_each_fault() {
        let want = [0.5f32, -0.25, 0.0];
        assert_eq!(within(&want, &want, 0.0), Ok(()));
        assert_eq!(within(&[0.5, -0.25, 0.004], &want, 5e-3), Ok(()));
        assert!(within(&[0.5, -0.25, 0.02], &want, 5e-3)
            .unwrap_err()
            .contains("from the CPU's"));
        assert!(within(&[0.5, -0.25], &want, 1.0)
            .unwrap_err()
            .contains("2 values where the CPU gives 3"));
        assert!(within(&[0.5, f32::NAN, 0.0], &want, 1.0)
            .unwrap_err()
            .contains("value 1 is NaN"));
        assert!(within(&[f32::INFINITY, 0.0, 0.0], &want, 1.0)
            .unwrap_err()
            .contains("value 0 is inf"));
    }

    #[test]
    fn the_decoder_check_passes_a_same_decoder_and_catches_one_that_forgets_its_state() {
        assert_eq!(check_decoder(&mut exact(), &mut exact(), 8, 4, 0.0), Ok(()));
        // Within the tolerance, and outside it.
        let mut near = Sum {
            forgets: false,
            off: 1e-3,
        };
        assert_eq!(check_decoder(&mut near, &mut exact(), 8, 4, DECODER_TOLERANCE), Ok(()));
        let mut far = Sum {
            forgets: false,
            off: 0.05,
        };
        let e = check_decoder(&mut far, &mut exact(), 8, 4, DECODER_TOLERANCE).unwrap_err();
        assert!(e.starts_with("block 0: its answer is"), "{e}");
        // The planted defect: a decoder that starts every block from nothing is right on the first block only.
        let mut forgets = Sum {
            forgets: true,
            off: 0.0,
        };
        let e = check_decoder(&mut forgets, &mut exact(), 8, 4, DECODER_TOLERANCE).unwrap_err();
        assert!(e.starts_with("block 1: its answer is"), "{e}");
    }

    #[test]
    fn the_check_latents_are_fixed_and_no_two_blocks_are_alike() {
        let a = check_latents(64, 4, 3);
        assert_eq!(a, check_latents(64, 4, 3));
        assert_eq!(a.iter().map(Vec::len).collect::<Vec<_>>(), [256, 256, 256]);
        assert!(a[0] != a[1] && a[1] != a[2]);
        assert!(a.iter().flatten().all(|v| v.abs() <= 1.5));
    }
}

#[cfg(test)]
mod flow_tests {
    use super::*;

    /// A stand-in flow head: each velocity is the row's patch scaled by the time plus its steering's mean, and the
    /// unsteered one leaves the steering out. `off` adds a constant error; `drops` gives one answer too few.
    struct Toy {
        off: f32,
        drops: bool,
    }

    impl FlowHead for Toy {
        fn velocity(
            &self,
            x: &[f32],
            _previous: &[f32],
            steers: &[&[f32]],
            t: f32,
            both: bool,
        ) -> Result<Vec<Vec<f32>>, String> {
            let n = x.len() / steers.len();
            let mut out = Vec::new();
            for (r, s) in steers.iter().enumerate() {
                let mean = s.iter().sum::<f32>() / s.len() as f32;
                let row = &x[r * n..(r + 1) * n];
                out.push(row.iter().map(|v| v * t + mean + self.off).collect());
                if both {
                    out.push(row.iter().map(|v| v * t + self.off).collect());
                }
            }
            if self.drops {
                out.pop();
            }
            Ok(out)
        }
    }

    #[test]
    fn a_flow_head_that_agrees_passes_its_check() {
        let exact = Toy { off: 0.0, drops: false };
        check_flow(&exact, &exact, 256, 2048, 4, FLOW_TOLERANCE).unwrap();
        let close = Toy {
            off: FLOW_TOLERANCE / 2.0,
            drops: false,
        };
        check_flow(&close, &exact, 256, 2048, 4, FLOW_TOLERANCE).unwrap();
    }

    #[test]
    fn a_flow_head_off_by_more_than_the_tolerance_or_short_an_answer_fails() {
        let exact = Toy { off: 0.0, drops: false };
        let off = Toy {
            off: 2.0 * FLOW_TOLERANCE,
            drops: false,
        };
        let err = check_flow(&off, &exact, 256, 2048, 4, FLOW_TOLERANCE).unwrap_err();
        assert!(err.starts_with("1 rows at time 0.9, answer 0:"), "{err}");
        let short = Toy { off: 0.0, drops: true };
        let err = check_flow(&short, &exact, 256, 2048, 4, FLOW_TOLERANCE).unwrap_err();
        assert!(err.contains("1 answers where the CPU gives 2"), "{err}");
    }
}
