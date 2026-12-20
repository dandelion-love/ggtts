//! Tiny synthetic VoxCPM model files for the tests: every key the released files carry, and the tensors those
//! keys give, at sizes small enough to write and run in a blink.
#![allow(dead_code)]

use std::path::PathBuf;

use ggtts_voxcpm::layout::{
    self, decoder_tensors, encoder_tensors, generator_tensors, Refusal, Version, KEY_ARCHITECTURE,
};

#[derive(Clone)]
pub enum Val {
    U32(u32),
    F32(f32),
    Str(String),
    U32s(Vec<u32>),
    F32s(Vec<f32>),
    Strs(Vec<String>),
}

/// A synthetic model file: its keys and its tensors, written as GGUF v3 with float tensors of zeros.
#[derive(Clone)]
pub struct Model {
    pub keys: Vec<(String, Val)>,
    pub tensors: Vec<(String, Vec<u64>, u32)>,
}

impl Model {
    pub fn set(&mut self, key: &str, v: Val) {
        match self.keys.iter_mut().find(|(k, _)| k == key) {
            Some(slot) => slot.1 = v,
            None => self.keys.push((key.to_string(), v)),
        }
    }

    pub fn drop_key(&mut self, key: &str) {
        self.keys.retain(|(k, _)| k != key);
    }

    pub fn bytes(&self) -> Vec<u8> {
        self.bytes_with(&|_, n| vec![0.0; n])
    }

