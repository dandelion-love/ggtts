//! The generator against the reference implementation: the same text and the same starting noise must give the
//! same latent patches and stop at the same patch.
//!
//! The reference's side is a set of dumps made by `tools/dump_reference.py`, which runs the upstream `voxcpm`
//! package in 32-bit floats on the CPU. The dumps for six texts a model are in `fixtures/parity/`. The engine's
//! side needs the matching model file at 32-bit float weights, which is several gigabytes, so the test runs only
//! when `GGTTS_VOXCPM_PARITY_MODEL` names one; without it the test says so and passes.
//!
//! Each text is generated twice:
//!
//! * **on the reference's history**: after each patch is compared, the model continues from the reference's
//!   patch, so every patch is judged on the same past and a difference cannot compound;
//! * **on its own**: the model continues from its own patches, as a render does, and must stop at the same patch.
//!   A difference in one patch feeds the next here, so the latents are printed and not held to a tolerance.
//!
//! One exception is named and measured, not waved through. Between the two language models sits a quantiser that
//! rounds each channel to a level. When a channel lands within a hair of a rounding boundary, two correct
//! implementations whose arithmetic differs in the last bits round it different ways, and from there they are
//! two different, equally valid continuations. The engine reports how close each step came
//! (`Output::quantiser_margins`); on the reference's history a patch is exempt from the latent tolerance only when
//! the margin of the step before it is under [`NEAR_BOUNDARY`], and the test prints every exemption it takes.
//!
//! A model file whose generator is stored in anything but 32-bit floats is refused before any case runs, naming
//! how many tensors and the first of them: at 16 bits the rounded weights alone move the latents past
//! [`LATENT_TOLERANCE`], and a run would report that as a parity failure. (The decoder is not read here.)
//!
//! Three more dumps a model are in a cloned voice (`--prompt`): `r01` hears a clip as a reference ahead of the
//! text, `k01` continues a clip, and `b01` does both (VoxCPM 1.5 has `k01` alone). Each carries the clip's latent
//! patches, which the test hands the engine as the request's prompt.
//!
//! Other variables: `GGTTS_VOXCPM_PARITY_DUMPS` reads dumps from another folder, `GGTTS_VOXCPM_PARITY_ONLY` runs
//! one case, `GGTTS_VOXCPM_PARITY_TRACE` prints every patch's difference and margin, and
//! `GGTTS_VOXCPM_PARITY_DEVICE=cuda` runs the generator on CUDA (a build with the `cuda` feature) against the same
//! CPU reference and tolerances.

mod common;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use ggtts_core::cancel::CancelSignal;
use ggtts_voxcpm::backend::{Backend, Device};
use ggtts_voxcpm::generator::{Model, Output, Prompt, Request, Settings, Stop};
use ggtts_voxcpm::noise::{Injected, Noise, Seeded};

/// How far a latent value may sit from the reference's when both continue from the same history. Latent values
/// are of order 1.
const LATENT_TOLERANCE: f32 = 2e-3;
/// The same, for the hidden states after the text is read (of order 1 to 10).
const STATE_TOLERANCE: f32 = 1e-4;
/// A quantiser margin (in levels) under which the two sides may round a channel different ways.
const NEAR_BOUNDARY: f32 = 1e-4;

struct Dump {
    meta: serde_json::Value,
    arrays: BTreeMap<String, Vec<f32>>,
}

fn load(json: &Path) -> Dump {
    let meta: serde_json::Value = serde_json::from_slice(&std::fs::read(json).unwrap()).unwrap();
    let raw = std::fs::read(json.with_extension("f32")).unwrap();
    let mut at = 0;
    let mut arrays = BTreeMap::new();
    for a in meta["arrays"].as_array().unwrap() {
        let shape = a["shape"].as_array().unwrap();
        let n: usize = shape.iter().map(|d| d.as_u64().unwrap() as usize).product();
        let values = raw[at..at + n * 4]
            .chunks_exact(4)
            .map(|c| f32::from_le_bytes(c.try_into().unwrap()))
            .collect();
        arrays.insert(a["name"].as_str().unwrap().to_string(), values);
        at += n * 4;
    }
    assert_eq!(at, raw.len(), "{}: the arrays do not fill the file", json.display());
    Dump { meta, arrays }
}

fn worst(a: &[f32], b: &[f32]) -> f32 {
    assert_eq!(a.len(), b.len());
    a.iter().zip(b).map(|(x, y)| (x - y).abs()).fold(0.0, f32::max)
}

