//! The layout reader on tiny synthetic model files: a good file of each version loads with its sizes, and each
//! planted fault is refused naming what is wrong.

use std::path::PathBuf;

use ggtts_voxcpm::layout::{self, generator_tensors, Refusal, Version, KEY_ARCHITECTURE};

#[derive(Clone)]
enum Val {
    U32(u32),
    F32(f32),
    Str(String),
    U32s(Vec<u32>),
}

/// A synthetic model file: its keys and its tensors, written as GGUF v3 with float tensors of zeros.
#[derive(Clone)]
struct Model {
    keys: Vec<(String, Val)>,
    tensors: Vec<(String, Vec<u64>, u32)>,
}

impl Model {
    fn set(&mut self, key: &str, v: Val) {
        match self.keys.iter_mut().find(|(k, _)| k == key) {
            Some(slot) => slot.1 = v,
            None => self.keys.push((key.to_string(), v)),
        }
    }

    fn drop_key(&mut self, key: &str) {
        self.keys.retain(|(k, _)| k != key);
    }

    fn bytes(&self) -> Vec<u8> {
        let string = |s: &str| {
            let mut b = (s.len() as u64).to_le_bytes().to_vec();
            b.extend_from_slice(s.as_bytes());
            b
        };
        let mut out = b"GGUF".to_vec();
        out.extend_from_slice(&3u32.to_le_bytes());
        out.extend_from_slice(&(self.tensors.len() as u64).to_le_bytes());
        out.extend_from_slice(&(self.keys.len() as u64).to_le_bytes());
        for (k, v) in &self.keys {
            out.extend(string(k));
            match v {
                Val::U32(x) => {
                    out.extend_from_slice(&4u32.to_le_bytes());
                    out.extend_from_slice(&x.to_le_bytes());
                }
                Val::F32(x) => {
                    out.extend_from_slice(&6u32.to_le_bytes());
                    out.extend_from_slice(&x.to_le_bytes());
                }
                Val::Str(x) => {
                    out.extend_from_slice(&8u32.to_le_bytes());
                    out.extend(string(x));
                }
                Val::U32s(xs) => {
                    out.extend_from_slice(&9u32.to_le_bytes());
                    out.extend_from_slice(&4u32.to_le_bytes());
                    out.extend_from_slice(&(xs.len() as u64).to_le_bytes());
                    for x in xs {
                        out.extend_from_slice(&x.to_le_bytes());
                    }
                }
            }
        }
        let mut offset = 0u64;
        for (name, dims, ty) in &self.tensors {
            out.extend(string(name));
            out.extend_from_slice(&(dims.len() as u32).to_le_bytes());
            for d in dims {
                out.extend_from_slice(&d.to_le_bytes());
            }
            out.extend_from_slice(&ty.to_le_bytes());
            out.extend_from_slice(&offset.to_le_bytes());
            offset += (dims.iter().product::<u64>() * 4).div_ceil(32) * 32;
        }
        out.resize(out.len().div_ceil(32) * 32, 0);
        out.resize(out.len() + offset as usize, 0);
        out
    }

