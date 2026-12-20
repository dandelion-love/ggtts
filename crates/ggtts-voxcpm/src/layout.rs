//! A VoxCPM model file's layout: its version, its sizes, and its generator tensors.
//!
//! [`inspect`] reads a GGUF header (never the tensor data) and returns a [`Layout`], or a [`Refusal`] naming what is
//! wrong with the file. The sizes come from the file's own metadata, so one reader covers VoxCPM 1.5 and VoxCPM2.
//!
//! The layout is the one written by the VoxCPM.cpp converter and published as `bluryar/VoxCPM-GGUF`; `DESIGN.md`
//! records the revision and licence. GGUF stores a tensor's dimensions fastest-varying first, so a linear layer's
//! weight is `(inputs, outputs)` here.

use std::collections::BTreeMap;
use std::fmt;
use std::path::Path;

use ggtts_core::gguf_meta::{self, Header, Kv};

/// The key that names the model's architecture version.
pub const KEY_ARCHITECTURE: &str = "voxcpm_architecture";

const TYPE_U32: u32 = 4;
const TYPE_I32: u32 = 5;
const TYPE_F32: u32 = 6;
const TYPE_BOOL: u32 = 7;
const TYPE_ARRAY: u32 = 9;

/// The ggml tensor types a file may store a tensor in: the float types and the block-quantized types ggml reads.
const TENSOR_TYPES: &[u32] = &[0, 1, 2, 3, 6, 7, 8, 10, 11, 12, 13, 14, 15, 30];

/// The float types: 32-bit and 16-bit.
const FLOAT_TYPES: &[u32] = &[0, 1];

/// A VoxCPM architecture version.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Version {
    /// The first architecture (`voxcpm`), which VoxCPM 1.5 uses.
    One,
    /// VoxCPM2 (`voxcpm2`): per-head channel width set apart from the hidden size, a fusion layer between the two
    /// language models, and a decoder that outputs a higher sample rate than it reads.
    Two,
}

impl Version {
    /// Every version the engine knows, with the value [`KEY_ARCHITECTURE`] holds for it.
    pub const KNOWN: &'static [(&'static str, Version)] = &[("voxcpm", Version::One), ("voxcpm2", Version::Two)];

    /// The version a file declares, when the engine knows it.
    pub fn of(declared: &str) -> Option<Version> {
        Self::KNOWN.iter().find(|(name, _)| *name == declared).map(|(_, v)| *v)
    }

    /// The value [`KEY_ARCHITECTURE`] holds for this version.
    pub fn name(self) -> &'static str {
        Self::KNOWN
            .iter()
            .find(|(_, v)| *v == self)
            .map(|(name, _)| *name)
            .unwrap_or("voxcpm")
    }
}

/// Why a file is not loaded.
#[derive(Debug, Clone, PartialEq)]
pub enum Refusal {
    /// The file could not be read as GGUF.
    Unreadable { why: String },
    /// The file is GGUF but not a VoxCPM model.
    OtherArchitecture {
        general_architecture: Option<String>,
        name: Option<String>,
    },
    /// The file is a VoxCPM model of a version the engine does not know.
    UnknownVersion { declared: String },
    /// A metadata key the engine needs is absent.
    MissingKey { key: String },
    /// A metadata key holds a value the engine cannot use.
    BadKey { key: String, why: String },
    /// A tensor the generator needs is absent.
    MissingTensor { name: String },
    /// A tensor does not have the shape the file's metadata gives.
    WrongShape {
        name: String,
        expected: Vec<u64>,
        found: Vec<u64>,
    },
    /// A tensor is stored in a type the engine does not read.
    UnknownTensorType { name: String, ggml_type: u32 },
    /// The file ends before the data its tensor directory points at.
    Truncated { name: String, needs: u64, file_len: u64 },
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Refusal::Unreadable { why } => write!(f, "not a readable GGUF file: {why}"),
            Refusal::OtherArchitecture {
                general_architecture,
                name,
            } => {
                write!(f, "not a VoxCPM model: the file has no {KEY_ARCHITECTURE} key")?;
                match (general_architecture, name) {
                    (Some(a), Some(n)) => write!(f, " (it is {n:?}, architecture {a:?})"),
                    (Some(a), None) => write!(f, " (its architecture is {a:?})"),
                    (None, Some(n)) => write!(f, " (it is {n:?})"),
                    (None, None) => Ok(()),
                }
            }
            Refusal::UnknownVersion { declared } => {
                let known: Vec<&str> = Version::KNOWN.iter().map(|(n, _)| *n).collect();
                write!(
                    f,
                    "the file declares VoxCPM architecture {declared:?}, which this engine does not know; it reads {}",
                    known.join(" and ")
                )
            }
            Refusal::MissingKey { key } => write!(f, "the file lacks the metadata key {key}"),
            Refusal::BadKey { key, why } => write!(f, "the metadata key {key} cannot be used: {why}"),
            Refusal::MissingTensor { name } => write!(f, "the file lacks the tensor {name}"),
            Refusal::WrongShape { name, expected, found } => write!(
                f,
                "the tensor {name} has shape {found:?}, but the file's metadata gives {expected:?}"
            ),
            Refusal::UnknownTensorType { name, ggml_type } => {
                write!(
                    f,
                    "the tensor {name} is stored as ggml type {ggml_type}, which this engine does not read"
                )
            }
            Refusal::Truncated { name, needs, file_len } => write!(
                f,
                "the file is cut short: the tensor {name} starts at byte {needs}, and the file has {file_len} bytes"
            ),
        }
    }
}

