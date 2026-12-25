//! The engine on tiny synthetic models of both versions: what it declares, that a draw decodes to the same samples
//! however it is fed, that each setting a load may give is honoured, and that what it does not take is refused.

mod common;

use common::speaking;
use ggtts_core::cancel::{CancelOutcome, CancelSignal};
use ggtts_core::engine::{
    ChunkRequest, Codes, DecodeContract, DecodeRequest, Engine, Generated, Latents, Stop, UnitKind, Units, UnitsRef,
};
use ggtts_core::hooks::Hooks;
use ggtts_core::trace::{Event, Events, NullEvents};
use ggtts_voxcpm::engine::{Settings, VoxCpm, COMPONENTS, FAMILY, FLOW};
use ggtts_voxcpm::layout::Version;

const VERSIONS: [Version; 2] = [Version::One, Version::Two];
const TEXT: &str = "唔該借借";

fn open(version: Version, settings: Settings) -> VoxCpm {
    VoxCpm::open(&speaking(version), 2, settings).unwrap()
}

/// Two solver steps, so a tiny draw is quick; the cap is the engine's own unless a test sets one.
fn quick() -> Settings {
    Settings {
        flow_steps: Some(2),
        ..Settings::default()
    }
}

fn req(text: &str, seed: u64) -> ChunkRequest<'_> {
    ChunkRequest {
        text,
        seed,
        chunk: 0,
        draw: 0,
        instruction: None,
        steer: None,
        reference: None,
    }
}

/// How many times each timed part ran, in the order the engine names them.
fn calls(times: &ggtts_core::components::ComponentTimings) -> Vec<u64> {
    times.components().iter().map(|c| c.calls.unwrap_or(0)).collect()
}

fn latents(g: &Generated) -> &Latents {
    g.units.as_latents().expect("the engine draws latent frames")
}

#[test]
fn the_engine_declares_one_family_and_its_units() {
    for version in VERSIONS {
        let mut e = open(version, quick());
        assert_eq!(e.info().family, FAMILY);
        assert_eq!(e.info().family, "voxcpm", "one family for both versions");
        assert_eq!(
            (e.info().backend.as_str(), e.info().parity.as_str()),
            ("ggml-cpu", "distribution")
        );
        assert_eq!(e.profile().name, "draft/voxcpm");
        assert_eq!(e.component_names(), COMPONENTS);
        assert!(e.p_stop_semantics().is_some());
        // The tiny model: 3 values a frame, 2 frames a patch, 20 samples a frame.
        let rate = if version == Version::Two { 48_000 } else { 16_000 };
        let units = e.unit_format().unwrap();
        assert_eq!(
            (units.kind, units.width, units.frames_per_step),
            (UnitKind::Latents, 3, 2)
        );
        assert_eq!(units.sample_rate, rate);
        assert!((units.step_audio_s - 40.0 / f64::from(rate)).abs() < 1e-12);
        // The decoder streams: blocks of one patch, carried state, no lookahead; it may run on another thread.
        assert_eq!(
            e.decode_contract(),
            DecodeContract::carried(2, rate).on_another_thread()
        );
        e.decode_contract().check().unwrap();
        assert!(e.decode_contract().streams_by_frame());
        assert!(e.split().is_some());
    }
}

