//! The generator on tiny synthetic models of both versions: a file loads and generates, and each thing a render
//! can set (the step count, the guidance, the temperature, the seed, the length cap, a cancellation) is honoured.
//!
//! The weights are small pseudo-random numbers, so what comes out means nothing as speech. What is checked is that
//! the settings reach the arithmetic. `tests/parity.rs` checks the arithmetic itself, on the released models.

mod common;

use std::path::PathBuf;

use common::{scatter, tiny};
use ggtts_core::cancel::CancelSignal;
use ggtts_voxcpm::backend::Backend;
use ggtts_voxcpm::generator::{Model, Output, Prompt, Request, Settings, Stop};
use ggtts_voxcpm::layout::Version;
use ggtts_voxcpm::noise::{Injected, Noise, Seeded};

/// A tiny model of `version` with pseudo-random weights, written to disk once for the whole run: tests run side by
/// side, and two of them writing the same file would hand a third a half-written one.
fn model_file(version: Version) -> PathBuf {
    static FILES: std::sync::OnceLock<[PathBuf; 2]> = std::sync::OnceLock::new();
    let files = FILES.get_or_init(|| [write_model(Version::One), write_model(Version::Two)]);
    files[(version == Version::Two) as usize].clone()
}

fn write_model(version: Version) -> PathBuf {
    let model = tiny(version);
    let bytes = model.bytes_with(&scatter);
    model.write_bytes(&format!("generate-{}.gguf", version.name()), &bytes)
}

fn load(version: Version) -> Model {
    Model::load(&model_file(version), Backend::cpu(2).unwrap()).unwrap()
}

const TOKENS: [u32; 4] = [3, 7, 1, 10];

/// Settings under which the tiny model cannot stop by itself, so the cap decides the length.
fn settings(patches: usize) -> Settings {
    Settings {
        steps: 4,
        guidance: 2.0,
        temperature: 1.0,
        min_patches: 1000,
        max_patches: patches,
    }
}

fn run(model: &Model, s: &Settings, noise: &mut dyn Noise) -> Output {
    model
        .generate(&TOKENS, s, noise, &CancelSignal::new(), |_, _| {})
        .unwrap()
}

#[test]
fn both_versions_load_and_generate_finite_patches() {
    for version in [Version::One, Version::Two] {
        let model = load(version);
        let out = run(&model, &settings(5), &mut Seeded(1));
        let size = (model.config.feat_dim * model.config.patch_size) as usize;
        assert_eq!(out.patches, 5, "{version:?}");
        assert_eq!(out.latents.len(), 5 * size);
        assert_eq!(out.stop, Stop::Cap);
        assert!(
            out.latents.iter().all(|v| v.is_finite()),
            "{version:?}: {:?}",
            &out.latents[..size]
        );
        assert!(out.latents.iter().any(|v| *v != 0.0));
        assert_eq!(out.stop_scores.len(), 5);
        // A margin for each step between patches.
        assert_eq!(out.quantiser_margins.len(), 4);
        assert!(out.quantiser_margins.iter().all(|m| (0.0..=0.5).contains(m)));
    }
}

#[test]
fn the_seed_decides_the_render_and_the_same_seed_repeats_it() {
    for version in [Version::One, Version::Two] {
        let model = load(version);
        let a = run(&model, &settings(4), &mut Seeded(7));
        let b = run(&model, &settings(4), &mut Seeded(7));
        let c = run(&model, &settings(4), &mut Seeded(8));
        assert_eq!(
            a.latents, b.latents,
            "{version:?}: the same seed is the same render, bit for bit"
        );
        assert_ne!(a.latents, c.latents, "{version:?}: another seed is another render");
    }
}

#[test]
fn injected_noise_stands_in_for_the_seed() {
    let model = load(Version::Two);
    let size = (model.config.feat_dim * model.config.patch_size) as usize;
    let blocks: Vec<Vec<f32>> = (0..3)
        .map(|i| {
            let mut block = vec![0f32; size];
            Seeded(11).fill(i, &mut block);
            block
        })
        .collect();
    let seeded = run(&model, &settings(3), &mut Seeded(11));
    let injected = run(&model, &settings(3), &mut Injected(blocks));
    assert_eq!(seeded.latents, injected.latents);
}