/// One generation of a dump's text. Gives the output and each patch as the engine made it.
fn generate(model: &Model, d: &Dump, on_reference_history: bool) -> (Output, Vec<Vec<f32>>) {
    let m = &d.meta;
    let tokens: Vec<u32> = m["tokens"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t.as_u64().unwrap() as u32)
        .collect();
    let patches = m["patches"].as_u64().unwrap() as usize;
    let settings = Settings {
        steps: m["steps"].as_u64().unwrap() as usize,
        guidance: m["guidance"].as_f64().unwrap() as f32,
        temperature: 1.0,
        min_patches: 2,
        max_patches: m["cap"].as_u64().unwrap() as usize,
    };
    // A dump made on the engine's own noise names its seed; one made on the reference's carries the draws.
    let mut noise: Box<dyn Noise> = match m["noise"].as_str() {
        Some("engine") => Box::new(Seeded(m["seed"].as_u64().unwrap())),
        _ => Box::new(Injected(
            (0..patches).map(|i| d.arrays[&format!("noise.{i}")].clone()).collect(),
        )),
    };
    // A dump made in a cloned voice carries the clip's latent patches.
    let clip = |name: &str| d.arrays.get(name).cloned().unwrap_or_default();
    let prompt = Prompt {
        reference: clip("prompt.reference"),
        continuation: clip("prompt.continuation"),
    };
    let request = Request {
        tokens: &tokens,
        settings: &settings,
        prompt: (prompt != Prompt::default()).then_some(&prompt),
        primed: None,
    };
    let mut made: Vec<Vec<f32>> = Vec::new();
    let out = model
        .generate_rows(
            &[request],
            1,
            &mut [noise.as_mut()],
            &CancelSignal::new(),
            &mut |_, i, patch| {
                made.push(patch.to_vec());
                if let (true, Some(reference)) = (on_reference_history, d.arrays.get(&format!("patch.{i}"))) {
                    patch.copy_from_slice(reference);
                }
            },
            &mut |_, _| {},
        )
        .unwrap()
        .expect("nobody cancelled")
        .remove(0);
    (out, made)
}

/// Why `layout`'s generator cannot be held to the reference at these tolerances, or `None` when every one of its
/// tensors is stored in 32-bit floats.
fn not_float32(layout: &ggtts_voxcpm::layout::Layout) -> Option<String> {
    let others: Vec<(&String, u32)> = layout
        .tensors
        .iter()
        .filter(|(name, t)| !name.starts_with(ggtts_voxcpm::layout::DECODER_PREFIX) && t.ggml_type != 0)
        .map(|(name, t)| (name, t.ggml_type))
        .collect();
    let (first, ty) = *others.first()?;
    let kind = match ty {
        1 => "16-bit floats (F16)".to_string(),
        30 => "16-bit floats (BF16)".to_string(),
        n => format!("ggml type {n}"),
    };
    Some(format!(
        "{} of the generator's tensors are not 32-bit floats; the first, {first}, is stored as {kind}. The parity \
         check holds latents to {LATENT_TOLERANCE:.0e}, which rounded weights alone exceed: give it a model file \
         with 32-bit float weights",
        others.len()
    ))
}

#[test]
fn a_model_file_not_in_32_bit_floats_is_refused_by_name() {
    let model = common::tiny(ggtts_voxcpm::layout::Version::Two);
    assert_eq!(not_float32(&model.inspect("parity-f32.gguf").unwrap()), None);
    for (ty, said) in [(1u32, "16-bit floats (F16)"), (30, "16-bit floats (BF16)")] {
        let mut half = model.clone();
        let at = half
            .tensors
            .iter()
            .position(|(name, dims, _)| !name.starts_with(ggtts_voxcpm::layout::DECODER_PREFIX) && dims.len() == 2)
            .expect("a matrix in the generator");
        half.tensors[at].2 = ty;
        let name = half.tensors[at].0.clone();
        let layout = ggtts_voxcpm::layout::inspect(&half.write(&format!("parity-{ty}.gguf"))).unwrap();
        let why = not_float32(&layout).expect("refused");
        assert!(why.starts_with("1 of the generator's tensors"), "{why}");
        assert!(why.contains(&name) && why.contains(said), "{why}");
    }
}

