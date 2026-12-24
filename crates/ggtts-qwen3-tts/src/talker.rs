//! The talker and the code predictor: text to codec tokens, one 16-code frame at a time.
//!
//! A port of qwen3-tts.cpp at `16bb5af`, `src/transformer/`, on the path its CLI takes on a CPU backend for a named
//! speaker and no reference audio:
//!
//! * the prompt as `build_prefill_graph` composes it (`transformer_embeddings.cpp:219-702`, the non-ICL branch),
//!   with the text projection of `project_text_tokens` (`:147-217`) called with the same batch sizes;
//! * the talker graphs, `build_prefill_forward_graph` and `build_step_graph` (`transformer_graph_talker.cpp`), with
//!   their inputs filled as `forward_prefill` and `forward_step_internal` fill them (`transformer_runtime.cpp`);
//! * the code predictor's prefill and step graphs (`transformer_graph_code_pred.cpp:165-572`), driven as
//!   `predict_codes_autoregressive` drives them (`transformer_runtime_code_pred.cpp:519-1051`);
//! * the generation loop of `TTSTransformer::generate` (`transformer_generate.cpp:43-441`) and the sampler of
//!   `transformer_sampling.h`: repetition penalty, top-k, top-p, and a Philox draw per sample, one stream shared by
//!   the talker and the predictor.
//!
//! The reference copies the talker's last hidden row into a device tensor the predictor reads; here it goes through
//! the host as the same f32 bits. Its replay graphs and dedicated schedulers are execution strategies over the same
//! graphs and are not reproduced.

use ggtts_core::hooks::Wants;
use ggtts_core::languages::{self, Declared, Field};
use ggtts_core::steer::Steering;
use std::collections::HashMap;
use std::path::Path;
use std::ptr;

use ggtts_core::engine::{EngineError, Stop};
use ggtts_ggml_sys as g;

use crate::cpu::{Cpu, Device, Meta};
use crate::gguf::{set_name, Gguf, Weights};
use crate::instruct;
use crate::tokenizer::Tokenizer;

/// What a talker forward hands back: the codec logits, the hidden row, and the requested layers' outputs.
pub type TalkerOutput = (Vec<f32>, Vec<f32>, Vec<(usize, Vec<f32>)>);

type T = *mut g::ggml_tensor;
type Ctx = *mut g::ggml_context;

const MAX_NODES: usize = 16384;
const CODE_PRED_MAX_NODES: usize = 4096;
/// The code predictor's KV cache length (`init_code_pred_kv_cache(16)`).
const CODE_PRED_CTX: i64 = 16;
/// Cache slots past [`CODE_PRED_CTX`] for a tree verify pass's nodes (#724): each node writes its keys and values to
/// its own slot, since siblings share a position, and the accepted path is copied to the positions' slots after the
/// pass. Every other graph views only the first [`CODE_PRED_CTX`] slots, so they read what they always read.
pub const CODE_PRED_TREE_SLOTS: usize = 64;

fn speaker_names(speakers: &HashMap<String, i32>) -> Vec<String> {
    let mut names: Vec<String> = speakers.keys().cloned().collect();
    names.sort();
    names
}

/// The speaker older single-speaker checkpoints carry, kept as the default wherever a model has it, so those
/// render exactly as they did.
pub const LEGACY_SPEAKER: &str = "hk_cantonese_speaker";

/// The speaker used when none is named: [`LEGACY_SPEAKER`] when the model has it, otherwise the first of the model's
/// speakers in alphabetical order (`hk_voice_343` for the released models, the same speaker the pinned default model
/// is given, so a file speaks with the same voice whether it is the default or given by path). `None` for a model
/// with no named speakers.
fn default_speaker(speakers: &HashMap<String, i32>) -> Option<String> {
    if speakers.contains_key(LEGACY_SPEAKER) {
        return Some(LEGACY_SPEAKER.to_string());
    }
    speaker_names(speakers).into_iter().next()
}

/// Looks a speaker up by name, ignoring case. An unknown name is an error that lists every speaker the model has,
/// in alphabetical order, and names the flag that chooses one; a model with no named speakers gets neither.
fn find_speaker(speakers: &HashMap<String, i32>, name: &str) -> Result<i32, EngineError> {
    if let Some(id) = speakers.get(&name.to_lowercase()) {
        return Ok(*id);
    }
    let names = speaker_names(speakers);
    if names.is_empty() {
        // Nothing to choose from, so --speaker is not offered.
        return Err(err(format!(
            "the talker has no speaker {name}: this model has no named speakers"
        )));
    }
    Err(err(format!(
        "the talker has no speaker {name}; this model's speakers are: {}. Choose one with --speaker",
        names.join(", ")
    )))
}

fn err(msg: impl Into<String>) -> EngineError {
    EngineError(msg.into())
}

/// The sampler settings. The defaults are the reference CLI's (`src/qwen3_tts.h:36-60`): the GGUF's own
/// `generation.*` keys are not read by the reference, so they are not read here.
///
/// The code predictor (the sub-talker, codebooks 1 to 15) samples with the talker's temperature, top-k and top-p and
/// no repetition penalty, as the reference does, unless a `subtalker_*` setting is given: the reference has no such
/// setting, so each one unset is the talker's.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Sampling {
    pub temperature: f32,
    pub top_k: i32,
    pub top_p: f32,
    pub repetition_penalty: f32,
    /// The code predictor's temperature; `None` is the talker's.
    pub subtalker_temperature: Option<f32>,
    /// The code predictor's top-k; `None` is the talker's.
    pub subtalker_top_k: Option<i32>,
    /// The code predictor's top-p; `None` is the talker's.
    pub subtalker_top_p: Option<f32>,
}

impl Default for Sampling {
    fn default() -> Self {
        Self {
            temperature: 0.9,
            top_k: 50,
            top_p: 1.0,
            repetition_penalty: 1.05,
            subtalker_temperature: None,
            subtalker_top_k: None,
            subtalker_top_p: None,
        }
    }
}

impl Sampling {
    /// Refuses settings this engine will not run. A temperature at or below zero means greedy decoding (`argmax`),
    /// and on this model greedy decoding does not terminate: the talker runs to the frame cap, and so does a greedy
    /// code predictor, whose codes then never let the talker stop. Neither is a temperature that is not a finite
    /// number. A top-k below zero, a top-p that is not a finite number at least zero, and a repetition penalty that
    /// is not a finite number above zero are refused too: the reference would divide by it or index with it.
    pub fn check(&self) -> Result<(), EngineError> {
        if !(self.temperature.is_finite() && self.temperature > 0.0) {
            return Err(err(format!(
                "sampling temperature {} refused: it must be above 0, since greedy decoding does not terminate on \
                 this model",
                self.temperature
            )));
        }
        if let Some(t) = self.subtalker_temperature.filter(|t| !(t.is_finite() && *t > 0.0)) {
            return Err(err(format!(
                "sub-talker sampling temperature {t} refused: it must be above 0, since greedy decoding of the \
                 sub-talker does not terminate on this model"
            )));
        }
        for (name, k) in [("top-k", Some(self.top_k)), ("sub-talker top-k", self.subtalker_top_k)] {
            if let Some(k) = k.filter(|k| *k < 0) {
                return Err(err(format!("{name} {k} refused: it must be 0 (off) or more")));
            }
        }
        // Top-k 1 keeps only the most likely token: greedy decoding by another name, whatever the temperature.
        if self.top_k == 1 {
            return Err(err(
                "top-k 1 refused: it keeps only the most likely token, which is greedy decoding, and greedy decoding \
                 does not terminate on this model",
            ));
        }
        if self.subtalker_top_k == Some(1) {
            return Err(err(
                "sub-talker top-k 1 refused: it keeps only the most likely token, which is greedy decoding, and \
                 greedy decoding of the sub-talker does not terminate on this model",
            ));
        }
        for (name, p) in [("top-p", Some(self.top_p)), ("sub-talker top-p", self.subtalker_top_p)] {
            if let Some(p) = p.filter(|p| !(p.is_finite() && *p >= 0.0)) {
                return Err(err(format!("{name} {p} refused: it must be a number, 0 or more")));
            }
        }
        if !(self.repetition_penalty.is_finite() && self.repetition_penalty > 0.0) {
            return Err(err(format!(
                "repetition penalty {} refused: it must be above 0",
                self.repetition_penalty
            )));
        }
        Ok(())
    }

    /// What the code predictor samples with: the `subtalker_*` settings where given, else the talker's, and no
    /// repetition penalty.
    pub fn subtalker(&self) -> Sampling {
        Sampling {
            temperature: self.subtalker_temperature.unwrap_or(self.temperature),
            top_k: self.subtalker_top_k.unwrap_or(self.top_k),
            top_p: self.subtalker_top_p.unwrap_or(self.top_p),
            repetition_penalty: 1.0,
            ..Sampling::default()
        }
    }
}

#[cfg(feature = "plant")]
pub use planted::Plant;

#[path = "talker_batch.rs"]
mod batch;
pub use batch::{BatchChunk, BATCH_ROWS, MAX_BATCH_ROWS};
#[cfg(not(feature = "plant"))]
pub(crate) use planted::Plant;

mod planted {
    /// A deliberate defect, for showing that the token identity check can fail. Public only with the `plant`
    /// feature, which exists for the identity tests: a build without it cannot plant one.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
    #[cfg_attr(not(feature = "plant"), allow(dead_code))]
    pub enum Plant {
        #[default]
        None,
        /// The talker's rope in normal (adjacent-pair) mode instead of M-RoPE.
        RopeNormal,
        /// The sampler's random stream starts one draw late.
        SamplerOffByOne,
        /// The frame hook of [`Talker::generate_streamed`](super::Talker::generate_streamed) draws once from the
        /// sampler's stream after each frame, so every later token moves. It fires only when a hook is passed: it
        /// exists to show that the hook's identity check can see a hook that is not quiet.
        FrameHookDraw,
        /// Simulate hook-triggered corruption of sampler logits after copying them for an observer.
        /// The test-only feature removes this branch entirely from production builds.
        HookLogitMutation,
        /// The style instruction's rows placed after the role rows instead of before them. Changes nothing for a
        /// request with no instruction.
        InstructionAfterRole,
        /// The steering add node left out of the talker graph: a steered request renders as an unsteered one. Changes
        /// nothing for a request with no steering. It exists to show that the steering checks can see a missing add.
        SteerAddMissing,
        /// Each steering vector added one layer late: the vector for layer `k` lands at `k + 1` (and nowhere when `k`
        /// is the last layer). It exists to show that the reference check sees a vector at the wrong layer.
        SteerLayerShift,
        /// Each steering vector added at its own layer and again at the next one. It exists to show that the
        /// reference check sees a vector at an extra layer.
        SteerNextLayerToo,
        /// The step hook of [`Talker::generate_steered`](super::Talker::generate_steered) draws once from the
        /// sampler's stream after each step it sees, so every later token moves. It fires only when a step hook is
        /// passed (a traced or hooked render): it exists to show that the trace-identity check sees an instrument that
        /// is not read-only.
        StepHookDraw,
        /// Export the previous prefill row instead of the last one.
        LayerCaptureWrongPrefillRow,
        /// Label a captured output as the following layer.
        LayerCaptureShift,
        /// Do not export requested layer values.
        LayerCaptureMissingExport,
        /// Force EOS after decode step zero, then omit that EOS layer callback.
        LayerCaptureOmitEos,
        /// Draw once from the sampler stream after each layer callback.
        LayerHookDraw,
        /// Force EOS after decode step zero for termination coverage.
        ForceEosAfterFirstDecode,
        /// The talker's named speakers dropped, as a model with none would load. It exists to show the engine's
        /// refusal when no speaker is named and the model has none to default to.
        NoSpeakers,
        /// The talker's speakers renamed to `hk_voice_343` and `hk_voice_777` (both the legacy speaker's id), as the
        /// released models name theirs, so an unset speaker takes the alphabetical branch of the default.
        VoiceSpeakersOnly,
        /// The engine's default-speaker resolution skipped: an unset speaker stays empty and is looked up as it is.
        /// It exists to show that the default-speaker check sees the resolution removed.
        NoDefaultSpeaker,
        /// In a batch ([`Talker::generate_batch`](super::Talker::generate_batch)), each chunk ends (end of speech) at
        /// frame `3 + seed % 8` unless it ended sooner. The tiny model caps every row on the same frame; this staggers
        /// the row ends, by seed so a chunk ends on the same frame alone or beside others, so the batch tests can
        /// reach a dead row beside live ones.
        BatchStaggeredEos,
    }

    #[cfg(feature = "plant")]
    impl Plant {
        /// `none`, `rope-normal`, `sampler-off-by-one`, `frame-hook-draw`, `instruction-after-role`,
        /// `steer-add-missing`, `steer-layer-shift`, `steer-next-layer-too`, `step-hook-draw`,
        /// `layer-capture-wrong-prefill-row`, `layer-capture-shift`, `layer-capture-missing-export`,
        /// `layer-capture-omit-eos`, `layer-hook-draw`, `force-eos-after-first-decode`, `no-speakers`,
        /// `voice-speakers-only`, `no-default-speaker` or `batch-staggered-eos`.
        pub fn parse(s: &str) -> Option<Self> {
            Some(match s {
                "" | "none" => Self::None,
                "rope-normal" => Self::RopeNormal,
                "sampler-off-by-one" => Self::SamplerOffByOne,
                "frame-hook-draw" => Self::FrameHookDraw,
                "no-speakers" => Self::NoSpeakers,
                "voice-speakers-only" => Self::VoiceSpeakersOnly,
                "no-default-speaker" => Self::NoDefaultSpeaker,
                "instruction-after-role" => Self::InstructionAfterRole,
                "steer-add-missing" => Self::SteerAddMissing,
                "steer-layer-shift" => Self::SteerLayerShift,
                "steer-next-layer-too" => Self::SteerNextLayerToo,
                "step-hook-draw" => Self::StepHookDraw,
                "layer-capture-wrong-prefill-row" => Self::LayerCaptureWrongPrefillRow,
                "layer-capture-shift" => Self::LayerCaptureShift,
                "layer-capture-missing-export" => Self::LayerCaptureMissingExport,
                "layer-capture-omit-eos" => Self::LayerCaptureOmitEos,
                "layer-hook-draw" => Self::LayerHookDraw,
                "force-eos-after-first-decode" => Self::ForceEosAfterFirstDecode,
                "batch-staggered-eos" => Self::BatchStaggeredEos,
                _ => return None,
            })
        }
    }
}

/// The reference CLI's language table (`src/main.cpp:679-689`): `auto` is -1, the rest are codec token ids. It says
/// nothing about a file: [`Qwen3Tts`](crate::engine::Qwen3Tts) asks the file's own table first
/// ([`ggtts_core::languages`]).
pub fn language_id(lang: &str) -> Option<i32> {
    languages::fixed_row(lang)
}

/// The language table a talker's header holds, for a talker of `rows` codec rows.
fn declared_languages(gguf: &Gguf, rows: i32) -> Declared {
    fn field<T>(gguf: &Gguf, key: &str, list: Option<Vec<T>>) -> Field<T> {
        match list {
            Some(list) => Field::Is(list),
            None if gguf.has(key) => Field::WrongType,
            None => Field::Absent,
        }
    }
    Declared::parse(
        field(gguf, languages::NAMES_KEY, gguf.strings(languages::NAMES_KEY)),
        field(gguf, languages::IDS_KEY, gguf.ints(languages::IDS_KEY)),
        rows,
    )
}

#[derive(Debug, Clone)]
pub struct Config {
    pub hidden_size: i32,
    pub n_layers: i32,
    pub n_heads: i32,
    pub n_kv_heads: i32,
    pub head_dim: i32,
    pub rms_norm_eps: f32,
    pub rope_theta: f32,
    pub codec_vocab_size: i32,
    pub n_codebooks: i32,
    pub cp_layers: i32,
    pub cp_vocab_size: i32,
    pub cp_hidden_size: i32,
    pub cp_n_heads: i32,
    pub cp_n_kv_heads: i32,
    pub cp_head_dim: i32,
    pub cp_rms_norm_eps: f32,
    pub cp_rope_theta: f32,
    pub codec_pad_id: i32,
    pub codec_bos_id: i32,
    pub codec_eos_id: i32,
    pub tts_bos_id: i32,
    pub tts_eos_id: i32,
    pub tts_pad_id: i32,
    pub codec_think_id: i32,
    pub codec_nothink_id: i32,
    pub codec_think_bos_id: i32,
    pub codec_think_eos_id: i32,
    /// `None` when the GGUF has no M-RoPE sections; then the talker uses NEOX rope.
    pub mrope_section: Option<[i32; 3]>,
    /// The checkpoint type, `base`, `custom_voice` or `voice_design`, as the reference reads and infers it
    /// ([`instruct::model_type`]).
    pub model_type: String,
    /// Whether the checkpoint takes a style instruction ([`instruct::supports_instruction`]).
    pub supports_instruction: bool,
    /// The header's `qwen3-tts.model_size` (`1b7`, `0b6`), empty when it has none ([`crate::profile_for`]).
    pub model_size: String,
}

struct Layer {
    attn_norm: T,
    attn_q_norm: T,
    attn_k_norm: T,
    attn_q: T,
    attn_k: T,
    attn_v: T,
    attn_output: T,
    ffn_norm: T,
    ffn_gate: T,
    ffn_up: T,
    ffn_down: T,
    /// Q, K and V weights concatenated, created on CUDA only, as the reference creates them in a CUDA build
    /// (`transformer_loader_tensors.cpp:308-370`) and uses them in step graphs on a CUDA backend.
    attn_qkv: T,
}

struct Cache {
    ctx: Ctx,
    buffer: g::ggml_backend_buffer_t,
    k: Vec<T>,
    v: Vec<T>,
    n_ctx: i64,
}

impl Drop for Cache {
    fn drop(&mut self) {
        // SAFETY: owned; freed once.
        unsafe {
            if !self.buffer.is_null() {
                g::ggml_backend_buffer_free(self.buffer);
            }
            if !self.ctx.is_null() {
                g::ggml_free(self.ctx);
            }
        }
    }
}

/// Called with each kept frame's 16 codes by [`Talker::generate_streamed`].
pub type FrameHook<'a> = dyn FnMut(&[i32]) + 'a;

/// What one request produced: frame-major codes, why it stopped, and the number of frames generated, thinking
/// frames included.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Generation {
    pub codes: Vec<i32>,
    pub stop: Stop,
}

/// Called once per talker step, after the codebook-0 token is drawn: the frame, the token, and what the caller's
/// [`Wants`] asked for: the end-of-speech probability under the sampler's distribution, and the logits as the sampler
/// saw them (after suppression and the repetition penalty, before temperature). Nothing unasked is computed.
pub type StepHook<'a> = dyn FnMut(i32, i32, Option<f64>, Option<&[f32]>) + 'a;

/// Called for a requested talker layer after a token is sampled, including thinking and EOS steps.
pub type LayerHook<'a> = dyn FnMut(i32, i32, usize, bool, &[f32]) + 'a;

/// Normalized EOS weight after the sampler's actual filtering, computed on a copy without using its random stream.
fn stop_probability(logits: &[f32], eos: i32, s: Sampling) -> f64 {
    if s.temperature <= 0.0 {
        return if argmax(logits) == eos { 1.0 } else { 0.0 };
    }
    let mut weights = logits.to_vec();
    let total = sampler_weights(&mut weights, s);
    if total > 0.0 {
        f64::from(weights[eos as usize] / total)
    } else {
        0.0
    }
}

struct Reference {
    speaker: Vec<f32>,
    text: Vec<i32>,
    audio: Vec<f32>,
}

impl Talker {
    pub(crate) fn has_reference(&self) -> bool {
        self.reference.is_some()
    }

    pub(crate) fn set_reference(&mut self, path: &Path) -> Result<(), EngineError> {
        use std::io::Read;
        let mut bytes = Vec::new();
        std::fs::File::open(path)
            .and_then(|file| file.take(1_048_577).read_to_end(&mut bytes))
            .map_err(|_| err("cannot read voice reference"))?;
        let invalid = || err("invalid Qwen voice reference");
        if bytes.len() > 1_048_576 {
            return Err(invalid());
        }
        let doc: serde_json::Value = serde_json::from_slice(&bytes).map_err(|_| invalid())?;
        let h = self.config.hidden_size as usize;
        let speaker: Vec<f32> =
            serde_json::from_value(doc["speakers"][h.to_string()].clone()).map_err(|_| invalid())?;
        let transcript = doc["transcript"].as_str().ok_or_else(invalid)?.trim();
        let frames: Vec<[i32; 16]> = serde_json::from_value(doc["codes"].clone()).map_err(|_| invalid())?;
        if doc["format"] != "ggtts-qwen-icl-v1"
            || transcript.is_empty()
            || transcript.len() > 4096
            || speaker.len() != h
            || !speaker.iter().all(|v| v.is_finite() && v.abs() < 1000.)
            || speaker.iter().all(|&v| v == 0.)
            || !(1..=375).contains(&frames.len())
            || frames.iter().flatten().any(|id| !(0..2048).contains(id))
            || self.model.cp_embd.len() != 15
        {
            return Err(invalid());
        }
        let text = self.tokenizer.encode_bytes(transcript.as_bytes())?;
        if text.is_empty() || text.len() > 512 {
            return Err(invalid());
        }
        let mut audio = vec![0.; frames.len() * h];
        for book in 0..16 {
            let ids: Vec<_> = frames.iter().map(|frame| frame[book]).collect();
            let table = if book == 0 {
                self.model.codec_embd
            } else {
                self.model.cp_embd[book - 1]
            };
            let rows = self.model.embedding_rows(table, &ids)?;
            if rows.len() != audio.len() {
                return Err(invalid());
            }
            for (sum, value) in audio.iter_mut().zip(rows) {
                *sum += value;
            }
        }
        self.reference = Some(Reference { speaker, text, audio });
        Ok(())
    }
}

/// The frame-level components behind their interfaces: the talker step ([`TalkerStep`]) and the code predictor
/// ([`CodePredictor`]), over one [`TalkerModel`]. The generation loop (prompt, prefill, codebook 0, hooks) is
/// [`Talker`]'s own and calls the components only through these interfaces, so a variant replaces one of them with
/// [`set_talker_step`](Talker::set_talker_step) or [`set_code_predictor`](Talker::set_code_predictor) and leaves the
/// rest as it was. The defaults, [`GraphTalkerStep`] and [`GraphCodePredictor`], are the code that ran before the
/// interfaces existed, unchanged.
///
/// `Talker` dereferences to its [`TalkerModel`], so the model's fields and methods (`config`, `tokenizer`,
/// `speaker_names`, `prefill_hidden`) read as they did.
pub struct Talker {
    reference: Option<Reference>,
    model: TalkerModel,
    step: Box<dyn TalkerStep>,
    predictor: Box<dyn CodePredictor>,
    /// What the components took since [`Talker::take_component_times`] last ran.
    times: crate::timers::ComponentTimes,
    /// The default predictor's prefill time, summed, and how many predictor calls reported one.
    cp_prefill_ns: u128,
    cp_prefill_reports: u64,
}

impl std::ops::Deref for Talker {
    type Target = TalkerModel;
    fn deref(&self) -> &TalkerModel {
        &self.model
    }
}

impl std::ops::DerefMut for Talker {
    fn deref_mut(&mut self) -> &mut TalkerModel {
        &mut self.model
    }
}

/// The talker step: one frame's 16 codes and its overlay row in, the next frame's codebook-0 logits and the talker's
/// hidden row out, writing the talker's key-value cache at position `n_past`. It draws nothing from the random
/// stream.
///
/// `steer` is the talker's steering rows, `(layer, vector)`, and `layer_indices` the layers whose outputs the caller
/// asked for; the returned outputs are those layers'.
pub trait TalkerStep {
    fn step(
        &mut self,
        model: &mut TalkerModel,
        codes: &[i32],
        overlay: &[f32],
        n_past: i64,
        steer: &[(usize, Vec<f32>)],
        layer_indices: &[usize],
    ) -> Result<TalkerOutput, EngineError>;
}

/// The code predictor: the talker's hidden row and codebook 0 in, codebooks 1 to 15 out, its own prefill and steps
/// included. It draws from `rng`, the stream codebook 0 was drawn from, in codebook order and nothing else (contract
/// C5 in `docs/render-pipeline.md`), so the next frame's codebook 0 draws where it did. `Ok(None)` means `cancel` was
/// seen.
pub trait CodePredictor {
    fn predict(
        &mut self,
        model: &mut TalkerModel,
        hidden: &[f32],
        cb0: i32,
        sampling: Sampling,
        rng: &mut Philox,
        cancel: Option<&ggtts_core::cancel::CancelSignal>,
    ) -> Result<Option<Vec<i32>>, EngineError>;
}

/// Today's talker step: one ggml graph per frame, built and run on the model's CPU or CUDA context
/// (`forward_step_internal`).
#[derive(Debug, Clone, Copy, Default)]
pub struct GraphTalkerStep;

impl TalkerStep for GraphTalkerStep {
    fn step(
        &mut self,
        model: &mut TalkerModel,
        codes: &[i32],
        overlay: &[f32],
        n_past: i64,
        steer: &[(usize, Vec<f32>)],
        layer_indices: &[usize],
    ) -> Result<TalkerOutput, EngineError> {
        model.talker_step(codes, overlay, n_past, steer, layer_indices)
    }
}

/// Today's code predictor: a prefill graph and 14 step graphs per frame, 15 draws from the shared stream
/// (`predict_codes_autoregressive`).
#[derive(Debug, Clone, Copy, Default)]
pub struct GraphCodePredictor;

impl CodePredictor for GraphCodePredictor {
    fn predict(
        &mut self,
        model: &mut TalkerModel,
        hidden: &[f32],
        cb0: i32,
        sampling: Sampling,
        rng: &mut Philox,
        cancel: Option<&ggtts_core::cancel::CancelSignal>,
    ) -> Result<Option<Vec<i32>>, EngineError> {
        model.predict_codes(hidden, cb0, sampling, rng, cancel)
    }
}