impl std::error::Error for Refusal {}

/// The sizes of one transformer stack.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Stack {
    pub hidden: u64,
    pub layers: u64,
    pub heads: u64,
    pub kv_heads: u64,
    /// The width of one attention head. VoxCPM2 states it (`kv_channels`); the first architecture derives it as
    /// `hidden / heads`.
    pub head_dim: u64,
    pub ffn: u64,
}

impl Stack {
    /// The width of the query projection's output.
    pub fn q_dim(&self) -> u64 {
        self.heads * self.head_dim
    }

    /// The width of the key and value projections' outputs.
    pub fn kv_dim(&self) -> u64 {
        self.kv_heads * self.head_dim
    }
}

/// Every size the generator needs, read from the file.
#[derive(Debug, Clone, PartialEq)]
pub struct Config {
    pub version: Version,
    /// The text-and-speech language model.
    pub base_lm: Stack,
    /// The residual language model: the base model's sizes at its own depth.
    pub residual_lm: Stack,
    /// Whether the residual model runs without rotary position encoding.
    pub residual_lm_no_rope: bool,
    /// The local encoder, which turns a patch of latent frames into one language-model input.
    pub encoder: Stack,
    /// The flow head (a local diffusion transformer), which turns a hidden state into a patch of latent frames.
    pub flow: Stack,
    pub vocab: u64,
    pub max_positions: u64,
    pub norm_eps: f32,
    pub rope_theta: f32,
    /// The per-frequency divisors of the rotary positions (MiniCPM's "long RoPE"), one for each pair of a head's
    /// channels. Every stack shares them.
    pub rope_factors: Vec<f32>,
    /// What the rotary sines and cosines are multiplied by: 1 unless the model extends its original context.
    pub rope_scale: f32,
    /// The channels of one latent frame.
    pub feat_dim: u64,
    /// The latent frames in one patch, which is one language-model step.
    pub patch_size: u64,
    /// The width of the scalar-quantized bottleneck between the two language models.
    pub fsq_dim: u64,
    /// The levels the bottleneck rounds to.
    pub fsq_scale: u64,
    /// The model's own guidance scale.
    pub guidance: f32,
    /// The smallest noise level of the flow.
    pub sigma_min: f32,
    /// The most language-model positions one request may take.
    pub max_length: u64,
    /// The sample rate the VAE reads (a reference clip's rate).
    pub sample_rate: u64,
    /// The sample rate the VAE writes.
    pub out_sample_rate: u64,
    /// The VAE decoder's upsampling rates; their product is the samples in one latent frame.
    pub decoder_rates: Vec<u64>,
    /// The channels of a latent frame as the VAE reads it.
    pub vae_latent_dim: u64,
    /// The VAE decoder's width before its first upsampling; each upsampling halves it.
    pub decoder_dim: u64,
    /// The sample-rate boundaries the VAE decoder is conditioned on; empty for a decoder with one output rate.
    pub sr_boundaries: Vec<u64>,
    /// The VAE encoder's width after its first convolution; each downsampling doubles it. `None` for a file that
    /// states no encoder, which speaks and cannot read a clip.
    pub encoder_dim: Option<u64>,
    /// The VAE encoder's downsampling rates; their product is the samples it reads for one latent frame. Empty
    /// with no encoder.
    pub encoder_rates: Vec<u64>,
}

impl Config {
    /// Audio samples in one latent frame, at the output rate.
    pub fn samples_per_frame(&self) -> u64 {
        self.decoder_rates.iter().product()
    }

    /// Audio samples the encoder reads for one latent frame, at the rate it reads ([`Self::sample_rate`]); `None`
    /// for a file with no encoder.
    pub fn samples_per_frame_in(&self) -> Option<u64> {
        self.encoder_dim.map(|_| self.encoder_rates.iter().product())
    }

    /// Which of the decoder's sample-rate buckets the output rate falls in: the boundaries below it.
    pub fn sr_bucket(&self) -> usize {
        self.sr_boundaries.iter().filter(|b| **b < self.out_sample_rate).count()
    }

    /// Seconds of audio in one patch, which is one language-model step.
    pub fn seconds_per_patch(&self) -> f64 {
        (self.patch_size * self.samples_per_frame()) as f64 / self.out_sample_rate as f64
    }
}

/// One entry of a file's tensor directory.
#[derive(Debug, Clone, PartialEq)]
pub struct TensorInfo {
    pub name: String,
    /// Dimensions, fastest-varying first.
    pub dims: Vec<u64>,
    pub ggml_type: u32,
    /// Offset into the data section.
    pub offset: u64,
}