#[test]
fn the_step_count_the_guidance_and_the_temperature_each_change_the_render() {
    for version in [Version::One, Version::Two] {
        let model = load(version);
        let base = run(&model, &settings(3), &mut Seeded(5));
        let with = |change: &dyn Fn(&mut Settings)| {
            let mut s = settings(3);
            change(&mut s);
            run(&model, &s, &mut Seeded(5)).latents
        };
        assert_ne!(base.latents, with(&|s| s.steps = 6), "{version:?}: steps");
        assert_ne!(base.latents, with(&|s| s.guidance = 1.0), "{version:?}: guidance");
        assert_ne!(base.latents, with(&|s| s.temperature = 0.5), "{version:?}: temperature");
    }
}

#[test]
fn temperature_scales_the_noise_so_zero_leaves_nothing_for_the_seed_to_decide() {
    let model = load(Version::One);
    let mut s = settings(3);
    s.temperature = 0.0;
    let a = run(&model, &s, &mut Seeded(1));
    let b = run(&model, &s, &mut Seeded(2));
    assert_eq!(a.latents, b.latents);
}

#[test]
fn one_idle_step_cannot_generate_a_patch() {
    let model = load(Version::One);
    let mut s = settings(1);
    s.steps = 1;
    let error = model
        .generate(&TOKENS, &s, &mut Seeded(3), &CancelSignal::new(), |_, _| {
            panic!("emitted a patch")
        })
        .expect_err("one step must be refused");
    assert!(error.contains("at least two solver steps"), "{error}");
}

#[test]
fn estimator_rows_match_actual_flow_invocations() {
    let model = load(Version::Two);
    for (steps, invocations) in [(2, 1), (5, 4), (10, 9)] {
        for (guidance, rows) in [(1.0, 1), (2.0, 2)] {
            model.trace_flow();
            let out = run(
                &model,
                &Settings {
                    steps,
                    guidance,
                    ..settings(2)
                },
                &mut Seeded(5),
            );
            let trace = model.take_flow_trace();
            assert_eq!(trace.len(), out.patches * invocations);
            assert!(trace.iter().all(|call| call.velocities.len() == rows));
            assert_eq!(out.timings.flow_rows, (trace.len() * rows) as u64);
        }
    }
}

#[test]
fn the_cap_ends_a_render_and_the_models_stop_is_obeyed_only_past_the_minimum() {
    let model = load(Version::One);
    assert_eq!(run(&model, &settings(2), &mut Seeded(1)).patches, 2);
    assert_eq!(run(&model, &settings(7), &mut Seeded(1)).patches, 7);
    // Let the model stop: it may only do so on a patch past the minimum, where its stop score is the larger.
    let mut s = settings(30);
    s.min_patches = 2;
    let out = run(&model, &s, &mut Seeded(1));
    let wants_stop = |i: usize| out.stop_scores[i][1] > out.stop_scores[i][0];
    match out.stop {
        Stop::Model => {
            let last = out.patches - 1;
            assert!(last > 2 && wants_stop(last), "stopped at patch {last}");
            assert!((3..last).all(|i| !wants_stop(i)), "an earlier stop was passed over");
        }
        Stop::Cap => {
            assert_eq!(out.patches, 30);
            assert!((3..30).all(|i| !wants_stop(i)), "a stop was passed over");
        }
        Stop::Cancelled => panic!("nothing cancelled this render"),
    }
}

#[test]
fn a_cancelled_render_ends_before_its_next_patch() {
    let model = load(Version::Two);
    let cancel = CancelSignal::new();
    let out = model
        .generate(&TOKENS, &settings(10), &mut Seeded(1), &cancel, |i, _| {
            if i == 1 {
                cancel.cancel();
            }
        })
        .unwrap();
    assert_eq!(out.stop, Stop::Cancelled);
    assert_eq!(out.patches, 2);
    // Cancelled before it starts: nothing is made.
    let out = model
        .generate(&TOKENS, &settings(10), &mut Seeded(1), &cancel, |_, _| {})
        .unwrap();
    assert_eq!((out.patches, out.stop), (0, Stop::Cancelled));
}