#[test]
fn the_engine_declares_exactly_the_keys_its_row_does() {
    let registered = ggtts_core::capabilities::Capabilities::of(FAMILY).unwrap();
    // The flow's steps and guidance, the temperature, the length cap, the decoder's runtime and threads; the seed
    // is every request's, and cancellation is asked of the engine itself.
    assert_eq!(
        registered.declared(),
        [
            "instruction",
            "sampler.temperature",
            "length_cap",
            "codec_runtime",
            "decoder_threads",
            "threadpool",
            "flow"
        ]
    );
    assert!(registered.unhandled().is_empty());
    // VoxCPM2 takes a voice description; a loaded VoxCPM 1.5 says it does not (`a_description_is_*`).
    assert!(registered.instruction && !registered.steering && !registered.speakers);
    assert_eq!(registered.devices, ["cpu", "cuda"]);
    assert!(registered.carried_blocks);
    assert_eq!(registered.flow, Some(FLOW));
    for version in VERSIONS {
        let e = open(version, quick());
        let loaded = e.capabilities();
        // A loaded VoxCPM 1.5 takes no description, and says why; VoxCPM2 with no voice takes one.
        let mut declared = registered.declared();
        if version == Version::One {
            declared.retain(|k| *k != "instruction");
        }
        assert_eq!(loaded.declared(), declared);
        assert_eq!(loaded.instruction, version == Version::Two);
        assert_eq!(loaded.no_instruction_why.is_some(), version == Version::One);
        assert_eq!(
            loaded.devices,
            if cfg!(feature = "cuda") {
                &["cpu", "cuda"][..]
            } else {
                &["cpu"][..]
            }
        );
        // The loaded engine states its own file's guidance scale; the tiny files say 2.
        assert_eq!(loaded.flow.unwrap().default_guidance, 2.0);
        // And what a voice needs of it: its version's, at the rate its encoder reads.
        let voice = loaded.reference.unwrap();
        assert_eq!(
            voice.transcript,
            if version == Version::Two {
                "optional"
            } else {
                "required"
            }
        );
        assert_eq!(voice.sample_rate, Some(16_000));
        assert_eq!(registered.reference.unwrap().sample_rate, None);
        // VoxCPM2 clones a chunk from audio handed with its request; by name, before its version is known, no.
        assert_eq!(loaded.chunk_reference, version == Version::Two);
        assert!(!registered.chunk_reference);
        assert_eq!(
            ggtts_core::capabilities::Capabilities {
                reference: registered.reference,
                chunk_reference: registered.chunk_reference,
                instruction: registered.instruction,
                no_instruction_why: None,
                ..loaded
            },
            // A build without LiteRT runs its decoder on ggml alone, and one without CUDA on the CPU alone.
            registered
                .clone()
                .compiled_codec_runtimes(cfg!(all(feature = "litert", unix)))
                .compiled_devices(cfg!(feature = "cuda"))
        );
        assert!(e.supports_cancellation());
        assert!(e.speakers().is_empty());
    }
}

#[test]
fn a_draw_decodes_to_the_same_samples_whole_in_blocks_and_as_it_is_made() {
    for version in VERSIONS {
        let mut e = open(version, quick());
        let drawn = e.generate(&req(TEXT, 7)).unwrap();
        let l = latents(&drawn);
        assert_eq!(l.dim, 3);
        assert!(
            l.n_frames() >= 2 && l.n_frames() % 2 == 0,
            "whole patches of two frames"
        );
        assert!(l.frames.iter().all(|v| v.is_finite()));
        // The same seed is the same draw; another seed is another.
        assert_eq!(e.generate(&req(TEXT, 7)).unwrap(), drawn);
        assert_ne!(e.generate(&req(TEXT, 8)).unwrap().units, drawn.units);

        let whole = e.decode(&DecodeRequest::new(&drawn.units, 7)).unwrap();
        assert_eq!(whole.samples.len(), l.n_frames() * 20);
        assert_eq!(whole.sample_rate, e.unit_format().unwrap().sample_rate);

        let split = e.split().unwrap();
        // Carried blocks of one patch.
        let mut state = Vec::new();
        let mut blocks = Vec::new();
        for (i, patch) in l.frames.chunks(2 * 3).enumerate() {
            let units = Units::Latents(Latents {
                dim: 3,
                frames: patch.to_vec(),
            });
            blocks.extend(split.decoder.carried_block(&mut state, &units, i * 2).unwrap());
        }
        assert!(blocks
            .iter()
            .zip(&whole.samples)
            .all(|(a, b)| a.to_bits() == b.to_bits()));
        assert_eq!(blocks.len(), whole.samples.len());

        // The frames handed out as the draw is made are the draw's, a patch at a time.
        let mut handed = Vec::new();
        let mut calls = 0;
        let framed = split
            .generator
            .generate_framed(&req(TEXT, 7), &mut NullEvents, &mut Hooks::new(), None, &mut |frame| {
                let UnitsRef::Latents { dim, frames } = frame else {
                    panic!("a frame of codes")
                };
                assert_eq!((dim, frames.len()), (3, 6));
                handed.extend_from_slice(frames);
                calls += 1;
            })
            .unwrap();
        let CancelOutcome::Completed(framed) = framed else {
            panic!("the framed draw did not complete")
        };
        assert_eq!(framed, drawn);
        assert_eq!(handed, l.frames);
        assert_eq!(calls, l.n_frames() / 2);
    }
}

