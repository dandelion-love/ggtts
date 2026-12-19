//! The layout reader on tiny synthetic model files: a good file of each version loads with its sizes, and each
//! planted fault is refused naming what is wrong.

mod common;

use common::{probe_config, tiny, Val};
use ggtts_voxcpm::layout::{self, generator_tensors, Refusal, Version, KEY_ARCHITECTURE};

#[test]
fn a_good_file_of_each_version_loads_with_the_sizes_its_keys_state() {
    for version in [Version::One, Version::Two] {
        let model = tiny(version);
        let layout = model.inspect(&format!("good-{}.gguf", version.name())).unwrap();
        // The reader's own config equals the one the test derives independently from the keys.
        assert_eq!(layout.config, probe_config(&model));
        assert_eq!(layout.config.version, version);
        assert_eq!(layout.generator_tensors(), generator_tensors(&layout.config).len());
        // The decoder half: two tensors for each of the first two convolutions, 21 for each upsampling block (and
        // two more where the decoder is conditioned on its output rate), and three at the end.
        let conditioned = if version == Version::Two { 2 } else { 0 };
        let decoder = layout::decoder_tensors(&layout.config).len();
        assert_eq!(decoder, 4 + 2 * (21 + conditioned) + 3);
        // The file's VAE tensors are the decoder's and the encoder's.
        assert_eq!(
            layout.vae_tensors(),
            decoder + layout::encoder_tensors(&layout.config).len()
        );
        layout::check_encoder(&layout, None).unwrap();
        layout::check_decoder(&layout, None).unwrap();
        assert_eq!(layout.config.sr_bucket(), if version == Version::Two { 3 } else { 0 });
    }
}

#[test]
fn the_two_versions_differ_where_the_released_files_do() {
    let one = tiny(Version::One).inspect("v1.gguf").unwrap().config;
    let two = tiny(Version::Two).inspect("v2.gguf").unwrap().config;
    // The first architecture derives a head's width; VoxCPM2 states it.
    assert_eq!((one.base_lm.head_dim, two.base_lm.head_dim), (2, 4));
    assert_eq!((one.base_lm.q_dim(), two.base_lm.q_dim()), (8, 16));
    assert_eq!((one.out_sample_rate, two.out_sample_rate), (16000, 48000));
    assert!(!one.residual_lm_no_rope && two.residual_lm_no_rope);
    let names = |c: &layout::Config| generator_tensors(c).into_iter().map(|(n, _)| n).collect::<Vec<_>>();
    assert!(!names(&one).contains(&"proj.fusion_concat.weight".to_string()));
    assert!(names(&two).contains(&"proj.fusion_concat.weight".to_string()));
    // 2 frames a patch, 20 samples a frame.
    assert_eq!(two.samples_per_frame(), 20);
    assert!((two.seconds_per_patch() - 40.0 / 48000.0).abs() < 1e-12);
}

#[test]
fn a_file_for_another_architecture_is_refused_naming_it() {
    let mut model = tiny(Version::Two);
    model.drop_key(KEY_ARCHITECTURE);
    model.set("general.name", Val::Str("Some LLM".into()));
    let refusal = model.inspect("other.gguf").unwrap_err();
    assert_eq!(
        refusal,
        Refusal::OtherArchitecture {
            general_architecture: Some("llama".into()),
            name: Some("Some LLM".into())
        }
    );
    let said = refusal.to_string();
    assert!(
        said.contains("not a VoxCPM model") && said.contains("Some LLM"),
        "{said}"
    );
}

#[test]
fn a_version_the_engine_does_not_know_is_refused_naming_it_and_the_known_ones() {
    let mut model = tiny(Version::Two);
    model.set(KEY_ARCHITECTURE, Val::Str("voxcpm3".into()));
    let refusal = model.inspect("v3.gguf").unwrap_err();
    assert_eq!(
        refusal,
        Refusal::UnknownVersion {
            declared: "voxcpm3".into()
        }
    );
    let said = refusal.to_string();
    assert!(
        said.contains("\"voxcpm3\"") && said.contains("voxcpm and voxcpm2"),
        "{said}"
    );
}

