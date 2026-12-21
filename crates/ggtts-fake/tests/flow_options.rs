//! The flow's solver steps and guidance scale on the latent test engine: both change its output and its step cost,
//! both are refused outside the engine's range or on an engine with no flow, and both are recorded when given.

use ggtts_core::capabilities::Capabilities;
use ggtts_core::engine::{ChunkRequest, Engine};
use ggtts_core::options::{check, record, Options};
use ggtts_fake::latent::{LatentFake, FLOW};
use ggtts_fake::{scripted_with, Settings};

const TEXT: &str = "今日天氣好好，我哋一齊去公園散步啦。";

fn req() -> ChunkRequest<'static> {
    ChunkRequest {
        text: TEXT,
        seed: 3,
        chunk: 0,
        draw: 0,
        instruction: None,
        steer: None,
        reference: None,
    }
}

fn flags(list: &[&str]) -> Options {
    let args: Vec<String> = list.iter().map(|s| s.to_string()).collect();
    Options::from_args(&args).unwrap_or_else(|e| panic!("{list:?}: {e}"))
}

fn latents(engine: &mut dyn Engine) -> Vec<f32> {
    engine
        .generate(&req())
        .unwrap()
        .units
        .as_latents()
        .unwrap()
        .frames
        .clone()
}

#[test]
fn both_settings_change_the_output_and_the_step_cost() {
    let mut own = LatentFake::new(2);
    assert_eq!(own.generator.flow(), (FLOW.default_steps, FLOW.default_guidance));
    assert_eq!(
        own.generator.step_evals(),
        FLOW.default_steps * 2,
        "guidance doubles the solve"
    );
    let base = latents(&mut own);

    // Naming the model's own values is the same render.
    let mut named = LatentFake::new(2).flow(Some(FLOW.default_steps as i32), Some(FLOW.default_guidance));
    assert_eq!(latents(&mut named), base);

    let mut fewer = LatentFake::new(2).flow(Some(4), None);
    assert_eq!(fewer.generator.step_evals(), 8);
    let by_steps = latents(&mut fewer);
    assert_eq!(by_steps.len(), base.len(), "the same frames, solved differently");
    assert_ne!(by_steps, base);

    // Guidance off halves the solver's work.
    let mut unguided = LatentFake::new(2).flow(None, Some(0.0));
    assert_eq!(unguided.generator.step_evals(), FLOW.default_steps);
    let by_guidance = latents(&mut unguided);
    assert_ne!(by_guidance, base);
    assert_ne!(by_guidance, by_steps);

    // The loader's path hands both to the engine.
    let settings = Settings::of(&flags(&["--flow-steps", "4"]).load);
    let mut loaded = scripted_with("fake-latent", &settings).unwrap();
    assert_eq!(latents(loaded.as_mut()), by_steps);
}

#[test]
fn both_are_checked_against_the_engines_flow_before_a_load() {
    let latent = Capabilities::of("fake-latent").unwrap();
    assert_eq!(latent.flow, Some(FLOW));
    let o = flags(&["--flow-steps", "4", "--flow-guidance", "1.5"]);
    let checked = check(&o, &latent).unwrap();
    // Recorded when given, and absent when not.
    let sampling = checked.options.load.sampling();
    assert_eq!(
        (sampling["flow_steps"].as_i64(), sampling["flow_guidance"].as_f64()),
        (Some(4), Some(1.5))
    );
    let reported = record(&checked.options, LatentFake::new(2).info());
    assert_eq!(reported["sampling"]["flow_steps"], 4);
    assert_eq!(reported["sampling"]["flow_guidance"], 1.5);
    assert!(Options::default().load.sampling().is_empty());
    // The ends of the range are taken.
    check(&flags(&["--flow-steps", "1", "--flow-guidance", "0"]), &latent).unwrap();
    check(&flags(&["--flow-steps", "50", "--flow-guidance", "10"]), &latent).unwrap();

    // Outside the engine's declared range: refused under the option's key.
    let r = check(&flags(&["--flow-steps", "51"]), &latent).unwrap_err();
    assert_eq!(r.key, "load.flow_steps");
    assert_eq!(
        r.message,
        "51 refused: the fake-latent engine solves its flow in 1 to 50 steps"
    );
    let r = check(&flags(&["--flow-guidance", "10.5"]), &latent).unwrap_err();
    assert_eq!(r.key, "load.flow_guidance");
    assert_eq!(
        r.message,
        "10.5 refused: the fake-latent engine takes a guidance scale from 0 to 10"
    );
    // Outside what any engine takes: refused when the option is read.
    for bad in [["--flow-steps", "0"], ["--flow-guidance", "-1"]] {
        let args: Vec<String> = bad.iter().map(|s| s.to_string()).collect();
        let r = Options::from_args(&args).unwrap_err();
        assert!(r.key.starts_with("load.flow_"), "{r}");
    }

    // An engine with no flow refuses each by its key, with the one refusal message. Kitten-TTS 2's decoder solves a
    // fixed two-step flow, which is not a setting, so it does not declare the key.
    for engine in ["qwen3-tts", "kitten-tts-2", "fake"] {
        let caps = Capabilities::of(engine).unwrap();
        assert!(!caps.has("flow"), "{engine}");
        for (flag, key) in [
            ("--flow-steps", "load.flow_steps"),
            ("--flow-guidance", "load.flow_guidance"),
        ] {
            let r = check(&flags(&[flag, "2"]), &caps).unwrap_err();
            assert_eq!(r.key, key, "{engine}");
            assert_eq!(r.to_string(), caps.refusal(key, None).to_string(), "{engine}");
            assert_eq!(
                r.message,
                format!(
                    "the {engine} engine does not take the flow solver settings (supported only by the voxcpm engine)"
                )
            );
        }
    }
}