#[test]
fn a_load_caps_a_draw_in_frames_or_in_seconds_and_says_so() {
    for version in VERSIONS {
        let rate = if version == Version::Two { 48_000.0 } else { 16_000.0 };
        // Uncapped, the tiny model draws more than any cap below.
        let own = latents(&open(version, quick()).generate(&req(TEXT, 3)).unwrap()).n_frames();
        assert!(own > 6, "{own}");
        for (settings, frames) in [
            // Seven frames is three whole patches.
            (
                Settings {
                    max_frames: Some(7),
                    ..quick()
                },
                6,
            ),
            // One frame is less than a patch: one patch, the least a draw makes.
            (
                Settings {
                    max_frames: Some(1),
                    ..quick()
                },
                2,
            ),
            // Four frames of 20 samples, and half a frame more.
            (
                Settings {
                    max_audio_s: Some(90.0 / rate),
                    ..quick()
                },
                4,
            ),
        ] {
            let mut e = open(version, settings);
            let g = e.generate(&req(TEXT, 3)).unwrap();
            assert_eq!((latents(&g).n_frames(), g.stop), (frames, Stop::Cap), "{settings:?}");
        }
    }
}

#[test]
fn the_flow_and_the_temperature_change_the_draw_and_guidance_off_halves_the_work() {
    for version in VERSIONS {
        let draw = |settings: Settings| {
            let mut e = open(
                version,
                Settings {
                    max_frames: Some(6),
                    ..settings
                },
            );
            let g = e.generate(&req(TEXT, 5)).unwrap();
            let times = e.split().unwrap().generator.take_component_times().unwrap();
            (latents(&g).frames.clone(), times)
        };
        let (base, times) = draw(quick());
        // The first interval is idle; each patch evaluates two rows.
        assert_eq!(calls(&times), [1, 6, 2, 2, 0, 0, 0, 0]);
        let names: Vec<&str> = times.components().iter().map(|c| c.name).collect();
        assert_eq!(names, COMPONENTS);

        let (steps, times) = draw(Settings {
            flow_steps: Some(3),
            ..quick()
        });
        assert_ne!(steps, base);
        assert_eq!(calls(&times)[1], 12);
        let (unguided, times) = draw(Settings {
            flow_guidance: Some(1.0),
            ..quick()
        });
        assert_ne!(unguided, base);
        assert_eq!(
            calls(&times)[1],
            3,
            "guidance 1 asks for one estimator row per active step"
        );
        let (cooler, _) = draw(Settings {
            temperature: Some(0.5),
            ..quick()
        });
        assert_ne!(cooler, base);
        // The model's own settings, named, are the unset ones.
        let (named, _) = draw(Settings {
            flow_guidance: Some(2.0),
            temperature: Some(1.0),
            ..quick()
        });
        assert_eq!(named, base);
    }
}

#[test]
fn a_batch_sums_estimator_rows_across_every_live_draw() {
    for (steps, guidance, per_patch) in [(5, 1.0, 4), (5, 2.0, 8), (10, 1.0, 9), (10, 2.0, 18)] {
        let mut e = open(
            Version::Two,
            Settings {
                flow_steps: Some(steps),
                flow_guidance: Some(guidance),
                max_frames: Some(4),
                ..Settings::default()
            },
        );
        let generator = e.split().unwrap().generator;
        let requests = [req(TEXT, 1), req(TEXT, 2), req(TEXT, 3), req(TEXT, 4), req(TEXT, 5)];
        let result = generator
            .generate_batch(&requests, None, &mut |_, _| {}, &mut |_, _| {})
            .unwrap();
        let CancelOutcome::Completed(draws) = result else {
            panic!("batch cancelled")
        };
        assert_eq!(draws.len(), requests.len());
        let patches: usize = draws.iter().map(|draw| latents(draw).n_frames() / 2).sum();
        assert_eq!(patches, 10);
        let times = generator.take_component_times().unwrap();
        assert_eq!(calls(&times)[1], patches as u64 * per_patch);
    }
}

#[test]
fn one_step_is_refused_before_opening_a_model() {
    let settings = Settings {
        flow_steps: Some(1),
        ..Settings::default()
    };
    let error = VoxCpm::open(std::path::Path::new("missing.gguf"), 1, settings)
        .err()
        .expect("one step must be refused");
    assert!(error.contains("load.flow_steps 1"), "{error}");
}

#[test]
fn the_times_are_taken_once() {
    let mut e = open(
        Version::One,
        Settings {
            max_frames: Some(4),
            ..quick()
        },
    );
    assert!(e.split().unwrap().generator.take_component_times().is_none());
    e.generate(&req(TEXT, 1)).unwrap();
    e.generate(&req(TEXT, 2)).unwrap();
    let both = e.split().unwrap().generator.take_component_times().unwrap();
    assert_eq!(calls(&both)[0], 2, "two draws read two texts");
    assert!(e.split().unwrap().generator.take_component_times().is_none());
}