/// What another engine leaves behind once it has rendered on CUDA (#1332): an open CUDA backend that has run a
/// graph with an f32 product of 32 columns (handed to cuBLAS, which makes its handle) and a one-column product with
/// an add after it (the pattern ggml fuses, read from its fusion switch at the first graph). `how` says how it opened
/// CUDA: `fast` through the entry at `Fast`, as Qwen3-TTS does; `f32` through the entry at `F32`, as VoxCPM and
/// Kitten-TTS 2 do; `raw` straight through ggml, as an engine did before the entry existed.
fn another_engine_ran_on_cuda(how: &str) -> usize {
    use ggtts_ggml_sys as g;
    let raw = how == "raw";
    // SAFETY: a backend, a context and a graph made, filled and run here; the backend is kept open on purpose.
    unsafe {
        let backend = match how {
            "raw" => g::ggml_backend_init_by_type(g::GGML_BACKEND_DEVICE_TYPE_GPU, std::ptr::null()),
            "fast" => g::cuda_backend_init(g::CudaPrecision::Fast).unwrap(),
            "f32" => g::cuda_backend_init(g::CudaPrecision::F32).unwrap(),
            other => panic!("GGTTS_VOXCPM_PARITY_CUDA_FIRST={other}: fast, f32 or raw"),
        };
        assert!(!backend.is_null(), "no CUDA backend for the first engine");
        let ctx = g::ggml_init(g::ggml_init_params {
            mem_size: 64 * 1024 * 1024,
            mem_buffer: std::ptr::null_mut(),
            no_alloc: true,
        });
        let w = g::ggml_new_tensor_2d(ctx, g::GGML_TYPE_F32, 64, 64);
        let wide = g::ggml_new_tensor_2d(ctx, g::GGML_TYPE_F32, 64, 32);
        let one = g::ggml_new_tensor_2d(ctx, g::GGML_TYPE_F32, 64, 1);
        let bias = g::ggml_new_tensor_2d(ctx, g::GGML_TYPE_F32, 64, 1);
        let graph = g::ggml_new_graph(ctx);
        g::ggml_build_forward_expand(graph, g::ggml_mul_mat(ctx, w, wide));
        g::ggml_build_forward_expand(graph, g::ggml_add(ctx, g::ggml_mul_mat(ctx, w, one), bias));
        assert!(!g::ggml_backend_alloc_ctx_tensors(ctx, backend).is_null());
        for t in [w, wide, one, bias] {
            let n = g::ggml_nelements(t) as usize;
            let data: Vec<f32> = (0..n).map(|i| (i % 7) as f32 * 0.1).collect();
            g::ggml_backend_tensor_set(t, data.as_ptr().cast(), 0, n * 4);
        }
        assert_eq!(g::ggml_backend_graph_compute(backend, graph), g::GGML_STATUS_SUCCESS);
        let _ = raw;
        println!("another engine ran on CUDA ({how})");
        backend as usize
    }
}