/// One code-predictor graph built once per load and replayed (#635; the mechanism #593's AC2 asks for). It owns its
/// context and its allocation, so its nodes and data pointers are the same on every call: the same kernels on the
/// same data as a graph rebuilt per step, without the rebuild, and stable enough for ggml's CUDA backend to replay
/// it as a CUDA graph.
struct ReplayGraph {
    /// The context's memory; it outlives `ctx`.
    _meta: Meta,
    ctx: Ctx,
    gf: *mut g::ggml_cgraph,
    galloc: g::ggml_gallocr_t,
    /// What is uploaded per call: the prefill's hidden row and codebook 0, or a step's previous code.
    inputs: Vec<T>,
    logits: T,
}

impl Drop for ReplayGraph {
    fn drop(&mut self) {
        // SAFETY: created once by `build_cp_replay`, freed once here.
        unsafe {
            if !self.galloc.is_null() {
                g::ggml_gallocr_free(self.galloc);
            }
            g::ggml_free(self.ctx);
        }
    }
}

/// The code predictor's prefill graph and its step graphs, in codebook order (#635).
struct CpReplay {
    graphs: Vec<ReplayGraph>,
}

/// The talker step graph built for one padded KV length over one KV cache (#635). Its inputs are, in order, the
/// frame's codes, the text overlay, the positions, the M-RoPE positions (null when the model has none) and the mask;
/// `hidden` is its second output.
struct TalkerReplay {
    n_kv_pad: i64,
    cache_key: usize,
    graph: ReplayGraph,
    hidden: T,
}

/// The loaded talker, code predictor and text tokenizer: the weights, caches and execution context the frame-level
/// components run on.
pub struct TalkerModel {
    pub config: Config,
    pub tokenizer: Tokenizer,
    speakers: HashMap<String, i32>,
    _weights: Weights,
    text_embd: T,
    text_fc1: T,
    text_fc1_b: T,
    text_fc2: T,
    text_fc2_b: T,
    codec_embd: T,
    codec_head: T,
    output_norm: T,
    layers: Vec<Layer>,
    cp_small_to_mtp: T,
    cp_small_to_mtp_b: T,
    cp_layers: Vec<Layer>,
    cp_embd: Vec<T>,
    cp_head: Vec<T>,
    cp_output_norm: T,
    /// The code predictor's graphs, built once and replayed (#635); dropped before the backends they run on.
    cp_replay: Option<CpReplay>,
    /// Why the predictor is not replayed, once that was decided (`GGTTS_CP_REPLAY=0`, or an unsupported node).
    cp_replay_off: Option<String>,
    /// CPU threads for the default predictor's computes (#585); none uses the load's.
    cp_threads: Option<i32>,
    /// The talker step graph for the current padded KV length and cache, replayed while both hold (#635).
    talker_replay: Option<TalkerReplay>,
    /// Why the talker step is not replayed (`GGTTS_TALKER_REPLAY=0`, or an unsupported node).
    talker_replay_off: Option<String>,
    cpu: Cpu,
    meta: Meta,
    cp_meta: Meta,
    cache: Option<Cache>,
    cp_cache: Option<Cache>,
    /// The caches a batch of chunks runs over (#353).
    batch: Option<batch::BatchCaches>,
    /// The default code predictor's last prefill time, which its caller collects (#610).
    cp_prefill_ns: Option<u128>,
    plant: Plant,
}

/// Typed metadata reads, as `get_u32_any` and `get_f32_any` do (`transformer_loader_metadata.cpp:12-30`).
fn u32_any(gguf: &Gguf, keys: &[&str], default: i32) -> i32 {
    keys.iter()
        .find(|k| gguf.has(k))
        .map(|k| gguf.u32_or(k, default))
        .unwrap_or(default)
}

fn f32_any(gguf: &Gguf, keys: &[&str], default: f32) -> f32 {
    keys.iter()
        .find(|k| gguf.has(k))
        .map(|k| gguf.f32_or(k, default))
        .unwrap_or(default)
}

impl Talker {
    pub fn load(path: &Path, threads: i32) -> Result<Self, EngineError> {
        Self::load_on(path, threads, Device::Cpu)
    }

    /// Loads onto `device`: the weights in its buffer, the caches and graphs on its backend.
    pub fn load_on(path: &Path, threads: i32, device: Device) -> Result<Self, EngineError> {
        Self::load_with(path, threads, device, Plant::None, |_| Ok(())).map(|(talker, ())| talker)
    }

    /// [`load_on`](Self::load_on) with a planted defect, for the identity tests' expected failures.
    #[cfg(feature = "plant")]
    pub fn load_planted(path: &Path, threads: i32, device: Device, plant: Plant) -> Result<Self, EngineError> {
        Self::load_with(path, threads, device, plant, |_| Ok(())).map(|(talker, ())| talker)
    }

    /// `check` is handed the languages the file declares once its header is read, before any weight is, so a load it
    /// refuses costs no more than the header. What it returns comes back with the talker.
    pub(crate) fn load_with<T>(
        path: &Path,
        threads: i32,
        device: Device,
        plant: Plant,
        check: impl FnOnce(Declared) -> Result<T, EngineError>,
    ) -> Result<(Self, T), EngineError> {
        let gguf = Gguf::open(path)?;
        let hidden_size = u32_any(
            &gguf,
            &["qwen3-tts.talker.embedding_length", "qwen3-tts.embedding_length"],
            1024,
        );
        let n_layers = u32_any(&gguf, &["qwen3-tts.talker.block_count", "qwen3-tts.block_count"], 28);
        let n_heads = u32_any(
            &gguf,
            &[
                "qwen3-tts.talker.attention.head_count",
                "qwen3-tts.attention.head_count",
            ],
            16,
        );
        let n_kv_heads = u32_any(
            &gguf,
            &[
                "qwen3-tts.talker.attention.head_count_kv",
                "qwen3-tts.attention.head_count_kv",
            ],
            8,
        );
        let head_dim = u32_any(
            &gguf,
            &[
                "qwen3-tts.talker.attention.key_length",
                "qwen3-tts.attention.key_length",
            ],
            128,
        );
        let rms_norm_eps = f32_any(
            &gguf,
            &[
                "qwen3-tts.talker.attention.layer_norm_rms_epsilon",
                "qwen3-tts.attention.layer_norm_rms_epsilon",
            ],
            1e-6,
        );
        let rope_theta = f32_any(
            &gguf,
            &["qwen3-tts.talker.rope.freq_base", "qwen3-tts.rope.freq_base"],
            1e6,
        );
        let mrope_section = ["qwen3-tts.talker.rope.mrope_section", "qwen3-tts.rope.mrope_section"]
            .iter()
            .find_map(|k| gguf.ints(k))
            .filter(|s| s.len() >= 3)
            .map(|s| [s[0], s[1], s[2]]);
        let config = Config {
            hidden_size,
            n_layers,
            n_heads,
            n_kv_heads,
            head_dim,
            rms_norm_eps,
            rope_theta,
            codec_vocab_size: u32_any(
                &gguf,
                &[
                    "qwen3-tts.talker.vocab_size",
                    "qwen3-tts.talker.codec_vocab_size",
                    "qwen3-tts.vocab_size",
                ],
                3072,
            ),
            n_codebooks: u32_any(
                &gguf,
                &["qwen3-tts.talker.num_codebooks", "qwen3-tts.num_code_groups"],
                16,
            ),
            cp_layers: u32_any(
                &gguf,
                &[
                    "qwen3-tts.code_pred.block_count",
                    "qwen3-tts.code_pred.layer_count",
                    "qwen3-tts.code_predictor.layer_count",
                ],
                5,
            ),
            cp_vocab_size: u32_any(
                &gguf,
                &["qwen3-tts.code_pred.vocab_size", "qwen3-tts.code_predictor.vocab_size"],
                2048,
            ),
            cp_hidden_size: u32_any(
                &gguf,
                &[
                    "qwen3-tts.code_pred.embedding_length",
                    "qwen3-tts.code_predictor.embedding_length",
                ],
                hidden_size,
            ),
            cp_n_heads: u32_any(
                &gguf,
                &[
                    "qwen3-tts.code_pred.attention.head_count",
                    "qwen3-tts.code_predictor.attention.head_count",
                ],
                n_heads,
            ),
            cp_n_kv_heads: u32_any(
                &gguf,
                &[
                    "qwen3-tts.code_pred.attention.head_count_kv",
                    "qwen3-tts.code_predictor.attention.head_count_kv",
                ],
                n_kv_heads,
            ),
            cp_head_dim: u32_any(
                &gguf,
                &[
                    "qwen3-tts.code_pred.attention.key_length",
                    "qwen3-tts.code_predictor.attention.key_length",
                ],
                head_dim,
            ),
            cp_rms_norm_eps: f32_any(
                &gguf,
                &[
                    "qwen3-tts.code_pred.attention.layer_norm_rms_epsilon",
                    "qwen3-tts.code_predictor.attention.layer_norm_rms_epsilon",
                ],
                rms_norm_eps,
            ),
            cp_rope_theta: f32_any(
                &gguf,
                &[
                    "qwen3-tts.code_pred.rope.freq_base",
                    "qwen3-tts.code_predictor.rope.freq_base",
                ],
                rope_theta,
            ),
            codec_pad_id: u32_any(&gguf, &["qwen3-tts.codec.pad_id"], 2148),
            codec_bos_id: u32_any(&gguf, &["qwen3-tts.codec.bos_id"], 2149),
            codec_eos_id: u32_any(&gguf, &["qwen3-tts.codec.eos_id", "qwen3-tts.codec.eos_token_id"], 2150),
            tts_bos_id: u32_any(
                &gguf,
                &[
                    "qwen3-tts.text.tts_bos_id",
                    "qwen3-tts.tts_bos_token_id",
                    "qwen3-tts.tts.bos_token_id",
                    "qwen3-tts.tts.bos_id",
                ],
                151672,
            ),
            tts_eos_id: u32_any(
                &gguf,
                &[
                    "qwen3-tts.text.tts_eos_id",
                    "qwen3-tts.tts_eos_token_id",
                    "qwen3-tts.tts.eos_token_id",
                    "qwen3-tts.tts.eos_id",
                ],
                151673,
            ),
            tts_pad_id: u32_any(
                &gguf,
                &[
                    "qwen3-tts.text.tts_pad_id",
                    "qwen3-tts.tts_pad_token_id",
                    "qwen3-tts.tts.pad_token_id",
                    "qwen3-tts.tts.pad_id",
                ],
                151671,
            ),
            codec_think_id: u32_any(&gguf, &["qwen3-tts.codec.think_id", "qwen3-tts.codec_think_id"], 2154),
            codec_nothink_id: u32_any(
                &gguf,
                &["qwen3-tts.codec.nothink_id", "qwen3-tts.codec_nothink_id"],
                2155,
            ),
            codec_think_bos_id: u32_any(
                &gguf,
                &["qwen3-tts.codec.think_bos_id", "qwen3-tts.codec_think_bos_id"],
                2156,
            ),
            codec_think_eos_id: u32_any(
                &gguf,
                &["qwen3-tts.codec.think_eos_id", "qwen3-tts.codec_think_eos_id"],
                2157,
            ),
            mrope_section,
            model_type: String::new(),
            model_size: String::new(),
            supports_instruction: false,
        };

        let declared = declared_languages(&gguf, config.codec_vocab_size);
        if let Some(defect) = declared.defect() {
            tracing::warn!("language table ignored: {defect}; using the built-in rows");
        }
        let checked = check(declared)?;

        // Speakers: `qwen3-tts.codec.speaker_names` and `speaker_ids`, names lower-cased
        // (`transformer_loader_metadata.cpp:314-350`, `normalize_speaker_name`).
        let mut speakers = HashMap::new();
        if let (Some(names), Some(ids)) = (
            gguf.strings("qwen3-tts.codec.speaker_names"),
            gguf.ints("qwen3-tts.codec.speaker_ids"),
        ) {
            for (n, id) in names.iter().zip(ids) {
                if !n.is_empty() && id >= 0 {
                    speakers.insert(n.to_lowercase(), id);
                }
            }
        }
        match plant {
            Plant::NoSpeakers => speakers.clear(),
            Plant::VoiceSpeakersOnly => {
                if let Some(id) = speakers.get(LEGACY_SPEAKER).copied() {
                    speakers = HashMap::from([("hk_voice_343".to_string(), id), ("hk_voice_777".to_string(), id)]);
                }
            }
            _ => {}
        }
        // The checkpoint type and whether it takes a style instruction ([`crate::instruct`]).
        let mut config = config;
        let declared = instruct::MODEL_TYPE_KEYS
            .iter()
            .find_map(|k| gguf.string(k).filter(|s| !s.is_empty()));
        config.model_size = gguf.string(crate::MODEL_SIZE_KEY).unwrap_or_default();
        let file_name = path.file_name().map(|n| n.to_string_lossy()).unwrap_or_default();
        config.model_type = instruct::model_type(declared.as_deref(), &file_name, !speakers.is_empty());
        config.supports_instruction = instruct::supports_instruction(
            &config.model_type,
            config.hidden_size,
            instruct::SUPPORTS_KEYS.iter().find_map(|k| gguf.flag(k)),
        );
        let tokenizer = Tokenizer::load(&gguf)?;

        // Every talker.* and code_pred.* tensor, at its file type and shape.
        let names: Vec<String> = (0..gguf.n_tensors())
            .map(|i| gguf.tensor_name(i))
            .filter(|n| n.starts_with("talker.") || n.starts_with("code_pred."))
            .collect();
        // SAFETY: size query; the context is owned by Weights.
        let ctx = unsafe {
            g::ggml_init(g::ggml_init_params {
                mem_size: g::ggml_tensor_overhead() * (2 * names.len() + 8),
                mem_buffer: ptr::null_mut(),
                no_alloc: true,
            })
        };
        let mut tensors = HashMap::new();
        for name in &names {
            let meta = gguf.meta_tensor(name);
            if meta.is_null() {
                continue;
            }
            // SAFETY: meta is a live metadata tensor; ctx has room.
            let t = unsafe { g::ggml_dup_tensor(ctx, meta) };
            set_name(t, name);
            tensors.insert(name.clone(), t);
        }
        let get = |n: &str| tensors.get(n).copied().unwrap_or(ptr::null_mut());
        let need = |n: &str| {
            tensors
                .get(n)
                .copied()
                .ok_or_else(|| err(format!("talker GGUF lacks {n}")))
        };
        let layer = |p: &str| -> Result<Layer, EngineError> {
            Ok(Layer {
                attn_norm: need(&format!("{p}attn_norm.weight"))?,
                attn_q_norm: get(&format!("{p}attn_q_norm.weight")),
                attn_k_norm: get(&format!("{p}attn_k_norm.weight")),
                attn_q: need(&format!("{p}attn_q.weight"))?,
                attn_k: need(&format!("{p}attn_k.weight"))?,
                attn_v: need(&format!("{p}attn_v.weight"))?,
                attn_output: need(&format!("{p}attn_output.weight"))?,
                ffn_norm: need(&format!("{p}ffn_norm.weight"))?,
                ffn_gate: need(&format!("{p}ffn_gate.weight"))?,
                ffn_up: need(&format!("{p}ffn_up.weight"))?,
                ffn_down: need(&format!("{p}ffn_down.weight"))?,
                attn_qkv: ptr::null_mut(),
            })
        };
        let mut layers = (0..config.n_layers)
            .map(|i| layer(&format!("talker.blk.{i}.")))
            .collect::<Result<Vec<_>, _>>()?;
        let mut cp_layers = (0..config.cp_layers)
            .map(|i| layer(&format!("code_pred.blk.{i}.")))
            .collect::<Result<Vec<_>, _>>()?;
        if device.is_cuda() {
            // Every code predictor layer, and the talker's when its hidden size is over 1024.
            let talker_too = config.hidden_size > 1024;
            for l in cp_layers.iter_mut().chain(layers.iter_mut().filter(|_| talker_too)) {
                // SAFETY: q, k, v are live tensors of ctx, which has room for one more per layer.
                unsafe {
                    let (q, k, v) = (l.attn_q, l.attn_k, l.attn_v);
                    if (*q).type_ != (*k).type_
                        || (*q).type_ != (*v).type_
                        || (*q).ne[0] != (*k).ne[0]
                        || (*q).ne[0] != (*v).ne[0]
                    {
                        return Err(err("incompatible Q/K/V weights for a packed layer"));
                    }
                    let rows = (*q).ne[1] + (*k).ne[1] + (*v).ne[1];
                    l.attn_qkv = g::ggml_new_tensor_2d(ctx, (*q).type_, (*q).ne[0], rows);
                }
            }
        }
        let n_cp = (config.n_codebooks - 1) as usize;
        let cp_embd = (0..n_cp)
            .map(|i| need(&format!("code_pred.codec_embd.{i}.weight")))
            .collect::<Result<Vec<_>, _>>()?;
        let cp_head = (0..n_cp)
            .map(|i| need(&format!("code_pred.lm_head.{i}.weight")))
            .collect::<Result<Vec<_>, _>>()?;
        let small = get("code_pred.small_to_mtp.weight");
        let cp_small_to_mtp = if small.is_null() {
            get("code_pred.mtp_proj.weight")
        } else {
            small
        };
        let small_b = get("code_pred.small_to_mtp.bias");
        let cp_small_to_mtp_b = if small_b.is_null() {
            get("code_pred.mtp_proj.bias")
        } else {
            small_b
        };
        let text_embd = need("talker.text_embd.weight")?;
        let text_fc1 = need("talker.text_proj.fc1.weight")?;
        let text_fc1_b = need("talker.text_proj.fc1.bias")?;
        let text_fc2 = need("talker.text_proj.fc2.weight")?;
        let text_fc2_b = need("talker.text_proj.fc2.bias")?;
        let codec_embd = need("talker.codec_embd.weight")?;
        let codec_head = need("talker.codec_head.weight")?;
        let output_norm = need("talker.output_norm.weight")?;
        let cp_output_norm = need("code_pred.output_norm.weight")?;
        // SAFETY: every tensor in `tensors` was made in ctx above.
        // The repacked weights are only ever read by mul_mat (`repackable`).
        let (buffer, repacked) = unsafe { gguf.load_into_repacked(ctx, &tensors, device, &repackable)? };
        let weights = Weights {
            ctx,
            buffer,
            repacked,
            tensors,
        };
        // The packed tensors get the same bytes, Q then K then V (`transformer_loader_tensors.cpp:436-464`).
        for l in layers.iter().chain(cp_layers.iter()).filter(|l| !l.attn_qkv.is_null()) {
            // SAFETY: all four tensors are allocated in the buffer just filled.
            unsafe {
                let mut off = 0;
                for t in [l.attn_q, l.attn_k, l.attn_v] {
                    let n = g::ggml_nbytes(t);
                    let mut b = vec![0u8; n];
                    g::ggml_backend_tensor_get(t, b.as_mut_ptr().cast(), 0, n);
                    g::ggml_backend_tensor_set(l.attn_qkv, b.as_ptr().cast(), off, n);
                    off += n;
                }
            }
        }
        let talker = Self::from_model(TalkerModel {
            config,
            tokenizer,
            speakers,
            _weights: weights,
            text_embd,
            text_fc1,
            text_fc1_b,
            text_fc2,
            text_fc2_b,
            codec_embd,
            codec_head,
            output_norm,
            layers,
            cp_small_to_mtp,
            cp_small_to_mtp_b,
            cp_layers,
            cp_embd,
            cp_head,
            cp_output_norm,
            cp_replay: None,
            cp_replay_off: None,
            cp_threads: None,
            talker_replay: None,
            talker_replay_off: None,
            cpu: Cpu::on(device, threads, MAX_NODES)?,
            meta: Meta::new(MAX_NODES),
            cp_meta: Meta::new(CODE_PRED_MAX_NODES),
            cache: None,
            cp_cache: None,
            batch: None,
            cp_prefill_ns: None,
            plant,
        });
        Ok((talker, checked))
    }

    /// The model with the default components: today's talker step and code predictor.
    fn from_model(model: TalkerModel) -> Self {
        Self {
            model,
            reference: None,
            step: Box::new(GraphTalkerStep),
            predictor: Box::new(GraphCodePredictor),
            times: Default::default(),
            cp_prefill_ns: 0,
            cp_prefill_reports: 0,
        }
    }

    /// The time each component took since the last call, summed over every chunk generated since, and resets
    /// it. `None` in an `untimed` build, which has no timers: an absent time is never reported as zero.
    pub fn take_component_times(&mut self) -> Option<crate::timers::ComponentTimes> {
        let mut t = std::mem::take(&mut self.times);
        let (prefill, reports) = (
            std::mem::take(&mut self.cp_prefill_ns),
            std::mem::take(&mut self.cp_prefill_reports),
        );
        t.code_predictor_prefill_ns = (reports == t.code_predictor_calls).then_some(prefill);
        crate::timers::ENABLED.then_some(t)
    }

    /// Replace the talker step, returning the one it replaces.
    pub fn set_talker_step(&mut self, step: Box<dyn TalkerStep>) -> Box<dyn TalkerStep> {
        std::mem::replace(&mut self.step, step)
    }

    /// The code predictor's hidden width: what a drafter offset applies to (#685).
    pub fn cp_hidden_size(&self) -> usize {
        self.model.config.cp_hidden_size as usize
    }

    /// Trained drafter offsets for this talker's code predictor (#685), checked against its hidden width, its
    /// vocabulary and its identity ([`head_probe`]): offsets trained on another talker are refused.
    pub fn load_draft_offsets(&mut self, path: &Path) -> Result<DraftOffsets, EngineError> {
        let c = &self.model.config;
        let o = DraftOffsets::load(path, c.cp_hidden_size as usize, c.cp_vocab_size as usize)?;
        let mine = head_probe(&mut self.model)?;
        let close = o.head_probe.len() == mine.len()
            && o.head_probe
                .iter()
                .zip(&mine)
                .all(|(a, b)| (a - b).abs() <= HEAD_PROBE_TOLERANCE * (1.0 + b.abs()));
        if !close {
            return Err(err(format!(
                "draft offsets {}: trained on another talker (its head_probe {:?} is not this talker's {:?})",
                path.display(),
                o.head_probe,
                mine
            )));
        }
        Ok(o)
    }

    /// This talker's identity for drafter offsets ([`head_probe`]).
    pub fn head_probe(&mut self) -> Result<Vec<f32>, EngineError> {
        head_probe(&mut self.model)
    }

    /// Replace the code predictor, returning the one it replaces.
    pub fn set_code_predictor(&mut self, predictor: Box<dyn CodePredictor>) -> Box<dyn CodePredictor> {
        std::mem::replace(&mut self.predictor, predictor)
    }

    /// Text to codec tokens, as the reference CLI renders `-t <text> --speaker <speaker> -l <lang> --seed <seed>
    /// --max-tokens <max_len>`: `Qwen3TTS::synthesize` then `TTSTransformer::generate`.
    ///
    /// `instruction` is the CLI's `--instruction`: `None` or an empty string is no instruction and takes exactly the
    /// path without one; a non-empty one is refused on a checkpoint that takes none ([`instruct::check`]).
    #[allow(clippy::too_many_arguments)]
    pub fn generate(
        &mut self,
        text: &str,
        instruction: Option<&str>,
        speaker: &str,
        language_id: i32,
        seed: u64,
        max_len: i32,
        sampling: Sampling,
    ) -> Result<Generation, EngineError> {
        self.generate_streamed(
            text,
            instruction,
            speaker,
            language_id,
            seed,
            max_len,
            sampling,
            None,
            None,
        )
    }