#[test]
fn what_the_patch_callback_leaves_is_what_the_model_continues_from() {
    let model = load(Version::One);
    let plain = run(&model, &settings(3), &mut Seeded(4));
    let edited = model
        .generate(
            &TOKENS,
            &settings(3),
            &mut Seeded(4),
            &CancelSignal::new(),
            |i, patch| {
                if i == 0 {
                    patch.iter_mut().for_each(|v| *v = 0.25);
                }
            },
        )
        .unwrap();
    let size = plain.latents.len() / 3;
    assert!(
        edited.latents[..size].iter().all(|v| *v == 0.25),
        "the edit is what is kept"
    );
    assert_ne!(
        plain.latents[size..],
        edited.latents[size..],
        "and what follows is made from it"
    );
}

#[test]
fn requests_the_model_cannot_serve_are_refused_saying_why() {
    let model = load(Version::One);
    let go = |tokens: &[u32], s: &Settings| {
        model
            .generate(tokens, s, &mut Seeded(1), &CancelSignal::new(), |_, _| {})
            .map(|o| o.patches)
            .unwrap_err()
    };
    assert!(go(&[], &settings(2)).contains("no text"));
    assert!(go(&[3, 11], &settings(2)).contains("token 11 is not in the model's vocabulary of 11"));
    let mut s = settings(2);
    s.steps = 0;
    assert!(go(&TOKENS, &s).contains("at least two solver steps"));
    s = settings(2);
    s.guidance = f32::NAN;
    assert!(go(&TOKENS, &s).contains("finite"));
    // The tiny model has 64 positions; four tokens and 61 patches do not fit.
    assert!(go(&TOKENS, &settings(61)).contains("more than the model's 64 positions"));
}

#[test]
fn a_file_that_ends_inside_a_tensor_is_refused_at_load() {
    let path = model_file(Version::One);
    let bytes = std::fs::read(&path).unwrap();
    let cut = path.with_file_name("generate-cut.gguf");
    // The layout check asks only that each tensor starts inside the file; the load reads every byte. The file ends
    // four bytes into the generator's last tensor (the decoder's tensors follow it).
    let layout = ggtts_voxcpm::layout::inspect(&path).unwrap();
    let last = layout.data_start + layout.tensors["stop.stop_head.weight"].offset;
    std::fs::write(&cut, &bytes[..last as usize + 4]).unwrap();
    let err = Model::load(&cut, Backend::cpu(1).unwrap()).map(|_| ()).unwrap_err();
    assert!(err.contains("the file ends before"), "{err}");
}

// ── several requests together ──

/// Four texts of different lengths, so the rows of a batch sit at different positions.
const TEXTS: [&[u32]; 4] = [&[3, 7, 1, 10], &[5, 2, 10], &[9, 4, 6, 8, 2, 10], &[1, 10]];

/// What a batch gave: each request's output, the order they ended in, and every patch handed out.
struct Batch {
    outs: Option<Vec<Output>>,
    ended: Vec<(usize, Stop, usize)>,
    patches: Vec<(usize, usize)>,
}

fn batch(model: &Model, caps: &[usize], rows: usize, cancel_after: Option<usize>) -> Batch {
    let settings: Vec<Settings> = caps.iter().map(|c| settings(*c)).collect();
    let requests: Vec<Request<'_>> = settings
        .iter()
        .enumerate()
        .map(|(i, settings)| Request {
            tokens: TEXTS[i],
            settings,
            prompt: None,
            primed: None,
        })
        .collect();
    let mut seeded: Vec<Seeded> = (0..caps.len()).map(|i| Seeded(40 + i as u64)).collect();
    let mut noises: Vec<&mut dyn Noise> = seeded.iter_mut().map(|s| s as &mut dyn Noise).collect();
    let cancel = CancelSignal::new();
    let (mut ended, mut patches) = (Vec::new(), Vec::new());
    let outs = model
        .generate_rows(
            &requests,
            rows,
            &mut noises,
            &cancel,
            &mut |request, i, _| {
                patches.push((request, i));
                if cancel_after == Some(patches.len()) {
                    cancel.cancel();
                }
            },
            &mut |request, out| ended.push((request, out.stop, out.patches)),
        )
        .unwrap();
    Batch { outs, ended, patches }
}

fn alone(model: &Model, request: usize, cap: usize) -> Output {
    model
        .generate(
            TEXTS[request],
            &settings(cap),
            &mut Seeded(40 + request as u64),
            &CancelSignal::new(),
            |_, _| {},
        )
        .unwrap()
}