/// A checked VoxCPM model file.
#[derive(Debug, Clone)]
pub struct Layout {
    pub config: Config,
    /// The model's name, as the file states it.
    pub name: Option<String>,
    /// Every tensor of the file, by name.
    pub tensors: BTreeMap<String, TensorInfo>,
    /// The byte where the data section starts.
    pub data_start: u64,
}

impl Layout {
    /// How many of the file's tensors belong to the generator half (everything but the VAE).
    pub fn generator_tensors(&self) -> usize {
        self.tensors.keys().filter(|n| !n.starts_with(VAE_PREFIX)).count()
    }

    /// The VAE's tensors, which the decoder half reads.
    pub fn vae_tensors(&self) -> usize {
        self.tensors.keys().filter(|n| n.starts_with(VAE_PREFIX)).count()
    }
}

/// The prefix of the VAE's tensors.
pub const VAE_PREFIX: &str = "audio_vae.";

struct Keys<'a>(&'a Header);

impl Keys<'_> {
    fn kv(&self, key: &str) -> Option<&Kv> {
        self.0.kv.iter().find(|k| k.key == key)
    }

    fn need(&self, key: &str) -> Result<&Kv, Refusal> {
        self.kv(key).ok_or_else(|| Refusal::MissingKey { key: key.to_string() })
    }

    fn int_of(kv: &Kv) -> Result<u64, Refusal> {
        let bad = |why: &str| Refusal::BadKey {
            key: kv.key.clone(),
            why: why.to_string(),
        };
        match (kv.ty, kv.raw.len()) {
            (TYPE_U32, 4) => Ok(u32::from_le_bytes(kv.raw[..4].try_into().unwrap()) as u64),
            (TYPE_I32, 4) => {
                let v = i32::from_le_bytes(kv.raw[..4].try_into().unwrap());
                u64::try_from(v).map_err(|_| bad("it is negative"))
            }
            (TYPE_BOOL, 1) => Ok(kv.raw[0] as u64),
            _ => Err(bad("it is not an integer")),
        }
    }

    /// A positive integer.
    fn size(&self, key: &str) -> Result<u64, Refusal> {
        let v = Self::int_of(self.need(key)?)?;
        match v {
            0 => Err(Refusal::BadKey {
                key: key.to_string(),
                why: "it is zero".into(),
            }),
            // A size past this is a damaged file, and would overflow the shape arithmetic.
            v if v > 1 << 24 => Err(Refusal::BadKey {
                key: key.to_string(),
                why: format!("{v} is too large"),
            }),
            v => Ok(v),
        }
    }

    fn size_or(&self, key: &str, default: u64) -> Result<u64, Refusal> {
        match self.kv(key) {
            Some(_) => self.size(key),
            None => Ok(default),
        }
    }

    fn flag_or(&self, key: &str, default: bool) -> Result<bool, Refusal> {
        match self.kv(key) {
            Some(kv) => Ok(Self::int_of(kv)? != 0),
            None => Ok(default),
        }
    }

    /// A finite number: a float, or an integer.
    fn number(&self, key: &str) -> Result<f32, Refusal> {
        let kv = self.need(key)?;
        let v = match (kv.ty, kv.raw.len()) {
            (TYPE_F32, 4) => f32::from_le_bytes(kv.raw[..4].try_into().unwrap()),
            _ => Self::int_of(kv)? as f32,
        };
        match v.is_finite() {
            true => Ok(v),
            false => Err(Refusal::BadKey {
                key: key.to_string(),
                why: "it is not a finite number".into(),
            }),
        }
    }

    fn str(&self, key: &str) -> Option<&str> {
        self.kv(key).and_then(Kv::as_str)
    }

    /// An array of finite, positive numbers.
    fn floats(&self, key: &str) -> Result<Vec<f32>, Refusal> {
        let kv = self.need(key)?;
        let bad = |why: &str| Refusal::BadKey {
            key: key.to_string(),
            why: why.to_string(),
        };
        if kv.ty != TYPE_ARRAY || kv.raw.len() < 12 {
            return Err(bad("it is not an array"));
        }
        if u32::from_le_bytes(kv.raw[..4].try_into().unwrap()) != TYPE_F32 {
            return Err(bad("it is not an array of floats"));
        }
        let n = u64::from_le_bytes(kv.raw[4..12].try_into().unwrap());
        let body = &kv.raw[12..];
        if n == 0 || n > 4096 || body.len() as u64 != n * 4 {
            return Err(bad("it does not hold between 1 and 4096 floats"));
        }
        body.chunks_exact(4)
            .map(|c| match f32::from_le_bytes(c.try_into().unwrap()) {
                v if v.is_finite() && v > 0.0 => Ok(v),
                _ => Err(bad("it holds a value that is not a positive number")),
            })
            .collect()
    }

    /// An array of positive integers.
    fn sizes(&self, key: &str) -> Result<Vec<u64>, Refusal> {
        let kv = self.need(key)?;
        let bad = |why: &str| Refusal::BadKey {
            key: key.to_string(),
            why: why.to_string(),
        };
        if kv.ty != TYPE_ARRAY || kv.raw.len() < 12 {
            return Err(bad("it is not an array"));
        }
        let elem = u32::from_le_bytes(kv.raw[..4].try_into().unwrap());
        let n = u64::from_le_bytes(kv.raw[4..12].try_into().unwrap());
        if elem != TYPE_U32 && elem != TYPE_I32 {
            return Err(bad("it is not an array of integers"));
        }
        let body = &kv.raw[12..];
        if n == 0 || n > 64 || body.len() as u64 != n * 4 {
            return Err(bad("it does not hold between 1 and 64 integers"));
        }
        body.chunks_exact(4)
            .map(|c| match i64::from(i32::from_le_bytes(c.try_into().unwrap())) {
                v if v > 0 => Ok(v as u64),
                _ => Err(bad("it holds a value that is not positive")),
            })
            .collect()
    }
}