    /// [`generate`](Self::generate), with two read-only callbacks.
    /// - `on_step`, with its [`Wants`], is called once per talker step, the step that drew end-of-speech included
    ///   ([`StepHook`]).
    /// - `on_frame` is called once per kept frame, with its 16 codes, as soon as they are final and before the next
    ///   talker step: the frames the returned codes hold, in order.
    ///
    /// Both read values the loop already has, plus what `on_step` asked for, computed on copies; the tokens are the
    /// same with or without them.
    #[allow(clippy::too_many_arguments)]
    pub fn generate_streamed(
        &mut self,
        text: &str,
        instruction: Option<&str>,
        speaker: &str,
        language_id: i32,
        seed: u64,
        max_len: i32,
        sampling: Sampling,
        on_step: Option<(Wants, &mut StepHook<'_>)>,
        on_frame: Option<&mut FrameHook<'_>>,
    ) -> Result<Generation, EngineError> {
        self.generate_steered(
            text,
            instruction,
            speaker,
            language_id,
            seed,
            max_len,
            sampling,
            None,
            on_step,
            on_frame,
        )
    }

    /// [`generate_streamed`](Self::generate_streamed) with steering: each of `steer`'s vectors, times its scale, is
    /// added to the hidden state at the output of its talker layer, after the layer's residual add, at every
    /// position of the prefill and of every step. `None` builds exactly the graphs `generate_streamed` builds, with no
    /// add node. The code predictor is not steered. Steering a talker cannot take is refused before anything runs
    /// ([`check_steer`](Self::check_steer)).
    #[allow(clippy::too_many_arguments)]
    pub fn generate_steered(
        &mut self,
        text: &str,
        instruction: Option<&str>,
        speaker: &str,
        language_id: i32,
        seed: u64,
        max_len: i32,
        sampling: Sampling,
        steer: Option<&Steering>,
        on_step: Option<(Wants, &mut StepHook<'_>)>,
        on_frame: Option<&mut FrameHook<'_>>,
    ) -> Result<Generation, EngineError> {
        self.generate_steered_with_layers(
            text,
            instruction,
            speaker,
            language_id,
            seed,
            max_len,
            sampling,
            steer,
            &[],
            None,
            on_step,
            on_frame,
        )
    }

    /// generate_steered while exporting selected post-residual talker layers.
    /// Layer indices are zero-based. Selected values are borrowed for the callback only.
    #[allow(clippy::too_many_arguments)]
    pub fn generate_steered_with_layers(
        &mut self,
        text: &str,
        instruction: Option<&str>,
        speaker: &str,
        language_id: i32,
        seed: u64,
        max_len: i32,
        sampling: Sampling,
        steer: Option<&Steering>,
        layer_indices: &[usize],
        on_layer: Option<&mut LayerHook<'_>>,
        on_step: Option<(Wants, &mut StepHook<'_>)>,
        on_frame: Option<&mut FrameHook<'_>>,
    ) -> Result<Generation, EngineError> {
        match self.generate_steered_inner(
            text,
            instruction,
            speaker,
            language_id,
            seed,
            max_len,
            sampling,
            steer,
            layer_indices,
            on_layer,
            on_step,
            on_frame,
            None,
        )? {
            ggtts_core::cancel::CancelOutcome::Completed(result) => Ok(result),
            _ => unreachable!("uncancellable generation cannot stop or be unsupported"),
        }
    }

    /// Polls between graphs and frames; an active graph must return first.
    #[allow(clippy::too_many_arguments)]
    pub fn generate_cancellable(
        &mut self,
        text: &str,
        instruction: Option<&str>,
        speaker: &str,
        language_id: i32,
        seed: u64,
        max_len: i32,
        sampling: Sampling,
        steer: Option<&Steering>,
        signal: &ggtts_core::cancel::CancelSignal,
    ) -> Result<ggtts_core::cancel::CancelOutcome<Generation>, EngineError> {
        self.generate_steered_inner(
            text,
            instruction,
            speaker,
            language_id,
            seed,
            max_len,
            sampling,
            steer,
            &[],
            None,
            None,
            None,
            Some(signal),
        )
    }

    /// Place the talker pool's workers for the CPUs the process may use now, before a read (#986,
    /// [`Cpu::place_workers`](crate::cpu::Cpu::place_workers)).
    pub(crate) fn place_cpu_workers(&mut self) {
        self.model.cpu.place_workers();
    }

    /// Every generate entry point's body: layer outputs, step and frame hooks, and a cancel signal, all optional.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn generate_steered_inner(
        &mut self,
        text: &str,
        instruction: Option<&str>,
        speaker: &str,
        language_id: i32,
        seed: u64,
        max_len: i32,
        sampling: Sampling,
        steer: Option<&Steering>,
        layer_indices: &[usize],
        mut on_layer: Option<&mut LayerHook<'_>>,
        mut on_step: Option<(Wants, &mut StepHook<'_>)>,
        mut on_frame: Option<&mut FrameHook<'_>>,
        cancel: Option<&ggtts_core::cancel::CancelSignal>,
    ) -> Result<ggtts_core::cancel::CancelOutcome<Generation>, EngineError> {
        self.place_cpu_workers();
        if cancel.is_some_and(|signal| signal.is_cancelled()) {
            return Ok(ggtts_core::cancel::CancelOutcome::Stopped);
        }
        sampling.check()?;
        if !layer_indices.is_empty() && on_layer.is_none() {
            return Err(err("talker layer outputs were requested without a layer callback"));
        }
        for &layer in layer_indices {
            if layer >= self.config.n_layers as usize {
                return Err(err(format!(
                    "requested talker layer {layer} is out of range for {} layers",
                    self.config.n_layers
                )));
            }
        }
        self.check_instruction(instruction)?;
        let steer = self.steer_rows(steer)?;
        let c = self.config.clone();
        let h = c.hidden_size as usize;
        let (spk, text_tokens) = self.prompt_tokens(text, speaker)?;
        if max_len <= 0 {
            return Ok(ggtts_core::cancel::CancelOutcome::Completed(Generation {
                codes: Vec::new(),
                stop: Stop::Cap,
            }));
        }
        let Prompt {
            prefill,
            prefill_len,
            trailing,
            trailing_len,
            tts_pad,
        } = self.prompt_rows(spk, &text_tokens, instruction, language_id)?;

        // Caches: the talker's sized to the request (`generate:140-152`), the predictor's 16 rows.
        let required = prefill_len + max_len as i64 + 8;
        let reuse = self
            .cache
            .as_ref()
            .is_some_and(|k| k.n_ctx >= required && k.n_ctx <= (required * 2).max(512));
        if !reuse {
            // A replayed talker step points into the cache it was built over (#635).
            self.talker_replay = None;
            self.cache = None;
            self.cache = Some(self.new_cache(
                g::GGML_TYPE_F16,
                [c.head_dim as i64, c.n_kv_heads as i64, required],
                c.n_layers as usize,
                required,
            )?);
        }
        if self.cp_cache.is_none() {
            self.cp_cache = Some(self.new_cache(
                g::GGML_TYPE_F16,
                [
                    c.cp_head_dim as i64,
                    CODE_PRED_CTX + CODE_PRED_TREE_SLOTS as i64,
                    c.cp_n_kv_heads as i64,
                ],
                c.cp_layers as usize,
                CODE_PRED_CTX,
            )?);
        }

        let watch = crate::timers::Stopwatch::start();
        let (mut logits, mut hidden, mut layer_outputs) =
            self.talker_prefill(&prefill, prefill_len, &steer, layer_indices)?;
        self.times.talker_prefill_ns += watch.ns();

        let mut out = Vec::with_capacity(max_len as usize * c.n_codebooks as usize);
        let mut n_past = prefill_len;
        let mut history: Vec<i32> = Vec::new();
        let mut rng = Philox {
            seed: seed as i64,
            subseq: if self.plant == Plant::SamplerOffByOne { 1 } else { 0 },
        };
        let suppress_start = c.cp_vocab_size.min(c.codec_vocab_size);
        let mut frame_codes = vec![0i32; c.n_codebooks as usize];
        let mut stop = Stop::Cap;
        for frame in 0..max_len {
            if cancel.is_some_and(|signal| signal.is_cancelled()) {
                return Ok(ggtts_core::cancel::CancelOutcome::Stopped);
            }
            for i in suppress_start..c.codec_vocab_size {
                if i != c.codec_eos_id {
                    logits[i as usize] = f32::NEG_INFINITY;
                }
            }
            repetition_penalty(&mut logits, &history, sampling.repetition_penalty);
            let wants = on_step.as_ref().map_or(Wants::NONE, |(w, _)| *w);
            let p_stop = wants
                .p_stop
                .then(|| stop_probability(&logits, c.codec_eos_id, sampling));
            let seen = wants.logits.then(|| logits.clone());
            #[cfg(feature = "plant")]
            if self.plant == Plant::HookLogitMutation && wants.logits && frame == 0 {
                logits.fill(-1.0e9);
                logits[0] = 1.0e9;
            }
            #[cfg(feature = "plant")]
            if (self.plant == Plant::ForceEosAfterFirstDecode || self.plant == Plant::LayerCaptureOmitEos) && frame == 1
            {
                logits.fill(f32::NEG_INFINITY);
                logits[c.codec_eos_id as usize] = 0.0;
            }
            let next = if sampling.temperature <= 0.0 {
                argmax(&logits)
            } else {
                sample_top_k_p(&mut logits, sampling, &mut rng)
            };
            if let Some((_, f)) = on_step.as_mut() {
                f(frame, next, p_stop, seen.as_deref());
                if self.plant == Plant::StepHookDraw {
                    rng.next_uniform();
                }
            }
            if let Some(f) = on_layer.as_mut() {
                for (layer, values) in &layer_outputs {
                    #[cfg(feature = "plant")]
                    if self.plant == Plant::LayerCaptureOmitEos && next == c.codec_eos_id {
                        continue;
                    }
                    let observed_frame = if self.plant == Plant::LayerCaptureShift {
                        frame + 1
                    } else {
                        frame
                    };
                    f(observed_frame, next, *layer, next == c.codec_eos_id, values);
                }
                #[cfg(feature = "plant")]
                if self.plant == Plant::LayerHookDraw {
                    rng.next_uniform();
                }
            }
            if next == c.codec_eos_id {
                stop = Stop::Eos;
                break;
            }
            let thinking = next >= c.codec_think_id && next <= c.codec_think_eos_id;
            frame_codes[0] = next;
            history.push(next);
            self.model.cp_prefill_ns = None;
            let watch = crate::timers::Stopwatch::start();
            let Some(rest) = self
                .predictor
                .predict(&mut self.model, &hidden, next, sampling, &mut rng, cancel)?
            else {
                return Ok(ggtts_core::cancel::CancelOutcome::Stopped);
            };
            self.times.code_predictor_ns += watch.ns();
            self.times.code_predictor_calls += 1;
            if let Some(ns) = self.model.cp_prefill_ns.take() {
                self.cp_prefill_ns += ns;
                self.cp_prefill_reports += 1;
            }
            if cancel.is_some_and(|signal| signal.is_cancelled()) {
                return Ok(ggtts_core::cancel::CancelOutcome::Stopped);
            }
            frame_codes[1..].copy_from_slice(&rest);
            if !thinking {
                out.extend_from_slice(&frame_codes);
                if let Some(f) = on_frame.as_mut() {
                    f(&frame_codes);
                    if self.plant == Plant::FrameHookDraw {
                        rng.next_uniform();
                    }
                }
            }
            if frame + 1 >= max_len {
                break;
            }
            let row = if (frame as usize) < trailing_len {
                &trailing[frame as usize * h..(frame as usize + 1) * h]
            } else {
                &tts_pad[..]
            };
            let row = row.to_vec();
            let watch = crate::timers::Stopwatch::start();
            let (l, hid, outputs) =
                self.step
                    .step(&mut self.model, &frame_codes, &row, n_past, &steer, layer_indices)?;
            self.times.talker_step_ns += watch.ns();
            self.times.talker_steps += 1;
            logits = l;
            hidden = hid;
            layer_outputs = outputs;
            n_past += 1;
        }
        if cancel.is_some_and(|signal| signal.is_cancelled()) {
            return Ok(ggtts_core::cancel::CancelOutcome::Stopped);
        }
        Ok(ggtts_core::cancel::CancelOutcome::Completed(Generation {
            codes: out,
            stop,
        }))
    }
}

/// A chunk's talker prompt: the prefill rows, then the text rows the steps overlay one per frame (`trailing`), and
/// the pad row they overlay after it (`build_prefill_graph`, non-ICL branch).
pub(crate) struct Prompt {
    pub(crate) prefill: Vec<f32>,
    pub(crate) prefill_len: i64,
    pub(crate) trailing: Vec<f32>,
    pub(crate) trailing_len: usize,
    pub(crate) tts_pad: Vec<f32>,
}

impl Talker {
    /// The speaker id and the text's tokens, refusing an unknown speaker or a text under 4 tokens.
    pub(crate) fn prompt_tokens(&mut self, text: &str, speaker: &str) -> Result<(i32, Vec<i32>), EngineError> {
        let spk = if self.has_reference() {
            0
        } else {
            self.speaker_id(speaker)
                .ok_or_else(|| err(format!("unknown speaker: {speaker}")))?
        };
        let text_tokens = self.tokenizer.encode_for_tts(text.as_bytes())?;
        if text_tokens.len() < 4 {
            return Err(err("need at least 4 text tokens"));
        }
        Ok((spk, text_tokens))
    }

    /// The prompt rows for a speaker and a text's tokens ([`prompt_tokens`](Self::prompt_tokens)).
    pub(crate) fn prompt_rows(
        &mut self,
        spk: i32,
        text_tokens: &[i32],
        instruction: Option<&str>,
        language_id: i32,
    ) -> Result<Prompt, EngineError> {
        let c = self.config.clone();
        let h = c.hidden_size as usize;
        let speaker_embd = match &self.reference {
            Some(r) => r.speaker.clone(),
            None => self.model.embedding_rows(self.model.codec_embd, &[spk])?,
        };

        // The prompt (`build_prefill_graph`, non-ICL branch).
        let special = self.project_text(&[c.tts_bos_id, c.tts_eos_id, c.tts_pad_id])?;
        let tts_bos = special[0..h].to_vec();
        let tts_eos = special[h..2 * h].to_vec();
        let tts_pad = special[2 * h..3 * h].to_vec();
        // The instruction's rows: `encode_instruct` (`pipeline_synthesize.cpp:1321-1324`), then the text projection
        // (`transformer_embeddings.cpp:301-314`). Nothing for no instruction or an empty one.
        let instruct_tokens = match instruction {
            Some(i) if !i.is_empty() => self.tokenizer.encode_instruct(i.as_bytes())?,
            _ => Vec::new(),
        };
        let instruct = if instruct_tokens.is_empty() {
            Vec::new()
        } else {
            self.project_text(&instruct_tokens)?
        };
        let role = self.project_text(&text_tokens[..3])?;
        let codec_prefill: Vec<i32> = if language_id < 0 {
            vec![c.codec_nothink_id, c.codec_think_bos_id, c.codec_think_eos_id]
        } else {
            vec![
                c.codec_think_id,
                c.codec_think_bos_id,
                language_id,
                c.codec_think_eos_id,
            ]
        };
        let codec_prefill_embed = self.model.embedding_rows(self.model.codec_embd, &codec_prefill)?;
        let codec_tail_embed = self
            .model
            .embedding_rows(self.model.codec_embd, &[c.codec_pad_id, c.codec_bos_id])?;
        let mut codec_input = codec_prefill_embed;
        codec_input.extend_from_slice(&speaker_embd);
        codec_input.extend_from_slice(&codec_tail_embed);
        let codec_input_len = codec_input.len() / h;
        let overlay_len = codec_input_len - 1;
        let mut codec_plus_overlay = vec![0f32; overlay_len * h];
        for t in 0..overlay_len {
            let overlay = if t == overlay_len - 1 { &tts_bos } else { &tts_pad };
            for j in 0..h {
                codec_plus_overlay[t * h + j] = overlay[j] + codec_input[t * h + j];
            }
        }
        let body_count = text_tokens.len() as i64 - 3 - 5;
        if body_count <= 0 {
            return Err(err("the text has no body tokens"));
        }
        let mut ids = self.reference.as_ref().map(|r| r.text.clone()).unwrap_or_default();
        ids.extend_from_slice(&text_tokens[3..3 + body_count as usize]);
        let mut body = self.project_text(&ids)?;
        body.extend_from_slice(&tts_eos);
        let codec_bos = &codec_tail_embed[h..2 * h];
        // The instruction rows first, then the role rows (`transformer_embeddings.cpp:656-668`).
        let (first, second) = if self.plant == Plant::InstructionAfterRole {
            (role, instruct)
        } else {
            (instruct, role)
        };
        let mut prefill = first;
        prefill.extend_from_slice(&second);
        prefill.extend_from_slice(&codec_plus_overlay);
        prefill.extend((0..h).map(|j| body[j] + codec_bos[j]));
        // Streaming ICL aligns transcript + target + EOS with BOS + reference frames.
        // Each frame is the sum of the sixteen codebook embeddings.
        let mut consumed = h;
        if let Some(r) = &self.reference {
            for frame in r.audio.chunks_exact(h) {
                let row = body.get(consumed..consumed + h).unwrap_or(&tts_pad);
                prefill.extend(row.iter().zip(frame).map(|(t, a)| t + a));
                consumed += h;
            }
        }
        let prefill_len = (prefill.len() / h) as i64;
        let trailing = if consumed < body.len() {
            body[consumed..].to_vec()
        } else {
            tts_pad.clone()
        };
        let trailing_len = trailing.len() / h;
        Ok(Prompt {
            prefill,
            prefill_len,
            trailing,
            trailing_len,
            tts_pad,
        })
    }
}

impl TalkerModel {
    pub fn speaker_id(&self, name: &str) -> Option<i32> {
        self.speakers.get(&name.to_lowercase()).copied()
    }

    /// The speaker's id, or the error a user sees for a name the model does not have ([`find_speaker`]).
    pub fn speaker(&self, name: &str) -> Result<i32, EngineError> {
        find_speaker(&self.speakers, name)
    }

    /// The speaker used when none is named ([`default_speaker`]); `None` for a model with no named speakers.
    pub fn default_speaker(&self) -> Option<String> {
        default_speaker(&self.speakers)
    }

    /// Whether the engine skips its default-speaker resolution: only under the planted `NoDefaultSpeaker`.
    pub(crate) fn skips_default_speaker(&self) -> bool {
        self.plant == Plant::NoDefaultSpeaker
    }

    /// The model's speaker names, lower-cased as they are matched, in alphabetical order.
    pub fn speaker_names(&self) -> Vec<String> {
        speaker_names(&self.speakers)
    }

    /// The header's model size ([`Config::model_size`]).
    pub fn model_size(&self) -> &str {
        &self.config.model_size
    }

    /// The checkpoint type ([`Config::model_type`]).
    pub fn model_type(&self) -> &str {
        &self.config.model_type
    }

    /// Whether the checkpoint takes a style instruction ([`Config::supports_instruction`]).
    pub fn supports_instruction(&self) -> bool {
        self.config.supports_instruction
    }

    /// `Ok` for no instruction or a checkpoint that takes one; the error a user sees otherwise.
    pub fn check_instruction(&self, instruction: Option<&str>) -> Result<(), EngineError> {
        instruct::check(
            instruction,
            &self.config.model_type,
            self.config.hidden_size,
            self.config.supports_instruction,
        )
    }

    /// `Ok` for steering this talker can apply: every layer in range and every vector of the hidden size.
    pub fn check_steer(&self, steer: &Steering) -> Result<(), EngineError> {
        steer
            .check(self.config.n_layers as usize, self.config.hidden_size as usize)
            .map_err(|e| err(e.0))
    }

    fn new_cache(&self, ty: g::ggml_type, ne: [i64; 3], n_layers: usize, n_ctx: i64) -> Result<Cache, EngineError> {
        // SAFETY: a fresh context sized for the tensors made in it; the buffer is on the compute backend.
        unsafe {
            let ctx = g::ggml_init(g::ggml_init_params {
                mem_size: g::ggml_tensor_overhead() * (2 * n_layers + 2),
                mem_buffer: ptr::null_mut(),
                no_alloc: true,
            });
            let mut k = Vec::new();
            let mut v = Vec::new();
            for _ in 0..n_layers {
                k.push(g::ggml_new_tensor_3d(ctx, ty, ne[0], ne[1], ne[2]));
                v.push(g::ggml_new_tensor_3d(ctx, ty, ne[0], ne[1], ne[2]));
            }
            let buffer = g::ggml_backend_alloc_ctx_tensors(ctx, self.cpu.backend);
            if buffer.is_null() {
                g::ggml_free(ctx);
                return Err(err("failed to allocate a KV cache"));
            }
            // Masked rows are never read, so this changes no result; it keeps the buffer's contents defined.
            g::ggml_backend_buffer_clear(buffer, 0);
            Ok(Cache {
                ctx,
                buffer,
                k,
                v,
                n_ctx,
            })
        }
    }

    /// Runs a graph built in `ctx` on the scheduler: allocate, `fill` the inputs, compute, `read` the outputs, reset.
    unsafe fn run<R>(
        &self,
        ctx: Ctx,
        gf: *mut g::ggml_cgraph,
        fill: impl FnOnce(),
        read: impl FnOnce() -> R,
    ) -> Result<R, EngineError> {
        let sched = self.cpu.sched;
        if !g::ggml_backend_sched_alloc_graph(sched, gf) {
            g::ggml_free(ctx);
            return Err(err("failed to allocate a graph"));
        }
        fill();
        self.cpu.cap_threads();
        if g::ggml_backend_sched_graph_compute(sched, gf) != g::GGML_STATUS_SUCCESS {
            g::ggml_backend_sched_reset(sched);
            g::ggml_free(ctx);
            return Err(err("graph compute failed"));
        }
        let r = read();
        g::ggml_backend_sched_reset(sched);
        g::ggml_free(ctx);
        Ok(r)
    }

    /// `lookup_embedding_rows` (`transformer_embeddings.cpp:11-97`): F16 and F32 tables read on the host when there
    /// are at most 32 rows; otherwise, and for quantized tables, `get_rows` and a cast to F32 in a graph.
    fn embedding_rows(&mut self, table: T, ids: &[i32]) -> Result<Vec<f32>, EngineError> {
        // SAFETY: table is a live weight in the CPU buffer; graph inputs are set after allocation.
        unsafe {
            let dim = (*table).ne[0] as usize;
            let vocab = (*table).ne[1];
            let ty = (*table).type_;
            if ids.iter().any(|&i| i < 0 || i as i64 >= vocab) {
                return Err(err("embedding token id out of range"));
            }
            if ids.len() <= 32 && (ty == g::GGML_TYPE_F16 || ty == g::GGML_TYPE_F32) {
                let mut out = Vec::with_capacity(dim * ids.len());
                for &id in ids {
                    let off = id as usize * (*table).nb[1];
                    if ty == g::GGML_TYPE_F32 {
                        let mut row = vec![0f32; dim];
                        g::ggml_backend_tensor_get(table, row.as_mut_ptr().cast(), off, dim * 4);
                        out.extend_from_slice(&row);
                    } else {
                        let mut row = vec![0u16; dim];
                        g::ggml_backend_tensor_get(table, row.as_mut_ptr().cast(), off, dim * 2);
                        out.extend(row.iter().map(|&x| g::ggml_fp16_to_fp32(x)));
                    }
                }
                return Ok(out);
            }
            let ctx = self.meta.context();
            let gf = g::ggml_new_graph_custom(ctx, MAX_NODES, false);
            let inp = g::ggml_new_tensor_1d(ctx, g::GGML_TYPE_I32, ids.len() as i64);
            g::ggml_set_input(inp);
            let rows = g::ggml_cast(ctx, g::ggml_get_rows(ctx, table, inp), g::GGML_TYPE_F32);
            g::ggml_set_output(rows);
            g::ggml_build_forward_expand(gf, rows);
            self.run(
                ctx,
                gf,
                || g::ggml_backend_tensor_set(inp, ids.as_ptr().cast(), 0, ids.len() * 4),
                || {
                    let mut out = vec![0f32; dim * ids.len()];
                    g::ggml_backend_tensor_get(rows, out.as_mut_ptr().cast(), 0, out.len() * 4);
                    out
                },
            )
        }
    }

    /// `project_text_tokens` (`transformer_embeddings.cpp:147-217`): text embedding, fc1, SiLU, fc2.
    fn project_text(&mut self, ids: &[i32]) -> Result<Vec<f32>, EngineError> {
        let h = self.config.hidden_size as usize;
        // SAFETY: as in embedding_rows.
        unsafe {
            let ctx = self.meta.context();
            let gf = g::ggml_new_graph_custom(ctx, MAX_NODES, false);
            let inp = g::ggml_new_tensor_1d(ctx, g::GGML_TYPE_I32, ids.len() as i64);
            g::ggml_set_input(inp);
            let mut cur = g::ggml_get_rows(ctx, self.text_embd, inp);
            cur = g::ggml_mul_mat(ctx, self.text_fc1, cur);
            cur = g::ggml_add(ctx, cur, self.text_fc1_b);
            cur = g::ggml_silu(ctx, cur);
            cur = g::ggml_mul_mat(ctx, self.text_fc2, cur);
            cur = g::ggml_add(ctx, cur, self.text_fc2_b);
            g::ggml_set_output(cur);
            g::ggml_build_forward_expand(gf, cur);
            self.run(
                ctx,
                gf,
                || g::ggml_backend_tensor_set(inp, ids.as_ptr().cast(), 0, ids.len() * 4),
                || {
                    let mut out = vec![0f32; h * ids.len()];
                    g::ggml_backend_tensor_get(cur, out.as_mut_ptr().cast(), 0, out.len() * 4);
                    out
                },
            )
        }
    }

    /// One talker layer stack over `cur` (`transformer_graph_talker.cpp:84-173` and `:271-389`), shared by prefill
    /// and step. Returns the final normed hidden states.
    #[allow(clippy::too_many_arguments)]
    unsafe fn talker_layers(
        &self,
        ctx: Ctx,
        gf: *mut g::ggml_cgraph,
        inp: T,
        n_tokens: i64,
        n_kv_pad: i64,
        pos: T,
        mrope_pos: T,
        mask: T,
        prefill: bool,
        steer: &[(usize, T)],
        layer_indices: &[usize],
        layer_outputs: &mut Vec<(usize, T)>,
    ) -> T {
        let cache = self.cache.as_ref().unwrap();
        self.talker_layers_on(
            ctx,
            gf,
            cache,
            inp,
            n_tokens,
            n_kv_pad,
            pos,
            pos,
            mrope_pos,
            mask,
            prefill,
            steer,
            layer_indices,
            layer_outputs,
        )
    }

    /// [`talker_layers`](Self::talker_layers) over `cache`, each row's keys and values written to cache row
    /// `slots[r]` rather than its position: a batch (#353) interleaves its chunks' rows in one cache.
    #[allow(clippy::too_many_arguments)]
    unsafe fn talker_layers_on(
        &self,
        ctx: Ctx,
        gf: *mut g::ggml_cgraph,
        cache: &Cache,
        inp: T,
        n_tokens: i64,
        n_kv_pad: i64,
        pos: T,
        slots: T,
        mrope_pos: T,
        mask: T,
        prefill: bool,
        steer: &[(usize, T)],
        layer_indices: &[usize],
        layer_outputs: &mut Vec<(usize, T)>,
    ) -> T {
        let c = &self.config;
        let (hd, nh, nkv) = (c.head_dim as i64, c.n_heads as i64, c.n_kv_heads as i64);
        let eps = c.rms_norm_eps;
        let mut sections = c.mrope_section.map(|s| [s[0], s[1], s[2], 0]).unwrap_or([0; 4]);
        let mut inp_l = inp;
        for (il, l) in self.layers.iter().enumerate() {
            let mut cur = g::ggml_mul(ctx, g::ggml_rms_norm(ctx, inp_l, eps), l.attn_norm);
            let packed = !prefill && self.cpu.device.is_cuda();
            let (mut q, mut k, v) = qkv(ctx, l, cur, hd, nh, nkv, n_tokens, packed);
            if !l.attn_q_norm.is_null() {
                q = g::ggml_mul(ctx, g::ggml_rms_norm(ctx, q, eps), l.attn_q_norm);
            }
            if !l.attn_k_norm.is_null() {
                k = g::ggml_mul(ctx, g::ggml_rms_norm(ctx, k, eps), l.attn_k_norm);
            }
            if self.plant == Plant::RopeNormal {
                q = g::ggml_rope_ext(
                    ctx,
                    q,
                    pos,
                    ptr::null_mut(),
                    hd as i32,
                    0,
                    0,
                    c.rope_theta,
                    1.0,
                    0.0,
                    1.0,
                    0.0,
                    0.0,
                );
                k = g::ggml_rope_ext(
                    ctx,
                    k,
                    pos,
                    ptr::null_mut(),
                    hd as i32,
                    0,
                    0,
                    c.rope_theta,
                    1.0,
                    0.0,
                    1.0,
                    0.0,
                    0.0,
                );
            } else if c.mrope_section.is_some() {
                let mode = g::GGML_ROPE_TYPE_MROPE as i32;
                q = g::ggml_rope_multi(
                    ctx,
                    q,
                    mrope_pos,
                    ptr::null_mut(),
                    hd as i32,
                    sections.as_mut_ptr(),
                    mode,
                    0,
                    c.rope_theta,
                    1.0,
                    0.0,
                    1.0,
                    0.0,
                    0.0,
                );
                k = g::ggml_rope_multi(
                    ctx,
                    k,
                    mrope_pos,
                    ptr::null_mut(),
                    hd as i32,
                    sections.as_mut_ptr(),
                    mode,
                    0,
                    c.rope_theta,
                    1.0,
                    0.0,
                    1.0,
                    0.0,
                    0.0,
                );
            } else {
                let mode = g::GGML_ROPE_TYPE_NEOX as i32;
                q = g::ggml_rope_ext(
                    ctx,
                    q,
                    pos,
                    ptr::null_mut(),
                    hd as i32,
                    mode,
                    0,
                    c.rope_theta,
                    1.0,
                    0.0,
                    1.0,
                    0.0,
                    0.0,
                );
                k = g::ggml_rope_ext(
                    ctx,
                    k,
                    pos,
                    ptr::null_mut(),
                    hd as i32,
                    mode,
                    0,
                    c.rope_theta,
                    1.0,
                    0.0,
                    1.0,
                    0.0,
                    0.0,
                );
            }
            let kc = cache.k[il];
            let vc = cache.v[il];
            let kc2 = g::ggml_view_2d(ctx, kc, hd * nkv, cache.n_ctx, (*kc).nb[2], 0);
            let vc2 = g::ggml_view_2d(ctx, vc, hd * nkv, cache.n_ctx, (*vc).nb[2], 0);
            let k2 = g::ggml_view_2d(ctx, k, hd * nkv, n_tokens, (*k).nb[2], 0);
            let v2 = g::ggml_view_2d(ctx, v, hd * nkv, n_tokens, (*v).nb[2], 0);
            g::ggml_build_forward_expand(gf, g::ggml_set_rows(ctx, kc2, k2, slots));
            g::ggml_build_forward_expand(gf, g::ggml_set_rows(ctx, vc2, v2, slots));
            let kk = g::ggml_view_3d(ctx, kc, hd, nkv, n_kv_pad, (*kc).nb[1], (*kc).nb[2], 0);
            let vv = g::ggml_view_3d(ctx, vc, hd, nkv, n_kv_pad, (*vc).nb[1], (*vc).nb[2], 0);
            let qq = g::ggml_permute(ctx, q, 0, 2, 1, 3);
            let kk = g::ggml_permute(ctx, kk, 0, 2, 1, 3);
            let vv = g::ggml_permute(ctx, vv, 0, 2, 1, 3);
            let fa = g::ggml_flash_attn_ext(ctx, qq, kk, vv, mask, 1.0 / (hd as f32).sqrt(), 0.0, 0.0);
            if prefill {
                g::ggml_flash_attn_ext_set_prec(fa, g::GGML_PREC_F32);
            }
            cur = g::ggml_cont_2d(ctx, fa, nh * hd, n_tokens);
            cur = g::ggml_mul_mat(ctx, l.attn_output, cur);
            cur = g::ggml_add(ctx, cur, inp_l);
            let inp_ff = cur;
            cur = g::ggml_mul(ctx, g::ggml_rms_norm(ctx, inp_ff, eps), l.ffn_norm);
            let gate = g::ggml_mul_mat(ctx, l.ffn_gate, cur);
            let up = g::ggml_mul_mat(ctx, l.ffn_up, cur);
            cur = g::ggml_swiglu_split(ctx, gate, up);
            cur = ffn_down(ctx, l.ffn_down, cur);
            inp_l = g::ggml_add(ctx, cur, inp_ff);
            // Steering: one add at the block's output, after its residual add, broadcast over every position. A layer
            // with no vector gets no node.
            if let Some(&(_, v)) = steer.iter().find(|(layer, _)| *layer == il) {
                inp_l = g::ggml_add(ctx, inp_l, v);
            }
            if layer_indices.contains(&il) && self.plant != Plant::LayerCaptureMissingExport {
                g::ggml_set_output(inp_l);
                let label = if self.plant == Plant::LayerCaptureShift {
                    il + 1
                } else {
                    il
                };
                layer_outputs.push((label, inp_l));
            }
        }
        g::ggml_mul(ctx, g::ggml_rms_norm(ctx, inp_l, eps), self.output_norm)
    }

    /// The steering rows a request adds, scaled, by layer: none for `None`. Refuses steering this talker cannot take.
    fn steer_rows(&self, steer: Option<&Steering>) -> Result<Vec<(usize, Vec<f32>)>, EngineError> {
        let Some(s) = steer else {
            return Ok(Vec::new());
        };
        self.check_steer(s)?;
        let rows: Vec<(usize, Vec<f32>)> = s.scaled().into_iter().map(|(l, v)| (l as usize, v)).collect();
        let n = self.config.n_layers as usize;
        Ok(match self.plant {
            Plant::SteerLayerShift => rows
                .into_iter()
                .map(|(l, v)| (l + 1, v))
                .filter(|(l, _)| *l < n)
                .collect(),
            Plant::SteerNextLayerToo => rows
                .into_iter()
                .flat_map(|(l, v)| [(l, v.clone()), (l + 1, v)])
                .filter(|(l, _)| *l < n)
                .collect(),
            _ => rows,
        })
    }

    /// One graph input per steered layer, each a row of the hidden size. Set with [`set_steer`](Self::set_steer).
    /// None under the planted missing add, so the graph is the unsteered one.
    unsafe fn steer_inputs(&self, ctx: Ctx, rows: &[(usize, Vec<f32>)]) -> Vec<(usize, T)> {
        if self.plant == Plant::SteerAddMissing {
            return Vec::new();
        }
        rows.iter()
            .map(|(l, _)| {
                let t = g::ggml_new_tensor_1d(ctx, g::GGML_TYPE_F32, self.config.hidden_size as i64);
                g::ggml_set_input(t);
                (*l, t)
            })
            .collect()
    }

    /// Fills the inputs [`steer_inputs`](Self::steer_inputs) made.
    unsafe fn set_steer(inputs: &[(usize, T)], rows: &[(usize, Vec<f32>)]) {
        for ((_, t), (_, v)) in inputs.iter().zip(rows) {
            g::ggml_backend_tensor_set(*t, v.as_ptr().cast(), 0, v.len() * 4);
        }
    }

    /// Positions, M-RoPE positions and the F16 causal mask as `forward_prefill` and `forward_step_internal` fill
    /// them.
    unsafe fn set_positions(&self, pos: T, mrope_pos: T, mask: T, n_past: i64, n_tokens: i64, n_kv_pad: i64) {
        let p: Vec<i32> = (0..n_tokens).map(|i| (n_past + i) as i32).collect();
        g::ggml_backend_tensor_set(pos, p.as_ptr().cast(), 0, p.len() * 4);
        if !mrope_pos.is_null() {
            let mut m = vec![0i32; 4 * n_tokens as usize];
            for (i, &v) in p.iter().enumerate() {
                m[i] = v;
                m[i + n_tokens as usize] = v;
                m[i + 2 * n_tokens as usize] = v;
            }
            g::ggml_backend_tensor_set(mrope_pos, m.as_ptr().cast(), 0, m.len() * 4);
        }
        let zero = g::ggml_fp32_to_fp16(0.0);
        let neg = g::ggml_fp32_to_fp16(f32::NEG_INFINITY);
        let mut mk = vec![neg; (n_tokens * n_kv_pad) as usize];
        for q in 0..n_tokens {
            let last = (n_past + q).min(n_kv_pad - 1);
            for k in 0..=last {
                mk[(q * n_kv_pad + k) as usize] = zero;
            }
        }
        g::ggml_backend_tensor_set(mask, mk.as_ptr().cast(), 0, mk.len() * 2);
    }

    fn n_kv_pad(&self, n_past: i64, n_tokens: i64) -> i64 {
        let n_ctx = self.cache.as_ref().unwrap().n_ctx;
        n_ctx.min(ggtts_ggml_sys::pad_to(n_past + n_tokens, 256))
    }

    unsafe fn talker_inputs(&self, ctx: Ctx, n_tokens: i64, n_kv_pad: i64) -> (T, T, T) {
        let pos = g::ggml_new_tensor_1d(ctx, g::GGML_TYPE_I32, n_tokens);
        g::ggml_set_input(pos);
        // An input the graph does not use must not exist: setting it would abort inside ggml.
        let mrope_pos = if self.config.mrope_section.is_some() && self.plant != Plant::RopeNormal {
            let t = g::ggml_new_tensor_1d(ctx, g::GGML_TYPE_I32, 4 * n_tokens);
            g::ggml_set_input(t);
            t
        } else {
            ptr::null_mut()
        };
        let mask = g::ggml_new_tensor_2d(ctx, g::GGML_TYPE_F16, n_kv_pad, n_tokens);
        g::ggml_set_input(mask);
        (pos, mrope_pos, mask)
    }

    /// `forward_prefill` from position 0: returns the last row's codec logits and hidden state.
    fn talker_prefill(
        &mut self,
        embd: &[f32],
        n_tokens: i64,
        steer: &[(usize, Vec<f32>)],
        layer_indices: &[usize],
    ) -> Result<TalkerOutput, EngineError> {
        self.talker_prefill_rows(embd, n_tokens, steer, false, layer_indices)
    }

    /// [`talker_prefill`](Self::talker_prefill), returning every row's hidden state when `all_rows`.
    fn talker_prefill_rows(
        &mut self,
        embd: &[f32],
        n_tokens: i64,
        steer: &[(usize, Vec<f32>)],
        all_rows: bool,
        layer_indices: &[usize],
    ) -> Result<TalkerOutput, EngineError> {
        let h = self.config.hidden_size as i64;
        let vocab = self.config.codec_vocab_size as usize;
        let n_kv_pad = self.n_kv_pad(0, n_tokens);
        // SAFETY: graph tensors are live in ctx until run() frees it; inputs are set after allocation.
        unsafe {
            let ctx = self.meta.context();
            let gf = g::ggml_new_graph_custom(ctx, MAX_NODES, false);
            let inp = g::ggml_new_tensor_2d(ctx, g::GGML_TYPE_F32, h, n_tokens);
            g::ggml_set_input(inp);
            let (pos, mrope_pos, mask) = self.talker_inputs(ctx, n_tokens, n_kv_pad);
            let steer_in = self.steer_inputs(ctx, steer);
            let mut layer_tensors = Vec::new();
            let hidden = self.talker_layers(
                ctx,
                gf,
                inp,
                n_tokens,
                n_kv_pad,
                pos,
                mrope_pos,
                mask,
                true,
                &steer_in,
                layer_indices,
                &mut layer_tensors,
            );
            for (_, tensor) in &layer_tensors {
                g::ggml_set_output(*tensor);
            }
            g::ggml_set_output(hidden);
            let logits = g::ggml_mul_mat(ctx, self.codec_head, hidden);
            g::ggml_set_output(logits);
            g::ggml_build_forward_expand(gf, logits);
            self.run(
                ctx,
                gf,
                || {
                    g::ggml_backend_tensor_set(inp, embd.as_ptr().cast(), 0, embd.len() * 4);
                    self.set_positions(pos, mrope_pos, mask, 0, n_tokens, n_kv_pad);
                    Self::set_steer(&steer_in, steer);
                },
                || {
                    let mut l = vec![0f32; vocab];
                    g::ggml_backend_tensor_get(
                        logits,
                        l.as_mut_ptr().cast(),
                        (n_tokens as usize - 1) * vocab * 4,
                        vocab * 4,
                    );
                    let first = if all_rows { 0 } else { n_tokens as usize - 1 };
                    let mut hid = vec![0f32; (n_tokens as usize - first) * h as usize];
                    g::ggml_backend_tensor_get(hidden, hid.as_mut_ptr().cast(), first * h as usize * 4, hid.len() * 4);
                    let mut layers = Vec::with_capacity(layer_tensors.len());
                    let row = if self.plant == Plant::LayerCaptureWrongPrefillRow {
                        (n_tokens as usize - 1).saturating_sub(1)
                    } else {
                        n_tokens as usize - 1
                    };
                    for &(layer, tensor) in &layer_tensors {
                        let mut values = vec![0f32; h as usize];
                        g::ggml_backend_tensor_get(
                            tensor,
                            values.as_mut_ptr().cast(),
                            row * h as usize * 4,
                            values.len() * 4,
                        );
                        layers.push((layer, values));
                    }
                    (l, hid, layers)
                },
            )
        }
    }

    /// The talker's final hidden state (after its output norm) for every row of a prefill of `embd`, `n_tokens` rows
    /// of the hidden size, from position 0, under `steer`. The prefill graph [`generate_steered`](Self::generate_steered)
    /// runs, on given rows instead of a composed prompt: for checking the talker against a reference.
    pub fn prefill_hidden(
        &mut self,
        embd: &[f32],
        n_tokens: usize,
        steer: Option<&Steering>,
    ) -> Result<Vec<f32>, EngineError> {
        let h = self.config.hidden_size as usize;
        if n_tokens == 0 || embd.len() != n_tokens * h {
            return Err(err(format!(
                "a prefill of {n_tokens} rows of {h} needs {} values, not {}",
                n_tokens * h,
                embd.len()
            )));
        }
        let rows = self.steer_rows(steer)?;
        let c = self.config.clone();
        let required = n_tokens as i64 + 8;
        if self.cache.as_ref().is_none_or(|k| k.n_ctx < required) {
            self.cache = None;
            self.cache = Some(self.new_cache(
                g::GGML_TYPE_F16,
                [c.head_dim as i64, c.n_kv_heads as i64, required],
                c.n_layers as usize,
                required,
            )?);
        }
        Ok(self.talker_prefill_rows(embd, n_tokens as i64, &rows, true, &[])?.1)
    }

    /// The number of nodes in the talker's prefill graph for `n_tokens` rows under `steer`. Test builds only: it
    /// shows that an unsteered graph has no steering node and a steered one has one per layer.
    #[cfg(feature = "plant")]
    pub fn prefill_graph_nodes(&mut self, n_tokens: usize, steer: Option<&Steering>) -> Result<i32, EngineError> {
        let rows = self.steer_rows(steer)?;
        let c = self.config.clone();
        let required = n_tokens as i64 + 8;
        if self.cache.as_ref().is_none_or(|k| k.n_ctx < required) {
            self.cache = None;
            self.cache = Some(self.new_cache(
                g::GGML_TYPE_F16,
                [c.head_dim as i64, c.n_kv_heads as i64, required],
                c.n_layers as usize,
                required,
            )?);
        }
        let n_tokens = n_tokens as i64;
        let h = c.hidden_size as i64;
        let n_kv_pad = self.n_kv_pad(0, n_tokens);
        // SAFETY: the graph is built and counted, never allocated or run; the context is freed before return.
        unsafe {
            let ctx = self.meta.context();
            let gf = g::ggml_new_graph_custom(ctx, MAX_NODES, false);
            let inp = g::ggml_new_tensor_2d(ctx, g::GGML_TYPE_F32, h, n_tokens);
            let (pos, mrope_pos, mask) = self.talker_inputs(ctx, n_tokens, n_kv_pad);
            let steer_in = self.steer_inputs(ctx, &rows);
            let mut layer_tensors = Vec::new();
            let hidden = self.talker_layers(
                ctx,
                gf,
                inp,
                n_tokens,
                n_kv_pad,
                pos,
                mrope_pos,
                mask,
                true,
                &steer_in,
                &[],
                &mut layer_tensors,
            );
            let logits = g::ggml_mul_mat(ctx, self.codec_head, hidden);
            g::ggml_build_forward_expand(gf, logits);
            let n = g::ggml_graph_n_nodes(gf);
            g::ggml_free(ctx);
            Ok(n)
        }
    }

    /// `forward_step_internal` with frame codes and an overlay row (`build_step_graph`, `use_frame_codes`).
    fn talker_step(
        &mut self,
        codes: &[i32],
        overlay: &[f32],
        n_past: i64,
        steer: &[(usize, Vec<f32>)],
        layer_indices: &[usize],
    ) -> Result<TalkerOutput, EngineError> {
        let h = self.config.hidden_size as i64;
        let vocab = self.config.codec_vocab_size as usize;
        let ncb = self.config.n_codebooks as i64;
        let n_kv_pad = self.n_kv_pad(n_past, 1);
        if n_past + 1 > self.cache.as_ref().unwrap().n_ctx {
            return Err(err("context length exceeded"));
        }
        if steer.is_empty() && layer_indices.is_empty() {
            if let Some(out) = self.talker_step_replayed(codes, overlay, n_past, n_kv_pad)? {
                return Ok(out);
            }
        }
        // SAFETY: as in talker_prefill.
        unsafe {
            let ctx = self.meta.context();
            let gf = g::ggml_new_graph_custom(ctx, MAX_NODES, false);
            let inp_codes = g::ggml_new_tensor_1d(ctx, g::GGML_TYPE_I32, ncb);
            g::ggml_set_input(inp_codes);
            let inp_overlay = g::ggml_new_tensor_2d(ctx, g::GGML_TYPE_F32, h, 1);
            g::ggml_set_input(inp_overlay);
            let idx = g::ggml_view_1d(ctx, inp_codes, 1, 0);
            let mut cur = g::ggml_reshape_2d(ctx, g::ggml_get_rows(ctx, self.codec_embd, idx), h, 1);
            for cb in 1..ncb as usize {
                let idx = g::ggml_view_1d(ctx, inp_codes, 1, cb * 4);
                let e = g::ggml_reshape_2d(ctx, g::ggml_get_rows(ctx, self.cp_embd[cb - 1], idx), h, 1);
                cur = g::ggml_add(ctx, cur, e);
            }
            cur = g::ggml_add(ctx, cur, inp_overlay);
            let (pos, mrope_pos, mask) = self.talker_inputs(ctx, 1, n_kv_pad);
            let steer_in = self.steer_inputs(ctx, steer);
            let mut layer_tensors = Vec::new();
            let hidden = self.talker_layers(
                ctx,
                gf,
                cur,
                1,
                n_kv_pad,
                pos,
                mrope_pos,
                mask,
                false,
                &steer_in,
                layer_indices,
                &mut layer_tensors,
            );
            for (_, tensor) in &layer_tensors {
                g::ggml_set_output(*tensor);
            }
            g::ggml_set_output(hidden);
            let logits = g::ggml_mul_mat(ctx, self.codec_head, hidden);
            g::ggml_set_output(logits);
            g::ggml_build_forward_expand(gf, logits);
            self.run(
                ctx,
                gf,
                || {
                    g::ggml_backend_tensor_set(inp_codes, codes.as_ptr().cast(), 0, codes.len() * 4);
                    g::ggml_backend_tensor_set(inp_overlay, overlay.as_ptr().cast(), 0, overlay.len() * 4);
                    self.set_positions(pos, mrope_pos, mask, n_past, 1, n_kv_pad);
                    Self::set_steer(&steer_in, steer);
                },
                || {
                    let mut l = vec![0f32; vocab];
                    g::ggml_backend_tensor_get(logits, l.as_mut_ptr().cast(), 0, vocab * 4);
                    let mut hid = vec![0f32; h as usize];
                    g::ggml_backend_tensor_get(hidden, hid.as_mut_ptr().cast(), 0, h as usize * 4);
                    let mut layers = Vec::with_capacity(layer_tensors.len());
                    for &(layer, tensor) in &layer_tensors {
                        let mut values = vec![0f32; h as usize];
                        g::ggml_backend_tensor_get(tensor, values.as_mut_ptr().cast(), 0, values.len() * 4);
                        layers.push((layer, values));
                    }
                    (l, hid, layers)
                },
            )
        }
    }

    /// The code predictor's layer stack (`transformer_graph_code_pred.cpp:242-321`, `:439-549`).
    unsafe fn cp_layers(&self, ctx: Ctx, gf: *mut g::ggml_cgraph, inp: T, n_tokens: i64, pos: T, mask: T) -> T {
        let n_view = self.cp_cache.as_ref().unwrap().n_ctx;
        self.cp_layers_at(ctx, gf, inp, n_tokens, pos, pos, n_view, mask)
    }

    /// [`cp_layers`](Self::cp_layers) with each row's keys and values written to cache slot `slots[r]` rather than
    /// its position, and attention over the first `n_view` slots (`mask` is `n_view` wide): a tree pass's nodes
    /// (#724) share positions, so each writes its own slot past [`CODE_PRED_CTX`].
    #[allow(clippy::too_many_arguments)]
    unsafe fn cp_layers_at(
        &self,
        ctx: Ctx,
        gf: *mut g::ggml_cgraph,
        inp: T,
        n_tokens: i64,
        pos: T,
        slots: T,
        n_view: i64,
        mask: T,
    ) -> T {
        let cache = self.cp_cache.as_ref().unwrap();
        self.cp_layers_on(ctx, gf, cache, inp, n_tokens, pos, slots, n_view, mask)
    }

    /// [`cp_layers_at`](Self::cp_layers_at) over `cache`: a batch (#353) runs its rows over its own cache.
    #[allow(clippy::too_many_arguments)]
    unsafe fn cp_layers_on(
        &self,
        ctx: Ctx,
        gf: *mut g::ggml_cgraph,
        cache: &Cache,
        inp: T,
        n_tokens: i64,
        pos: T,
        slots: T,
        n_view: i64,
        mask: T,
    ) -> T {
        let c = &self.config;
        let (hd, nh, nkv) = (c.cp_head_dim as i64, c.cp_n_heads as i64, c.cp_n_kv_heads as i64);
        let eps = c.cp_rms_norm_eps;
        let neox = g::GGML_ROPE_TYPE_NEOX as i32;
        let mut inp_l = inp;
        for (il, l) in self.cp_layers.iter().enumerate() {
            let mut cur = g::ggml_mul(ctx, g::ggml_rms_norm(ctx, inp_l, eps), l.attn_norm);
            let packed = n_tokens == 1 && self.cpu.device.is_cuda();
            let (mut q, mut k, v) = qkv(ctx, l, cur, hd, nh, nkv, n_tokens, packed);
            if !l.attn_q_norm.is_null() {
                q = g::ggml_mul(ctx, g::ggml_rms_norm(ctx, q, eps), l.attn_q_norm);
            }
            if !l.attn_k_norm.is_null() {
                k = g::ggml_mul(ctx, g::ggml_rms_norm(ctx, k, eps), l.attn_k_norm);
            }
            q = g::ggml_rope_ext(
                ctx,
                q,
                pos,
                ptr::null_mut(),
                hd as i32,
                neox,
                0,
                c.cp_rope_theta,
                1.0,
                0.0,
                1.0,
                0.0,
                0.0,
            );
            k = g::ggml_rope_ext(
                ctx,
                k,
                pos,
                ptr::null_mut(),
                hd as i32,
                neox,
                0,
                c.cp_rope_theta,
                1.0,
                0.0,
                1.0,
                0.0,
                0.0,
            );
            let kc = cache.k[il];
            let vc = cache.v[il];
            let kcache = g::ggml_cont(ctx, g::ggml_permute(ctx, k, 0, 2, 1, 3));
            let vcache = g::ggml_cont(ctx, g::ggml_permute(ctx, v, 0, 2, 1, 3));
            g::ggml_build_forward_expand(gf, g::ggml_set_rows(ctx, kc, kcache, slots));
            g::ggml_build_forward_expand(gf, g::ggml_set_rows(ctx, vc, vcache, slots));
            let kfull = g::ggml_view_3d(ctx, kc, hd, n_view, nkv, (*kc).nb[1], (*kc).nb[2], 0);
            let vfull = g::ggml_view_3d(ctx, vc, hd, n_view, nkv, (*vc).nb[1], (*vc).nb[2], 0);
            let qq = g::ggml_permute(ctx, q, 0, 2, 1, 3);
            let fa = g::ggml_flash_attn_ext(ctx, qq, kfull, vfull, mask, 1.0 / (hd as f32).sqrt(), 0.0, 0.0);
            g::ggml_flash_attn_ext_set_prec(fa, g::GGML_PREC_F32);
            cur = g::ggml_reshape_2d(ctx, fa, nh * hd, n_tokens);
            cur = g::ggml_mul_mat(ctx, l.attn_output, cur);
            cur = g::ggml_add(ctx, cur, inp_l);
            let inp_ff = cur;
            cur = g::ggml_mul(ctx, g::ggml_rms_norm(ctx, inp_ff, eps), l.ffn_norm);
            let gate = g::ggml_mul_mat(ctx, l.ffn_gate, cur);
            let up = g::ggml_mul_mat(ctx, l.ffn_up, cur);
            cur = g::ggml_swiglu_split(ctx, gate, up);
            cur = ffn_down(ctx, l.ffn_down, cur);
            inp_l = g::ggml_add(ctx, cur, inp_ff);
        }
        g::ggml_mul(ctx, g::ggml_rms_norm(ctx, inp_l, eps), self.cp_output_norm)
    }

    unsafe fn small_to_mtp(&self, ctx: Ctx, cur: T) -> T {
        if self.cp_small_to_mtp.is_null() {
            return cur;
        }
        let mut cur = g::ggml_mul_mat(ctx, self.cp_small_to_mtp, cur);
        if !self.cp_small_to_mtp_b.is_null() {
            let b = g::ggml_reshape_2d(ctx, self.cp_small_to_mtp_b, self.config.cp_hidden_size as i64, 1);
            cur = g::ggml_add(ctx, cur, g::ggml_repeat(ctx, b, cur));
        }
        cur
    }

    /// CPU threads for the default code predictor's computes (#585): none runs it on the load's threads. The
    /// predictor's step is about 190 small nodes, and on a phone one thread can beat four. Every other compute (the
    /// talker step, the speculative verify) sets the load's threads again before it runs.
    pub fn set_cp_threads(&mut self, threads: Option<i32>) {
        self.cp_threads = threads.filter(|n| *n > 0);
    }

    /// Run the talker step, the code predictor and the batched step on one persistent CPU threadpool of the load's
    /// threads (#593, `load.cpu_threadpool` `persistent`), or on a disposable pool per compute, ggml's default. The
    /// code predictor's fewer threads ([`set_cp_threads`](Self::set_cp_threads)) run on that many of the pool's.
    /// Exact: the codes do not depend on it.
    pub fn set_persistent_pool(&mut self, persistent: bool) -> Result<(), EngineError> {
        // #986: on Android the talker's workers keep off the biggest core, so its computing thread has it alone.
        self.cpu
            .set_persistent_pool_placed(persistent, cfg!(target_os = "android"))
    }

    /// The persistent pool's threads, if one is attached ([`set_persistent_pool`](Self::set_persistent_pool)).
    pub fn pool_threads(&self) -> Option<i32> {
        self.cpu.pool_threads()
    }

    /// `predict_codes_autoregressive`: codebooks 1 to 15 for one frame, drawing from the shared stream, on
    /// [`set_cp_threads`](Self::set_cp_threads)'s threads when given.
    fn predict_codes(
        &mut self,
        hidden: &[f32],
        cb0: i32,
        sampling: Sampling,
        rng: &mut Philox,
        cancel: Option<&ggtts_core::cancel::CancelSignal>,
    ) -> Result<Option<Vec<i32>>, EngineError> {
        let Some(n) = self.cp_threads else {
            return self.predict_codes_on_threads(hidden, cb0, sampling, rng, cancel);
        };
        let load = self.cpu.threads;
        self.cpu.threads = n.min(load);
        let r = self.predict_codes_on_threads(hidden, cb0, sampling, rng, cancel);
        self.cpu.threads = load;
        r
    }

    fn predict_codes_on_threads(
        &mut self,
        hidden: &[f32],
        cb0: i32,
        sampling: Sampling,
        rng: &mut Philox,
        cancel: Option<&ggtts_core::cancel::CancelSignal>,
    ) -> Result<Option<Vec<i32>>, EngineError> {
        if cancel.is_some_and(|signal| signal.is_cancelled()) {
            return Ok(None);
        }
        if self.cp_replay.is_none() && self.cp_replay_off.is_none() {
            if std::env::var("GGTTS_CP_REPLAY").is_ok_and(|v| v == "0") {
                self.cp_replay_off = Some("GGTTS_CP_REPLAY=0".into());
            } else {
                // SAFETY: builds graphs over this model's live weights and cache.
                match unsafe { self.build_cp_replay() } {
                    Ok(r) => self.cp_replay = Some(r),
                    Err(why) => self.cp_replay_off = Some(why),
                }
            }
        }
        if self.cp_replay.is_some() {
            return self.predict_codes_replayed(hidden, cb0, sampling, rng, cancel);
        }
        let c = self.config.clone();
        let h = c.hidden_size as i64;
        let vocab = c.cp_vocab_size as usize;
        let n_ctx = CODE_PRED_CTX;
        let zero = unsafe { g::ggml_fp32_to_fp16(0.0) };
        let neg = unsafe { g::ggml_fp32_to_fp16(f32::NEG_INFINITY) };
        let mut out = vec![0i32; (c.n_codebooks - 1) as usize];

        // Prefill: [hidden; codec_embd[cb0]] at positions 0 and 1.
        let prefill_watch = crate::timers::Stopwatch::start();
        // SAFETY: as in talker_prefill.
        let mut logits = unsafe {
            let ctx = self.cp_meta.context();
            let gf = g::ggml_new_graph_custom(ctx, CODE_PRED_MAX_NODES, false);
            let inp_hidden = g::ggml_new_tensor_1d(ctx, g::GGML_TYPE_F32, h);
            g::ggml_set_input(inp_hidden);
            let inp_cb0 = g::ggml_new_tensor_1d(ctx, g::GGML_TYPE_I32, 1);
            g::ggml_set_input(inp_cb0);
            let pos = g::ggml_new_tensor_1d(ctx, g::GGML_TYPE_I32, 2);
            g::ggml_set_input(pos);
            let mask = g::ggml_new_tensor_2d(ctx, g::GGML_TYPE_F16, n_ctx, 2);
            g::ggml_set_input(mask);
            let hid2 = g::ggml_reshape_2d(ctx, inp_hidden, h, 1);
            let cb0_2d = g::ggml_reshape_2d(ctx, g::ggml_get_rows(ctx, self.codec_embd, inp_cb0), h, 1);
            let cur = g::ggml_concat(ctx, hid2, cb0_2d, 1);
            let cur = self.small_to_mtp(ctx, cur);
            let cur = self.cp_layers(ctx, gf, cur, 2, pos, mask);
            let hs = c.cp_hidden_size as i64;
            let last = g::ggml_view_2d(ctx, cur, hs, 1, (*cur).nb[1], hs as usize * 4);
            let logits = g::ggml_mul_mat(ctx, self.cp_head[0], last);
            g::ggml_set_output(logits);
            g::ggml_build_forward_expand(gf, logits);
            let mut m = vec![neg; 2 * n_ctx as usize];
            m[0] = zero;
            m[n_ctx as usize] = zero;
            m[n_ctx as usize + 1] = zero;
            self.run(
                ctx,
                gf,
                || {
                    g::ggml_backend_tensor_set(inp_hidden, hidden.as_ptr().cast(), 0, hidden.len() * 4);
                    g::ggml_backend_tensor_set(inp_cb0, (&cb0 as *const i32).cast(), 0, 4);
                    let p = [0i32, 1];
                    g::ggml_backend_tensor_set(pos, p.as_ptr().cast(), 0, 8);
                    g::ggml_backend_tensor_set(mask, m.as_ptr().cast(), 0, m.len() * 2);
                },
                || {
                    let mut l = vec![0f32; vocab];
                    g::ggml_backend_tensor_get(logits, l.as_mut_ptr().cast(), 0, vocab * 4);
                    l
                },
            )?
        };
        self.cp_prefill_ns = Some(prefill_watch.ns());
        out[0] = sample_top_k_p(&mut logits, sampling.subtalker(), rng);

        for step in 1..out.len() {
            if cancel.is_some_and(|signal| signal.is_cancelled()) {
                return Ok(None);
            }
            let n_past = step as i32 + 1;
            // SAFETY: as in talker_prefill.
            let mut logits = unsafe {
                let ctx = self.cp_meta.context();
                let gf = g::ggml_new_graph_custom(ctx, CODE_PRED_MAX_NODES, false);
                let inp_code = g::ggml_new_tensor_1d(ctx, g::GGML_TYPE_I32, 1);
                g::ggml_set_input(inp_code);
                let pos = g::ggml_new_tensor_1d(ctx, g::GGML_TYPE_I32, 1);
                g::ggml_set_input(pos);
                let mask = g::ggml_new_tensor_2d(ctx, g::GGML_TYPE_F16, n_ctx, 1);
                g::ggml_set_input(mask);
                let cur = g::ggml_reshape_2d(ctx, g::ggml_get_rows(ctx, self.cp_embd[step - 1], inp_code), h, 1);
                let cur = self.small_to_mtp(ctx, cur);
                let cur = self.cp_layers(ctx, gf, cur, 1, pos, mask);
                let logits = g::ggml_mul_mat(ctx, self.cp_head[step], cur);
                g::ggml_set_output(logits);
                g::ggml_build_forward_expand(gf, logits);
                let mut m = vec![neg; n_ctx as usize];
                let max_unmasked = (n_ctx as i32 - 1).min(step as i32 + 1);
                for x in m.iter_mut().take(max_unmasked as usize + 1) {
                    *x = zero;
                }
                let prev = out[step - 1];
                self.run(
                    ctx,
                    gf,
                    || {
                        g::ggml_backend_tensor_set(inp_code, (&prev as *const i32).cast(), 0, 4);
                        g::ggml_backend_tensor_set(pos, (&n_past as *const i32).cast(), 0, 4);
                        g::ggml_backend_tensor_set(mask, m.as_ptr().cast(), 0, m.len() * 2);
                    },
                    || {
                        let mut l = vec![0f32; vocab];
                        g::ggml_backend_tensor_get(logits, l.as_mut_ptr().cast(), 0, vocab * 4);
                        l
                    },
                )?
            };
            out[step] = sample_top_k_p(&mut logits, sampling.subtalker(), rng);
        }
        if cancel.is_some_and(|signal| signal.is_cancelled()) {
            return Ok(None);
        }
        Ok(Some(out))
    }

    /// The CPU scheduler this model's graphs run through, for a profiler that observes its nodes
    /// (`examples/cp_profile.rs`). A replayed graph runs on the backend directly and is never seen by it.
    #[doc(hidden)]
    pub fn cpu_sched(&self) -> g::ggml_backend_sched_t {
        self.cpu.sched
    }

    /// The code predictor's prefill for the speculative predictor (#594): the graph
    /// [`predict_codes`](Self::predict_codes) runs, which also returns the last row's hidden state (after the output
    /// norm, before the head) for a drafter. Codebook 1's logits and that hidden row.
    pub fn cp_prefill_with_hidden(&mut self, hidden: &[f32], cb0: i32) -> Result<(Vec<f32>, Vec<f32>), EngineError> {
        let c = self.config.clone();
        let h = c.hidden_size as i64;
        let hs = c.cp_hidden_size as i64;
        let vocab = c.cp_vocab_size as usize;
        let n_ctx = CODE_PRED_CTX;
        let zero = unsafe { g::ggml_fp32_to_fp16(0.0) };
        let neg = unsafe { g::ggml_fp32_to_fp16(f32::NEG_INFINITY) };
        // SAFETY: as in talker_prefill.
        unsafe {
            let ctx = self.cp_meta.context();
            let gf = g::ggml_new_graph_custom(ctx, CODE_PRED_MAX_NODES, false);
            let inp_hidden = g::ggml_new_tensor_1d(ctx, g::GGML_TYPE_F32, h);
            g::ggml_set_input(inp_hidden);
            let inp_cb0 = g::ggml_new_tensor_1d(ctx, g::GGML_TYPE_I32, 1);
            g::ggml_set_input(inp_cb0);
            let pos = g::ggml_new_tensor_1d(ctx, g::GGML_TYPE_I32, 2);
            g::ggml_set_input(pos);
            let mask = g::ggml_new_tensor_2d(ctx, g::GGML_TYPE_F16, n_ctx, 2);
            g::ggml_set_input(mask);
            let hid2 = g::ggml_reshape_2d(ctx, inp_hidden, h, 1);
            let cb0_2d = g::ggml_reshape_2d(ctx, g::ggml_get_rows(ctx, self.codec_embd, inp_cb0), h, 1);
            let cur = g::ggml_concat(ctx, hid2, cb0_2d, 1);
            let cur = self.small_to_mtp(ctx, cur);
            let cur = self.cp_layers(ctx, gf, cur, 2, pos, mask);
            let last = g::ggml_view_2d(ctx, cur, hs, 1, (*cur).nb[1], hs as usize * 4);
            let logits = g::ggml_mul_mat(ctx, self.cp_head[0], last);
            g::ggml_set_output(logits);
            g::ggml_set_output(cur);
            g::ggml_build_forward_expand(gf, logits);
            let mut m = vec![neg; 2 * n_ctx as usize];
            m[0] = zero;
            m[n_ctx as usize] = zero;
            m[n_ctx as usize + 1] = zero;
            self.run(
                ctx,
                gf,
                || {
                    g::ggml_backend_tensor_set(inp_hidden, hidden.as_ptr().cast(), 0, hidden.len() * 4);
                    g::ggml_backend_tensor_set(inp_cb0, (&cb0 as *const i32).cast(), 0, 4);
                    let p = [0i32, 1];
                    g::ggml_backend_tensor_set(pos, p.as_ptr().cast(), 0, 8);
                    g::ggml_backend_tensor_set(mask, m.as_ptr().cast(), 0, m.len() * 2);
                },
                || {
                    let mut l = vec![0f32; vocab];
                    g::ggml_backend_tensor_get(logits, l.as_mut_ptr().cast(), 0, vocab * 4);
                    let mut row = vec![0f32; hs as usize];
                    g::ggml_backend_tensor_get(cur, row.as_mut_ptr().cast(), hs as usize * 4, hs as usize * 4);
                    (l, row)
                },
            )
        }
    }

    /// One verify pass of the speculative predictor (#594): `inputs.len()` rows in one graph, so the predictor's
    /// weights are read once for all of them. Indices are into the frame's 15 residual codes (`out[0]` is codebook 1).
    /// Row `j` feeds `inputs[j]` (row 0 `out[first - 1]`, the rest drafts of `out[first ..]`) at position
    /// `first + 1 + j`, embedded with table `first - 1 + j`, and gives the logits of `out[first + j]` from head
    /// `first + j`: what the step graph of [`predict_codes`](Self::predict_codes) gives one row at a time. Rows past a rejected draft are written to the cache and overwritten by the next
    /// pass, which the causal mask keeps them out of until then. Each row's logits, and each row's hidden state.
    pub fn cp_verify(&mut self, first: usize, inputs: &[i32]) -> Result<(Rows, Rows), EngineError> {
        let c = self.config.clone();
        let k = inputs.len();
        let last_codebook = (c.n_codebooks - 1) as usize;
        if k == 0 || first == 0 || first + k > last_codebook {
            return Err(err(format!(
                "a verify pass covers codebooks 1 to {last_codebook}, not {first} to {}",
                first + k
            )));
        }
        let h = c.hidden_size as i64;
        let hs = c.cp_hidden_size as i64;
        let vocab = c.cp_vocab_size as usize;
        let n_ctx = CODE_PRED_CTX;
        let zero = unsafe { g::ggml_fp32_to_fp16(0.0) };
        let neg = unsafe { g::ggml_fp32_to_fp16(f32::NEG_INFINITY) };
        // SAFETY: as in talker_prefill.
        unsafe {
            let ctx = self.cp_meta.context();
            let gf = g::ggml_new_graph_custom(ctx, CODE_PRED_MAX_NODES, false);
            let mut codes = Vec::with_capacity(k);
            let mut cur: T = ptr::null_mut();
            for j in 0..k {
                let code = g::ggml_new_tensor_1d(ctx, g::GGML_TYPE_I32, 1);
                g::ggml_set_input(code);
                codes.push(code);
                let row = g::ggml_reshape_2d(ctx, g::ggml_get_rows(ctx, self.cp_embd[first - 1 + j], code), h, 1);
                cur = if j == 0 { row } else { g::ggml_concat(ctx, cur, row, 1) };
            }
            let pos = g::ggml_new_tensor_1d(ctx, g::GGML_TYPE_I32, k as i64);
            g::ggml_set_input(pos);
            let mask = g::ggml_new_tensor_2d(ctx, g::GGML_TYPE_F16, n_ctx, k as i64);
            g::ggml_set_input(mask);
            let cur = self.small_to_mtp(ctx, cur);
            let cur = self.cp_layers(ctx, gf, cur, k as i64, pos, mask);
            g::ggml_set_output(cur);
            let mut heads = Vec::with_capacity(k);
            for j in 0..k {
                // One row needs no view: the step graph applies the head to the whole one-row output.
                let row = if k == 1 {
                    cur
                } else {
                    g::ggml_view_2d(ctx, cur, hs, 1, (*cur).nb[1], j * (*cur).nb[1])
                };
                let logits = g::ggml_mul_mat(ctx, self.cp_head[first + j], row);
                g::ggml_set_output(logits);
                g::ggml_build_forward_expand(gf, logits);
                heads.push(logits);
            }
            let mut m = vec![neg; k * n_ctx as usize];
            for j in 0..k {
                let visible = (n_ctx as usize - 1).min(first + 1 + j);
                for x in m[j * n_ctx as usize..].iter_mut().take(visible + 1) {
                    *x = zero;
                }
            }
            let positions: Vec<i32> = (0..k).map(|j| (first + 1 + j) as i32).collect();
            self.run(
                ctx,
                gf,
                || {
                    for (t, code) in codes.iter().zip(inputs) {
                        g::ggml_backend_tensor_set(*t, (code as *const i32).cast(), 0, 4);
                    }
                    g::ggml_backend_tensor_set(pos, positions.as_ptr().cast(), 0, k * 4);
                    g::ggml_backend_tensor_set(mask, m.as_ptr().cast(), 0, m.len() * 2);
                },
                || {
                    let logits = heads
                        .iter()
                        .map(|t| {
                            let mut l = vec![0f32; vocab];
                            g::ggml_backend_tensor_get(*t, l.as_mut_ptr().cast(), 0, vocab * 4);
                            l
                        })
                        .collect();
                    let hidden = (0..k)
                        .map(|j| {
                            let mut row = vec![0f32; hs as usize];
                            g::ggml_backend_tensor_get(
                                cur,
                                row.as_mut_ptr().cast(),
                                j * hs as usize * 4,
                                hs as usize * 4,
                            );
                            row
                        })
                        .collect();
                    (logits, hidden)
                },
            )
        }
    }

    /// One tree verify pass (#724). The root row feeds `root` (`out[first - 1]`) at position `first + 1`, as
    /// [`cp_verify`](Self::cp_verify)'s first row does, and gives the logits of `out[first]`. Each node is `(code,
    /// depth, parent)`, parent `None` being the root and parents coming before their children. A node at depth `d`
    /// feeds a drafted `out[first - 1 + d]` at position `first + 1 + d`, and gives the logits of `out[first + d]` from
    /// head `first + d`. Each row sees the frame's cache up to position `first`, the root, its own ancestors and
    /// itself, never a sibling or a cousin, so a node's logits are those a chain through its path would give. The
    /// root's keys and values land in its position's slot, and node `r`'s in tree slot `r` until
    /// [`cp_commit_tree`](Self::cp_commit_tree) copies the accepted path to the positions' slots. Returns each row's
    /// logits and hidden state, root first.
    pub fn cp_verify_tree(
        &mut self,
        first: usize,
        root: i32,
        nodes: &[(i32, usize, Option<usize>)],
        leak: bool,
    ) -> Result<(Rows, Rows), EngineError> {
        let c = self.config.clone();
        let last_codebook = (c.n_codebooks - 1) as usize;
        let r = nodes.len();
        if first == 0 || first >= last_codebook || r > CODE_PRED_TREE_SLOTS {
            return Err(err(format!(
                "a tree pass covers codebooks 1 to {last_codebook} with at most {CODE_PRED_TREE_SLOTS} nodes, not \
                 codebook {first} with {r}"
            )));
        }
        for (i, &(_, depth, parent)) in nodes.iter().enumerate() {
            let parent_ok = match parent {
                None => depth == 1,
                Some(p) => p < i && nodes[p].1 + 1 == depth,
            };
            if depth == 0 || first + depth >= last_codebook || !parent_ok {
                return Err(err(format!(
                    "tree node {i} at depth {depth} under {parent:?} does not fit a pass at codebook {first}"
                )));
            }
        }
        let h = c.hidden_size as i64;
        let hs = c.cp_hidden_size as i64;
        let vocab = c.cp_vocab_size as usize;
        let n_ctx = CODE_PRED_CTX as usize;
        let n_view = n_ctx + r;
        let rows = r + 1;
        let zero = unsafe { g::ggml_fp32_to_fp16(0.0) };
        let neg = unsafe { g::ggml_fp32_to_fp16(f32::NEG_INFINITY) };
        // Per row: its input code, embedding table, position, slot and head.
        let mut plan: Vec<(i32, usize, i32, i32, usize)> =
            vec![(root, first - 1, (first + 1) as i32, (first + 1) as i32, first)];
        for (i, &(code, depth, _)) in nodes.iter().enumerate() {
            plan.push((
                code,
                first - 1 + depth,
                (first + 1 + depth) as i32,
                (n_ctx + i) as i32,
                first + depth,
            ));
        }
        let mut m = vec![neg; rows * n_view];
        for row in 0..rows {
            let line = &mut m[row * n_view..(row + 1) * n_view];
            line[..=first + 1].iter_mut().for_each(|x| *x = zero);
            let mut at = row.checked_sub(1);
            while let Some(i) = at {
                line[n_ctx + i] = zero;
                at = nodes[i].2;
            }
            if leak && row > 0 {
                // Planted: every node also sees every other node of the pass.
                line[n_ctx..n_ctx + r].iter_mut().for_each(|x| *x = zero);
            }
        }
        let positions: Vec<i32> = plan.iter().map(|p| p.2).collect();
        let slot_ids: Vec<i32> = plan.iter().map(|p| p.3).collect();
        // SAFETY: as in talker_prefill.
        unsafe {
            let ctx = self.cp_meta.context();
            let gf = g::ggml_new_graph_custom(ctx, CODE_PRED_MAX_NODES, false);
            let mut codes = Vec::with_capacity(rows);
            let mut cur: T = ptr::null_mut();
            for (j, p) in plan.iter().enumerate() {
                let code = g::ggml_new_tensor_1d(ctx, g::GGML_TYPE_I32, 1);
                g::ggml_set_input(code);
                codes.push(code);
                let row = g::ggml_reshape_2d(ctx, g::ggml_get_rows(ctx, self.cp_embd[p.1], code), h, 1);
                cur = if j == 0 { row } else { g::ggml_concat(ctx, cur, row, 1) };
            }
            let pos = g::ggml_new_tensor_1d(ctx, g::GGML_TYPE_I32, rows as i64);
            g::ggml_set_input(pos);
            let slots = g::ggml_new_tensor_1d(ctx, g::GGML_TYPE_I32, rows as i64);
            g::ggml_set_input(slots);
            let mask = g::ggml_new_tensor_2d(ctx, g::GGML_TYPE_F16, n_view as i64, rows as i64);
            g::ggml_set_input(mask);
            let cur = self.small_to_mtp(ctx, cur);
            let cur = self.cp_layers_at(ctx, gf, cur, rows as i64, pos, slots, n_view as i64, mask);
            g::ggml_set_output(cur);
            let mut heads = Vec::with_capacity(rows);
            for (j, p) in plan.iter().enumerate() {
                let row = if rows == 1 {
                    cur
                } else {
                    g::ggml_view_2d(ctx, cur, hs, 1, (*cur).nb[1], j * (*cur).nb[1])
                };
                let logits = g::ggml_mul_mat(ctx, self.cp_head[p.4], row);
                g::ggml_set_output(logits);
                g::ggml_build_forward_expand(gf, logits);
                heads.push(logits);
            }
            self.run(
                ctx,
                gf,
                || {
                    for (t, p) in codes.iter().zip(&plan) {
                        g::ggml_backend_tensor_set(*t, (&p.0 as *const i32).cast(), 0, 4);
                    }
                    g::ggml_backend_tensor_set(pos, positions.as_ptr().cast(), 0, rows * 4);
                    g::ggml_backend_tensor_set(slots, slot_ids.as_ptr().cast(), 0, rows * 4);
                    g::ggml_backend_tensor_set(mask, m.as_ptr().cast(), 0, m.len() * 2);
                },
                || {
                    let logits = heads
                        .iter()
                        .map(|t| {
                            let mut l = vec![0f32; vocab];
                            g::ggml_backend_tensor_get(*t, l.as_mut_ptr().cast(), 0, vocab * 4);
                            l
                        })
                        .collect();
                    let hidden = (0..rows)
                        .map(|j| {
                            let mut row = vec![0f32; hs as usize];
                            g::ggml_backend_tensor_get(
                                cur,
                                row.as_mut_ptr().cast(),
                                j * hs as usize * 4,
                                hs as usize * 4,
                            );
                            row
                        })
                        .collect();
                    (logits, hidden)
                },
            )
        }
    }

    /// After a tree pass at `first` (#724): node `path[i]` (depth `i + 1`) was accepted, so its keys and values move
    /// from its tree slot to position `first + 2 + i`'s slot, where the next pass's rows look for them.
    pub fn cp_commit_tree(&mut self, first: usize, path: &[usize]) -> Result<(), EngineError> {
        let cache = self
            .cp_cache
            .as_ref()
            .ok_or_else(|| err("the code predictor's cache does not exist yet"))?;
        let c = &self.config;
        let (hd, nkv) = (c.cp_head_dim as usize, c.cp_n_kv_heads as usize);
        let row_bytes = hd * 2;
        let n_ctx = CODE_PRED_CTX as usize;
        let mut buf = vec![0u8; row_bytes];
        // SAFETY: offsets stay inside each cache tensor: slots below CODE_PRED_CTX + CODE_PRED_TREE_SLOTS, heads below
        // the tensor's third dimension, one row of `hd` f16 values each.
        unsafe {
            for &t in cache.k.iter().chain(&cache.v) {
                let (nb1, nb2) = ((*t).nb[1], (*t).nb[2]);
                for (i, &node) in path.iter().enumerate() {
                    let (from, to) = (n_ctx + node, first + 2 + i);
                    if node >= CODE_PRED_TREE_SLOTS || to >= n_ctx {
                        return Err(err(format!("tree node {node} cannot move to position {to}")));
                    }
                    for hh in 0..nkv {
                        g::ggml_backend_tensor_get(t, buf.as_mut_ptr().cast(), hh * nb2 + from * nb1, row_bytes);
                        g::ggml_backend_tensor_set(t, buf.as_ptr().cast(), hh * nb2 + to * nb1, row_bytes);
                    }
                }
            }
        }
        Ok(())
    }

    /// The heads of `out[first .. first + n]` applied to one hidden row (#627): each depth's logits as the drafter
    /// sees them, one GEMV per head and no layer. `hidden` is the code predictor's hidden state after its output norm.
    pub fn cp_heads_on(&mut self, hidden: &[f32], first: usize, n: usize) -> Result<Vec<Vec<f32>>, EngineError> {
        let c = self.config.clone();
        let hs = c.cp_hidden_size as i64;
        let vocab = c.cp_vocab_size as usize;
        if hidden.len() != hs as usize || n == 0 || first + n > self.cp_head.len() {
            return Err(err(format!(
                "heads {first} to {} on a hidden row of {}: the predictor has {} heads of width {hs}",
                first + n,
                hidden.len(),
                self.cp_head.len()
            )));
        }
        // SAFETY: as in talker_prefill.
        unsafe {
            let ctx = self.cp_meta.context();
            let gf = g::ggml_new_graph_custom(ctx, CODE_PRED_MAX_NODES, false);
            let x = g::ggml_new_tensor_2d(ctx, g::GGML_TYPE_F32, hs, 1);
            g::ggml_set_input(x);
            let heads: Vec<T> = (0..n)
                .map(|i| {
                    let l = g::ggml_mul_mat(ctx, self.cp_head[first + i], x);
                    g::ggml_set_output(l);
                    g::ggml_build_forward_expand(gf, l);
                    l
                })
                .collect();
            self.run(
                ctx,
                gf,
                || g::ggml_backend_tensor_set(x, hidden.as_ptr().cast(), 0, hidden.len() * 4),
                || {
                    heads
                        .iter()
                        .map(|t| {
                            let mut l = vec![0f32; vocab];
                            g::ggml_backend_tensor_get(*t, l.as_mut_ptr().cast(), 0, vocab * 4);
                            l
                        })
                        .collect()
                },
            )
        }
    }
}

// ── speculative codebooks (#594) ──

/// One vector per row of a verify pass: each row's logits, or each row's hidden state.
pub type Rows = Vec<Vec<f32>>;

/// A drafted code for one codebook and the distribution it was drawn from.
#[derive(Debug, Clone, PartialEq)]
pub struct Draft {
    pub code: i32,
    /// The drafter's distribution over the vocabulary, normalised, with `q[code] > 0`; `None` when the draft is a
    /// point mass at `code` (a drafter that takes an argmax).
    pub q: Option<Vec<f32>>,
}

/// What a drafter sees before a verify pass.
#[derive(Debug, Clone, Copy)]
pub struct DraftContext<'a> {
    /// The frame's codebook 0.
    pub cb0: i32,
    /// The residual codes already drawn, `out[..first]` (`out[0]` is codebook 1).
    pub codes: &'a [i32],
    /// The index of the first code to draft (1 to 14): drafts are for `out[first ..]`.
    pub first: usize,
    /// The code predictor's hidden state at the row that gave `out[first - 1]`'s logits (after the output norm,
    /// before the head): what the next depths' heads apply to.
    pub hidden: &'a [f32],
    /// The sub-talker's sampler settings, which the verifier filters the predictor's own logits with.
    pub sampling: Sampling,
}

/// Drafts the next codebooks of a frame for [`SpeculativeCodePredictor`] to verify (the drafter itself is #627).
pub trait Drafter {
    /// Up to `n` drafts for `out[ctx.first ..]`, in order. Every draw it makes comes from `rng`, the
    /// speculative predictor's private stream, never the frame's shared one.
    fn draft(
        &mut self,
        model: &mut TalkerModel,
        ctx: DraftContext<'_>,
        n: usize,
        rng: &mut Philox,
    ) -> Result<Vec<Draft>, EngineError>;

    /// The `m` most likely candidates for `out[ctx.first - 1 + depth]`, best first, for a tree pass (#724). `prev` is
    /// the code right before the target: `out[ctx.first - 1]` at depth 1, otherwise the candidate the node descends
    /// from. Deterministic: a tree draws nothing. `None` for a drafter that cannot rank, which a tree refuses.
    fn ranked(
        &mut self,
        model: &mut TalkerModel,
        ctx: DraftContext<'_>,
        depth: usize,
        prev: i32,
        m: usize,
    ) -> Result<Option<Vec<i32>>, EngineError> {
        let _ = (model, ctx, depth, prev, m);
        Ok(None)
    }

    /// The distribution `q` this drafter draws `out[ctx.first - 1 + depth]` from, normalised over the vocabulary, for a
    /// tree of sampled drafts (#728): the tree samples a node's children from it on the private stream and verifies
    /// them against it. `prev` is as for [`ranked`](Self::ranked). `None` for a drafter that drafts a point mass,
    /// which a sampled tree refuses.
    fn distribution(
        &mut self,
        model: &mut TalkerModel,
        ctx: DraftContext<'_>,
        depth: usize,
        prev: i32,
    ) -> Result<Option<Vec<f32>>, EngineError> {
        let _ = (model, ctx, depth, prev);
        Ok(None)
    }
}

/// The shape of a tree verify pass (#724): each node a path of candidate ranks from the root, `[0]` the best
/// candidate for the first drafted code, `[0, 1]` the second-best for the next code under it, and so on. Read from a
/// JSON file `{"nodes": [[0], [1], [0, 0], ...]}`, as `draft_tree measure` writes it from calibration statistics.
/// Every node's parent path must be a node too, ranks are below [`TreeShape::MAX_RANK`], depth is at most
/// [`TreeShape::MAX_DEPTH`], and there are at most [`CODE_PRED_TREE_SLOTS`] nodes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TreeShape {
    /// Paths, parents before children; empty for a sampled tree.
    nodes: Vec<Vec<u8>>,
    /// A tree of sampled drafts (#728): `branching[d - 1]` children sampled from the drafter's `q` under every node at
    /// depth `d - 1`, the root being depth 0. Read from `{"branching": [4, 1, 1]}`.
    branching: Vec<usize>,
}

impl TreeShape {
    pub const MAX_RANK: u8 = 64;
    pub const MAX_DEPTH: usize = 7;