/// The largest difference between two draws' latents, which must be the same length.
fn apart(a: &Output, b: &Output) -> f32 {
    assert_eq!(a.latents.len(), b.latents.len());
    a.latents
        .iter()
        .zip(&b.latents)
        .map(|(x, y)| (x - y).abs())
        .fold(0.0, f32::max)
}

/// How far a row of a batch may sit from the same request drawn alone. The arithmetic of a row is the same in
/// either, so this is room for the last bits only; latents are of order 1.
const ROW_TOLERANCE: f32 = 1e-5;

#[test]
fn each_row_of_a_batch_is_the_request_drawn_alone() {
    for version in [Version::One, Version::Two] {
        let model = load(version);
        let caps = [5, 3, 6, 4];
        for rows in [2, 4] {
            let b = batch(&model, &caps, rows, None);
            let outs = b.outs.expect("an uncancelled batch gives its outputs");
            assert_eq!(outs.len(), 4);
            for (i, out) in outs.iter().enumerate() {
                let solo = alone(&model, i, caps[i]);
                assert_eq!(
                    (out.patches, out.stop),
                    (caps[i], Stop::Cap),
                    "request {i} at {rows} rows"
                );
                let d = apart(out, &solo);
                assert!(
                    d <= ROW_TOLERANCE,
                    "request {i} at {rows} rows is {d} from its solo draw"
                );
                // What the stop head and the quantiser said for the row is the solo draw's too.
                assert_eq!(out.stop_scores.len(), solo.stop_scores.len());
                for (a, s) in out.stop_scores.iter().zip(&solo.stop_scores) {
                    assert!((a[0] - s[0]).abs() <= 1e-4 && (a[1] - s[1]).abs() <= 1e-4);
                }
                assert_eq!(out.quantiser_margins.len(), solo.quantiser_margins.len());
            }
        }
    }
}

#[test]
fn a_batch_of_one_row_is_the_requests_one_after_another() {
    let model = load(Version::One);
    let caps = [3, 2, 4];
    let b = batch(&model, &caps, 1, None);
    let outs = b.outs.unwrap();
    for (i, out) in outs.iter().enumerate() {
        assert_eq!(out.latents, alone(&model, i, caps[i]).latents, "request {i}");
    }
    let order: Vec<usize> = b.ended.iter().map(|e| e.0).collect();
    assert_eq!(order, [0, 1, 2]);
}

#[test]
fn a_row_that_stops_is_refilled_and_its_end_is_told_at_once() {
    for version in [Version::One, Version::Two] {
        let model = load(version);
        // Two rows, four requests: the second ends first and the third takes its row, then the first ends and the
        // fourth takes that one.
        let caps = [4, 2, 5, 1];
        model.trace_flow();
        let b = batch(&model, &caps, 2, None);
        let trace = model.take_flow_trace();
        assert_eq!(trace.len(), 7 * 3, "three active solves in each of seven passes");
        let order: Vec<(usize, usize)> = b.ended.iter().map(|e| (e.0, e.2)).collect();
        assert_eq!(order, [(1, 2), (0, 4), (3, 1), (2, 5)]);
        // Each pass hands out one patch a live row, rows in the order they were started.
        assert_eq!(
            b.patches,
            [
                (0, 0),
                (1, 0),
                (0, 1),
                (1, 1),
                (0, 2),
                (2, 0),
                (0, 3),
                (2, 1),
                (2, 2),
                (3, 0),
                (2, 3),
                (2, 4)
            ]
        );
        let outs = b.outs.unwrap();
        let counted = outs.iter().map(|out| out.timings.flow_rows).sum::<u64>();
        let evaluated = trace.iter().map(|call| call.velocities.len()).sum::<usize>();
        assert_eq!(evaluated, 72, "six estimator rows for each of twelve patches");
        assert_eq!(counted, evaluated as u64);
        for (i, out) in outs.iter().enumerate() {
            let d = apart(out, &alone(&model, i, caps[i]));
            assert!(d <= ROW_TOLERANCE, "refilled request {i} is {d} from its solo draw");
        }
    }
}

#[test]
fn a_cancelled_batch_stops_within_a_pass_and_gives_no_outputs() {
    let model = load(Version::One);
    // Cancelled as the third patch is handed out: the second pass's first row. The pass finishes its rows and no
    // third pass starts.
    let b = batch(&model, &[6, 6, 6], 2, Some(3));
    assert!(b.outs.is_none());
    assert_eq!(b.patches, [(0, 0), (1, 0), (0, 1), (1, 1)]);
    // Both rows being drawn end as cancelled, with what they had; the request not yet started is never told.
    assert_eq!(b.ended, [(0, Stop::Cancelled, 2), (1, Stop::Cancelled, 2)]);
}