#[test]
fn a_missing_tensor_is_refused_by_name() {
    for gone in [
        "blk.1.attn_q.weight",
        "locdit.time_mlp.linear_2.bias",
        "stop.stop_head.weight",
    ] {
        let mut model = tiny(Version::One);
        model.tensors.retain(|(n, _, _)| n != gone);
        let refusal = model.inspect("missing.gguf").unwrap_err();
        assert_eq!(refusal, Refusal::MissingTensor { name: gone.into() });
        assert!(refusal.to_string().contains(gone));
    }
    // VoxCPM2's fusion layer is required of a VoxCPM2 file, and of no other.
    let mut two = tiny(Version::Two);
    two.tensors.retain(|(n, _, _)| n != "proj.fusion_concat.bias");
    assert_eq!(
        two.inspect("nofusion.gguf").unwrap_err(),
        Refusal::MissingTensor {
            name: "proj.fusion_concat.bias".into()
        }
    );
}

#[test]
fn a_tensor_whose_shape_disagrees_with_the_keys_is_refused_with_both_shapes() {
    let mut model = tiny(Version::Two);
    let slot = model
        .tensors
        .iter_mut()
        .find(|(n, _, _)| n == "locenc.in_proj.weight")
        .unwrap();
    slot.1 = vec![4, 4];
    let refusal = model.inspect("shape.gguf").unwrap_err();
    assert_eq!(
        refusal,
        Refusal::WrongShape {
            name: "locenc.in_proj.weight".into(),
            expected: vec![3, 4],
            found: vec![4, 4]
        }
    );
    // The same file with a key changed instead: every tensor of that stack now disagrees.
    let mut model = tiny(Version::Two);
    model.set("voxcpm_lm_config_num_key_value_heads", Val::U32(1));
    match model.inspect("kv.gguf").unwrap_err() {
        Refusal::WrongShape { name, expected, found } => {
            assert_eq!(
                (name.as_str(), expected, found),
                ("blk.0.attn_k.weight", vec![8, 4], vec![8, 8])
            );
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_missing_or_unusable_key_is_refused_by_key() {
    let mut model = tiny(Version::One);
    model.drop_key("voxcpm_patch_size");
    assert_eq!(
        model.inspect("nokey.gguf").unwrap_err(),
        Refusal::MissingKey {
            key: "voxcpm_patch_size".into()
        }
    );

    for (key, value, word) in [
        ("voxcpm_feat_dim", Val::U32(0), "zero"),
        ("voxcpm_feat_dim", Val::Str("64".into()), "not an integer"),
        ("voxcpm_lm_config_hidden_size", Val::U32(u32::MAX), "too large"),
        ("voxcpm_lm_config_rms_norm_eps", Val::F32(f32::NAN), "finite"),
        ("voxcpm_audio_vae_config_decoder_rates", Val::U32(4), "not an array"),
        (
            "voxcpm_audio_vae_config_decoder_rates",
            Val::U32s(vec![4, 0]),
            "not positive",
        ),
        ("voxcpm_lm_config_num_attention_heads", Val::U32(3), "do not divide"),
        (
            "voxcpm_lm_config_rope_scaling_short_factor",
            Val::F32s(vec![1.0, 1.0, 1.0]),
            "two channels a factor",
        ),
        (
            "voxcpm_lm_config_rope_scaling_short_factor",
            Val::F32s(vec![0.0]),
            "not a positive number",
        ),
        (
            "voxcpm_lm_config_rope_scaling_short_factor",
            Val::U32(1),
            "not an array",
        ),
        ("voxcpm_lm_config_use_mup", Val::U32(1), "use_mup"),
    ] {
        let mut model = tiny(Version::One);
        model.set(key, value);
        match model.inspect("badkey.gguf").unwrap_err() {
            Refusal::BadKey { key: k, why } => {
                assert!(why.contains(word), "{key}: {why}");
                assert!(k.starts_with("voxcpm_"), "{k}");
            }
            other => panic!("{key}: {other:?}"),
        }
    }
}

#[test]
fn a_tensor_type_the_engine_does_not_read_is_refused() {
    let mut model = tiny(Version::One);
    model
        .tensors
        .iter_mut()
        .find(|(n, _, _)| n == "output_norm.weight")
        .unwrap()
        .2 = 99;
    assert_eq!(
        model.inspect("type.gguf").unwrap_err(),
        Refusal::UnknownTensorType {
            name: "output_norm.weight".into(),
            ggml_type: 99
        }
    );
}

#[test]
fn a_file_cut_short_is_refused() {
    let model = tiny(Version::One);
    let bytes = model.bytes();
    let dir = std::env::temp_dir().join(format!("ggtts-voxcpm-layout-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    // Cut inside the data section: the header is whole, the last tensors' data is gone.
    let header = ggtts_core::gguf_meta::read_header(&bytes[..]).unwrap();
    let cut = dir.join("cut.gguf");
    std::fs::write(&cut, &bytes[..header.data_start() as usize + 64]).unwrap();
    match layout::inspect(&cut).unwrap_err() {
        Refusal::Truncated { needs, file_len, .. } => assert!(needs >= file_len),
        other => panic!("{other:?}"),
    }
    // Cut inside the header: not readable as GGUF.
    let stub = dir.join("stub.gguf");
    std::fs::write(&stub, &bytes[..40]).unwrap();
    assert!(matches!(
        layout::inspect(&stub).unwrap_err(),
        Refusal::Unreadable { .. }
    ));
    // Not GGUF at all.
    let text = dir.join("text.gguf");
    std::fs::write(&text, b"this is not a model").unwrap();
    let said = layout::inspect(&text).unwrap_err().to_string();
    assert!(said.contains("not a readable GGUF file"), "{said}");
}

#[test]
fn a_file_whose_decoder_is_incomplete_or_misshapen_is_refused_naming_the_tensor() {
    for version in [Version::One, Version::Two] {
        let name = |what: &str| format!("decoder-{what}-{}.gguf", version.name());
        // A tensor missing.
        let mut model = tiny(version);
        let gone = "audio_vae.decoder.model.3.block.2.block.3.weight";
        model.tensors.retain(|(n, _, _)| n != gone);
        let layout = model.inspect(&name("missing")).unwrap();
        match layout::check_decoder(&layout, None) {
            Err(Refusal::MissingTensor { name }) => assert_eq!(name, gone),
            other => panic!("{other:?}"),
        }
        // An upsampling whose kernel is not twice its rate.
        let mut model = tiny(version);
        let kernel = "audio_vae.decoder.model.2.block.1.weight";
        let slot = model.tensors.iter_mut().find(|(n, _, _)| n == kernel).unwrap();
        assert_eq!(slot.1, vec![10, 4, 8]);
        slot.1 = vec![9, 4, 8];
        let layout = model.inspect(&name("kernel")).unwrap();
        match layout::check_decoder(&layout, None) {
            Err(Refusal::WrongShape { name, expected, found }) => {
                assert_eq!(
                    (name.as_str(), expected, found),
                    (kernel, vec![10, 4, 8], vec![9, 4, 8])
                );
            }
            other => panic!("{other:?}"),
        }
        // A convolution stored in a block-quantized type, which the decoder reads only for its matrices.
        let mut model = tiny(version);
        let taps = "audio_vae.decoder.model.0.weight";
        model.tensors.iter_mut().find(|(n, _, _)| n == taps).unwrap().2 = 12;
        let layout = model.inspect(&name("type")).unwrap();
        match layout::check_decoder(&layout, None) {
            Err(Refusal::UnknownTensorType { name, ggml_type }) => assert_eq!((name.as_str(), ggml_type), (taps, 12)),
            other => panic!("{other:?}"),
        }
        // A width that cannot be halved once for each rate.
        let mut model = tiny(version);
        model.set("voxcpm_audio_vae_config_decoder_dim", Val::U32(6));
        let layout = model.inspect(&name("width")).unwrap();
        let refusal = layout::check_decoder(&layout, None).unwrap_err().to_string();
        assert!(
            refusal.contains("voxcpm_audio_vae_config_decoder_dim") && refusal.contains("6"),
            "{refusal}"
        );
    }
}