    /// A tree from its paths, refused when a path is empty, too deep, ranks too far, repeats, or has no parent.
    pub fn new(mut nodes: Vec<Vec<u8>>) -> Result<Self, EngineError> {
        nodes.sort_by(|a, b| a.len().cmp(&b.len()).then_with(|| a.cmp(b)));
        if nodes.is_empty() || nodes.len() > CODE_PRED_TREE_SLOTS {
            return Err(err(format!(
                "a tree has 1 to {CODE_PRED_TREE_SLOTS} nodes, not {}",
                nodes.len()
            )));
        }
        let mut seen = std::collections::HashSet::new();
        for p in &nodes {
            if p.is_empty() || p.len() > Self::MAX_DEPTH || p.iter().any(|&r| r >= Self::MAX_RANK) {
                return Err(err(format!(
                    "tree node {p:?}: a path of 1 to {} ranks, each below {}",
                    Self::MAX_DEPTH,
                    Self::MAX_RANK
                )));
            }
            if p.len() > 1 && !seen.contains(&p[..p.len() - 1]) {
                return Err(err(format!("tree node {p:?} has no parent {:?}", &p[..p.len() - 1])));
            }
            if !seen.insert(p.clone()) {
                return Err(err(format!("tree node {p:?} is given twice")));
            }
        }
        Ok(Self {
            nodes,
            branching: Vec::new(),
        })
    }