#[test]
fn a_batch_the_model_cannot_draw_is_refused_saying_why() {
    let model = load(Version::One);
    let (a, b) = (
        settings(2),
        Settings {
            steps: 5,
            ..settings(2)
        },
    );
    let requests = [
        Request {
            tokens: TEXTS[0],
            settings: &a,
            prompt: None,
            primed: None,
        },
        Request {
            tokens: TEXTS[1],
            settings: &b,
            prompt: None,
            primed: None,
        },
    ];
    let cancel = CancelSignal::new();
    let run = |requests: &[Request<'_>], rows: usize, noises: usize| {
        let mut seeded: Vec<Seeded> = (0..noises).map(|i| Seeded(i as u64)).collect();
        let mut noises: Vec<&mut dyn Noise> = seeded.iter_mut().map(|s| s as &mut dyn Noise).collect();
        model
            .generate_rows(requests, rows, &mut noises, &cancel, &mut |_, _, _| {}, &mut |_, _| {})
            .map(|o| o.map(|o| o.len()))
    };
    let err = run(&requests, 2, 2).unwrap_err();
    assert!(
        err.contains("share the flow's steps, guidance and temperature"),
        "{err}"
    );
    assert!(run(&requests[..1], 0, 1).unwrap_err().contains("at least one row"));
    assert!(run(&requests[..1], 2, 2)
        .unwrap_err()
        .contains("1 requests were given 2 noise sources"));
    // No requests is no work.
    assert_eq!(run(&[], 2, 0).unwrap(), Some(0));
}

// ── a voice to clone ──

fn patch_size(model: &Model) -> usize {
    (model.config.feat_dim * model.config.patch_size) as usize
}

/// The noise of patches `from..from + n` of a seeded draw, as the blocks a draw numbering its patches from 0 takes.
fn noise_from(seed: u64, from: usize, n: usize, size: usize) -> Injected {
    let mut seeded = Seeded(seed);
    Injected(
        (from..from + n)
            .map(|i| {
                let mut block = vec![0f32; size];
                seeded.fill(i, &mut block);
                block
            })
            .collect(),
    )
}

fn prompted(
    model: &Model,
    tokens: &[u32],
    s: &Settings,
    prompt: &Prompt,
    noise: &mut dyn Noise,
) -> Result<Output, String> {
    let request = Request {
        tokens,
        settings: s,
        prompt: Some(prompt),
        primed: None,
    };
    let mut noises: Vec<&mut dyn Noise> = vec![noise];
    model
        .generate_rows(
            &[request],
            1,
            &mut noises,
            &CancelSignal::new(),
            &mut |_, _, _| {},
            &mut |_, _| {},
        )
        .map(|outs| outs.expect("nobody cancelled").remove(0))
}

/// A clip the draw continues is read as if the model had just made it: handed the first patches of a draw as the
/// clip, with the same text and the noise of the patches that follow, the model makes the rest of that draw.
#[test]
fn a_draw_continued_from_its_own_first_patches_is_the_rest_of_the_draw() {
    for version in [Version::One, Version::Two] {
        let model = load(version);
        let size = patch_size(&model);
        let whole = run(&model, &settings(7), &mut Seeded(5));
        for k in [1, 3, 6] {
            let prompt = Prompt {
                reference: Vec::new(),
                continuation: whole.latents[..k * size].to_vec(),
            };
            let rest = prompted(
                &model,
                &TOKENS,
                &settings(7 - k),
                &prompt,
                &mut noise_from(5, k, 7 - k, size),
            )
            .unwrap();
            assert_eq!(rest.patches, 7 - k);
            let worst = rest
                .latents
                .iter()
                .zip(&whole.latents[k * size..])
                .map(|(a, b)| (a - b).abs())
                .fold(0.0, f32::max);
            assert!(
                worst <= 1e-4,
                "{}: continued after {k} patches, the rest is {worst} from the draw",
                version.name()
            );
        }
    }
}