#[test]
fn a_cancelled_draw_stops_and_an_uncancelled_one_is_the_plain_draw() {
    for version in VERSIONS {
        let mut e = open(
            version,
            Settings {
                max_frames: Some(6),
                ..quick()
            },
        );
        let plain = e.generate(&req(TEXT, 9)).unwrap();
        let signal = CancelSignal::new();
        match e.generate_cancellable(&req(TEXT, 9), &signal).unwrap() {
            CancelOutcome::Completed(g) => assert_eq!(g, plain),
            _ => panic!("an uncancelled draw did not complete"),
        }
        signal.cancel();
        assert!(matches!(
            e.generate_cancellable(&req(TEXT, 9), &signal).unwrap(),
            CancelOutcome::Stopped
        ));
        // Cancelled from the frame callback after the first patch: the draw stops before the next.
        let signal = CancelSignal::new();
        let mut seen = 0;
        let out = e
            .split()
            .unwrap()
            .generator
            .generate_framed(
                &req(TEXT, 9),
                &mut NullEvents,
                &mut Hooks::new(),
                Some(&signal),
                &mut |_| {
                    seen += 1;
                    signal.cancel();
                },
            )
            .unwrap();
        assert!(matches!(out, CancelOutcome::Stopped));
        assert_eq!(seen, 1);
    }
}

#[test]
fn a_persistent_cpu_pool_matches_the_default_and_can_restart_after_cancellation() {
    for version in VERSIONS {
        let settings = Settings {
            max_frames: Some(6),
            ..quick()
        };
        let request = req(TEXT, 9);
        let mut baseline = open(version, settings);
        let expected = baseline.generate(&request).unwrap();
        assert_eq!(latents(&expected).n_frames(), 6);
        let expected_audio = baseline.decode(&DecodeRequest::new(&expected.units, 9)).unwrap();

        let mut pooled = open(
            version,
            Settings {
                persistent_pool: true,
                ..settings
            },
        );
        let signal = CancelSignal::new();
        let mut patches = 0;
        let cancelled = pooled
            .split()
            .unwrap()
            .generator
            .generate_framed(&request, &mut NullEvents, &mut Hooks::new(), Some(&signal), &mut |_| {
                patches += 1;
                signal.cancel();
            })
            .unwrap();
        assert!(matches!(cancelled, CancelOutcome::Stopped));
        assert_eq!(patches, 1);

        let drawn = pooled.generate(&request).unwrap();
        assert_eq!(drawn, expected);
        let decoder = pooled.split().unwrap().decoder.sendable().unwrap();
        let audio = std::thread::scope(|scope| {
            scope
                .spawn(|| decoder.decode(&DecodeRequest::new(&drawn.units, 9)).unwrap())
                .join()
                .unwrap()
        });
        assert_eq!(audio.sample_rate, expected_audio.sample_rate);
        assert_eq!(audio.samples.len(), expected_audio.samples.len());
        assert!(audio
            .samples
            .iter()
            .zip(&expected_audio.samples)
            .all(|(a, b)| a.to_bits() == b.to_bits()));
    }
}

struct Steps(Vec<(u32, f64, f64)>);

impl Events for Steps {
    fn level(&self) -> u8 {
        1
    }
    fn emit(&mut self, e: Event<'_>) {
        if let Event::LatentStep {
            frame, norm, p_stop, ..
        } = e
        {
            self.0.push((frame, norm, p_stop.expect("a stop probability")));
        }
    }
}

#[test]
fn a_traced_draw_is_the_plain_draw_with_a_step_line_a_patch() {
    for version in VERSIONS {
        let mut e = open(
            version,
            Settings {
                max_frames: Some(6),
                ..quick()
            },
        );
        let plain = e.generate(&req(TEXT, 4)).unwrap();
        let mut steps = Steps(Vec::new());
        assert_eq!(e.generate_traced(&req(TEXT, 4), &mut steps).unwrap(), plain);
        let frames: Vec<u32> = steps.0.iter().map(|s| s.0).collect();
        assert_eq!(frames, [0, 2, 4]);
        assert!(steps
            .0
            .iter()
            .all(|(_, norm, p)| *norm > 0.0 && (0.0..=1.0).contains(p)));
        // The stop probability is the head's two scores through a softmax.
        assert!((ggtts_voxcpm::engine::p_stop([0.0, 0.0]) - 0.5).abs() < 1e-12);
        assert!(ggtts_voxcpm::engine::p_stop([-3.0, 3.0]) > 0.99);
    }
}