    /// The most children a sampled node takes.
    pub const MAX_BRANCH: usize = 16;

    /// A tree of sampled drafts (#728), refused when a depth has no children or too many, it is too deep, or it
    /// spends more nodes than the tree slots hold.
    pub fn sampled(branching: Vec<usize>) -> Result<Self, EngineError> {
        if branching.is_empty() || branching.len() > Self::MAX_DEPTH {
            return Err(err(format!(
                "a sampled tree is 1 to {} deep, not {}",
                Self::MAX_DEPTH,
                branching.len()
            )));
        }
        if let Some(b) = branching.iter().find(|&&b| b == 0 || b > Self::MAX_BRANCH) {
            return Err(err(format!(
                "a sampled tree gives each node 1 to {} children, not {b}",
                Self::MAX_BRANCH
            )));
        }
        let mut width = 1usize;
        let nodes: usize = branching
            .iter()
            .map(|&b| {
                width = width.saturating_mul(b);
                width
            })
            .sum();
        if nodes > CODE_PRED_TREE_SLOTS {
            return Err(err(format!(
                "a sampled tree of {branching:?} spends {nodes} nodes; a pass holds {CODE_PRED_TREE_SLOTS}"
            )));
        }
        Ok(Self {
            nodes: Vec::new(),
            branching,
        })
    }