/// A reference clip ahead of the text changes the draw, the same way each time; VoxCPM 1.5 has no such place for
/// a clip and says so.
#[test]
fn a_reference_clip_steers_the_draw_on_voxcpm2_alone() {
    // The marker tokens need a vocabulary that holds them, which the tiny models' own does not.
    let small = load(Version::Two);
    let prompt = Prompt {
        reference: vec![0.1; patch_size(&small)],
        continuation: Vec::new(),
    };
    let err = prompted(&small, &TOKENS, &settings(2), &prompt, &mut Seeded(9)).unwrap_err();
    assert!(err.contains("no tokens to mark a reference clip"), "{err}");

    let model = Model::load(&common::speaking(Version::Two), Backend::cpu(2).unwrap()).unwrap();
    let size = patch_size(&model);
    let plain = run(&model, &settings(4), &mut Seeded(9));
    let voice = run(&model, &settings(5), &mut Seeded(77));
    let prompt = Prompt {
        reference: voice.latents.clone(),
        continuation: Vec::new(),
    };
    assert_eq!(prompt.positions(size), 5 + 2);
    let a = prompted(&model, &TOKENS, &settings(4), &prompt, &mut Seeded(9)).unwrap();
    let b = prompted(&model, &TOKENS, &settings(4), &prompt, &mut Seeded(9)).unwrap();
    assert_eq!(a.latents, b.latents);
    assert_eq!(a.latents.len(), plain.latents.len());
    assert_ne!(a.latents, plain.latents, "the reference changed nothing");
    assert!(a.latents.iter().all(|v| v.is_finite()));
    // A reference and a clip to continue go together.
    let both = Prompt {
        reference: voice.latents.clone(),
        continuation: plain.latents[..2 * size].to_vec(),
    };
    assert_eq!(both.positions(size), 5 + 2 + 2);
    let c = prompted(&model, &TOKENS, &settings(3), &both, &mut Seeded(9)).unwrap();
    assert_eq!(c.patches, 3);
    assert_ne!(c.latents, a.latents[..3 * size]);

    let old = Model::load(&common::speaking(Version::One), Backend::cpu(2).unwrap()).unwrap();
    let size = patch_size(&old);
    let prompt = Prompt {
        reference: vec![0.1; 2 * size],
        continuation: Vec::new(),
    };
    let err = prompted(&old, &TOKENS, &settings(3), &prompt, &mut Seeded(9)).unwrap_err();
    assert!(err.contains("no reference clip"), "{err}");
}

#[test]
fn a_prompt_the_model_cannot_read_is_refused_saying_why() {
    let model = load(Version::Two);
    let size = patch_size(&model);
    let ragged = Prompt {
        reference: Vec::new(),
        continuation: vec![0.0; size + 1],
    };
    let err = prompted(&model, &TOKENS, &settings(2), &ragged, &mut Seeded(1)).unwrap_err();
    assert!(err.contains("whole patches"), "{err}");
    let nan = Prompt {
        reference: Vec::new(),
        continuation: vec![f32::NAN; size],
    };
    let err = prompted(&model, &TOKENS, &settings(2), &nan, &mut Seeded(1)).unwrap_err();
    assert!(err.contains("not a number"), "{err}");
    // The prompt takes room of the model's context: text, prompt and patches must fit together.
    let room = model.config.max_length.min(model.config.max_positions) as usize;
    let long = Prompt {
        reference: Vec::new(),
        continuation: vec![0.0; (room - TOKENS.len() - 1) * size],
    };
    let err = prompted(&model, &TOKENS, &settings(2), &long, &mut Seeded(1)).unwrap_err();
    assert!(err.contains("positions of prompt"), "{err}");
    assert!(prompted(&model, &TOKENS, &settings(1), &long, &mut Seeded(1)).is_ok());
}