fn stack(keys: &Keys, section: &str, layers_key: Option<&str>, kv_heads: Option<u64>) -> Result<Stack, Refusal> {
    let k = |field: &str| format!("voxcpm_{section}_{field}");
    let (hidden_field, ffn_field, heads_field) = match section {
        "lm_config" => ("hidden_size", "intermediate_size", "num_attention_heads"),
        _ => ("hidden_dim", "ffn_dim", "num_heads"),
    };
    let hidden = keys.size(&k(hidden_field))?;
    let heads = keys.size(&k(heads_field))?;
    let layers = match (layers_key, section) {
        (Some(key), _) => keys.size(key)?,
        (None, "lm_config") => keys.size(&k("num_hidden_layers"))?,
        (None, _) => keys.size(&k("num_layers"))?,
    };
    let kv_heads = match kv_heads {
        Some(n) => n,
        None => keys.size(&k("num_key_value_heads"))?,
    };
    let channels_key = k("kv_channels");
    let head_dim = match keys.kv(&channels_key) {
        Some(_) => keys.size(&channels_key)?,
        None if hidden % heads == 0 => hidden / heads,
        None => {
            return Err(Refusal::BadKey {
                key: k(heads_field),
                why: format!("{heads} heads do not divide the hidden size {hidden}"),
            })
        }
    };
    if kv_heads > heads || heads % kv_heads != 0 {
        return Err(Refusal::BadKey {
            key: "voxcpm_lm_config_num_key_value_heads".into(),
            why: format!("{kv_heads} key-value heads do not divide {heads} heads"),
        });
    }
    Ok(Stack {
        hidden,
        layers,
        heads,
        kv_heads,
        head_dim,
        ffn: keys.size(&k(ffn_field))?,
    })
}

fn config(keys: &Keys, version: Version) -> Result<Config, Refusal> {
    let base_lm = stack(keys, "lm_config", None, None)?;
    let residual_lm = stack(keys, "lm_config", Some("voxcpm_residual_lm_num_layers"), None)?;
    let encoder = stack(keys, "encoder_config", None, Some(base_lm.kv_heads))?;
    let flow = stack(keys, "dit_config", None, Some(base_lm.kv_heads))?;
    let sample_rate = keys.size("voxcpm_audio_vae_config_sample_rate")?;
    if keys.flag_or("voxcpm_lm_config_use_mup", false)? {
        return Err(Refusal::BadKey {
            key: "voxcpm_lm_config_use_mup".into(),
            why: "the engine does not read a model that scales its embeddings and residuals (use_mup)".into(),
        });
    }
    // The reference builds its rotary table for the model's whole context: the long factors when that is past the
    // original context, the short ones otherwise.
    let max_positions = keys.size("voxcpm_lm_config_max_position_embeddings")?;
    let original = keys.size_or(
        "voxcpm_lm_config_rope_scaling_original_max_position_embeddings",
        max_positions,
    )?;
    let factors_key = match max_positions > original {
        true => "voxcpm_lm_config_rope_scaling_long_factor",
        false => "voxcpm_lm_config_rope_scaling_short_factor",
    };
    let rope_factors = keys.floats(factors_key)?;
    for (what, stack) in [
        ("language model", &base_lm),
        ("local encoder", &encoder),
        ("flow head", &flow),
    ] {
        if rope_factors.len() as u64 * 2 != stack.head_dim {
            return Err(Refusal::BadKey {
                key: factors_key.into(),
                why: format!(
                    "it holds {} factors, and the {what}'s heads are {} wide (two channels a factor)",
                    rope_factors.len(),
                    stack.head_dim
                ),
            });
        }
    }
    let rope_scale = match original {
        0 | 1 => 1.0,
        o => (1.0 + (max_positions as f64 / o as f64).ln() / (o as f64).ln()).sqrt() as f32,
    };
    Ok(Config {
        version,
        base_lm,
        residual_lm,
        residual_lm_no_rope: keys.flag_or("voxcpm_residual_lm_no_rope", false)?,
        encoder,
        flow,
        vocab: keys.size("voxcpm_lm_config_vocab_size")?,
        max_positions,
        norm_eps: keys.number("voxcpm_lm_config_rms_norm_eps")?,
        rope_theta: keys.number("voxcpm_lm_config_rope_theta")?,
        rope_factors,
        rope_scale,
        feat_dim: keys.size("voxcpm_feat_dim")?,
        patch_size: keys.size("voxcpm_patch_size")?,
        fsq_dim: keys.size("voxcpm_scalar_quantization_latent_dim")?,
        fsq_scale: keys.size("voxcpm_scalar_quantization_scale")?,
        guidance: keys.number("voxcpm_dit_config_cfm_config_inference_cfg_rate")?,
        sigma_min: keys.number("voxcpm_dit_config_cfm_config_sigma_min")?,
        max_length: keys.size("voxcpm_max_length")?,
        sample_rate,
        out_sample_rate: keys.size_or("voxcpm_audio_vae_config_out_sample_rate", sample_rate)?,
        decoder_rates: keys.sizes("voxcpm_audio_vae_config_decoder_rates")?,
        vae_latent_dim: keys.size("voxcpm_audio_vae_config_latent_dim")?,
        decoder_dim: keys.size("voxcpm_audio_vae_config_decoder_dim")?,
        sr_boundaries: match keys.kv("voxcpm_audio_vae_config_sr_bin_boundaries") {
            Some(_) => keys.sizes("voxcpm_audio_vae_config_sr_bin_boundaries")?,
            None => Vec::new(),
        },
        encoder_dim: match keys.kv("voxcpm_audio_vae_config_encoder_dim") {
            Some(_) => Some(keys.size("voxcpm_audio_vae_config_encoder_dim")?),
            None => None,
        },
        encoder_rates: match keys.kv("voxcpm_audio_vae_config_encoder_dim") {
            Some(_) => keys.sizes("voxcpm_audio_vae_config_encoder_rates")?,
            None => Vec::new(),
        },
    })
}