    /// The children per node at each depth of a sampled tree; empty for a tree of ranked candidates.
    pub fn branching(&self) -> &[usize] {
        &self.branching
    }

    /// Whether the tree's nodes are sampled drafts (#728) rather than ranked candidates (#724).
    pub fn is_sampled(&self) -> bool {
        !self.branching.is_empty()
    }

    /// Reads a tree file (see [`TreeShape`]).
    pub fn load(path: &Path) -> Result<Self, EngineError> {
        let bad = |why: String| err(format!("draft tree {}: {why}", path.display()));
        let v: serde_json::Value = serde_json::from_slice(&std::fs::read(path).map_err(|e| bad(e.to_string()))?)
            .map_err(|e| bad(e.to_string()))?;
        if let Some(b) = v.get("branching") {
            let branching = b
                .as_array()
                .and_then(|a| {
                    a.iter()
                        .map(|x| x.as_u64().map(|x| x as usize))
                        .collect::<Option<Vec<_>>>()
                })
                .ok_or_else(|| bad(format!("{b}: not a list of children per depth")))?;
            return Self::sampled(branching).map_err(|e| bad(e.0));
        }
        let nodes = v["nodes"]
            .as_array()
            .ok_or_else(|| bad("no \"nodes\" list".into()))?
            .iter()
            .map(|p| {
                p.as_array()
                    .and_then(|a| {
                        a.iter()
                            .map(|r| r.as_u64().and_then(|r| u8::try_from(r).ok()))
                            .collect()
                    })
                    .ok_or_else(|| bad(format!("{p}: not a list of ranks")))
            })
            .collect::<Result<Vec<Vec<u8>>, _>>()?;
        Self::new(nodes).map_err(|e| bad(e.0))
    }

    /// The paths, parents before children.
    pub fn nodes(&self) -> &[Vec<u8>] {
        &self.nodes
    }

    /// The deepest path's length.
    pub fn depth(&self) -> usize {
        if self.is_sampled() {
            return self.branching.len();
        }
        self.nodes.iter().map(Vec::len).max().unwrap_or(0)
    }
}

/// Trained offsets for [`HeadDrafter`] (#685): for each drafted code `j` (`out[j]`, 1 to 14) and draft distance `d`
/// (1 to 7, so the draft is the `d`-th of its pass and reads the row that gave `out[j - d]`), a low-rank residual
/// `h + up · silu(down · h)` applied to that row before head `j`. Read from a safetensors file of `F32` tensors named
/// `draft.{j}.{d}.down` (`rank` by the hidden width) and `draft.{j}.{d}.up` (the hidden width by `rank`). A pair the
/// file does not hold drafts from the row unchanged, as the untrained drafter does. A pair may also carry
/// `draft.{j}.{d}.anchor` and `draft.{j}.{d}.prev` (the vocabulary by `rank`), embeddings of two codes the drafter holds
/// when it drafts: `out[j - d]`, the code sampled just before the pass, and `out[j - 1]`, the code right before the
/// target (that code at `d = 1`, otherwise the drafter's own preceding draft). Their rows are added inside the silu:
/// `h + up · silu(down · h + anchor[out[j - d]] + prev[out[j - 1]])`. The verifier is unchanged, so the codes keep
/// their distribution whatever the offsets are; only acceptance moves.
#[derive(Debug, Clone, Default)]
pub struct DraftOffsets {
    pairs: HashMap<(usize, usize), Pair>,
    hidden: usize,
    /// The talker the offsets were trained on, as `__metadata__.head_probe` records it: see [`head_probe`].
    head_probe: Vec<f32>,
}

/// The tolerance on a recorded [`head_probe`]: the trainer reads it from the same engine path, so it agrees to
/// rounding; another talker's heads differ in the first digits.
const HEAD_PROBE_TOLERANCE: f32 = 1e-3;

/// A talker's identity for drafter offsets (#685): each of the code predictor's 15 heads applied to the first basis
/// vector, summed over the vocabulary. Cheap (15 GEMVs), and a trainer can compute it from the heads `cp_dump` writes
/// (`heads.f32[j][0][..]`, summed), so a file names the talker it was trained on without hashing the whole GGUF.
pub fn head_probe(model: &mut TalkerModel) -> Result<Vec<f32>, EngineError> {
    let hs = model.config.cp_hidden_size as usize;
    let n = (model.config.n_codebooks - 1) as usize;
    let mut e = vec![0f32; hs];
    e[0] = 1.0;
    Ok(model.cp_heads_on(&e, 0, n)?.iter().map(|r| r.iter().sum()).collect())
}

/// A safetensors file's tensors by `(code, distance, part)`: values and shape.
type Tensors<'a> = HashMap<(usize, usize, &'a str), (Vec<f32>, Vec<usize>)>;

#[derive(Debug, Clone, Default)]
struct Pair {
    /// A constant offset added to the row (`draft.{j}.{d}.bias`, the hidden width): the per-distance offset of
    /// position-aware RVQ speculation (arXiv 2609.37007), which shares one vector across every code at a distance.
    bias: Option<Vec<f32>>,
    /// The low-rank residual; `rank` 0 when the pair has only a bias.
    down: Vec<f32>,
    up: Vec<f32>,
    rank: usize,
    /// `anchor` and `prev`, each the vocabulary by `rank`, and the vocabulary size; empty when the pair has none.
    codes: Option<(Vec<f32>, Vec<f32>, usize)>,
}

impl DraftOffsets {
    /// Reads `path`, refusing a file that is not safetensors, holds a tensor other than `F32`, names a pair out of
    /// range, has `down` and `up` shapes that disagree with each other or with `hidden`, the predictor's width, or
    /// code tables whose vocabulary is not `vocab`, the predictor's. It must record `head_probe` in its metadata, a
    /// JSON list of 15 numbers; [`Talker::load_draft_offsets`] checks it against the talker.
    pub fn load(path: &Path, hidden: usize, vocab: usize) -> Result<Self, EngineError> {
        let o = Self::load_unchecked(path, hidden, vocab)?;
        if o.head_probe.is_empty() {
            return Err(err(format!(
                "draft offsets {}: its metadata names no talker (head_probe): it cannot be checked against one",
                path.display()
            )));
        }
        Ok(o)
    }

    /// [`load`](Self::load) without requiring the talker identity: for offline tools that read offsets against the
    /// heads a dump recorded, never for a render. [`head_probe`](Self::head_probe) is empty when the file has none.
    pub fn load_unchecked(path: &Path, hidden: usize, vocab: usize) -> Result<Self, EngineError> {
        let bad = |why: String| err(format!("draft offsets {}: {why}", path.display()));
        let bytes = std::fs::read(path).map_err(|e| bad(e.to_string()))?;
        if bytes.len() < 8 {
            return Err(bad("too short for a safetensors header".into()));
        }
        let n = u64::from_le_bytes(bytes[..8].try_into().unwrap()) as usize;
        let body = bytes
            .get(8..8usize.saturating_add(n))
            .ok_or_else(|| bad("the header runs past the end".into()))?;
        let data = &bytes[8 + n..];
        let header: serde_json::Map<String, serde_json::Value> =
            serde_json::from_slice(body).map_err(|e| bad(format!("header: {e}")))?;
        let mut tensors: Tensors<'_> = HashMap::new();
        for (name, t) in &header {
            if name == "__metadata__" {
                continue;
            }
            let parts: Vec<&str> = name.split('.').collect();
            let (j, d, which) = match parts.as_slice() {
                ["draft", j, d, which @ ("down" | "up" | "anchor" | "prev" | "bias")] => (
                    j.parse::<usize>().map_err(|_| bad(format!("{name}: not a pair")))?,
                    d.parse::<usize>().map_err(|_| bad(format!("{name}: not a pair")))?,
                    *which,
                ),
                _ => return Err(bad(format!("{name}: not a draft offset tensor"))),
            };
            if !(1..15).contains(&j) || !(1..=7).contains(&d) || d > j {
                return Err(bad(format!("{name}: code {j} at distance {d} is out of range")));
            }
            if t["dtype"] != "F32" {
                return Err(bad(format!("{name}: dtype {}, not F32", t["dtype"])));
            }
            let ints = |key: &str| -> Vec<usize> {
                t[key]
                    .as_array()
                    .map(|a| a.iter().filter_map(|x| x.as_u64().map(|x| x as usize)).collect())
                    .unwrap_or_default()
            };
            let (shape, off) = (ints("shape"), ints("data_offsets"));
            let dims = if which == "bias" { 1 } else { 2 };
            if shape.len() != dims
                || off.len() != 2
                || off[1] < off[0]
                || off[1] - off[0] != 4 * shape.iter().product::<usize>()
                || off[1] > data.len()
            {
                return Err(bad(format!("{name}: shape {shape:?} and offsets {off:?} do not agree")));
            }
            let v = data[off[0]..off[1]]
                .chunks_exact(4)
                .map(|b| f32::from_le_bytes(b.try_into().unwrap()))
                .collect();
            tensors.insert((j, d, which), (v, shape));
        }
        let mut pairs = HashMap::new();
        let mut used = 0;
        let mut keys: Vec<(usize, usize)> = tensors.keys().map(|&(j, d, _)| (j, d)).collect();
        keys.sort_unstable();
        keys.dedup();
        for (j, d) in keys {
            let bias = match tensors.get(&(j, d, "bias")) {
                Some((b, bs)) => {
                    if bs[0] != hidden {
                        return Err(bad(format!(
                            "draft.{j}.{d}.bias: {bs:?} does not fit a hidden width of {hidden}"
                        )));
                    }
                    used += 1;
                    Some(b.clone())
                }
                None => None,
            };
            let Some((down, ds)) = tensors.get(&(j, d, "down")) else {
                if tensors.contains_key(&(j, d, "up")) {
                    return Err(bad(format!("draft.{j}.{d}.up has no down")));
                }
                if bias.is_none() {
                    return Err(bad(format!("draft.{j}.{d}: code tables without a down and up pair")));
                }
                pairs.insert(
                    (j, d),
                    Pair {
                        bias,
                        ..Default::default()
                    },
                );
                continue;
            };
            let (u, us) = tensors
                .get(&(j, d, "up"))
                .ok_or_else(|| bad(format!("draft.{j}.{d}.down has no up")))?;
            let rank = ds[0];
            if ds[1] != hidden || us[0] != hidden || us[1] != rank {
                return Err(bad(format!(
                    "draft.{j}.{d}: down {ds:?} and up {us:?} do not fit a hidden width of {hidden}"
                )));
            }
            used += 2;
            let codes = match (tensors.get(&(j, d, "anchor")), tensors.get(&(j, d, "prev"))) {
                (None, None) => None,
                (Some((a, a_s)), Some((p, p_s))) => {
                    if a_s[0] != vocab {
                        return Err(bad(format!(
                            "draft.{j}.{d}: code tables of {} codes, but the talker's code predictor has {vocab}",
                            a_s[0]
                        )));
                    }
                    if a_s[1] != rank || a_s != p_s {
                        return Err(bad(format!(
                            "draft.{j}.{d}: anchor {a_s:?} and prev {p_s:?} must both be the vocabulary by rank {rank}"
                        )));
                    }
                    used += 2;
                    Some((a.clone(), p.clone(), a_s[0]))
                }
                _ => return Err(bad(format!("draft.{j}.{d}: anchor and prev come together"))),
            };
            pairs.insert(
                (j, d),
                Pair {
                    bias,
                    down: down.clone(),
                    up: u.clone(),
                    rank,
                    codes,
                },
            );
        }
        if used != tensors.len() {
            return Err(bad("a tensor belongs to no down and up pair".into()));
        }
        let head_probe: Vec<f32> = header
            .get("__metadata__")
            .and_then(|m| m.get("head_probe"))
            .and_then(|v| v.as_str())
            .and_then(|s| serde_json::from_str::<Vec<f32>>(s).ok())
            .unwrap_or_default();
        Ok(Self {
            pairs,
            hidden,
            head_probe,
        })
    }

    /// The talker identity the file records ([`head_probe`]).
    pub fn head_probe(&self) -> &[f32] {
        &self.head_probe
    }

    /// The pairs the file holds.
    pub fn len(&self) -> usize {
        self.pairs.len()
    }

    pub fn is_empty(&self) -> bool {
        self.pairs.is_empty()
    }

    /// The row head `j` drafts from at distance `d`: `h` moved by that pair's offset, or `h` itself. `anchor` is
    /// `out[j - d]` and `prev` is `out[j - 1]` (or the drafter's own preceding draft); a pair without code
    /// embeddings ignores them, and a code outside a pair's vocabulary adds no row.
    pub fn apply(&self, j: usize, d: usize, h: &[f32], anchor: i32, prev: i32) -> Vec<f32> {
        let Some(pair) = self.pairs.get(&(j, d)) else {
            return h.to_vec();
        };
        let (hs, rank) = (self.hidden, pair.rank);
        let h: Vec<f32> = match &pair.bias {
            Some(b) => h.iter().zip(b).map(|(x, y)| x + y).collect(),
            None => h.to_vec(),
        };
        if rank == 0 {
            return h;
        }
        let row = |table: &[f32], vocab: usize, code: i32, r: usize| -> f32 {
            if code >= 0 && (code as usize) < vocab {
                table[code as usize * rank + r]
            } else {
                0.0
            }
        };
        let z: Vec<f32> = (0..rank)
            .map(|r| {
                let mut x: f32 = pair.down[r * hs..(r + 1) * hs].iter().zip(&h).map(|(a, b)| a * b).sum();
                if let Some((a, p, vocab)) = &pair.codes {
                    x += row(a, *vocab, anchor, r) + row(p, *vocab, prev, r);
                }
                x / (1.0 + (-x).exp())
            })
            .collect();
        (0..hs)
            .map(|i| {
                h[i] + pair.up[i * rank..(i + 1) * rank]
                    .iter()
                    .zip(&z)
                    .map(|(a, b)| a * b)
                    .sum::<f32>()
            })
            .collect()
    }
}

/// The drafter of #627: the later depths' own heads applied to the latest hidden row
/// ([`TalkerModel::cp_heads_on`]), with no new weights and no training. Each draft is drawn from the head's logits
/// filtered as the verifier filters the predictor's own (temperature, top-k, top-p), and carries that distribution,
/// so the verifier accepts it with probability `min(1, p / q)`. With `greedy` it takes the argmax instead and drafts a
/// point mass, drawing nothing. With `offsets` (#685) each draft's row is first moved by its trained offset.
#[derive(Debug, Clone, Default)]
pub struct HeadDrafter {
    pub greedy: bool,
    pub offsets: Option<std::rc::Rc<DraftOffsets>>,
}

impl Drafter for HeadDrafter {
    fn draft(
        &mut self,
        model: &mut TalkerModel,
        ctx: DraftContext<'_>,
        n: usize,
        rng: &mut Philox,
    ) -> Result<Vec<Draft>, EngineError> {
        let draw = |mut logits: Vec<f32>, rng: &mut Philox| {
            if self.greedy {
                return Draft {
                    code: argmax(&logits),
                    q: None,
                };
            }
            let q = filtered(&logits, ctx.sampling);
            let code = sample_top_k_p(&mut logits, ctx.sampling, rng);
            Draft { code, q: Some(q) }
        };
        let Some(o) = self.offsets.clone() else {
            let rows = model.cp_heads_on(ctx.hidden, ctx.first, n)?;
            return Ok(rows.into_iter().map(|logits| draw(logits, rng)).collect());
        };
        // Each draft conditions on the one before it, so they are drafted in order.
        let anchor = ctx.codes[ctx.first - 1];
        let mut drafts: Vec<Draft> = Vec::with_capacity(n);
        for i in 0..n {
            let j = ctx.first + i;
            let prev = drafts.last().map_or(anchor, |d| d.code);
            let h = o.apply(j, i + 1, ctx.hidden, anchor, prev);
            let logits = model.cp_heads_on(&h, j, 1)?.remove(0);
            drafts.push(draw(logits, rng));
        }
        Ok(drafts)
    }

    fn ranked(
        &mut self,
        model: &mut TalkerModel,
        ctx: DraftContext<'_>,
        depth: usize,
        prev: i32,
        m: usize,
    ) -> Result<Option<Vec<i32>>, EngineError> {
        let j = ctx.first - 1 + depth;
        let logits = match &self.offsets {
            Some(o) => {
                let h = o.apply(j, depth, ctx.hidden, ctx.codes[ctx.first - 1], prev);
                model.cp_heads_on(&h, j, 1)?.remove(0)
            }
            None => model.cp_heads_on(ctx.hidden, j, 1)?.remove(0),
        };
        Ok(Some(top(&logits, m)))
    }

    fn distribution(
        &mut self,
        model: &mut TalkerModel,
        ctx: DraftContext<'_>,
        depth: usize,
        prev: i32,
    ) -> Result<Option<Vec<f32>>, EngineError> {
        if self.greedy {
            return Ok(None);
        }
        let j = ctx.first - 1 + depth;
        let logits = match &self.offsets {
            Some(o) => {
                let h = o.apply(j, depth, ctx.hidden, ctx.codes[ctx.first - 1], prev);
                model.cp_heads_on(&h, j, 1)?.remove(0)
            }
            None => model.cp_heads_on(ctx.hidden, j, 1)?.remove(0),
        };
        Ok(Some(filtered(&logits, ctx.sampling)))
    }
}

/// The `m` best indices of `logits`, highest first, a lower index first among equals.
fn top(logits: &[f32], m: usize) -> Vec<i32> {
    let mut idx: Vec<i32> = (0..logits.len() as i32).collect();
    let m = m.min(idx.len());
    let by = |a: &i32, b: &i32| logits[*b as usize].total_cmp(&logits[*a as usize]).then(a.cmp(b));
    if m < idx.len() {
        idx.select_nth_unstable_by(m, by);
        idx.truncate(m);
    }
    idx.sort_by(by);
    idx
}

/// Where the speculative predictor's private stream starts: far past any subsequence the shared stream reaches (a
/// frame uses 16), so the two never meet. Each frame's private draws start at `PRIVATE_BASE + 64 * base`, `base`
/// being the shared stream's position at the frame's first code-predictor draw; a frame makes fewer than 64 of them.
pub const PRIVATE_BASE: i64 = 1 << 48;

/// The code predictor with speculative codebooks (#594): codebooks drafted `k - 1` at a time are checked in one
/// `k`-row pass ([`TalkerModel::cp_verify`]) and accepted by speculative rejection sampling against the sub-talker's
/// filtered distribution (temperature, top-k and top-p, as [`sample_top_k_p`] filters it), with a bonus draw when a
/// pass accepts every draft. The codes are drawn from the same distribution as [`GraphCodePredictor`]'s.
///
/// **The draw order (contract C5's speculative clause).** Codebook `j` (1 to 15) of a frame owns the shared stream's
/// subsequence `base + j - 1`, where `base` is the stream's position when the predictor is called. Its uniform there
/// is either its sampling draw (codebook 1, the first codebook of each pass and a pass's bonus) or the acceptance
/// test of its draft. A rejected draft's replacement, and every draw the drafter makes, come from a private stream at
/// [`PRIVATE_BASE`]` + 64 * base`, in the order they are made. The shared stream is left at `base + 15`, whatever was
/// accepted, so the next frame's codebook 0 draws where it always did. At `k = 1` there is no draft, every codebook
/// is drawn at its own subsequence from the same logits, and the codes are [`GraphCodePredictor`]'s bit for bit.
pub struct SpeculativeCodePredictor {
    /// Rows per verify pass: `k - 1` drafts and the row that verifies the last of them. 1 is no speculation.
    pub k: usize,
    pub drafter: Box<dyn Drafter>,
    /// A tree of candidates to verify per pass instead of a chain (#724); see [`TreeShape`] and the tree pass below.
    pub tree: Option<std::rc::Rc<TreeShape>>,
    /// Test-only (`plant`): a wrong verifier, for showing that the exactness test sees each.
    #[cfg(feature = "plant")]
    pub plant: SpeculativePlant,
    /// Drafts proposed and accepted, per position, and the passes and frames run, since construction. Shared, so a
    /// caller can read them after installing the predictor with [`Talker::set_code_predictor`].
    pub stats: std::rc::Rc<std::cell::RefCell<SpeculativeStats>>,
    /// Where the predictor's time goes (#722), since construction: shared like `stats`, and kept apart from it so
    /// two runs' stats still compare equal.
    pub times: std::rc::Rc<std::cell::RefCell<SpeculativeTimes>>,
}