/// What is done once for a voice ([`Model::prime`]) changes no draw. A reference clip is read into the language
/// models once and every text goes on from it; a clip that is continued follows the text, so only the hearing of
/// its patches is kept. Either way each chunk of a read draws what it would with the voice read afresh.
#[test]
fn a_primed_voice_draws_what_the_voice_read_afresh_draws() {
    for version in [Version::One, Version::Two] {
        let model = Model::load(&common::speaking(version), Backend::cpu(2).unwrap()).unwrap();
        let size = patch_size(&model);
        let voice = run(&model, &settings(5), &mut Seeded(77));
        let reference = Prompt {
            reference: voice.latents.clone(),
            continuation: Vec::new(),
        };
        let continued = Prompt {
            reference: Vec::new(),
            continuation: voice.latents[..3 * size].to_vec(),
        };
        let both = Prompt {
            reference: voice.latents.clone(),
            continuation: voice.latents[..3 * size].to_vec(),
        };
        if version == Version::One {
            let err = model.prime(&reference).err().unwrap();
            assert!(err.contains("no reference clip"), "{err}");
        }
        let prompts: &[(&Prompt, usize)] = match version {
            Version::One => &[(&continued, 0)],
            Version::Two => &[(&reference, 7), (&continued, 0), (&both, 7)],
        };
        // Two chunks of one read: two texts, each with its own seed.
        let chunks: [(&[u32], u64); 2] = [(&TOKENS, 9), (&TOKENS[1..], 4)];
        for (prompt, kept) in prompts {
            let primed = model.prime(prompt).unwrap();
            assert_eq!(primed.positions_kept(), *kept);
            assert_eq!(primed.prompt(), *prompt);
            let s = settings(4);
            let mut once = Vec::new();
            for (tokens, seed) in chunks {
                let fresh = prompted(&model, tokens, &s, prompt, &mut Seeded(seed)).unwrap();
                let request = Request {
                    tokens,
                    settings: &s,
                    prompt: None,
                    primed: Some(&primed),
                };
                let out = model
                    .generate_one(request, &mut Seeded(seed), &CancelSignal::new(), |_, _| {})
                    .unwrap();
                assert_eq!((out.patches, out.stop), (fresh.patches, fresh.stop));
                let worst = out
                    .latents
                    .iter()
                    .zip(&fresh.latents)
                    .map(|(a, b)| (a - b).abs())
                    .fold(0.0, f32::max);
                eprintln!("{}: kept {kept} positions, worst {worst:e}", version.name());
                match kept {
                    // Nothing of the language models' read is kept: the same graphs, the same draw to the bit.
                    0 => assert_eq!(out.latents, fresh.latents),
                    _ => assert!(worst <= 1e-4, "{}: {worst} from the voice read afresh", version.name()),
                }
                once.push(out);
            }
            assert_ne!(once[0].latents, once[1].latents);
            // And drawn together in one pass, each is what it is alone.
            let requests: Vec<Request<'_>> = chunks
                .iter()
                .map(|(tokens, _)| Request {
                    tokens,
                    settings: &s,
                    prompt: None,
                    primed: Some(&primed),
                })
                .collect();
            let mut seeded: Vec<Seeded> = chunks.iter().map(|(_, seed)| Seeded(*seed)).collect();
            let mut noises: Vec<&mut dyn Noise> = seeded.iter_mut().map(|s| s as &mut dyn Noise).collect();
            let outs = model
                .generate_rows(
                    &requests,
                    2,
                    &mut noises,
                    &CancelSignal::new(),
                    &mut |_, _, _| {},
                    &mut |_, _| {},
                )
                .unwrap()
                .unwrap();
            for (together, alone) in outs.iter().zip(&once) {
                let worst = together
                    .latents
                    .iter()
                    .zip(&alone.latents)
                    .map(|(a, b)| (a - b).abs())
                    .fold(0.0, f32::max);
                assert!(together.patches == alone.patches && worst <= 1e-4, "{worst}");
            }
        }
    }
}

// A fresh graph per step is the independent reference for every velocity.
// Include row replacement and shrinking batches, then switch guidance on the same model.
#[test]
fn every_step_matches_a_fresh_flow_graph() {
    for version in [Version::One, Version::Two] {
        let model = load(version);
        model.trace_flow();
        let _ = batch(&model, &[2, 4, 1], 2, None);
        for guidance in [1.0, 2.0] {
            let mut s = settings(2);
            s.steps = 10;
            s.guidance = guidance;
            run(&model, &s, &mut Seeded(55));
        }
        let calls = model.take_flow_trace();
        assert!(calls.iter().any(|c| c.steers.len() == 2));
        assert!(calls.iter().any(|c| !c.both));
        for call in calls {
            let steers: Vec<_> = call.steers.iter().map(Vec::as_slice).collect();
            let fresh = model
                .velocity_ggml(&call.x, &call.previous, &steers, call.t, call.both)
                .unwrap();
            assert_eq!(call.velocities, fresh);
        }
    }
}