fn directory(header: &Header) -> Result<Vec<TensorInfo>, Refusal> {
    let bad = |why: &str| Refusal::Unreadable {
        why: format!("its tensor directory {why}"),
    };
    let b = &header.tensor_infos;
    let mut at = 0usize;
    let mut take = |n: usize| -> Result<&[u8], Refusal> {
        let end = at
            .checked_add(n)
            .filter(|e| *e <= b.len())
            .ok_or_else(|| bad("ends early"))?;
        let s = &b[at..end];
        at = end;
        Ok(s)
    };
    let mut out = Vec::new();
    for _ in 0..header.n_tensors {
        let n = u64::from_le_bytes(take(8)?.try_into().unwrap());
        let n = usize::try_from(n)
            .ok()
            .filter(|n| *n <= 1 << 16)
            .ok_or_else(|| bad("holds a name that is too long"))?;
        let name = String::from_utf8(take(n)?.to_vec()).map_err(|_| bad("holds a name that is not UTF-8"))?;
        let n_dims = u32::from_le_bytes(take(4)?.try_into().unwrap());
        if n_dims > 8 {
            return Err(bad("holds a tensor of more than 8 dimensions"));
        }
        let mut dims = Vec::with_capacity(n_dims as usize);
        for _ in 0..n_dims {
            dims.push(u64::from_le_bytes(take(8)?.try_into().unwrap()));
        }
        let ggml_type = u32::from_le_bytes(take(4)?.try_into().unwrap());
        let offset = u64::from_le_bytes(take(8)?.try_into().unwrap());
        out.push(TensorInfo {
            name,
            dims,
            ggml_type,
            offset,
        });
    }
    Ok(out)
}

fn stack_tensors(prefix: &str, s: &Stack, out: &mut Vec<(String, Vec<u64>)>) {
    for i in 0..s.layers {
        let mut t = |name: &str, dims: Vec<u64>| out.push((format!("{prefix}blk.{i}.{name}.weight"), dims));
        t("attn_norm", vec![s.hidden]);
        t("attn_q", vec![s.hidden, s.q_dim()]);
        t("attn_k", vec![s.hidden, s.kv_dim()]);
        t("attn_v", vec![s.hidden, s.kv_dim()]);
        t("attn_output", vec![s.q_dim(), s.hidden]);
        t("ffn_norm", vec![s.hidden]);
        t("ffn_gate", vec![s.hidden, s.ffn]);
        t("ffn_up", vec![s.hidden, s.ffn]);
        t("ffn_down", vec![s.ffn, s.hidden]);
    }
    out.push((format!("{prefix}output_norm.weight"), vec![s.hidden]));
}

fn linear(name: &str, inputs: u64, outputs: u64, out: &mut Vec<(String, Vec<u64>)>) {
    out.push((format!("{name}.weight"), vec![inputs, outputs]));
    out.push((format!("{name}.bias"), vec![outputs]));
}