    /// The file, with each tensor's values from `fill` (its name and its element count).
    pub fn bytes_with(&self, fill: &dyn Fn(&str, usize) -> Vec<f32>) -> Vec<u8> {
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
                Val::F32s(xs) => {
                    out.extend_from_slice(&9u32.to_le_bytes());
                    out.extend_from_slice(&6u32.to_le_bytes());
                    out.extend_from_slice(&(xs.len() as u64).to_le_bytes());
                    for x in xs {
                        out.extend_from_slice(&x.to_le_bytes());
                    }
                }
                Val::Strs(xs) => {
                    out.extend_from_slice(&9u32.to_le_bytes());
                    out.extend_from_slice(&8u32.to_le_bytes());
                    out.extend_from_slice(&(xs.len() as u64).to_le_bytes());
                    for x in xs {
                        out.extend(string(x));
                    }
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
        let data = out.len();
        for (name, dims, _) in &self.tensors {
            let n = dims.iter().product::<u64>() as usize;
            let values = fill(name, n);
            assert_eq!(values.len(), n, "{name}");
            out.extend(values.iter().flat_map(|v| v.to_le_bytes()));
            out.resize(data + (out.len() - data).div_ceil(32) * 32, 0);
        }
        assert_eq!(out.len(), data + offset as usize);
        out
    }

    pub fn write(&self, name: &str) -> PathBuf {
        self.write_bytes(name, &self.bytes())
    }

    pub fn write_bytes(&self, name: &str, bytes: &[u8]) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("ggtts-voxcpm-tests-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(name);
        std::fs::write(&path, bytes).unwrap();
        path
    }

    pub fn inspect(&self, name: &str) -> Result<layout::Layout, Refusal> {
        layout::inspect(&self.write(name))
    }
}

/// A tiny model of `version`, with every key the released files of that version carry and the tensors its own keys
/// give.
pub fn tiny(version: Version) -> Model {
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
        ("voxcpm_audio_vae_config_latent_dim".into(), Val::U32(3)),
        ("voxcpm_audio_vae_config_decoder_dim".into(), Val::U32(8)),
        ("voxcpm_audio_vae_config_encoder_dim".into(), Val::U32(2)),
        ("voxcpm_audio_vae_config_encoder_rates".into(), Val::U32s(vec![4, 5])),
    ];
    // One rotary factor for each pair of a head's channels: heads are 2 wide in the first architecture's tiny
    // model (hidden 8 over 4 heads, and 4 over 2), and 3 is not even, so the VoxCPM2 one states 4.
    keys.push((
        "voxcpm_lm_config_rope_scaling_short_factor".into(),
        Val::F32s(if two { vec![1.0, 1.25] } else { vec![1.5] }),
    ));
    if two {
        keys.extend([
            ("voxcpm_lm_config_kv_channels".into(), Val::U32(4)),
            ("voxcpm_encoder_config_kv_channels".into(), Val::U32(4)),
            ("voxcpm_dit_config_kv_channels".into(), Val::U32(4)),
            ("voxcpm_residual_lm_no_rope".into(), Val::U32(1)),
            ("voxcpm_audio_vae_config_out_sample_rate".into(), Val::U32(48000)),
            (
                "voxcpm_audio_vae_config_sr_bin_boundaries".into(),
                Val::U32s(vec![20000, 30000, 40000]),
            ),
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
    // The encoder ahead of the decoder, so the file ends in the decoder's last tensor.
    model
        .tensors
        .extend(encoder_tensors(&config).into_iter().map(|(n, d, _)| (n, d, 0)));
    model
        .tensors
        .extend(decoder_tensors(&config).into_iter().map(|(n, d, _)| (n, d, 0)));
    model
}

/// The config a tiny model's keys give, worked out here without the reader, so the reader's answer has something
/// independent to equal.
pub fn probe_config(model: &Model) -> layout::Config {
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
        rope_factors: if two { vec![1.0, 1.25] } else { vec![1.5] },
        rope_scale: 1.0,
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
        vae_latent_dim: 3,
        decoder_dim: 8,
        sr_boundaries: if two { vec![20000, 30000, 40000] } else { vec![] },
        encoder_dim: Some(2),
        encoder_rates: vec![4, 5],
    }
}

/// A tensor's values for a model that computes something: norm weights are 1, and everything else is a small
/// scatter that depends only on the tensor's name, so a test can work the same values out again.
pub fn scatter(name: &str, n: usize) -> Vec<f32> {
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
}

/// The vocabulary of a [`speaking`] model: the unknown token, the word start, the Latin letters, a few Chinese
/// characters, and fillers up to the ids the engine appends to a request.
pub const SPEAKING_VOCAB: usize = 112;

/// A tiny model the engine can render with: [`tiny`], with a tokenizer in the file and a vocabulary that holds the
/// token that starts the audio. Its tensors are [`scatter`]ed.
pub fn speaking(version: Version) -> PathBuf {
    static FILES: std::sync::OnceLock<[PathBuf; 2]> = std::sync::OnceLock::new();
    let files = FILES.get_or_init(|| [speaking_of(Version::One, 64, None), speaking_of(Version::Two, 64, None)]);
    files[(version == Version::Two) as usize].clone()
}

/// [`speaking`], with room for 1024 positions: enough to hold a second of a voice's clip beside the text.
#[allow(dead_code)]
pub fn roomy(version: Version) -> PathBuf {
    static FILES: std::sync::OnceLock<[PathBuf; 2]> = std::sync::OnceLock::new();
    let files = FILES.get_or_init(|| {
        [
            speaking_of(Version::One, 1024, None),
            speaking_of(Version::Two, 1024, None),
        ]
    });
    files[(version == Version::Two) as usize].clone()
}

/// [`roomy`] with other weights in its audio decoder and every other tensor the same: what a second file for the
/// decoder holds. The generator's draw is the same from either, and the audio is not.
#[allow(dead_code)]
pub fn roomy_with_another_decoder(version: Version) -> PathBuf {
    static FILES: std::sync::OnceLock<[PathBuf; 2]> = std::sync::OnceLock::new();
    let files = FILES.get_or_init(|| {
        [
            speaking_of(Version::One, 1024, Some("other")),
            speaking_of(Version::Two, 1024, Some("other")),
        ]
    });
    files[(version == Version::Two) as usize].clone()
}

/// The decoder of [`roomy_with_another_decoder`] in a file of its own: that file's keys and its decoder tensors,
/// and no other tensor. What `scripts/voxcpm_decoder_file.py` writes from a released file.
#[allow(dead_code)]
pub fn another_decoder_alone(version: Version) -> PathBuf {
    let whole = roomy_with_another_decoder(version);
    let mut model = tiny(version);
    model.set("voxcpm_lm_config_max_position_embeddings", Val::U32(1024));
    model.set("voxcpm_max_length", Val::U32(1024));
    model.set("voxcpm_lm_config_vocab_size", Val::U32(SPEAKING_VOCAB as u32));
    let config = layout::inspect(&whole).unwrap().config;
    model.tensors = decoder_tensors(&config)
        .into_iter()
        .map(|(n, d, _)| (n, d, 0))
        .collect();
    let fill = |name: &str, n: usize| scatter(&format!("other:{name}"), n);
    model.write_bytes(
        &format!("decoder-alone-{}.gguf", version.name()),
        &model.bytes_with(&fill),
    )
}

/// `decoder` names another set of decoder weights: the decoder's tensors are scattered under that name.
fn speaking_of(version: Version, room: u32, decoder: Option<&str>) -> PathBuf {
    {
        let mut model = tiny(version);
        model.set("voxcpm_lm_config_max_position_embeddings", Val::U32(room));
        model.set("voxcpm_max_length", Val::U32(room));
        let mut tokens: Vec<String> = vec!["<unk>".into(), "\u{2581}".into()];
        tokens.extend(('a'..='z').map(String::from));
        tokens.extend("唔該借我想喺前面個站落車你好".chars().map(String::from));
        tokens.extend((tokens.len()..SPEAKING_VOCAB).map(|i| format!("<filler{i}>")));
        model.set("voxcpm_lm_config_vocab_size", Val::U32(SPEAKING_VOCAB as u32));
        model.set("tokenizer.ggml.tokens", Val::Strs(tokens));
        model.set("tokenizer.ggml.merges", Val::Strs(vec![]));
        model.set("tokenizer.ggml.unknown_token_id", Val::U32(0));
        let mut config = probe_config(&model);
        config.vocab = SPEAKING_VOCAB as u64;
        model.tensors = generator_tensors(&config).into_iter().map(|(n, d)| (n, d, 0)).collect();
        model
            .tensors
            .extend(decoder_tensors(&config).into_iter().map(|(n, d, _)| (n, d, 0)));
        model
            .tensors
            .extend(encoder_tensors(&config).into_iter().map(|(n, d, _)| (n, d, 0)));
        let fill = |name: &str, n: usize| match decoder {
            Some(salt) if name.starts_with(layout::DECODER_PREFIX) => scatter(&format!("{salt}:{name}"), n),
            _ => scatter(name, n),
        };
        model.write_bytes(
            &format!(
                "speaking-{}-{room}{}.gguf",
                version.name(),
                decoder.map(|d| format!("-{d}")).unwrap_or_default()
            ),
            &model.bytes_with(&fill),
        )
    }
}