/// Nanoseconds a [`SpeculativeCodePredictor`] spent in each part of its frames (#722): the prefill and its draw, the
/// drafter, the verify graph, and the acceptance (filtering each row, the tests, the replacement and bonus draws).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SpeculativeTimes {
    pub prefill_ns: u64,
    pub draft_ns: u64,
    pub verify_ns: u64,
    pub accept_ns: u64,
}

/// What a [`SpeculativeCodePredictor`] did: per residual code position (`out[0]` is codebook 1), the drafts proposed
/// and accepted there, and the verify passes and frames run.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SpeculativeStats {
    pub proposed: [u64; 15],
    pub accepted: [u64; 15],
    pub passes: u64,
    pub frames: u64,
}

impl SpeculativeStats {
    /// Accepted over proposed at one position; `None` where nothing was proposed.
    pub fn rate(&self, at: usize) -> Option<f64> {
        (self.proposed[at] > 0).then(|| self.accepted[at] as f64 / self.proposed[at] as f64)
    }

    /// Codes per verify pass, counting the prefill's code as its own pass: 15 per frame over prefills and passes.
    pub fn codes_per_pass(&self) -> Option<f64> {
        let calls = self.passes + self.frames;
        (calls > 0).then(|| 15.0 * self.frames as f64 / calls as f64)
    }
}

impl SpeculativeCodePredictor {
    pub fn new(k: usize, drafter: Box<dyn Drafter>) -> Self {
        Self {
            k: k.max(1),
            drafter,
            tree: None,
            #[cfg(feature = "plant")]
            plant: SpeculativePlant::None,
            stats: Default::default(),
            times: Default::default(),
        }
    }
}

/// Test-only (`plant`): verifiers that look right and are not, each of which the exactness test must see.
#[cfg(feature = "plant")]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SpeculativePlant {
    #[default]
    None,
    /// Accept every draft without the rejection test: the drafter's distribution.
    AcceptEveryDraft,
    /// Replace a rejected draft with a draw from `p`, not from `max(0, p - q)` (M1).
    RedrawFromP,
    /// Accept a draft with probability `p(d)`, ignoring `q` (M2).
    IgnoreQ,
    /// A tree pass whose mask lets every node see every other node of the pass, siblings included (#724).
    TreeSiblingLeak,
    /// A sampled tree that tests every child against `p`, never updating the residual between rounds (#728).
    TreeNoResidual,
    /// A sampled tree that draws a node's code from `p` when every child is rejected, not from the residual (#728).
    TreeRedrawFromP,
}

/// The sub-talker's filtered distribution over the vocabulary: [`sample_top_k_p`]'s weights, normalised.
fn filtered(logits: &[f32], s: Sampling) -> Vec<f32> {
    let mut w = logits.to_vec();
    let sum = sampler_weights(&mut w, s);
    w.iter_mut().for_each(|x| *x /= sum);
    w
}

/// A draw from `p - q` where positive, renormalised: the replacement of a rejected draft.
fn residual(p: &[f32], draft: &Draft, rng: &mut Philox) -> i32 {
    let r: Vec<f32> = match &draft.q {
        Some(q) => p.iter().zip(q).map(|(a, b)| (a - b).max(0.0)).collect(),
        None => p
            .iter()
            .enumerate()
            .map(|(i, &a)| if i as i32 == draft.code { 0.0 } else { a })
            .collect(),
    };
    let sum: f32 = r.iter().sum();
    let (w, sum) = if sum > 0.0 { (&r[..], sum) } else { (p, p.iter().sum()) };
    let target = rng.next_uniform() * sum;
    let mut acc = 0f32;
    for (i, &x) in w.iter().enumerate() {
        acc += x;
        if acc >= target && x > 0.0 {
            return i as i32;
        }
    }
    w.iter().rposition(|&x| x > 0.0).unwrap_or(0) as i32
}

impl SpeculativeCodePredictor {
    /// The tree pass (#724), after the prefill drew `out[0]`. Each pass drafts the tree's candidates from the row that
    /// gave `out[s - 1]`, verifies them in one [`TalkerModel::cp_verify_tree`] pass, then walks it: the root row's
    /// logits draw `out[s]` at codebook `s + 1`'s own subsequence, exactly as [`GraphCodePredictor`] draws it, and while
    /// the code drawn is a child of the current node, that child's row draws the next code the same way. The draws are
    /// the default predictor's (the same uniforms on logits computed from the same codes), so a tree changes how many
    /// codes a pass yields, never which: a pass yields one code plus one per matched depth. The accepted path's keys
    /// and values are then moved to their positions ([`TalkerModel::cp_commit_tree`]).
    #[allow(clippy::too_many_arguments)]
    fn predict_tree(
        &mut self,
        model: &mut TalkerModel,
        tree: &TreeShape,
        mut out: Vec<i32>,
        mut last_hidden: Vec<f32>,
        cb0: i32,
        sub: Sampling,
        rng: &mut Philox,
        base: i64,
        cancel: Option<&ggtts_core::cancel::CancelSignal>,
    ) -> Result<Option<Vec<i32>>, EngineError> {
        let n = out.len();
        let seed = rng.seed;
        let slot = |j: usize| Philox {
            seed,
            subseq: base + j as i64 - 1,
        };
        #[cfg(feature = "plant")]
        let leak = self.plant == SpeculativePlant::TreeSiblingLeak;
        #[cfg(not(feature = "plant"))]
        let leak = false;
        let mut s = 1;
        while s < n {
            if cancel.is_some_and(|signal| signal.is_cancelled()) {
                return Ok(None);
            }
            // Nodes whose rows draw a code: depth d draws out[s + d], so d is at most n - 1 - s.
            let cap = n - 1 - s;
            let ctx = DraftContext {
                cb0,
                codes: &out[..s],
                first: s,
                hidden: &last_hidden,
                sampling: sub,
            };
            // Candidates per parent, as many as the tree's children of that parent rank to.
            let shape: Vec<&Vec<u8>> = tree.nodes().iter().filter(|p| p.len() <= cap).collect();
            let mut nodes: Vec<(i32, usize, Option<usize>)> = Vec::with_capacity(shape.len());
            let mut index: std::collections::HashMap<&[u8], usize> = std::collections::HashMap::new();
            let mut ranked: std::collections::HashMap<Option<usize>, Vec<i32>> = std::collections::HashMap::new();
            for path in &shape {
                let depth = path.len();
                let parent = (depth > 1).then(|| index[&path[..depth - 1]]);
                if let std::collections::hash_map::Entry::Vacant(e) = ranked.entry(parent) {
                    let m = shape
                        .iter()
                        .filter(|q| q.len() == depth && q[..depth - 1] == path[..depth - 1])
                        .map(|q| q[depth - 1] as usize + 1)
                        .max()
                        .unwrap_or(1);
                    let prev = parent.map_or(out[s - 1], |p| nodes[p].0);
                    let cands = self
                        .drafter
                        .ranked(model, ctx, depth, prev, m)?
                        .ok_or_else(|| err("this drafter cannot rank candidates, so it cannot fill a tree"))?;
                    e.insert(cands);
                }
                let code = ranked[&parent][path[depth - 1] as usize];
                index.insert(path.as_slice(), nodes.len());
                nodes.push((code, depth, parent));
            }
            let (rows, hiddens) = model.cp_verify_tree(s, out[s - 1], &nodes, leak)?;
            self.stats.borrow_mut().passes += 1;
            let mut row = 0usize;
            let mut path = Vec::new();
            let mut j = s;
            loop {
                let mut logits = rows[row].clone();
                out[j] = sample_top_k_p(&mut logits, sub, &mut slot(j + 1));
                last_hidden = hiddens[row].clone();
                j += 1;
                if j >= n {
                    break;
                }
                // The code just drawn was drafted at this depth when the current node has children; it is accepted when
                // one of them is that code.
                let depth = path.len() + 1;
                let parent = path.last().copied();
                if !nodes.iter().any(|&(_, d, p)| d == depth && p == parent) {
                    break;
                }
                self.stats.borrow_mut().proposed[j - 1] += 1;
                let child = nodes
                    .iter()
                    .position(|&(code, d, p)| d == depth && p == parent && code == out[j - 1]);
                let Some(c) = child else { break };
                self.stats.borrow_mut().accepted[j - 1] += 1;
                path.push(c);
                row = c + 1;
            }
            model.cp_commit_tree(s, &path)?;
            s = j;
        }
        self.stats.borrow_mut().frames += 1;
        rng.subseq = base + n as i64;
        if cancel.is_some_and(|signal| signal.is_cancelled()) {
            return Ok(None);
        }
        Ok(Some(out))
    }
}

/// A draw from `w` (unnormalised, non-negative) with one uniform from `rng`.
fn draw_from(w: &[f32], rng: &mut Philox) -> i32 {
    let sum: f32 = w.iter().sum();
    let target = rng.next_uniform() * sum;
    let mut acc = 0f32;
    for (i, &x) in w.iter().enumerate() {
        acc += x;
        if acc >= target && x > 0.0 {
            return i as i32;
        }
    }
    w.iter().rposition(|&x| x > 0.0).unwrap_or(0) as i32
}

impl SpeculativeCodePredictor {
    /// The sampled tree pass (#728), after the prefill drew `out[0]`. Each pass samples the children of every node
    /// from the drafter's `q` on the private stream (`branching[d - 1]` per node at depth `d - 1`), checks the tree in
    /// one [`TalkerModel::cp_verify_tree`] pass, then walks it by multi-round speculative sampling (SpecInfer): at a
    /// node whose row gives `p` for the next code, its children are tried in turn, each accepted with
    /// `min(1, r(x) / q(x))` against the residual `r`, which starts at `p` and becomes `max(r - q, 0)`, normalised,
    /// after each rejection. An accepted child is descended into; when every child is rejected the code is drawn from
    /// the last residual and the pass ends; a node without children draws its code from `p` (the bonus). Each code
    /// then has `p`'s distribution, as in the chain. Uniforms: a code's first test, and a bonus draw, use its
    /// codebook's own subsequence of the shared stream, as the chain's do; later tests and residual draws come from the
    /// private stream. The shared stream ends at `base + 15`.
    #[allow(clippy::too_many_arguments)]
    fn predict_sampled_tree(
        &mut self,
        model: &mut TalkerModel,
        tree: &TreeShape,
        mut out: Vec<i32>,
        mut last_hidden: Vec<f32>,
        cb0: i32,
        sub: Sampling,
        rng: &mut Philox,
        base: i64,
        cancel: Option<&ggtts_core::cancel::CancelSignal>,
    ) -> Result<Option<Vec<i32>>, EngineError> {
        let n = out.len();
        let seed = rng.seed;
        let slot = |j: usize| Philox {
            seed,
            subseq: base + j as i64 - 1,
        };
        let mut private = Philox {
            seed,
            subseq: PRIVATE_BASE + 64 * base,
        };
        #[cfg(feature = "plant")]
        let plant = self.plant;
        let branching = tree.branching().to_vec();
        let mut s = 1;
        while s < n {
            if cancel.is_some_and(|signal| signal.is_cancelled()) {
                return Ok(None);
            }
            let cap = (n - 1 - s).min(branching.len());
            let ctx = DraftContext {
                cb0,
                codes: &out[..s],
                first: s,
                hidden: &last_hidden,
                sampling: sub,
            };
            // Breadth first: each parent's children sampled from the q the parent's code conditions.
            let mut nodes: Vec<(i32, usize, Option<usize>)> = Vec::new();
            let mut qs: Vec<Vec<f32>> = Vec::new(); // q per parent: index 0 the root's, i + 1 node i's
            let mut kids: Vec<Vec<usize>> = Vec::new();
            let mut frontier: Vec<Option<usize>> = vec![None];
            for depth in 1..=cap {
                let mut next = Vec::new();
                for &parent in &frontier {
                    let prev = parent.map_or(out[s - 1], |p| nodes[p].0);
                    let q = self
                        .drafter
                        .distribution(model, ctx, depth, prev)?
                        .ok_or_else(|| err("this drafter drafts a point mass, so it cannot sample a tree"))?;
                    let at = parent.map_or(0, |p| p + 1);
                    if qs.len() <= at {
                        qs.resize(at + 1, Vec::new());
                        kids.resize(at + 1, Vec::new());
                    }
                    for _ in 0..branching[depth - 1] {
                        let code = draw_from(&q, &mut private);
                        kids[at].push(nodes.len());
                        next.push(Some(nodes.len()));
                        nodes.push((code, depth, parent));
                    }
                    qs[at] = q;
                }
                frontier = next;
            }
            qs.resize(nodes.len() + 1, Vec::new());
            kids.resize(nodes.len() + 1, Vec::new());
            let (rows, hiddens) = model.cp_verify_tree(s, out[s - 1], &nodes, false)?;
            self.stats.borrow_mut().passes += 1;
            // Walk: `at` is the current node's row (0 the root), `j` the code its row draws.
            let mut at = 0usize;
            let mut path = Vec::new();
            let mut j = s;
            loop {
                let p = filtered(&rows[at], sub);
                last_hidden = hiddens[at].clone();
                if kids[at].is_empty() {
                    let mut logits = rows[at].clone();
                    out[j] = sample_top_k_p(&mut logits, sub, &mut slot(j + 1));
                    j += 1;
                    break;
                }
                let q = &qs[at];
                let mut r = p.clone();
                let mut accepted = None;
                self.stats.borrow_mut().proposed[j] += 1;
                for (round, &c) in kids[at].iter().enumerate() {
                    let x = nodes[c].0 as usize;
                    let u = if round == 0 {
                        slot(j + 1).next_uniform()
                    } else {
                        private.next_uniform()
                    };
                    if u * q[x] < r[x] {
                        accepted = Some(c);
                        break;
                    }
                    #[cfg(feature = "plant")]
                    if plant == SpeculativePlant::TreeNoResidual {
                        continue;
                    }
                    let mut next: Vec<f32> = r.iter().zip(q).map(|(a, b)| (a - b).max(0.0)).collect();
                    let sum: f32 = next.iter().sum();
                    if sum > 0.0 {
                        next.iter_mut().for_each(|x| *x /= sum);
                        r = next;
                    }
                }
                match accepted {
                    Some(c) => {
                        self.stats.borrow_mut().accepted[j] += 1;
                        out[j] = nodes[c].0;
                        j += 1;
                        path.push(c);
                        at = c + 1;
                        if j >= n {
                            break;
                        }
                    }
                    None => {
                        #[cfg(feature = "plant")]
                        if plant == SpeculativePlant::TreeRedrawFromP {
                            r = p;
                        }
                        out[j] = draw_from(&r, &mut private);
                        j += 1;
                        break;
                    }
                }
            }
            model.cp_commit_tree(s, &path)?;
            s = j;
        }
        self.stats.borrow_mut().frames += 1;
        rng.subseq = base + n as i64;
        if cancel.is_some_and(|signal| signal.is_cancelled()) {
            return Ok(None);
        }
        Ok(Some(out))
    }
}

impl CodePredictor for SpeculativeCodePredictor {
    fn predict(
        &mut self,
        model: &mut TalkerModel,
        hidden: &[f32],
        cb0: i32,
        sampling: Sampling,
        rng: &mut Philox,
        cancel: Option<&ggtts_core::cancel::CancelSignal>,
    ) -> Result<Option<Vec<i32>>, EngineError> {
        if cancel.is_some_and(|signal| signal.is_cancelled()) {
            return Ok(None);
        }
        let n = (model.config.n_codebooks - 1) as usize;
        let sub = sampling.subtalker();
        let (seed, base) = (rng.seed, rng.subseq);
        let slot = |j: usize| Philox {
            seed,
            subseq: base + j as i64 - 1,
        };
        let mut private = Philox {
            seed,
            subseq: PRIVATE_BASE + 64 * base,
        };
        let mut out = vec![0i32; n];
        let ns = |t: std::time::Instant| t.elapsed().as_nanos() as u64;
        let t = std::time::Instant::now();
        let (mut logits, mut last_hidden) = model.cp_prefill_with_hidden(hidden, cb0)?;
        out[0] = sample_top_k_p(&mut logits, sub, &mut slot(1));
        self.times.borrow_mut().prefill_ns += ns(t);
        if let Some(tree) = self.tree.clone() {
            if tree.is_sampled() {
                return self.predict_sampled_tree(model, &tree, out, last_hidden, cb0, sub, rng, base, cancel);
            }
            return self.predict_tree(model, &tree, out, last_hidden, cb0, sub, rng, base, cancel);
        }
        let mut s = 1;
        while s < n {
            if cancel.is_some_and(|signal| signal.is_cancelled()) {
                return Ok(None);
            }
            let k = self.k.min(n - s);
            let t = std::time::Instant::now();
            let mut drafts = if k > 1 {
                let ctx = DraftContext {
                    cb0,
                    codes: &out[..s],
                    first: s,
                    hidden: &last_hidden,
                    sampling: sub,
                };
                self.drafter.draft(model, ctx, k - 1, &mut private)?
            } else {
                Vec::new()
            };
            drafts.truncate(k - 1);
            self.times.borrow_mut().draft_ns += ns(t);
            let mut inputs = vec![out[s - 1]];
            inputs.extend(drafts.iter().map(|d| d.code));
            let t = std::time::Instant::now();
            let (rows, hiddens) = model.cp_verify(s, &inputs)?;
            self.times.borrow_mut().verify_ns += ns(t);
            let t = std::time::Instant::now();
            self.stats.borrow_mut().passes += 1;
            let mut advanced = rows.len();
            for (j, row) in rows.into_iter().enumerate() {
                let codebook = s + j + 1;
                let Some(draft) = drafts.get(j) else {
                    // Every draft before this row was accepted: the bonus draw, at this codebook's own subsequence.
                    let mut row = row;
                    out[s + j] = sample_top_k_p(&mut row, sub, &mut slot(codebook));
                    last_hidden = hiddens[j].clone();
                    break;
                };
                self.stats.borrow_mut().proposed[s + j] += 1;
                let p = filtered(&row, sub);
                let u = slot(codebook).next_uniform();
                let q = draft.q.as_ref().map_or(1.0, |q| q[draft.code as usize]);
                let accept = u * q < p[draft.code as usize];
                #[cfg(feature = "plant")]
                let accept = match self.plant {
                    SpeculativePlant::AcceptEveryDraft => true,
                    SpeculativePlant::IgnoreQ => u < p[draft.code as usize],
                    _ => accept,
                };
                if accept {
                    self.stats.borrow_mut().accepted[s + j] += 1;
                    out[s + j] = draft.code;
                    continue;
                }
                #[cfg(feature = "plant")]
                if self.plant == SpeculativePlant::RedrawFromP {
                    let point = Draft { code: -1, q: None };
                    out[s + j] = residual(&p, &point, &mut private);
                    last_hidden = hiddens[j].clone();
                    advanced = j + 1;
                    break;
                }
                out[s + j] = residual(&p, draft, &mut private);
                last_hidden = hiddens[j].clone();
                advanced = j + 1;
                break;
            }
            self.times.borrow_mut().accept_ns += ns(t);
            s += advanced;
        }
        self.stats.borrow_mut().frames += 1;
        rng.subseq = base + n as i64;
        if cancel.is_some_and(|signal| signal.is_cancelled()) {
            return Ok(None);
        }
        Ok(Some(out))
    }
}

impl TalkerModel {
    /// Why the code predictor is not replayed (`None` while it is, or before its first frame).
    pub fn code_predictor_replay_off(&self) -> Option<&str> {
        self.cp_replay_off.as_deref()
    }

    /// Builds the code predictor's prefill graph and its step graphs once (#635), exactly as `predict_codes` builds
    /// them per call, each in its own context and allocated once on the compute backend's buffer type. The positions
    /// and the mask are constants of each graph, so they are set here. `Err` says why not: every node must run on
    /// the compute backend, since a replayed graph runs there without the scheduler's fallback.
    unsafe fn build_cp_replay(&mut self) -> Result<CpReplay, String> {
        if self.cp_cache.is_none() {
            return Err("the code predictor's cache does not exist yet".into());
        }
        let c = self.config.clone();
        let h = c.hidden_size as i64;
        let n_ctx = CODE_PRED_CTX;
        let zero = g::ggml_fp32_to_fp16(0.0);
        let neg = g::ggml_fp32_to_fp16(f32::NEG_INFINITY);
        let backend = self.cpu.backend;
        let n = (c.n_codebooks - 1) as usize;
        let mut graphs = Vec::with_capacity(n);
        for step in 0..n {
            let mut meta = Meta::new(CODE_PRED_MAX_NODES);
            let ctx = meta.context();
            if ctx.is_null() {
                return Err("ggml_init failed for a code-predictor graph".into());
            }
            let gf = g::ggml_new_graph_custom(ctx, CODE_PRED_MAX_NODES, false);
            let mut rg = ReplayGraph {
                _meta: meta,
                ctx,
                gf,
                galloc: ptr::null_mut(),
                inputs: Vec::new(),
                logits: ptr::null_mut(),
            };
            let (pos, mask, posv, maskv);
            if step == 0 {
                let inp_hidden = g::ggml_new_tensor_1d(ctx, g::GGML_TYPE_F32, h);
                g::ggml_set_input(inp_hidden);
                let inp_cb0 = g::ggml_new_tensor_1d(ctx, g::GGML_TYPE_I32, 1);
                g::ggml_set_input(inp_cb0);
                pos = g::ggml_new_tensor_1d(ctx, g::GGML_TYPE_I32, 2);
                g::ggml_set_input(pos);
                mask = g::ggml_new_tensor_2d(ctx, g::GGML_TYPE_F16, n_ctx, 2);
                g::ggml_set_input(mask);
                let hid2 = g::ggml_reshape_2d(ctx, inp_hidden, h, 1);
                let cb0_2d = g::ggml_reshape_2d(ctx, g::ggml_get_rows(ctx, self.codec_embd, inp_cb0), h, 1);
                let cur = g::ggml_concat(ctx, hid2, cb0_2d, 1);
                let cur = self.small_to_mtp(ctx, cur);
                let cur = self.cp_layers(ctx, gf, cur, 2, pos, mask);
                let hs = c.cp_hidden_size as i64;
                let last = g::ggml_view_2d(ctx, cur, hs, 1, (*cur).nb[1], hs as usize * 4);
                rg.logits = g::ggml_mul_mat(ctx, self.cp_head[0], last);
                rg.inputs = vec![inp_hidden, inp_cb0];
                posv = vec![0i32, 1];
                let mut m = vec![neg; 2 * n_ctx as usize];
                m[0] = zero;
                m[n_ctx as usize] = zero;
                m[n_ctx as usize + 1] = zero;
                maskv = m;
            } else {
                let inp_code = g::ggml_new_tensor_1d(ctx, g::GGML_TYPE_I32, 1);
                g::ggml_set_input(inp_code);
                pos = g::ggml_new_tensor_1d(ctx, g::GGML_TYPE_I32, 1);
                g::ggml_set_input(pos);
                mask = g::ggml_new_tensor_2d(ctx, g::GGML_TYPE_F16, n_ctx, 1);
                g::ggml_set_input(mask);
                let cur = g::ggml_reshape_2d(ctx, g::ggml_get_rows(ctx, self.cp_embd[step - 1], inp_code), h, 1);
                let cur = self.small_to_mtp(ctx, cur);
                let cur = self.cp_layers(ctx, gf, cur, 1, pos, mask);
                rg.logits = g::ggml_mul_mat(ctx, self.cp_head[step], cur);
                rg.inputs = vec![inp_code];
                posv = vec![step as i32 + 1];
                let mut m = vec![neg; n_ctx as usize];
                let max_unmasked = (n_ctx as i32 - 1).min(step as i32 + 1);
                for x in m.iter_mut().take(max_unmasked as usize + 1) {
                    *x = zero;
                }
                maskv = m;
            }
            g::ggml_set_output(rg.logits);
            // The positions and the mask are set once, below, and read on every replay: marked as outputs so the
            // allocator never lends their memory to a later node of the graph (it reuses an input's memory once its
            // last reader has run).
            g::ggml_set_output(pos);
            g::ggml_set_output(mask);
            g::ggml_build_forward_expand(gf, rg.logits);
            for i in 0..g::ggml_graph_n_nodes(gf) {
                let node = g::ggml_graph_node(gf, i);
                if !g::ggml_backend_supports_op(backend, node) {
                    let op = std::ffi::CStr::from_ptr(g::ggml_op_desc(node))
                        .to_string_lossy()
                        .into_owned();
                    return Err(format!(
                        "the compute backend does not run {op} (code-predictor graph {step})"
                    ));
                }
            }
            rg.galloc = g::ggml_gallocr_new(g::ggml_backend_get_default_buffer_type(backend));
            if rg.galloc.is_null() || !g::ggml_gallocr_alloc_graph(rg.galloc, gf) {
                return Err(format!("could not allocate code-predictor graph {step}"));
            }
            g::ggml_backend_tensor_set(pos, posv.as_ptr().cast(), 0, posv.len() * 4);
            g::ggml_backend_tensor_set(mask, maskv.as_ptr().cast(), 0, maskv.len() * 2);
            graphs.push(rg);
        }
        Ok(CpReplay { graphs })
    }