/// Every tensor the generator half reads, with the shape `config` gives it, in a fixed order.
pub fn generator_tensors(config: &Config) -> Vec<(String, Vec<u64>)> {
    let (lm, enc, flow) = (&config.base_lm, &config.encoder, &config.flow);
    let mut out = vec![("token_embd.weight".to_string(), vec![lm.hidden, config.vocab])];
    stack_tensors("", lm, &mut out);
    stack_tensors("residual_lm.", &config.residual_lm, &mut out);
    stack_tensors("locenc.", enc, &mut out);
    linear("locenc.in_proj", config.feat_dim, enc.hidden, &mut out);
    out.push(("locenc.special_token".to_string(), vec![enc.hidden]));
    stack_tensors("locdit.", flow, &mut out);
    linear("locdit.in_proj", config.feat_dim, flow.hidden, &mut out);
    linear("locdit.cond_proj", config.feat_dim, flow.hidden, &mut out);
    linear("locdit.out_proj", flow.hidden, config.feat_dim, &mut out);
    for mlp in ["time_mlp", "delta_time_mlp"] {
        linear(&format!("locdit.{mlp}.linear_1"), flow.hidden, flow.hidden, &mut out);
        linear(&format!("locdit.{mlp}.linear_2"), flow.hidden, flow.hidden, &mut out);
    }
    linear("proj.enc_to_lm", enc.hidden, lm.hidden, &mut out);
    linear("proj.lm_to_dit", lm.hidden, flow.hidden, &mut out);
    linear("proj.res_to_dit", lm.hidden, flow.hidden, &mut out);
    if config.version == Version::Two {
        linear("proj.fusion_concat", 2 * lm.hidden, lm.hidden, &mut out);
    }
    linear("fsq.in_proj", lm.hidden, config.fsq_dim, &mut out);
    linear("fsq.out_proj", config.fsq_dim, lm.hidden, &mut out);
    linear("stop.stop_proj", lm.hidden, lm.hidden, &mut out);
    out.push(("stop.stop_head.weight".to_string(), vec![lm.hidden, 2]));
    out
}

/// The prefix of the VAE decoder's tensors.
pub const DECODER_PREFIX: &str = "audio_vae.decoder.";

/// The dilations of the three residual units after each upsampling.
pub const DILATIONS: [u64; 3] = [1, 3, 9];

/// The taps of the decoder's wide convolutions.
pub const KERNEL: u64 = 7;

/// How the decoder reads one of its tensors.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DecoderUse {
    /// Read into 32-bit floats when loaded: 32-bit or 16-bit floats in the file.
    Floats,
    /// A matrix the decoder multiplies by, kept at the type the file stores it in.
    Matrix,
}

/// Every tensor the decoder half reads, with the shape `config` gives it and how it is read, in a fixed order.
///
/// The decoder is a stack of causal convolutions: a depthwise convolution and a widening over the latent frame,
/// then for each rate an upsampling (a transposed convolution of twice the rate) followed by three residual units,
/// then a convolution down to one channel.
pub fn decoder_tensors(config: &Config) -> Vec<(String, Vec<u64>, DecoderUse)> {
    use DecoderUse::{Floats, Matrix};
    let p = DECODER_PREFIX;
    let (latent, dim) = (config.vae_latent_dim, config.decoder_dim);
    let buckets = config.sr_boundaries.len() as u64 + 1;
    let mut out = vec![
        (format!("{p}model.0.weight"), vec![KERNEL, 1, latent], Floats),
        (format!("{p}model.0.bias"), vec![latent], Floats),
        (format!("{p}model.1.weight"), vec![1, latent, dim], Matrix),
        (format!("{p}model.1.bias"), vec![dim], Floats),
    ];
    let mut width = dim;
    for (i, rate) in config.decoder_rates.iter().enumerate() {
        let (wide, narrow) = (width, width / 2);
        let m = format!("{p}model.{}.block", i + 2);
        if !config.sr_boundaries.is_empty() {
            let c = format!("{p}sr_cond_model.{}", i + 2);
            out.push((format!("{c}.scale_embed.weight"), vec![wide, buckets], Floats));
            out.push((format!("{c}.bias_embed.weight"), vec![wide, buckets], Floats));
        }
        out.push((format!("{m}.0.alpha"), vec![1, wide], Floats));
        out.push((format!("{m}.1.weight"), vec![2 * rate, narrow, wide], Floats));
        out.push((format!("{m}.1.bias"), vec![narrow], Floats));
        for unit in 0..DILATIONS.len() {
            let u = format!("{m}.{}.block", unit + 2);
            out.push((format!("{u}.0.alpha"), vec![1, narrow], Floats));
            out.push((format!("{u}.1.weight"), vec![KERNEL, 1, narrow], Floats));
            out.push((format!("{u}.1.bias"), vec![narrow], Floats));
            out.push((format!("{u}.2.alpha"), vec![1, narrow], Floats));
            out.push((format!("{u}.3.weight"), vec![narrow, narrow], Matrix));
            out.push((format!("{u}.3.bias"), vec![narrow], Floats));
        }
        width = narrow;
    }
    let n = config.decoder_rates.len();
    out.push((format!("{p}model.{}.alpha", n + 2), vec![1, width], Floats));
    out.push((format!("{p}model.{}.weight", n + 3), vec![KERNEL, width, 1], Floats));
    out.push((format!("{p}model.{}.bias", n + 3), vec![1], Floats));
    out
}

pub const ENCODER_PREFIX: &str = "audio_vae.encoder.";

/// The taps of the convolution that gives a latent frame its values.
pub const MU_KERNEL: u64 = 3;

