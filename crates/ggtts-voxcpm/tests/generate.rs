//! The generator on tiny synthetic models of both versions: a file loads and generates, and each thing a render
//! can set (the step count, the guidance, the temperature, the seed, the length cap, a cancellation) is honoured.
//!
//! The weights are small pseudo-random numbers, so what comes out means nothing as speech. What is checked is that
//! the settings reach the arithmetic. `tests/parity.rs` checks the arithmetic itself, on the released models.

mod common;

use std::path::PathBuf;

use common::tiny;
use ggtts_core::cancel::CancelSignal;
use ggtts_voxcpm::backend::Backend;
use ggtts_voxcpm::generator::{Model, Output, Settings, Stop};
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
    let bytes = model.bytes_with(&|name, n| {
        // Norm weights are 1; everything else is a small deterministic scatter that depends on the tensor's name.
        if name.ends_with("_norm.weight") {
            return vec![1.0; n];
        }
        let mut state = name
            .bytes()
            .fold(0x9E37_79B9u32, |h, b| (h ^ b as u32).wrapping_mul(0x0100_0193));
        (0..n)
            .map(|_| {
                state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                ((state >> 8) as f32 / (1u32 << 24) as f32 - 0.5) * 0.6
            })
            .collect()
    });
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
    // One idle step alone moves nothing: with a single step the patch is the noise itself, times the temperature.
    let mut s = settings(1);
    s.steps = 1;
    s.temperature = 0.5;
    let size = (model.config.feat_dim * model.config.patch_size) as usize;
    let mut noise = vec![0f32; size];
    Seeded(3).fill(0, &mut noise);
    let out = run(&model, &s, &mut Seeded(3));
    let scaled: Vec<f32> = noise.iter().map(|v| v * 0.5).collect();
    assert_eq!(out.latents, scaled);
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
    assert!(go(&TOKENS, &s).contains("at least one step"));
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
    // The layout check asks only that each tensor starts inside the file; the load reads every byte.
    std::fs::write(&cut, &bytes[..bytes.len() - 40]).unwrap();
    let err = Model::load(&cut, Backend::cpu(1).unwrap()).map(|_| ()).unwrap_err();
    assert!(err.contains("the file ends before"), "{err}");
}