    /// The talker step on a replayed graph (#635): `Ok(None)` when it is not replayed, and the per-step path runs.
    /// The graph is the one `talker_step` builds with no steering and no captured layers, built once per padded KV
    /// length and KV cache, and rebuilt when either changes (a longer chunk, or a cache reallocated for it).
    fn talker_step_replayed(
        &mut self,
        codes: &[i32],
        overlay: &[f32],
        n_past: i64,
        n_kv_pad: i64,
    ) -> Result<Option<TalkerOutput>, EngineError> {
        if self.talker_replay_off.is_some() {
            return Ok(None);
        }
        if std::env::var("GGTTS_TALKER_REPLAY").is_ok_and(|v| v == "0") {
            self.talker_replay_off = Some("GGTTS_TALKER_REPLAY=0".into());
            return Ok(None);
        }
        let cache_key = self.cache.as_ref().map_or(0, |c| c.k[0] as usize);
        if self
            .talker_replay
            .as_ref()
            .is_none_or(|r| r.n_kv_pad != n_kv_pad || r.cache_key != cache_key)
        {
            self.talker_replay = None;
            // SAFETY: builds a graph over this model's live weights and cache.
            match unsafe { self.build_talker_replay(n_kv_pad, cache_key) } {
                Ok(r) => self.talker_replay = Some(r),
                Err(why) => {
                    self.talker_replay_off = Some(why);
                    return Ok(None);
                }
            }
        }
        let h = self.config.hidden_size as usize;
        let vocab = self.config.codec_vocab_size as usize;
        let backend = self.cpu.backend;
        let r = self.talker_replay.as_ref().expect("built above");
        let inp = &r.graph.inputs;
        // The positions and mask as set_positions builds them, uploaded on the backend's stream.
        let p = [n_past as i32];
        let mrope = [n_past as i32, n_past as i32, n_past as i32, 0];
        let zero = unsafe { g::ggml_fp32_to_fp16(0.0) };
        let neg = unsafe { g::ggml_fp32_to_fp16(f32::NEG_INFINITY) };
        let mut mk = vec![neg; n_kv_pad as usize];
        let last = n_past.min(n_kv_pad - 1);
        for x in mk.iter_mut().take(last as usize + 1) {
            *x = zero;
        }
        let mut l = vec![0f32; vocab];
        let mut hid = vec![0f32; h];
        // SAFETY: the graph and its inputs were allocated by build_talker_replay and live as long as `r`.
        unsafe {
            g::ggml_backend_tensor_set_async(backend, inp[0], codes.as_ptr().cast(), 0, codes.len() * 4);
            g::ggml_backend_tensor_set_async(backend, inp[1], overlay.as_ptr().cast(), 0, overlay.len() * 4);
            g::ggml_backend_tensor_set_async(backend, inp[2], p.as_ptr().cast(), 0, 4);
            if !inp[3].is_null() {
                g::ggml_backend_tensor_set_async(backend, inp[3], mrope.as_ptr().cast(), 0, 16);
            }
            g::ggml_backend_tensor_set_async(backend, inp[4], mk.as_ptr().cast(), 0, mk.len() * 2);
            self.cpu.cap_threads();
            if g::ggml_backend_graph_compute(backend, r.graph.gf) != g::GGML_STATUS_SUCCESS {
                return Err(err("graph compute failed"));
            }
            g::ggml_backend_tensor_get(r.graph.logits, l.as_mut_ptr().cast(), 0, vocab * 4);
            g::ggml_backend_tensor_get(r.hidden, hid.as_mut_ptr().cast(), 0, h * 4);
        }
        Ok(Some((l, hid, Vec::new())))
    }

    unsafe fn build_talker_replay(&mut self, n_kv_pad: i64, cache_key: usize) -> Result<TalkerReplay, String> {
        let h = self.config.hidden_size as i64;
        let ncb = self.config.n_codebooks as i64;
        let backend = self.cpu.backend;
        let mut meta = Meta::new(MAX_NODES);
        let ctx = meta.context();
        if ctx.is_null() {
            return Err("ggml_init failed for the talker step graph".into());
        }
        let gf = g::ggml_new_graph_custom(ctx, MAX_NODES, false);
        let mut rg = ReplayGraph {
            _meta: meta,
            ctx,
            gf,
            galloc: ptr::null_mut(),
            inputs: Vec::new(),
            logits: ptr::null_mut(),
        };
        let inp_codes = g::ggml_new_tensor_1d(ctx, g::GGML_TYPE_I32, ncb);
        g::ggml_set_input(inp_codes);
        let inp_overlay = g::ggml_new_tensor_2d(ctx, g::GGML_TYPE_F32, h, 1);
        g::ggml_set_input(inp_overlay);
        let idx = g::ggml_view_1d(ctx, inp_codes, 1, 0);
        let mut cur = g::ggml_reshape_2d(ctx, g::ggml_get_rows(ctx, self.codec_embd, idx), h, 1);
        for cb in 1..ncb as usize {
            let idx = g::ggml_view_1d(ctx, inp_codes, 1, cb * 4);
            let e = g::ggml_reshape_2d(ctx, g::ggml_get_rows(ctx, self.cp_embd[cb - 1], idx), h, 1);
            cur = g::ggml_add(ctx, cur, e);
        }
        cur = g::ggml_add(ctx, cur, inp_overlay);
        let (pos, mrope_pos, mask) = self.talker_inputs(ctx, 1, n_kv_pad);
        let mut layer_tensors = Vec::new();
        let hidden = self.talker_layers(
            ctx,
            gf,
            cur,
            1,
            n_kv_pad,
            pos,
            mrope_pos,
            mask,
            false,
            &[],
            &[],
            &mut layer_tensors,
        );
        g::ggml_set_output(hidden);
        rg.logits = g::ggml_mul_mat(ctx, self.codec_head, hidden);
        g::ggml_set_output(rg.logits);
        g::ggml_build_forward_expand(gf, rg.logits);
        rg.inputs = vec![inp_codes, inp_overlay, pos, mrope_pos, mask];
        for i in 0..g::ggml_graph_n_nodes(gf) {
            let node = g::ggml_graph_node(gf, i);
            if !g::ggml_backend_supports_op(backend, node) {
                let op = std::ffi::CStr::from_ptr(g::ggml_op_desc(node))
                    .to_string_lossy()
                    .into_owned();
                return Err(format!("the compute backend does not run {op} (talker step graph)"));
            }
        }
        rg.galloc = g::ggml_gallocr_new(g::ggml_backend_get_default_buffer_type(backend));
        if rg.galloc.is_null() || !g::ggml_gallocr_alloc_graph(rg.galloc, gf) {
            return Err("could not allocate the talker step graph".into());
        }
        Ok(TalkerReplay {
            n_kv_pad,
            cache_key,
            graph: rg,
            hidden,
        })
    }

    /// `predict_codes` on the replayed graphs: the same graphs, inputs, draws and cancellation points, with only the
    /// per-call inputs uploaded (on the backend's stream) before each compute.
    fn predict_codes_replayed(
        &mut self,
        hidden: &[f32],
        cb0: i32,
        sampling: Sampling,
        rng: &mut Philox,
        cancel: Option<&ggtts_core::cancel::CancelSignal>,
    ) -> Result<Option<Vec<i32>>, EngineError> {
        let vocab = self.config.cp_vocab_size as usize;
        let n = (self.config.n_codebooks - 1) as usize;
        let backend = self.cpu.backend;
        let mut out = vec![0i32; n];
        let mut prefill_ns = None;
        let replay = self.cp_replay.as_ref().expect("replay built");
        for step in 0..n {
            if step > 0 && cancel.is_some_and(|signal| signal.is_cancelled()) {
                return Ok(None);
            }
            let watch = crate::timers::Stopwatch::start();
            let rg = &replay.graphs[step];
            let prev = if step > 0 { out[step - 1] } else { cb0 };
            let mut logits = vec![0f32; vocab];
            // SAFETY: the graph and its inputs were allocated by build_cp_replay and live as long as `replay`.
            unsafe {
                if step == 0 {
                    g::ggml_backend_tensor_set_async(
                        backend,
                        rg.inputs[0],
                        hidden.as_ptr().cast(),
                        0,
                        hidden.len() * 4,
                    );
                    g::ggml_backend_tensor_set_async(backend, rg.inputs[1], (&prev as *const i32).cast(), 0, 4);
                } else {
                    g::ggml_backend_tensor_set_async(backend, rg.inputs[0], (&prev as *const i32).cast(), 0, 4);
                }
                self.cpu.cap_threads();
                if g::ggml_backend_graph_compute(backend, rg.gf) != g::GGML_STATUS_SUCCESS {
                    return Err(err("graph compute failed"));
                }
                g::ggml_backend_tensor_get(rg.logits, logits.as_mut_ptr().cast(), 0, vocab * 4);
            }
            if step == 0 {
                prefill_ns = Some(watch.ns());
            }
            out[step] = sample_top_k_p(&mut logits, sampling.subtalker(), rng);
        }
        self.cp_prefill_ns = prefill_ns;
        if cancel.is_some_and(|signal| signal.is_cancelled()) {
            return Ok(None);
        }
        Ok(Some(out))
    }
}

/// Q, K and V for one layer: three projections, or on a CUDA step graph one packed projection viewed three ways
/// (`transformer_graph_talker.cpp:280-299`, `transformer_graph_code_pred.cpp:448-467`).
#[allow(clippy::too_many_arguments)]
unsafe fn qkv(ctx: Ctx, l: &Layer, cur: T, hd: i64, nh: i64, nkv: i64, n_tokens: i64, packed: bool) -> (T, T, T) {
    if packed && !l.attn_qkv.is_null() {
        let all = g::ggml_mul_mat(ctx, l.attn_qkv, cur);
        let nb0 = (*all).nb[0];
        let row = hd as usize * nb0;
        let q_bytes = hd as usize * nh as usize * nb0;
        let kv_bytes = hd as usize * nkv as usize * nb0;
        let q = g::ggml_view_3d(ctx, all, hd, nh, n_tokens, row, (*all).nb[1], 0);
        let k = g::ggml_view_3d(ctx, all, hd, nkv, n_tokens, row, (*all).nb[1], q_bytes);
        let v = g::ggml_view_3d(ctx, all, hd, nkv, n_tokens, row, (*all).nb[1], q_bytes + kv_bytes);
        return (q, k, v);
    }
    (
        g::ggml_reshape_3d(ctx, g::ggml_mul_mat(ctx, l.attn_q, cur), hd, nh, n_tokens),
        g::ggml_reshape_3d(ctx, g::ggml_mul_mat(ctx, l.attn_k, cur), hd, nkv, n_tokens),
        g::ggml_reshape_3d(ctx, g::ggml_mul_mat(ctx, l.attn_v, cur), hd, nkv, n_tokens),
    )
}

/// `ffn_down_matmul`: an F16 down projection is cast to F32 first.
/// The matrix weights of the talker and code predictor that only `mul_mat` reads, so they may live in ggml's CPU
/// repack buffer: the attention and FFN weights, the codec and code-predictor heads, and the text and MTP
/// projections. Never an embedding table (`get_rows` reads those) or a norm. CUDA's packed Q/K/V copies Q, K and V
/// out of their buffer, which a repacked weight cannot do, but nothing is repacked on CUDA.
pub fn repackable(name: &str) -> bool {
    const LAYER: [&str; 7] = [
        ".attn_q.weight",
        ".attn_k.weight",
        ".attn_v.weight",
        ".attn_output.weight",
        ".ffn_gate.weight",
        ".ffn_up.weight",
        ".ffn_down.weight",
    ];
    ((name.starts_with("talker.blk.") || name.starts_with("code_pred.blk.")) && LAYER.iter().any(|s| name.ends_with(s)))
        || (name.starts_with("code_pred.lm_head.") && name.ends_with(".weight"))
        || matches!(
            name,
            "talker.codec_head.weight"
                | "talker.text_proj.fc1.weight"
                | "talker.text_proj.fc2.weight"
                | "code_pred.mtp_proj.weight"
                | "code_pred.small_to_mtp.weight"
        )
}

#[cfg(test)]
mod repack_rule {
    use super::repackable;

    #[test]
    fn matrix_weights_repack_and_tables_and_norms_do_not() {
        for n in [
            "talker.blk.0.attn_q.weight",
            "talker.blk.27.ffn_down.weight",
            "code_pred.blk.4.attn_output.weight",
            "code_pred.lm_head.14.weight",
            "talker.codec_head.weight",
            "talker.text_proj.fc2.weight",
            "code_pred.mtp_proj.weight",
        ] {
            assert!(repackable(n), "{n}");
        }
        for n in [
            "talker.text_embd.weight",
            "talker.codec_embd.weight",
            "code_pred.codec_embd.3.weight",
            "talker.blk.0.attn_norm.weight",
            "talker.blk.0.attn_q_norm.weight",
            "talker.output_norm.weight",
            "talker.text_proj.fc1.bias",
            "code_pred.mtp_proj.bias",
            "talker.blk.0.attn_q.bias",
        ] {
            assert!(!repackable(n), "{n}");
        }
    }
}

unsafe fn ffn_down(ctx: Ctx, w: T, x: T) -> T {
    let w = if (*w).type_ == g::GGML_TYPE_F16 {
        g::ggml_cast(ctx, w, g::GGML_TYPE_F32)
    } else {
        w
    };
    g::ggml_mul_mat(ctx, w, x)
}

/// The sampler's random stream: Philox4x32-10 keyed by the seed, one counter per draw
/// (`transformer_sampling.h:18-77`).
#[derive(Debug, Clone, Copy)]
pub struct Philox {
    pub seed: i64,
    pub subseq: i64,
}

impl Philox {
    fn round(c: [u32; 4], k0: u32, k1: u32) -> [u32; 4] {
        let p0 = 0xD251_1F53u64 * c[0] as u64;
        let p1 = 0xCD9E_8D57u64 * c[2] as u64;
        let (hi0, lo0) = ((p0 >> 32) as u32, p0 as u32);
        let (hi1, lo1) = ((p1 >> 32) as u32, p1 as u32);
        [hi1 ^ c[1] ^ k0, lo1, hi0 ^ c[3] ^ k1, lo0]
    }

    /// `transformer_philox_uniform(seed, subseq)`, then advances.
    pub fn next_uniform(&mut self) -> f32 {
        let s = self.subseq as u64;
        self.subseq += 1;
        let mut c = [0u32, 0, s as u32, (s >> 32) as u32];
        let (mut k0, mut k1) = (self.seed as u32, ((self.seed as u64) >> 32) as u32);
        for i in 0..10 {
            c = Self::round(c, k0, k1);
            if i != 9 {
                k0 = k0.wrapping_add(0x9E37_79B9);
                k1 = k1.wrapping_add(0xBB67_AE85);
            }
        }
        (c[0] as f32 + 0.5f32) * (1.0f32 / 4_294_967_296.0f32)
    }
}

fn argmax(logits: &[f32]) -> i32 {
    let mut best = 0usize;
    for i in 1..logits.len() {
        if logits[i] > logits[best] {
            best = i;
        }
    }
    best as i32
}

/// `transformer_apply_repetition_penalty`: each distinct earlier token once.
fn repetition_penalty(logits: &mut [f32], history: &[i32], penalty: f32) {
    if penalty == 1.0 || history.is_empty() {
        return;
    }
    let mut seen = vec![false; logits.len()];
    for &t in history {
        if t < 0 || t as usize >= logits.len() || seen[t as usize] {
            continue;
        }
        seen[t as usize] = true;
        let s = logits[t as usize];
        logits[t as usize] = if s < 0.0 { s * penalty } else { s / penalty };
    }
}

/// `transformer_sample_top_k_p` (`transformer_sampling.h:113-213`).
pub fn sample_top_k_p(logits: &mut [f32], s: Sampling, rng: &mut Philox) -> i32 {
    let n = logits.len();
    if s.temperature <= 0.0 {
        return argmax(logits);
    }
    let sum = sampler_weights(logits, s);
    let target = rng.next_uniform() * sum;
    let mut acc = 0f32;
    for (i, &x) in logits.iter().enumerate() {
        acc += x;
        if acc >= target {
            return i as i32;
        }
    }
    n as i32 - 1
}

/// Mutate a copy or the sampler's logits into the exact unnormalized f32 weights used for its draw.
fn sampler_weights(logits: &mut [f32], s: Sampling) -> f32 {
    let n = logits.len();
    let inv = 1.0f32 / s.temperature;
    for x in logits.iter_mut() {
        *x *= inv;
    }
    if s.top_k > 0 && (s.top_k as usize) < n {
        // The k-th largest value, as nth_element with std::greater finds it: a selection, not a sort (#722). The
        // value at position k - 1 is the same one a full descending sort puts there, so the weights are unchanged.
        let mut sorted = logits.to_vec();
        let k = s.top_k as usize - 1;
        sorted.select_nth_unstable_by(k, |a, b| b.partial_cmp(a).unwrap_or(std::cmp::Ordering::Equal));
        let threshold = sorted[k];
        for x in logits.iter_mut() {
            if *x < threshold {
                *x = f32::NEG_INFINITY;
            }
        }
    }
    if s.top_p > 0.0 && s.top_p < 1.0 {
        let max = logits.iter().fold(f32::NEG_INFINITY, |m, &x| if x > m { x } else { m });
        let mut sum_exp = 0f32;
        for &x in logits.iter() {
            sum_exp += (x - max).exp();
        }
        let inv_sum = 1.0f32 / sum_exp;
        let cutoff = max - 16.0;
        let mut probs: Vec<(usize, f32)> = Vec::new();
        for (i, x) in logits.iter_mut().enumerate() {
            if *x >= cutoff {
                probs.push((i, (*x - max).exp() * inv_sum));
            } else {
                *x = f32::NEG_INFINITY;
            }
        }
        // std::sort is not stable; equal probabilities keep index order here, which can differ.
        probs.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
        let mut cum = 0f32;
        for (j, &(i, p)) in probs.iter().enumerate() {
            if j > 0 && cum >= s.top_p {
                logits[i] = f32::NEG_INFINITY;
            }
            cum += p;
        }
    }
    let max = logits.iter().fold(f32::NEG_INFINITY, |m, &x| if x > m { x } else { m });
    let mut sum = 0f32;
    for x in logits.iter_mut() {
        *x = (*x - max).exp();
        sum += *x;
    }
    sum
}

#[cfg(test)]
mod tests {
    use super::*;

    fn speakers(names: &[&str]) -> HashMap<String, i32> {
        names
            .iter()
            .enumerate()
            .map(|(i, n)| (n.to_string(), 3000 + i as i32))
            .collect()
    }

    #[test]
    fn a_known_speaker_is_found_whatever_its_case() {
        let s = speakers(&["hk_voice_777", "hk_voice_343"]);
        assert_eq!(find_speaker(&s, "hk_voice_343").unwrap(), 3001);
        assert_eq!(find_speaker(&s, "HK_Voice_777").unwrap(), 3000);
    }

    #[test]
    fn an_unnamed_speaker_is_the_legacy_one_if_present_else_the_first_alphabetically() {
        let map = |names: &[(&str, i32)]| {
            names
                .iter()
                .map(|(n, i)| (n.to_string(), *i))
                .collect::<HashMap<_, _>>()
        };
        // The released models: two speakers, no legacy one. The lower id is not what decides.
        assert_eq!(
            default_speaker(&map(&[("hk_voice_777", 3000), ("hk_voice_343", 3001)])).as_deref(),
            Some("hk_voice_343")
        );
        // An older checkpoint keeps its speaker even when another sorts first.
        assert_eq!(
            default_speaker(&map(&[("a_speaker", 1), (LEGACY_SPEAKER, 2)])).as_deref(),
            Some(LEGACY_SPEAKER)
        );
        assert_eq!(default_speaker(&HashMap::new()), None);
    }

    #[test]
    fn an_unknown_speaker_error_lists_the_models_speakers_and_the_flag() {
        let s = speakers(&["hk_voice_777", "hk_voice_343"]);
        let e = find_speaker(&s, "hk_cantonese_speaker").unwrap_err().0;
        assert_eq!(
            e,
            "the talker has no speaker hk_cantonese_speaker; this model's speakers are: hk_voice_343, hk_voice_777. \
             Choose one with --speaker"
        );
        assert_eq!(speaker_names(&s), ["hk_voice_343", "hk_voice_777"]);
    }

    #[test]
    fn an_unknown_speaker_error_says_so_when_the_model_names_none() {
        let e = find_speaker(&HashMap::new(), "anyone").unwrap_err().0;
        assert_eq!(e, "the talker has no speaker anyone: this model has no named speakers");
        assert!(!e.contains("--speaker"), "{e}");
    }

    // Frozen pre-refactor sampler control. It must stay independent of sampler_weights.
    fn previous_sample(logits: &mut [f32], s: Sampling, rng: &mut Philox) -> i32 {
        let n = logits.len();
        if s.temperature <= 0.0 {
            return argmax(logits);
        }
        let inv = 1.0f32 / s.temperature;
        for x in logits.iter_mut() {
            *x *= inv;
        }
        if s.top_k > 0 && (s.top_k as usize) < n {
            let mut sorted = logits.to_vec();
            sorted.sort_by(|a, b| b.partial_cmp(a).unwrap_or(std::cmp::Ordering::Equal));
            let threshold = sorted[s.top_k as usize - 1];
            for x in logits.iter_mut() {
                if *x < threshold {
                    *x = f32::NEG_INFINITY;
                }
            }
        }
        if s.top_p > 0.0 && s.top_p < 1.0 {
            let max = logits.iter().fold(f32::NEG_INFINITY, |m, &x| if x > m { x } else { m });
            let mut sum_exp = 0f32;
            for &x in logits.iter() {
                sum_exp += (x - max).exp();
            }
            let inv_sum = 1.0f32 / sum_exp;
            let cutoff = max - 16.0;
            let mut probs = Vec::new();
            for (i, x) in logits.iter_mut().enumerate() {
                if *x >= cutoff {
                    probs.push((i, (*x - max).exp() * inv_sum));
                } else {
                    *x = f32::NEG_INFINITY;
                }
            }
            probs.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
            let mut cum = 0f32;
            for (j, &(i, p)) in probs.iter().enumerate() {
                if j > 0 && cum >= s.top_p {
                    logits[i] = f32::NEG_INFINITY;
                }
                cum += p;
            }
        }
        let max = logits.iter().fold(f32::NEG_INFINITY, |m, &x| if x > m { x } else { m });
        let mut sum = 0f32;
        for x in logits.iter_mut() {
            *x = (*x - max).exp();
            sum += *x;
        }
        let target = rng.next_uniform() * sum;
        let mut acc = 0f32;
        for (i, &x) in logits.iter().enumerate() {
            acc += x;
            if acc >= target {
                return i as i32;
            }
        }
        n as i32 - 1
    }

    #[test]
    fn sampler_refactor_preserves_previous_draws_weights_and_rng() {
        let settings = [
            Sampling {
                temperature: 0.0,
                top_k: 0,
                top_p: 1.0,
                ..Sampling::default()
            },
            Sampling {
                temperature: 0.7,
                top_k: 0,
                top_p: 1.0,
                ..Sampling::default()
            },
            Sampling {
                temperature: 1.2,
                top_k: 3,
                top_p: 0.75,
                ..Sampling::default()
            },
            Sampling {
                temperature: 1.0,
                top_k: 0,
                top_p: 0.999_999_94,
                ..Sampling::default()
            },
        ];
        for setting in settings {
            for seed in 0..100 {
                let logits = vec![0.0, -17.0, -17.0, 0.0, -1.0, 2.0, -20.0];
                let mut old = logits.clone();
                let mut new = logits;
                let mut a = Philox { seed, subseq: 0 };
                let mut b = Philox { seed, subseq: 0 };
                assert_eq!(
                    previous_sample(&mut old, setting, &mut a),
                    sample_top_k_p(&mut new, setting, &mut b)
                );
                assert_eq!(old, new, "sampler weights changed");
                assert_eq!(
                    a.next_uniform().to_bits(),
                    b.next_uniform().to_bits(),
                    "RNG state changed"
                );
            }
        }
    }

    #[test]
    fn stop_probability_follows_sampler_cutoff() {
        let settings = Sampling {
            temperature: 1.0,
            top_k: 0,
            top_p: 0.999_999_94,
            ..Sampling::default()
        };
        let mut logits = vec![-17.0; 11];
        logits[0] = 0.0;
        let probability = stop_probability(&logits, 1, settings);
        let mut rng = Philox { seed: 0, subseq: 0 };
        sample_top_k_p(&mut logits, settings, &mut rng);
        assert_eq!(logits[1], 0.0, "sampler's max-minus-16 cutoff removes EOS");
        assert_eq!(probability, 0.0, "EOS mass must use the same cutoff");
    }

    #[test]
    fn stop_probability_uses_the_sampler_weights_for_filter_and_tie_cases() {
        let inputs = [vec![3.0, 1.0, -2.0], vec![0.0, 0.0, -1.0], vec![0.0, -17.0, -17.0]];
        let settings = [
            Sampling {
                temperature: 0.7,
                top_k: 0,
                top_p: 1.0,
                ..Sampling::default()
            },
            Sampling {
                temperature: 1.2,
                top_k: 1,
                top_p: 1.0,
                ..Sampling::default()
            },
            Sampling {
                temperature: 1.0,
                top_k: 0,
                top_p: 0.75,
                ..Sampling::default()
            },
        ];
        for logits in inputs {
            for setting in settings {
                let mut observed = logits.clone();
                let mut rng = Philox { seed: 3, subseq: 0 };
                sample_top_k_p(&mut observed, setting, &mut rng);
                let total: f32 = observed.iter().sum();
                for (eos, &weight) in observed.iter().enumerate() {
                    assert_eq!(
                        stop_probability(&logits, eos as i32, setting),
                        f64::from(weight / total)
                    );
                }
            }
        }
        let greedy = Sampling {
            temperature: 0.0,
            ..Sampling::default()
        };
        assert_eq!(stop_probability(&[0.0, 1.0, 1.0], 1, greedy), 1.0);
        assert_eq!(stop_probability(&[0.0, 1.0, 1.0], 2, greedy), 0.0);
    }

    #[test]
    fn philox_is_deterministic_and_in_range() {
        let mut a = Philox {
            seed: 20260905,
            subseq: 0,
        };
        let mut b = Philox {
            seed: 20260905,
            subseq: 0,
        };
        for _ in 0..100 {
            let x = a.next_uniform();
            assert_eq!(x.to_bits(), b.next_uniform().to_bits());
            assert!(x > 0.0 && x < 1.0);
        }
    }

    #[test]
    fn languages_match_the_cli_table() {
        assert_eq!(language_id("zh"), Some(2055));
        assert_eq!(language_id("auto"), Some(-1));
        assert_eq!(language_id("yue"), None);
    }
}