/// How the encoder reads one of its tensors.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EncoderUse {
    /// Read into 32-bit floats when loaded.
    Floats,
    /// A convolution's weight, `[taps, inputs, outputs]`: a matrix product over a window of its input, so it is
    /// kept at the type the file stores it in, and may be stored with its taps and inputs as one dimension.
    Window,
}

/// How many columns before its input a downsampling of `stride` reads: the padding the reference gives it, which
/// the first architecture makes one column longer for an odd stride.
pub fn downsampling_reach(version: Version, stride: u64) -> u64 {
    let padding = stride.div_ceil(2);
    match version {
        Version::One => 2 * padding,
        Version::Two => 2 * padding - stride % 2,
    }
}

/// Every tensor the encoder half reads, with the shape `config` gives it and how it is read, in a fixed order.
/// Empty for a file with no encoder.
///
/// The encoder mirrors the decoder: a convolution from the one channel of audio, then for each rate three residual
/// units followed by a downsampling (a convolution whose kernel is twice its stride) that doubles the width, then
/// a convolution to the latent frame's channels.
pub fn encoder_tensors(config: &Config) -> Vec<(String, Vec<u64>, EncoderUse)> {
    use EncoderUse::{Floats, Window};
    let Some(dim) = config.encoder_dim else {
        return Vec::new();
    };
    let p = ENCODER_PREFIX;
    let mut out = vec![
        (format!("{p}block.0.weight"), vec![KERNEL, 1, dim], Floats),
        (format!("{p}block.0.bias"), vec![dim], Floats),
    ];
    let mut width = dim;
    for (i, rate) in config.encoder_rates.iter().enumerate() {
        let m = format!("{p}block.{}.block", i + 1);
        for unit in 0..DILATIONS.len() {
            let u = format!("{m}.{unit}.block");
            out.push((format!("{u}.0.alpha"), vec![1, width], Floats));
            out.push((format!("{u}.1.weight"), vec![KERNEL, 1, width], Floats));
            out.push((format!("{u}.1.bias"), vec![width], Floats));
            out.push((format!("{u}.2.alpha"), vec![1, width], Floats));
            out.push((format!("{u}.3.weight"), vec![1, width, width], Window));
            out.push((format!("{u}.3.bias"), vec![width], Floats));
        }
        let n = DILATIONS.len();
        out.push((format!("{m}.{n}.alpha"), vec![1, width], Floats));
        out.push((
            format!("{m}.{}.weight", n + 1),
            vec![2 * rate, width, 2 * width],
            Window,
        ));
        out.push((format!("{m}.{}.bias", n + 1), vec![2 * width], Floats));
        width *= 2;
    }
    out.push((
        format!("{p}fc_mu.weight"),
        vec![MU_KERNEL, width, config.vae_latent_dim],
        Window,
    ));
    out.push((format!("{p}fc_mu.bias"), vec![config.vae_latent_dim], Floats));
    out
}

/// Check the encoder half of a file whose generator half passed [`check`]: the file states an encoder, and every
/// encoder tensor is there, at the shape the configuration gives and a type the encoder reads.
pub fn check_encoder(layout: &Layout, file_len: Option<u64>) -> Result<(), Refusal> {
    let config = &layout.config;
    if config.encoder_dim.is_none() {
        return Err(Refusal::MissingKey {
            key: "voxcpm_audio_vae_config_encoder_dim".to_string(),
        });
    }
    let squeezed = |dims: &[u64]| -> Vec<u64> {
        let kept: Vec<u64> = dims.iter().copied().filter(|d| *d != 1).collect();
        match kept.is_empty() {
            true => vec![1],
            false => kept,
        }
    };
    for (name, expected, reads) in encoder_tensors(config) {
        let found = layout
            .tensors
            .get(&name)
            .ok_or_else(|| Refusal::MissingTensor { name: name.clone() })?;
        let shaped = squeezed(&found.dims) == squeezed(&expected)
            || (reads == EncoderUse::Window
                && squeezed(&found.dims) == squeezed(&[expected[0] * expected[1], expected[2]]));
        if !shaped {
            return Err(Refusal::WrongShape {
                name,
                expected,
                found: found.dims.clone(),
            });
        }
        let readable = match reads {
            EncoderUse::Floats => FLOAT_TYPES.contains(&found.ggml_type),
            EncoderUse::Window => TENSOR_TYPES.contains(&found.ggml_type),
        };
        if !readable {
            return Err(Refusal::UnknownTensorType {
                name,
                ggml_type: found.ggml_type,
            });
        }
        if let Some(file_len) = file_len {
            let needs = layout.data_start.saturating_add(found.offset);
            if needs >= file_len {
                return Err(Refusal::Truncated { name, needs, file_len });
            }
        }
    }
    Ok(())
}