#[test]
fn the_generator_matches_the_reference() {
    let Ok(model) = std::env::var("GGTTS_VOXCPM_PARITY_MODEL") else {
        println!("skipped: set GGTTS_VOXCPM_PARITY_MODEL to a 32-bit float model file to run the parity check");
        return;
    };
    if let Some(why) = not_float32(&ggtts_voxcpm::layout::inspect(Path::new(&model)).unwrap()) {
        panic!("{model}: {why}");
    }
    let threads = std::thread::available_parallelism().map_or(4, |n| n.get() / 2).max(1);
    let device = match std::env::var("GGTTS_VOXCPM_PARITY_DEVICE").as_deref() {
        Err(_) | Ok("cpu") => Device::Cpu,
        Ok("cuda") => Device::Cuda,
        Ok(other) => panic!("GGTTS_VOXCPM_PARITY_DEVICE={other}: cpu or cuda"),
    };
    println!("parity on {device:?}");
    // #1332: another engine in this process opened CUDA and ran on it first, the way a reader that switches
    // engines does. Its backend stays open, as that engine's would.
    let first = std::env::var("GGTTS_VOXCPM_PARITY_CUDA_FIRST")
        .ok()
        .filter(|_| device == Device::Cuda);
    let started_f32 = ggtts_ggml_sys::env_asks_f32();
    let _first = first.as_deref().map(another_engine_ran_on_cuda);
    let backend = Backend::new(device, threads, None);
    if first.as_deref() == Some("fast") && !started_f32 {
        // A TF32 engine opened CUDA first and the process did not start asking for f32: VoxCPM cannot get its
        // precision, and must say so rather than run at TF32 (#1332).
        let e = backend
            .err()
            .expect("VoxCPM loaded on CUDA after a TF32 engine opened it");
        assert!(e.contains("NVIDIA_TF32_OVERRIDE=0"), "{e}");
        println!("refused, as it should be: {e}");
        return;
    }
    let model = Model::load(Path::new(&model), backend.unwrap()).unwrap();
    let dumps = std::env::var("GGTTS_VOXCPM_PARITY_DUMPS")
        .map(PathBuf::from)
        .unwrap_or_else(|_| {
            Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("fixtures/parity")
                .join(model.config.version.name())
        });
    let mut cases: Vec<PathBuf> = std::fs::read_dir(&dumps)
        .unwrap_or_else(|e| panic!("{}: {e}", dumps.display()))
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|e| e == "json"))
        .collect();
    cases.sort();
    assert!(!cases.is_empty(), "{} holds no dumps", dumps.display());
    let only = std::env::var("GGTTS_VOXCPM_PARITY_ONLY").ok();
    let trace = std::env::var("GGTTS_VOXCPM_PARITY_TRACE").is_ok();
    let mut failures = Vec::new();
    let mut ran = 0;
    for case in &cases {
        let d = load(case);
        let id = d.meta["id"].as_str().unwrap();
        if only.as_deref().is_some_and(|o| o != id) {
            continue;
        }
        ran += 1;
        assert_eq!(
            d.meta["architecture"].as_str().unwrap(),
            model.config.version.name(),
            "{id}: the dump is of another model"
        );
        let patches = d.meta["patches"].as_u64().unwrap() as usize;
        let stopped_by_model = d.meta["stopped_by_model"].as_bool().unwrap();
        let reference = |i: usize| &d.arrays[&format!("patch.{i}")];

        for on_reference_history in [true, false] {
            let how = if on_reference_history {
                "on the reference's history"
            } else {
                "on its own"
            };
            let (out, made) = generate(&model, &d, on_reference_history);
            let drift: Vec<f32> = made
                .iter()
                .take(patches)
                .enumerate()
                .map(|(i, p)| worst(p, reference(i)))
                .collect();
            // The margin of the step that made the state patch `i` was made from; the first patch follows the text.
            let margin = |i: usize| match i {
                0 => 0.5,
                i => out.quantiser_margins.get(i - 1).copied().unwrap_or(0.5),
            };
            // On the reference's history a patch is judged unless the step before it ran close to a rounding
            // boundary. On its own nothing is judged against a tolerance: a difference feeds the next patch, so
            // what is held is the stop patch, and the worst difference is printed.
            let judged = |i: usize| on_reference_history && margin(i) >= NEAR_BOUNDARY;
            let latent = (0..drift.len())
                .filter(|i| judged(*i))
                .map(|i| drift[i])
                .fold(0.0, f32::max);
            let exempt: Vec<String> = (0..drift.len())
                .filter(|i| on_reference_history && !judged(*i) && drift[*i] > LATENT_TOLERANCE)
                .map(|i| format!("{i} ({:.1e})", drift[i]))
                .collect();
            let overall = drift.iter().copied().fold(0.0, f32::max);
            // After a clip to continue, the prefix ends on a patch, whose base state the engine gives quantised and
            // the dump holds as the language model left it: only the residual state is the same thing in both.
            let state = match d.arrays.contains_key("prompt.continuation") {
                true => worst(&out.text_states.1, &d.arrays["residual_hidden"]),
                false => worst(&out.text_states.0, &d.arrays["base_hidden"])
                    .max(worst(&out.text_states.1, &d.arrays["residual_hidden"])),
            };
            let t = out.timings;
            println!(
                "{id} {how}: {} patches (reference {patches}), stop {:?}; text states off by {state:.1e}, latents \
                 by at most {overall:.1e} ({latent:.1e} judged); exempt patches past the tolerance: {}; closest \
                 margin {:.1e}; \
                 prefill {:.0?}, flow {:.2?}, encoder {:.0?}, LM steps {:.0?}",
                out.patches,
                out.stop,
                if exempt.is_empty() {
                    "none".to_string()
                } else {
                    exempt.join(", ")
                },
                out.quantiser_margins.iter().copied().fold(0.5, f32::min),
                t.prefill,
                t.flow,
                t.encoder,
                t.lm_step,
            );
            if trace {
                let line: Vec<String> = drift.iter().map(|d| format!("{d:.1e}")).collect();
                println!("  by patch: {}", line.join(" "));
                let line: Vec<String> = (0..drift.len()).map(|i| format!("{:.1e}", margin(i))).collect();
                println!("  margins:  {}", line.join(" "));
            }
            if out.patches != patches {
                failures.push(format!(
                    "{id} {how}: stopped at patch {}, the reference at {patches}",
                    out.patches
                ));
            }
            if (out.stop == Stop::Model) != stopped_by_model {
                failures.push(format!(
                    "{id} {how}: stop {:?}, and the reference's model stop was {stopped_by_model}",
                    out.stop
                ));
            }
            if state > STATE_TOLERANCE {
                failures.push(format!(
                    "{id} {how}: the text states are off by {state:.3e}, past {STATE_TOLERANCE:.0e}"
                ));
            }
            if latent > LATENT_TOLERANCE {
                failures.push(format!(
                    "{id} {how}: a latent is off by {latent:.3e}, past {LATENT_TOLERANCE:.0e}"
                ));
            }
        }
    }
    assert!(ran > 0, "no case ran");
    assert!(failures.is_empty(), "{}", failures.join("\n"));
    if device == Device::Cuda {
        // The other order (#1332): a TF32 engine opened after VoxCPM still runs, at f32.
        another_engine_ran_on_cuda("fast");
    }
}