#[test]
fn what_the_engine_does_not_take_is_refused_by_name() {
    let mut e = open(
        Version::One,
        Settings {
            max_frames: Some(2),
            ..quick()
        },
    );
    let instructed = ChunkRequest {
        instruction: Some("speak slowly"),
        ..req(TEXT, 1)
    };
    let err = e.generate(&instructed).unwrap_err().0;
    assert!(err.contains("on VoxCPM2 only, and this is VoxCPM 1.5"), "{err}");
    // An empty instruction is none.
    let empty = ChunkRequest {
        instruction: Some(""),
        ..req(TEXT, 1)
    };
    let drawn = e.generate(&empty).unwrap();

    // The decoder: codec tokens, then latent frames of another dimension, each naming what it takes and got.
    let codes = Units::Codes(Codes {
        codebooks: 16,
        frames: vec![0; 32],
    });
    let err = e.decode(&DecodeRequest::new(&codes, 1)).unwrap_err().0;
    assert!(
        err.contains("the voxcpm decoder") && err.contains("latent frames") && err.contains("codec tokens"),
        "{err}"
    );
    let wide = Units::Latents(Latents {
        dim: 64,
        frames: vec![0.0; 128],
    });
    let err = e.decode(&DecodeRequest::new(&wide, 1)).unwrap_err().0;
    assert_eq!(
        err,
        "the voxcpm decoder takes latent frames of dimension 3 and was handed dimension 64"
    );
    let split = e.split().unwrap();
    let err = split.decoder.carried_block(&mut Vec::new(), &wide, 0).unwrap_err().0;
    assert!(err.contains("dimension 3") && err.contains("dimension 64"), "{err}");
    // A block longer than a patch, and a block out of place.
    let long = Units::Latents(Latents {
        dim: 3,
        frames: vec![0.0; 9],
    });
    let err = split.decoder.carried_block(&mut Vec::new(), &long, 0).unwrap_err().0;
    assert_eq!(err, "the voxcpm decoder takes blocks of 2 frames and was handed 3");
    let err = split
        .decoder
        .carried_block(&mut Vec::new(), &drawn.units, 2)
        .unwrap_err()
        .0;
    assert!(err.contains("frame 2") && err.contains("no carried state"), "{err}");

    // A text the model's context cannot hold, with what to do about it.
    let long_text = "a ".repeat(40);
    let err = e.generate(&req(&long_text, 1)).unwrap_err().0;
    assert!(
        err.contains("reads at most 64 positions") && err.contains("shorter chunks"),
        "{err}"
    );
}

#[test]
fn a_file_with_no_tokenizer_is_refused_at_load() {
    let model = common::tiny(Version::One);
    let path = model.write_bytes("engine-no-tokenizer.gguf", &model.bytes_with(&common::scatter));
    let err = VoxCpm::open(&path, 1, Settings::default()).map(|_| ()).unwrap_err();
    assert!(err.contains("tokenizer.ggml.tokens"), "{err}");
}

/// Android hands a model in a folder the user picked as `/proc/self/fd/<n>`: the descriptor is readable, and opening
/// that path again is refused because the app may not read the file underneath. A file whose mode refuses every
/// reader stands in for that here: the engine loads it through the descriptor, never by reopening the path.
#[cfg(unix)]
#[test]
fn a_model_given_as_an_open_descriptor_loads_without_reopening_its_path() {
    use std::os::fd::AsRawFd;
    use std::os::unix::fs::PermissionsExt;
    let dir = std::env::temp_dir().join(format!("ggtts-voxcpm-fd-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    for version in VERSIONS {
        let copy = dir.join(format!("{}.gguf", version.name()));
        std::fs::copy(speaking(version), &copy).unwrap();
        let held = std::fs::File::open(&copy).unwrap();
        std::fs::set_permissions(&copy, std::fs::Permissions::from_mode(0o000)).unwrap();
        let by_fd = std::path::PathBuf::from(format!("/proc/self/fd/{}", held.as_raw_fd()));
        // A process that can still reopen it (root ignores the mode) cannot show the fault; say so and skip.
        if std::fs::File::open(&by_fd).is_ok() {
            eprintln!("skipped: this process may reopen a file whose mode refuses every reader");
            break;
        }
        let mut e = VoxCpm::open(&by_fd, 2, quick()).unwrap_or_else(|why| panic!("{}: {why}", version.name()));
        let drawn = e.generate(&req(TEXT, 7));
        assert!(drawn.is_ok(), "{}: {:?}", version.name(), drawn.err());
        std::fs::set_permissions(&copy, std::fs::Permissions::from_mode(0o600)).unwrap();
    }
    std::fs::remove_dir_all(&dir).ok();
}