/// Check the decoder half of a file whose generator half passed [`check`]: every decoder tensor is there, at the
/// shape the configuration gives and a type the decoder reads.
pub fn check_decoder(layout: &Layout, file_len: Option<u64>) -> Result<(), Refusal> {
    let config = &layout.config;
    let bad = |key: &str, why: String| Refusal::BadKey {
        key: key.to_string(),
        why,
    };
    let halvings = config.decoder_rates.len() as u32;
    if config.decoder_dim >> halvings == 0 || config.decoder_dim % (1 << halvings) != 0 {
        return Err(bad(
            "voxcpm_audio_vae_config_decoder_dim",
            format!(
                "{} cannot be halved once for each of the decoder's {halvings} rates",
                config.decoder_dim
            ),
        ));
    }
    // A shape is the same with or without its dimensions of 1: exports differ in which they keep.
    let squeezed = |dims: &[u64]| -> Vec<u64> {
        let kept: Vec<u64> = dims.iter().copied().filter(|d| *d != 1).collect();
        match kept.is_empty() {
            true => vec![1],
            false => kept,
        }
    };
    for (name, expected, reads) in decoder_tensors(config) {
        let found = layout
            .tensors
            .get(&name)
            .ok_or_else(|| Refusal::MissingTensor { name: name.clone() })?;
        if squeezed(&found.dims) != squeezed(&expected) {
            return Err(Refusal::WrongShape {
                name,
                expected,
                found: found.dims.clone(),
            });
        }
        let readable = match reads {
            DecoderUse::Floats => FLOAT_TYPES.contains(&found.ggml_type),
            DecoderUse::Matrix => TENSOR_TYPES.contains(&found.ggml_type),
        };
        if !readable {
            return Err(Refusal::UnknownTensorType {
                name,
                ggml_type: found.ggml_type,
            });
        }
        if let Some(file_len) = file_len {
            let needs = layout.data_start.saturating_add(found.offset);
            if needs >= file_len {
                return Err(Refusal::Truncated { name, needs, file_len });
            }
        }
    }
    Ok(())
}

/// Check a header that has been read: `file_len` is the file's length when it is known.
pub fn check(header: &Header, file_len: Option<u64>) -> Result<Layout, Refusal> {
    let layout = described(header)?;
    check_generator(&layout, file_len)?;
    Ok(layout)
}

/// What a header says the file is: its version, its configuration and its tensor directory. No tensor is checked,
/// so this is also what a file that holds one half alone gives ([`inspect_decoder`]).
fn described(header: &Header) -> Result<Layout, Refusal> {
    let keys = Keys(header);
    let name = keys.str("general.name").map(str::to_string);
    let Some(declared) = keys.str(KEY_ARCHITECTURE) else {
        return Err(Refusal::OtherArchitecture {
            general_architecture: keys.str("general.architecture").map(str::to_string),
            name,
        });
    };
    let version = Version::of(declared).ok_or_else(|| Refusal::UnknownVersion {
        declared: declared.to_string(),
    })?;
    let config = config(&keys, version)?;
    let tensors: BTreeMap<String, TensorInfo> = directory(header)?.into_iter().map(|t| (t.name.clone(), t)).collect();
    Ok(Layout {
        config,
        name,
        tensors,
        data_start: header.data_start(),
    })
}

/// Check the generator half of a file: every tensor the language models and the flow head read is there, at the
/// shape the configuration gives and a type the engine reads.
fn check_generator(layout: &Layout, file_len: Option<u64>) -> Result<(), Refusal> {
    let (tensors, data_start) = (&layout.tensors, layout.data_start);
    for (name, expected) in generator_tensors(&layout.config) {
        let found = tensors
            .get(&name)
            .ok_or_else(|| Refusal::MissingTensor { name: name.clone() })?;
        // Trailing dimensions of 1 are the same shape: one export keeps the local encoder's special token as a
        // vector, another as the four-dimensional parameter it was trained as.
        let mut dims = found.dims.clone();
        while dims.len() > expected.len() && dims.last() == Some(&1) {
            dims.pop();
        }
        if dims != expected {
            return Err(Refusal::WrongShape {
                name,
                expected,
                found: found.dims.clone(),
            });
        }
        if !TENSOR_TYPES.contains(&found.ggml_type) {
            return Err(Refusal::UnknownTensorType {
                name,
                ggml_type: found.ggml_type,
            });
        }
        if let Some(file_len) = file_len {
            let needs = data_start.saturating_add(found.offset);
            if needs >= file_len {
                return Err(Refusal::Truncated { name, needs, file_len });
            }
        }
    }
    Ok(())
}

/// Read the header of a file the audio decoder is loaded from: a model file, or a file that holds the decoder
/// alone with the model file's keys (`scripts/voxcpm_decoder_file.py`). The generator's tensors are not asked for;
/// [`check_decoder`] checks the decoder's.
pub fn inspect_decoder(path: &Path) -> Result<Layout, Refusal> {
    let header = gguf_meta::header(path).map_err(|e| Refusal::Unreadable { why: e.to_string() })?;
    described(&header)
}

/// Read and check the model file at `path`. Only its header is read.
pub fn inspect(path: &Path) -> Result<Layout, Refusal> {
    let header = gguf_meta::header(path).map_err(|e| Refusal::Unreadable { why: e.to_string() })?;
    let file_len = ggtts_core::fdpath::open(path)
        .and_then(|f| f.metadata())
        .ok()
        .map(|m| m.len());
    check(&header, file_len)
}
