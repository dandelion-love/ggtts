//! VoxCPM's audio decoder from a second file (the `vae` role, `load.codec`), through both of the loader's entry
//! points: `load`, which `ggtts-render` and the book tool call, and `binding::open`, which the C ABI, Python and
//! Kotlin call. On tiny synthetic models whose decoders differ and whose every other tensor is the same: the draw
//! is the model file's, the audio is the second file's, the load records the file under its role, and a decoder
//! of the other version is refused through each in the same words.

#[path = "../../ggtts-voxcpm/tests/common/mod.rs"]
mod common;

use std::path::{Path, PathBuf};

use ggtts_core::engine::{ChunkRequest, DecodeRequest, Engine};
use ggtts_load::binding::{self, Device, FileChecks, Wording};
use ggtts_load::{load, Request, Tuning};
use ggtts_voxcpm::layout::Version;

const TEXT: &str = "唔該借借";

const WORDING: Wording = Wording {
    choose_speaker: "",
    device_setting: "device",
    cpu_only: |engine, _| format!("the {engine} engine runs on the CPU only"),
    no_engines_for_defaults: "",
    offline_hint: "",
    file_checks: FileChecks::InTurn,
};

fn tuning() -> Tuning {
    Tuning {
        flow_steps: Some(2),
        max_frames: Some(8),
        ..Tuning::default()
    }
}

fn by_load(model: &Path, decoder: Option<&Path>) -> Result<Box<dyn Engine>, String> {
    let t = tuning();
    load(&Request {
        engine: "voxcpm".into(),
        model: Some(model.to_path_buf()),
        codec: decoder.map(Path::to_path_buf),
        flow_steps: t.flow_steps,
        max_frames: t.max_frames,
        ..Default::default()
    })
}

fn by_binding(model: &Path, decoder: Option<&Path>) -> Result<binding::Opened, String> {
    binding::open(
        binding::Request {
            engine: "voxcpm",
            model: Some(model.to_path_buf()),
            codec: decoder.map(Path::to_path_buf),
            voice: None,
            speaker: None,
            instruction: None,
            device: Device::Cpu,
            threads: 1,
            models: None,
            tuning: tuning(),
        },
        &WORDING,
        &mut |_| {},
    )
    .map_err(|fail| fail.1)
}

/// The latent frames of one draw, and the audio the engine makes of them.
fn render(e: &mut dyn Engine) -> (Vec<f32>, Vec<f32>) {
    let drawn = e
        .generate(&ChunkRequest {
            text: TEXT,
            seed: 7,
            chunk: 0,
            draw: 0,
            instruction: None,
            steer: None,
            reference: None,
        })
        .unwrap();
    let frames = drawn.units.as_latents().unwrap().frames.clone();
    let audio = e.decode(&DecodeRequest::new(&drawn.units, 7)).unwrap().samples;
    (frames, audio)
}

fn render_held(opened: binding::Opened) -> (Vec<f32>, Vec<f32>) {
    let slot = binding::slot(opened.held);
    let done = binding::with_engine(
        &slot,
        |_| panic!("the engine is not usable"),
        || {},
        |e, _| Ok(render(e)),
    );
    match done {
        Ok(out) => out,
        Err(fail) => panic!("{}", fail.1),
    }
}

fn roles(files: &[ggtts_models::ModelFile]) -> Vec<(String, PathBuf)> {
    files.iter().map(|f| (f.role.clone(), f.path.clone())).collect()
}

#[test]
fn a_second_file_gives_the_decoder_and_the_model_file_still_gives_the_draw() {
    let model = common::roomy(Version::Two);
    let other = common::roomy_with_another_decoder(Version::Two);

    let (own_frames, own_audio) = render(by_load(&model, None).unwrap().as_mut());
    let (others_frames, others_audio) = render(by_load(&other, None).unwrap().as_mut());
    // The helper's two files differ in the decoder and nowhere else, or the rest of this test shows nothing.
    assert_eq!(own_frames, others_frames, "the two files draw differently");
    assert_ne!(own_audio, others_audio, "the two files decode alike");

    let (frames, audio) = render(by_load(&model, Some(&other)).unwrap().as_mut());
    assert_eq!(frames, own_frames, "the second file changed the draw");
    assert_eq!(audio, others_audio, "the audio is not the second file's decoder's");

    // The other entry point, the same audio, and the file recorded under its role.
    let opened = by_binding(&model, Some(&other)).unwrap();
    assert_eq!(
        roles(&opened.files),
        [("model".to_string(), model.clone()), ("vae".to_string(), other.clone())]
    );
    assert_eq!(render_held(opened), (own_frames.clone(), others_audio.clone()));

    // A file that holds that decoder alone gives the same audio, and cannot stand as the model file.
    let alone = common::another_decoder_alone(Version::Two);
    assert_eq!(
        render(by_load(&model, Some(&alone)).unwrap().as_mut()),
        (own_frames.clone(), others_audio.clone())
    );
    let opened = by_binding(&model, Some(&alone)).unwrap();
    assert_eq!(render_held(opened), (own_frames.clone(), others_audio.clone()));
    // It has none of what the generator reads, and the refusal says what the file lacks.
    let err = by_load(&alone, None).err().expect("a decoder alone is not a model");
    assert!(err.contains("the file lacks"), "{err}");

    // Without one, nothing is recorded beside the model and the audio is the model file's own.
    let opened = by_binding(&model, None).unwrap();
    assert_eq!(roles(&opened.files), [("model".to_string(), model.clone())]);
    assert_eq!(render_held(opened), (own_frames, own_audio));
}

#[test]
fn a_decoder_file_that_cannot_be_used_is_refused_by_both() {
    let two = common::roomy(Version::Two);
    let one = common::roomy(Version::One);
    let missing = std::env::temp_dir().join(format!("ggtts-no-such-decoder-{}.gguf", std::process::id()));

    // Each version's latent frames are its own, so the other version's decoder is refused naming both.
    let a = by_load(&two, Some(&one)).err().expect("refused by load");
    let b = by_binding(&two, Some(&one)).err().expect("refused by the binding");
    for err in [&a, &b] {
        assert!(
            err.contains(Version::One.name()) && err.contains(Version::Two.name()),
            "{err}"
        );
    }
    assert_eq!(a, b);

    // A path with nothing at it is refused naming the path, before or while loading.
    let name = missing.file_name().unwrap().to_str().unwrap();
    let a = by_load(&two, Some(&missing)).err().expect("refused by load");
    let b = by_binding(&two, Some(&missing)).err().expect("refused by the binding");
    assert!(a.contains(name), "{a}");
    assert!(b.contains(name), "{b}");
}