    fn write(&self, name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("ggtts-voxcpm-layout-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(name);
        std::fs::write(&path, self.bytes()).unwrap();
        path
    }

    fn inspect(&self, name: &str) -> Result<layout::Layout, Refusal> {
        layout::inspect(&self.write(name))
    }
}

/// A tiny model of `version`, with every key the released files of that version carry and the tensors its own keys
/// give.
fn tiny(version: Version) -> Model {
    let two = version == Version::Two;
    let mut keys: Vec<(String, Val)> = vec![
        ("general.architecture".into(), Val::Str("llama".into())),
        (
            "general.name".into(),
            Val::Str(if two { "tiny-2" } else { "tiny-1" }.into()),
        ),
        (KEY_ARCHITECTURE.into(), Val::Str(version.name().into())),
        ("voxcpm_lm_config_hidden_size".into(), Val::U32(8)),
        ("voxcpm_lm_config_intermediate_size".into(), Val::U32(16)),
        ("voxcpm_lm_config_num_attention_heads".into(), Val::U32(4)),
        ("voxcpm_lm_config_num_key_value_heads".into(), Val::U32(2)),
        ("voxcpm_lm_config_num_hidden_layers".into(), Val::U32(2)),
        ("voxcpm_lm_config_vocab_size".into(), Val::U32(11)),
        ("voxcpm_lm_config_max_position_embeddings".into(), Val::U32(64)),
        ("voxcpm_lm_config_rms_norm_eps".into(), Val::F32(1e-5)),
        ("voxcpm_lm_config_rope_theta".into(), Val::U32(10000)),
        ("voxcpm_residual_lm_num_layers".into(), Val::U32(1)),
        ("voxcpm_encoder_config_hidden_dim".into(), Val::U32(4)),
        ("voxcpm_encoder_config_ffn_dim".into(), Val::U32(8)),
        ("voxcpm_encoder_config_num_heads".into(), Val::U32(2)),
        ("voxcpm_encoder_config_num_layers".into(), Val::U32(1)),
        ("voxcpm_dit_config_hidden_dim".into(), Val::U32(4)),
        ("voxcpm_dit_config_ffn_dim".into(), Val::U32(8)),
        ("voxcpm_dit_config_num_heads".into(), Val::U32(2)),
        ("voxcpm_dit_config_num_layers".into(), Val::U32(1)),
        ("voxcpm_dit_config_cfm_config_inference_cfg_rate".into(), Val::F32(2.0)),
        ("voxcpm_dit_config_cfm_config_sigma_min".into(), Val::F32(1e-6)),
        ("voxcpm_feat_dim".into(), Val::U32(3)),
        ("voxcpm_patch_size".into(), Val::U32(2)),
        ("voxcpm_scalar_quantization_latent_dim".into(), Val::U32(5)),
        ("voxcpm_scalar_quantization_scale".into(), Val::U32(9)),
        ("voxcpm_max_length".into(), Val::U32(64)),
        ("voxcpm_audio_vae_config_sample_rate".into(), Val::U32(16000)),
        ("voxcpm_audio_vae_config_decoder_rates".into(), Val::U32s(vec![5, 4])),
    ];
    if two {
        keys.extend([
            ("voxcpm_lm_config_kv_channels".into(), Val::U32(3)),
            ("voxcpm_encoder_config_kv_channels".into(), Val::U32(3)),
            ("voxcpm_dit_config_kv_channels".into(), Val::U32(3)),
            ("voxcpm_residual_lm_no_rope".into(), Val::U32(1)),
            ("voxcpm_audio_vae_config_out_sample_rate".into(), Val::U32(48000)),
        ]);
    }
    let mut model = Model { keys, tensors: vec![] };
    // With no tensors yet, the keys are read and the first generator tensor is asked for.
    let header = ggtts_core::gguf_meta::read_header(&model.bytes()[..]).unwrap();
    match layout::check(&header, None) {
        Err(Refusal::MissingTensor { name }) => assert_eq!(name, "token_embd.weight"),
        other => panic!("a file with no tensors gave {other:?}"),
    }
    let config = probe_config(&model);
    model.tensors = generator_tensors(&config).into_iter().map(|(n, d)| (n, d, 0)).collect();
    model
        .tensors
        .push(("audio_vae.decoder.model.0.bias".into(), vec![3], 0));
    model
}

/// The config a tiny model's keys give, worked out here without the reader, so the reader's answer has something
/// independent to equal.
fn probe_config(model: &Model) -> layout::Config {
    let get = |key: &str| match model.keys.iter().find(|(k, _)| k == key).map(|(_, v)| v.clone()) {
        Some(Val::U32(x)) => Some(x as u64),
        _ => None,
    };
    let two = get("voxcpm_lm_config_kv_channels").is_some();
    let stack = |hidden: &str, ffn: &str, heads: &str, layers: &str, channels: &str| {
        let (hidden, heads) = (get(hidden).unwrap(), get(heads).unwrap());
        layout::Stack {
            hidden,
            layers: get(layers).unwrap(),
            heads,
            kv_heads: get("voxcpm_lm_config_num_key_value_heads").unwrap(),
            head_dim: get(channels).unwrap_or(hidden / heads),
            ffn: get(ffn).unwrap(),
        }
    };
    let lm = |layers: &str| {
        stack(
            "voxcpm_lm_config_hidden_size",
            "voxcpm_lm_config_intermediate_size",
            "voxcpm_lm_config_num_attention_heads",
            layers,
            "voxcpm_lm_config_kv_channels",
        )
    };
    let local = |section: &str| {
        stack(
            &format!("voxcpm_{section}_hidden_dim"),
            &format!("voxcpm_{section}_ffn_dim"),
            &format!("voxcpm_{section}_num_heads"),
            &format!("voxcpm_{section}_num_layers"),
            &format!("voxcpm_{section}_kv_channels"),
        )
    };
    layout::Config {
        version: if two { Version::Two } else { Version::One },
        base_lm: lm("voxcpm_lm_config_num_hidden_layers"),
        residual_lm: lm("voxcpm_residual_lm_num_layers"),
        residual_lm_no_rope: two,
        encoder: local("encoder_config"),
        flow: local("dit_config"),
        vocab: 11,
        max_positions: 64,
        norm_eps: 1e-5,
        rope_theta: 10000.0,
        feat_dim: 3,
        patch_size: 2,
        fsq_dim: 5,
        fsq_scale: 9,
        guidance: 2.0,
        sigma_min: 1e-6,
        max_length: 64,
        sample_rate: 16000,
        out_sample_rate: if two { 48000 } else { 16000 },
        decoder_rates: vec![5, 4],
    }
}

#[test]
fn a_good_file_of_each_version_loads_with_the_sizes_its_keys_state() {
    for version in [Version::One, Version::Two] {
        let model = tiny(version);
        let layout = model.inspect(&format!("good-{}.gguf", version.name())).unwrap();
        // The reader's own config equals the one the test derives independently from the keys.
        assert_eq!(layout.config, probe_config(&model));
        assert_eq!(layout.config.version, version);
        assert_eq!(layout.generator_tensors(), generator_tensors(&layout.config).len());
        assert_eq!(layout.vae_tensors(), 1);
    }
}

#[test]
fn the_two_versions_differ_where_the_released_files_do() {
    let one = tiny(Version::One).inspect("v1.gguf").unwrap().config;
    let two = tiny(Version::Two).inspect("v2.gguf").unwrap().config;
    // The first architecture derives a head's width; VoxCPM2 states it.
    assert_eq!((one.base_lm.head_dim, two.base_lm.head_dim), (2, 3));
    assert_eq!((one.base_lm.q_dim(), two.base_lm.q_dim()), (8, 12));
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
                ("blk.0.attn_k.weight", vec![8, 3], vec![8, 6])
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
