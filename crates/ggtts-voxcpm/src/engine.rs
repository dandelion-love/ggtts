//! The VoxCPM engine: the generator and the decoder behind the traits the shared pipeline drives.
//!
//! One engine serves both versions. The model file says which it is, and the two halves are loaded from that one
//! file: [`VoxGenerator`] (text to latent patches) and [`VoxDecoder`] (latent frames to audio). They own disjoint
//! state, each on its own backend, so a scheduler may drive them apart ([`Engine::split`]).
//!
//! What a load may set, and nothing else: the flow's step count and guidance scale, the temperature of each
//! patch's starting noise, and a cap on a draw's length. A request carries the seed, and a draw can be cancelled
//! between patches. VoxCPM2 takes a voice description (`render.instruction`) as upstream VoxCPM2 does: in front of
//! the text, in brackets, with no voice or a reference voice, and never with a clip it continues
//! ([`VoxGenerator::no_instruction_why`]). VoxCPM 1.5 takes none. Neither takes steering or a speaker.
//!
//! The units are latent frames, frame by frame ([`Latents`]). One generation step makes one patch of them, and the
//! decoder turns each frame into a fixed number of samples as it arrives, with carried state and no lookahead.

use std::path::{Path, PathBuf};

use ggtts_core::cancel::{CancelOutcome, CancelSignal};
use ggtts_core::capabilities::{Capabilities, FlowRange, Reference};
use ggtts_core::components::{ComponentTimings, NamedTiming};
use ggtts_core::engine::{
    CarriedState, ChunkDecoder, ChunkGenerator, ChunkRequest, DecodeContract, DecodeRequest, Engine, EngineError,
    EngineInfo, Generated, Latents, Pcm, Split, Stop, UnitFormat, UnitKind, Units, UnitsRef,
};
use ggtts_core::hooks::Hooks;
use ggtts_core::profile::Profile;
use ggtts_core::trace::{Event, Events, NullEvents};

use crate::backend::{Backend, Device};
use crate::generator::{self, Model, Output, Primed};
use crate::layout::{Config, Version};
use crate::noise::{Noise, Seeded};
use crate::reference::{self, Prepared, Voice};
use crate::runtime;
use crate::tokenizer::Tokenizer;
use crate::vae::Vae;

/// The engine's family name: one for both versions.
pub const FAMILY: &str = "voxcpm";

/// How many chunks a batched pass draws together. Each row adds its own columns to every matrix product, so the
/// weights are read once a pass whatever the count. On a desktop CPU that makes four rows 4% to 10% faster than
/// one (`DESIGN.md`), so batching is offered and is not what `render.scheduler` `auto` picks.
pub const BATCH_ROWS: usize = 4;

/// The parts of a draw the engine times, including preparation of a per-chunk reference.
pub const COMPONENTS: &[&str] = &[
    "text_read",
    "flow_solve",
    "local_encoder",
    "lm_step",
    "reference_encode",
    "reference_prime",
    "reference_cache_hit",
    "reference_cache_miss",
];

#[derive(Default)]
struct ReferenceTimings {
    encode: Option<std::time::Duration>,
    prime: Option<std::time::Duration>,
    cache_hit: Option<std::time::Duration>,
    cache_miss: Option<std::time::Duration>,
}

impl ReferenceTimings {
    fn named(self) -> [NamedTiming; 4] {
        let durations = [self.encode, self.prime, self.cache_hit, self.cache_miss];
        std::array::from_fn(|i| NamedTiming {
            name: COMPONENTS[i + 4],
            ns: durations[i].unwrap_or_default().as_nanos(),
            calls: u64::from(durations[i].is_some()),
        })
    }
}

const DECODER: &str = "the voxcpm decoder";
const FLOW_HEAD: &str = "the voxcpm flow head";

/// What a load sets. Each `None` is the model's own.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Settings {
    /// The flow's solver steps for each patch (`load.flow_steps`).
    pub flow_steps: Option<u32>,
    /// The flow's guidance scale (`load.flow_guidance`); 1 turns guidance off.
    pub flow_guidance: Option<f64>,
    /// What each patch's starting noise is multiplied by (`load.temperature`).
    pub temperature: Option<f64>,
    /// The most latent frames one draw makes (`load.max_frames`).
    pub max_frames: Option<i32>,
    /// The most audio one draw makes, in seconds (`load.max_audio_s`).
    pub max_audio_s: Option<f64>,
    /// CPU threads for the decoder (`load.decoder_threads`); `None` is the load's threads. Given or not, the
    /// decoder's count is capped at every decode so that it and the generator, which run at once under the
    /// overlapped scheduler, ask for no more CPUs than this process may use. The samples do not depend on it.
    pub decoder_threads: Option<i32>,
    /// Reuse a CPU worker pool between graphs. Off by default.
    pub persistent_pool: bool,
    /// Where the generator and the ggml decoder run (`load.device`). A voice is still prepared on the CPU.
    pub device: Device,
}

/// The decoder's thread count for a load of `threads` with `load.decoder_threads` `given`, before the cap beside the
/// generator: `given`, or `threads`. A count below one is refused, naming the option.
pub fn decoder_threads(threads: usize, given: Option<i32>) -> Result<usize, String> {
    match given {
        Some(n) if n < 1 => Err(format!(
            "load.decoder_threads {n}: the decoder needs at least one CPU thread"
        )),
        Some(n) => Ok(n as usize),
        None => Ok(threads.max(1)),
    }
}

/// The generator half: text to latent frames.
pub struct VoxGenerator {
    model: Model,
    tokenizer: Tokenizer,
    settings: Settings,
    /// The voice every draw takes, when the load named one.
    voice: Option<(Prepared, Primed)>,
    times: Option<ComponentTimings>,
    /// The model file and the threads a chunk reference is encoded with.
    source: (PathBuf, usize),
    /// Chunk references already prepared and primed, newest last, each under its [`reference_key`]: a read hands
    /// the same audio with every chunk, so it is encoded once.
    references: Vec<(u64, Primed)>,
    /// How many chunk references were encoded, for a check that a repeated one is not.
    reference_encodes: usize,
}

/// How many prepared chunk references a generator keeps.
const KEPT_REFERENCES: usize = 2;

/// A chunk reference's key: its rate and every sample's bits.
fn reference_key(r: &ggtts_core::engine::ChunkReference<'_>) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    r.sample_rate.hash(&mut h);
    r.samples.len().hash(&mut h);
    for x in r.samples {
        x.to_bits().hash(&mut h);
    }
    h.finish()
}

impl VoxGenerator {
    /// The voice the load named, as it was prepared.
    pub fn voice(&self) -> Option<&Prepared> {
        self.voice.as_ref().map(|(v, _)| v)
    }

    /// How many chunk references this generator has encoded: one for each audio it was handed, however many chunks
    /// carried it (up to the last [`KEPT_REFERENCES`]).
    pub fn reference_encodes(&self) -> usize {
        self.reference_encodes
    }

    /// Make sure a request's chunk reference is prepared and primed, refusing one the generator cannot take: on
    /// VoxCPM 1.5, and on a load that already names a voice.
    fn prepare_reference(&mut self, req: &ChunkRequest<'_>) -> Result<ReferenceTimings, EngineError> {
        let Some(r) = req.reference else {
            return Ok(ReferenceTimings::default());
        };
        if self.voice.is_some() {
            return Err(EngineError(format!(
                "the {FAMILY} load names a voice (load.voice), so a chunk reference is refused: a chunk takes one \
                 voice"
            )));
        }
        let started = std::time::Instant::now();
        let key = reference_key(&r);
        if let Some(at) = self.references.iter().position(|(k, _)| *k == key) {
            let kept = self.references.remove(at);
            self.references.push(kept);
            return Ok(ReferenceTimings {
                cache_hit: Some(started.elapsed()),
                ..ReferenceTimings::default()
            });
        }
        let cache_miss = started.elapsed();
        let (path, threads) = &self.source;
        let started = std::time::Instant::now();
        let prepared = reference::prepare_samples(r.samples, r.sample_rate, path, &self.model.config, *threads)
            .map_err(EngineError)?;
        let encode = started.elapsed();
        let started = std::time::Instant::now();
        let primed = self.model.prime(&prepared.prompt()).map_err(EngineError)?;
        let prime = started.elapsed();
        self.reference_encodes += 1;
        if self.references.len() == KEPT_REFERENCES {
            self.references.remove(0);
        }
        self.references.push((key, primed));
        Ok(ReferenceTimings {
            encode: Some(encode),
            prime: Some(prime),
            cache_hit: None,
            cache_miss: Some(cache_miss),
        })
    }

    /// The primed voice a request's draw takes: its chunk reference's, else the load's. A chunk reference that is
    /// not kept is an error, never a draw in no voice: it must have been prepared ([`Self::prepare_reference`]) and
    /// not pushed out since.
    fn primed_for(&self, req: &ChunkRequest<'_>) -> Result<Option<&Primed>, EngineError> {
        match req.reference {
            Some(r) => {
                let key = reference_key(&r);
                match self.references.iter().find(|(k, _)| *k == key) {
                    Some((_, p)) => Ok(Some(p)),
                    None => Err(EngineError(format!(
                        "chunk {}'s reference was not kept: the {FAMILY} engine keeps {KEPT_REFERENCES} chunk \
                         references at once",
                        req.chunk
                    ))),
                }
            }
            None => Ok(self.voice.as_ref().map(|(_, p)| p)),
        }
    }

    /// A request's tokens, and how many of them are the text's own. A voice that is continued puts its
    /// transcript ahead of the text, as one text. A description goes in front of the text in brackets, as upstream
    /// VoxCPM2's `(control)text`; it is not the text's own, so the length cap does not grow with it.
    pub fn tokens_for(&self, text: &str, instruction: Option<&str>) -> (Vec<u32>, usize) {
        match (self.voice().and_then(|v| v.transcript.as_deref()), instruction) {
            (Some(said), _) => (
                self.tokenizer.request(&format!("{said}{text}")),
                self.tokenizer.request(text).len(),
            ),
            (None, Some(described)) => (
                self.tokenizer.request(&format!("({described}){text}")),
                self.tokenizer.request(text).len(),
            ),
            (None, None) => {
                let t = self.tokenizer.request(text);
                let n = t.len();
                (t, n)
            }
        }
    }

    /// Why this load takes no voice description, or `None` when it takes one: VoxCPM2 takes one with no voice or a
    /// reference voice. VoxCPM 1.5 takes none, and neither does a clip the load continues: upstream refuses a
    /// control instruction beside a clip's transcript.
    pub fn no_instruction_why(&self) -> Option<String> {
        if self.model.config.version != Version::Two {
            return Some(format!(
                "the {FAMILY} engine takes a voice description (render.instruction) on VoxCPM2 only, and this is \
                 VoxCPM 1.5"
            ));
        }
        if self.voice().is_some_and(|v| v.transcript.is_some()) {
            return Some(format!(
                "the {FAMILY} load continues a clip with its transcript (load.voice), and a continued clip takes no \
                 voice description (render.instruction); give the clip without its transcript, as a reference, to \
                 describe the voice"
            ));
        }
        None
    }

    /// Refuses a request's description where this load takes none ([`Self::no_instruction_why`]). An empty one is
    /// none.
    fn check_instruction(&self, req: &ChunkRequest<'_>) -> Result<(), EngineError> {
        match (req.instruction(), self.no_instruction_why()) {
            (Some(_), Some(why)) => Err(EngineError(why)),
            _ => Ok(()),
        }
    }

    pub fn config(&self) -> &Config {
        &self.model.config
    }

    /// The flow's steps and guidance in force: the load's, else ten steps at the model's own scale.
    pub fn flow(&self) -> (usize, f32) {
        (
            self.settings.flow_steps.map_or(FLOW.default_steps, |n| n) as usize,
            self.settings
                .flow_guidance
                .map_or(self.model.config.guidance, |g| g as f32),
        )
    }

    /// How a draw is steered: the load's settings over the model's own, and the cap. `tokens` is every token of
    /// the request and `own` how many are the text's; the cap follows the text, and the room what is held.
    fn settings_for(
        &self,
        tokens: usize,
        own: usize,
        primed: Option<&Primed>,
    ) -> Result<generator::Settings, EngineError> {
        let c = &self.model.config;
        let voice = primed.map_or(0, |p| p.prompt().positions((c.feat_dim * c.patch_size) as usize));
        let mut s = generator::Settings::for_text(c, own);
        (s.steps, s.guidance) = self.flow();
        if let Some(t) = self.settings.temperature {
            s.temperature = t as f32;
        }
        let frames_per_s = c.patch_size as f64 / c.seconds_per_patch();
        let asked = ggtts_core::options::frame_cap(self.settings.max_frames, self.settings.max_audio_s, frames_per_s);
        if let Some(frames) = asked {
            // The last whole patch within the cap, and at least one.
            s.max_patches = (frames / c.patch_size as usize).max(1);
        }
        // The text and every patch take one position each of the model's context.
        let room = c.max_length.min(c.max_positions) as usize;
        let held = tokens + voice;
        if held >= room {
            return Err(EngineError(match voice {
                0 => format!(
                    "the text is {tokens} tokens and the {FAMILY} model reads at most {room} positions, text and \
                     audio together; render it in shorter chunks"
                ),
                _ => format!(
                    "the text and the voice's transcript are {tokens} tokens and the voice's clip {voice} \
                     positions, and the {FAMILY} model reads at most {room} positions, text and audio together; \
                     render it in shorter chunks or use a shorter clip"
                ),
            }));
        }
        s.max_patches = s.max_patches.min(room - held);
        Ok(s)
    }

    fn draw(
        &mut self,
        req: &ChunkRequest<'_>,
        events: &mut dyn Events,
        cancel: Option<&CancelSignal>,
        on_frame: &mut dyn FnMut(UnitsRef<'_>),
    ) -> Result<CancelOutcome<Generated>, EngineError> {
        self.check_instruction(req)?;
        ggtts_core::steer::refuse_steer(req, FAMILY)?;
        let reference_times = self.prepare_reference(req)?;
        let primed = self.primed_for(req)?;
        let c = &self.model.config;
        let (dim, per_patch) = (c.feat_dim as usize, c.patch_size as usize);
        let (tokens, own) = self.tokens_for(req.text, req.instruction());
        let settings = self.settings_for(tokens.len(), own, primed)?;
        let never = CancelSignal::new();
        let mut framed = vec![0f32; dim * per_patch];
        let out = self
            .model
            .generate_one(
                generator::Request {
                    tokens: &tokens,
                    settings: &settings,
                    prompt: None,
                    primed,
                },
                &mut Seeded(req.seed),
                cancel.unwrap_or(&never),
                |_, patch| {
                    by_frame(patch, dim, per_patch, &mut framed);
                    on_frame(UnitsRef::Latents {
                        dim: dim as u16,
                        frames: &framed,
                    });
                },
            )
            .map_err(EngineError)?;
        self.record(&out, reference_times);
        if out.stop == generator::Stop::Cancelled {
            return Ok(CancelOutcome::Stopped);
        }
        if events.level() > 0 {
            for (i, (patch, scores)) in out
                .latents
                .chunks_exact(dim * per_patch)
                .zip(&out.stop_scores)
                .enumerate()
            {
                let norm = patch.iter().map(|x| f64::from(*x) * f64::from(*x)).sum::<f64>().sqrt();
                events.emit(Event::LatentStep {
                    chunk: req.chunk,
                    frame: (i * per_patch) as u32,
                    norm,
                    p_stop: Some(p_stop(*scores)),
                });
            }
        }
        Ok(CancelOutcome::Completed(self.generated(&out)))
    }

    /// What the pipeline is handed for a finished draw: its patches frame by frame, and why it ended.
    fn generated(&self, out: &Output) -> Generated {
        let c = &self.model.config;
        let (dim, per_patch) = (c.feat_dim as usize, c.patch_size as usize);
        let mut frames = vec![0f32; out.latents.len()];
        for (patch, to) in out
            .latents
            .chunks_exact(dim * per_patch)
            .zip(frames.chunks_exact_mut(dim * per_patch))
        {
            by_frame(patch, dim, per_patch, to);
        }
        Generated {
            units: Units::Latents(Latents {
                dim: dim as u16,
                frames,
            }),
            stop: match out.stop {
                generator::Stop::Cap => Stop::Cap,
                _ => Stop::Eos,
            },
        }
    }

    /// Draw several chunks together, [`BATCH_ROWS`] at a time, each later chunk taking the row of the first to
    /// stop.
    fn draw_batch(
        &mut self,
        reqs: &[ChunkRequest<'_>],
        cancel: Option<&CancelSignal>,
        on_frame: &mut dyn FnMut(usize, UnitsRef<'_>),
        on_row_end: &mut dyn FnMut(usize, &Generated),
    ) -> Result<CancelOutcome<Vec<Generated>>, EngineError> {
        let c = &self.model.config;
        let (dim, per_patch) = (c.feat_dim as usize, c.patch_size as usize);
        let mut tokens = Vec::with_capacity(reqs.len());
        let mut settings = Vec::with_capacity(reqs.len());
        for req in reqs {
            self.check_instruction(req)?;
            ggtts_core::steer::refuse_steer(req, FAMILY)?;
        }
        // Every reference the batch needs is kept while it runs, so a batch holds no more than are kept.
        let mut keys: Vec<u64> = reqs
            .iter()
            .filter_map(|r| r.reference.as_ref().map(reference_key))
            .collect();
        keys.sort_unstable();
        keys.dedup();
        if keys.len() > KEPT_REFERENCES {
            return Err(EngineError(format!(
                "a batch carries {} different chunk references, and the {FAMILY} engine keeps {KEPT_REFERENCES} at \
                 once; draw them in smaller batches",
                keys.len()
            )));
        }
        let mut reference_times = reqs
            .iter()
            .map(|req| self.prepare_reference(req).map(Some))
            .collect::<Result<Vec<_>, _>>()?;
        let mut primed = Vec::with_capacity(reqs.len());
        for req in reqs {
            primed.push(self.primed_for(req)?);
        }
        for (req, p) in reqs.iter().zip(&primed) {
            let (t, own) = self.tokens_for(req.text, req.instruction());
            settings.push(self.settings_for(t.len(), own, *p)?);
            tokens.push(t);
        }
        let requests: Vec<generator::Request<'_>> = tokens
            .iter()
            .zip(&settings)
            .zip(&primed)
            .map(|((tokens, settings), primed)| generator::Request {
                tokens,
                settings,
                prompt: None,
                primed: *primed,
            })
            .collect();
        let mut seeded: Vec<Seeded> = reqs.iter().map(|r| Seeded(r.seed)).collect();
        let mut noises: Vec<&mut dyn Noise> = seeded.iter_mut().map(|s| s as &mut dyn Noise).collect();
        let never = CancelSignal::new();
        let mut framed = vec![0f32; dim * per_patch];
        let mut ended: Vec<(Output, usize)> = Vec::new();
        let this = &*self;
        let outs = this
            .model
            .generate_rows(
                &requests,
                BATCH_ROWS,
                &mut noises,
                cancel.unwrap_or(&never),
                &mut |i, _, patch| {
                    by_frame(patch, dim, per_patch, &mut framed);
                    on_frame(
                        i,
                        UnitsRef::Latents {
                            dim: dim as u16,
                            frames: &framed,
                        },
                    );
                },
                &mut |i, out| {
                    // A cancelled draw is not handed on: the call gives no results for it.
                    if out.stop != generator::Stop::Cancelled {
                        on_row_end(i, &this.generated(out));
                    }
                    ended.push((out.clone(), i));
                },
            )
            .map_err(EngineError)?;
        for (out, i) in &ended {
            self.record(out, reference_times[*i].take().unwrap_or_default());
        }
        Ok(match outs {
            Some(outs) => CancelOutcome::Completed(outs.iter().map(|o| self.generated(o)).collect()),
            None => CancelOutcome::Stopped,
        })
    }

    /// Add a draw's times to the ones not yet taken.
    fn record(&mut self, out: &Output, reference_times: ReferenceTimings) {
        let patches = out.patches as u64;
        let t = &out.timings;
        let named = |i: usize, d: std::time::Duration, calls: u64| NamedTiming {
            name: COMPONENTS[i],
            ns: d.as_nanos(),
            calls,
        };
        let [encode, prime, hit, miss] = reference_times.named();
        ComponentTimings::accumulate(
            &mut self.times,
            Some(ComponentTimings::of_named(&[
                named(0, t.prefill, 1),
                named(1, t.flow, t.flow_rows),
                named(2, t.encoder, patches.saturating_sub(1)),
                named(3, t.lm_step, patches.saturating_sub(1)),
                encode,
                prime,
                hit,
                miss,
            ])),
        );
    }

    fn refuse_hooks(hooks: &Hooks) -> Result<(), EngineError> {
        match hooks.wants().any() || !hooks.layers().is_empty() {
            true => Err(EngineError(format!(
                "the {FAMILY} engine exports nothing to tensor hooks"
            ))),
            false => Ok(()),
        }
    }

    fn completed(outcome: CancelOutcome<Generated>) -> Result<Generated, EngineError> {
        match outcome {
            CancelOutcome::Completed(g) => Ok(g),
            _ => Err(EngineError(format!(
                "the {FAMILY} engine stopped a draw nobody cancelled"
            ))),
        }
    }
}

/// The probability the stop head gave to stopping, from its two scores (go on, stop).
pub fn p_stop(scores: [f32; 2]) -> f64 {
    1.0 / (1.0 + (f64::from(scores[0]) - f64::from(scores[1])).exp())
}

/// A patch channel by channel (`c * frames + f`) to frame by frame (`f * dim + c`).
fn by_frame(patch: &[f32], dim: usize, frames: usize, out: &mut [f32]) {
    for c in 0..dim {
        for f in 0..frames {
            out[f * dim + c] = patch[c * frames + f];
        }
    }
}

impl ChunkGenerator for VoxGenerator {
    fn family(&self) -> &str {
        FAMILY
    }

    fn generate(&mut self, req: &ChunkRequest<'_>) -> Result<Generated, EngineError> {
        self.draw(req, &mut NullEvents, None, &mut |_| {})
            .and_then(Self::completed)
    }

    fn supports_cancellation(&self) -> bool {
        true
    }

    fn generate_cancellable(
        &mut self,
        req: &ChunkRequest<'_>,
        signal: &CancelSignal,
    ) -> Result<CancelOutcome<Generated>, EngineError> {
        self.draw(req, &mut NullEvents, Some(signal), &mut |_| {})
    }

    fn generate_traced(&mut self, req: &ChunkRequest<'_>, events: &mut dyn Events) -> Result<Generated, EngineError> {
        self.draw(req, events, None, &mut |_| {}).and_then(Self::completed)
    }

    fn generate_hooked(
        &mut self,
        req: &ChunkRequest<'_>,
        events: &mut dyn Events,
        hooks: &mut Hooks,
    ) -> Result<Generated, EngineError> {
        Self::refuse_hooks(hooks)?;
        self.generate_traced(req, events)
    }

    fn take_component_times(&mut self) -> Option<ComponentTimings> {
        self.times.take()
    }

    fn generate_framed(
        &mut self,
        req: &ChunkRequest<'_>,
        events: &mut dyn Events,
        hooks: &mut Hooks,
        cancel: Option<&CancelSignal>,
        on_frame: &mut dyn FnMut(UnitsRef<'_>),
    ) -> Result<CancelOutcome<Generated>, EngineError> {
        Self::refuse_hooks(hooks)?;
        self.draw(req, events, cancel, on_frame)
    }

    fn batch_rows(&self) -> usize {
        BATCH_ROWS
    }

    fn batch_refills(&self) -> bool {
        true
    }

    fn generate_batch(
        &mut self,
        reqs: &[ChunkRequest<'_>],
        cancel: Option<&CancelSignal>,
        on_frame: &mut dyn FnMut(usize, UnitsRef<'_>),
        on_row_end: &mut dyn FnMut(usize, &Generated),
    ) -> Result<CancelOutcome<Vec<Generated>>, EngineError> {
        self.draw_batch(reqs, cancel, on_frame, on_row_end)
    }
}

/// Where the decoder and the flow head run, as a load names it: `load.codec_runtime`, `load.codec_litert` and the
/// `flow_litert` file role (`load.file flow_litert=PATH`).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct DecoderChoice {
    /// `ggml`, `litert-cpu`, `litert-gpu` or `litert-gpu-fp16`; `None` or `auto` tries the GPU runtimes where a
    /// LiteRT file is given and this build has LiteRT, then ggml. Each part with a LiteRT file is chosen apart.
    pub runtime: Option<String>,
    /// VoxCPM2's decoder exported to LiteRT (`scripts/litert/voxcpm_vae_export.py`).
    pub litert: Option<std::path::PathBuf>,
    /// VoxCPM2's flow head exported to LiteRT (`scripts/litert/voxcpm_flow_export.py`).
    pub flow_litert: Option<std::path::PathBuf>,
    /// The folder LiteRT keeps each part's packed CPU weights in between loads (`litert` under `load.cache_dir`, as
    /// for Qwen3-TTS's decoder); `None` packs them in memory on every load. The samples do not depend on it.
    pub litert_cache: Option<std::path::PathBuf>,
}

/// The CPU threads VoxCPM's LiteRT decoder is compiled with: the count the ggml decoder would take beside a generator
/// of `generator` threads on `allowed` CPUs ([`crate::backend::compute_threads`]). LiteRT fixes its threads when it
/// compiles, so the cap is read once, at load, where ggml's is read at every decode.
pub fn litert_decoder_threads(decoder: usize, generator: usize, allowed: usize) -> usize {
    crate::backend::compute_threads(decoder.max(1) as i32, Some(generator.max(1) as i32), allowed).max(1) as usize
}

/// The file role a load gives VoxCPM2's flow head export by (`load.file flow_litert=PATH`).
pub const FLOW_LITERT_ROLE: &str = "flow_litert";

/// The path `load.file` gives for `role` (`ROLE=PATH` entries, checked by the load before an engine opens).
pub fn role_file(entries: &[String], role: &str) -> Option<std::path::PathBuf> {
    entries
        .iter()
        .find_map(|e| e.split_once('=').filter(|(r, _)| *r == role).map(|(_, p)| p.into()))
}

/// The decoder a load chose: ggml's, or LiteRT's.
enum Audio {
    Ggml(Box<Vae>),
    #[cfg(all(feature = "litert", unix))]
    LiteRt(Box<crate::litert::LiteRtVae>),
}

/// The decoder half: latent frames to audio.
pub struct VoxDecoder {
    audio: Audio,
    /// The ggml decoder's shape, which a LiteRT decoder was held to at load.
    dim: usize,
    patch: usize,
    rate: u32,
}

impl VoxDecoder {
    fn dim(&self) -> u16 {
        self.dim as u16
    }

    /// The frames of one carried block: one patch, so a patch is heard as soon as it is made.
    fn block_frames(&self) -> usize {
        self.patch
    }

    fn decode_block(&mut self, latents: &[f32], state: &mut Vec<Vec<f32>>) -> Result<Vec<f32>, String> {
        match &mut self.audio {
            Audio::Ggml(v) => v.decode_block(latents, state),
            #[cfg(all(feature = "litert", unix))]
            Audio::LiteRt(v) => v.decode_block(latents, state),
        }
    }

    /// A whole chunk from a fresh state, a patch at a time.
    fn decode_all(&mut self, latents: &[f32]) -> Result<Vec<f32>, String> {
        match &mut self.audio {
            Audio::Ggml(v) => Vae::decode(v, latents),
            #[cfg(all(feature = "litert", unix))]
            Audio::LiteRt(l) => {
                let mut state = Vec::new();
                let mut audio = Vec::new();
                for block in latents.chunks(self.patch * self.dim) {
                    audio.extend(l.decode_block(block, &mut state)?);
                }
                Ok(audio)
            }
        }
    }
}

// SAFETY: a `VoxDecoder` is its `Vae` or its LiteRT decoder, each the only owner of what it points at (LiteRT's
// environment, model and buffers are made for it and used from one thread at a time). A `Vae` is the only owner of everything it points at: its backend (the
// `Rc` is made in `VoxCpm::open` and moved in, never cloned out), its scheduler, and its own copy of the decoder's
// weights. Nothing in it is shared with the generator, which has a backend of its own, and ggml's contexts and CPU
// backends are not tied to the thread that made them. So moving the whole decoder to another thread, or lending it
// to one for a read, moves every reference to that state together.
unsafe impl Send for VoxDecoder {}

impl ChunkDecoder for VoxDecoder {
    fn sendable(&mut self) -> Option<&mut (dyn ChunkDecoder + Send)> {
        Some(self)
    }

    fn decode(&mut self, req: &DecodeRequest<'_>) -> Result<Pcm, EngineError> {
        let latents = req.units.latents_for(DECODER, self.dim())?;
        Ok(Pcm {
            samples: self.decode_all(&latents.frames).map_err(EngineError)?,
            sample_rate: self.rate,
        })
    }

    fn contract(&mut self) -> DecodeContract {
        DecodeContract::carried(self.block_frames(), self.rate).on_another_thread()
    }

    fn carried_block(&mut self, state: &mut CarriedState, units: &Units, pos: usize) -> Result<Vec<f32>, EngineError> {
        let latents = units.latents_for(DECODER, self.dim())?;
        if latents.n_frames() > self.block_frames() {
            return Err(EngineError(format!(
                "{DECODER} takes blocks of {} frames and was handed {}",
                self.block_frames(),
                latents.n_frames()
            )));
        }
        if (pos == 0) != state.is_empty() {
            return Err(EngineError(format!(
                "{DECODER} was handed the block at frame {pos} with {} carried state",
                if state.is_empty() { "no" } else { "a draw's" }
            )));
        }
        self.decode_block(&latents.frames, state).map_err(EngineError)
    }
}

/// The flow settings the engine takes: 2 to 100 solver steps, and a guidance scale from 1 (off) to 10. Ten steps
/// at scale 2 when a load names neither; a loaded engine states its model file's own scale.
pub const FLOW: FlowRange = ggtts_core::engines::VOXCPM_FLOW;

/// A loaded VoxCPM model: either version.
pub struct VoxCpm {
    info: EngineInfo,
    generator: VoxGenerator,
    decoder: VoxDecoder,
}

impl VoxCpm {
    /// Load both halves from the model file at `path`: the generator on `threads` CPU threads, the decoder on
    /// `settings.decoder_threads` (the load's threads when unset), capped beside the generator's
    /// ([`Settings::decoder_threads`]).
    pub fn open(path: &Path, threads: usize, settings: Settings) -> Result<Self, String> {
        Self::open_in_voice(path, None, threads, settings)
    }

    /// [`Self::open`] in a voice to clone (`load.voice`): a clip, or a record of a clip and its transcript
    /// ([`crate::reference`]). The clip is prepared here, once, or read as it was prepared before.
    pub fn open_in_voice(
        path: &Path,
        voice: Option<&Path>,
        threads: usize,
        settings: Settings,
    ) -> Result<Self, String> {
        Self::open_with(path, None, voice, threads, settings)
    }

    /// [`Self::open_in_voice`] with the audio decoder read from `decoder` (the `vae` file role, `load.codec`) in
    /// place of the model file's own. It is for a model file whose decoder weights were quantized with the rest
    /// (DESIGN.md, "The decoder of a quantized file"). `decoder` is any VoxCPM GGUF of the same version, and only
    /// its decoder is read; another version's is refused, since each version's latent frames are its own. A
    /// voice is still prepared with the model file's encoder, which the generator was trained beside.
    pub fn open_with(
        path: &Path,
        decoder: Option<&Path>,
        voice: Option<&Path>,
        threads: usize,
        settings: Settings,
    ) -> Result<Self, String> {
        Self::open_decoding(path, decoder, voice, threads, settings, &DecoderChoice::default())
    }

    /// [`Self::open_with`] with the decoder's runtime chosen by [`runtime::choose`] from `runtime`: a LiteRT
    /// runtime decodes from `runtime.litert`, and is held to the ggml decoder on three fixed blocks before it is used.
    pub fn open_decoding(
        path: &Path,
        decoder: Option<&Path>,
        voice: Option<&Path>,
        threads: usize,
        settings: Settings,
        runtime: &DecoderChoice,
    ) -> Result<Self, String> {
        if let Some(steps) = settings
            .flow_steps
            .filter(|n| !i32::try_from(*n).is_ok_and(|n| FLOW.takes_steps(n)))
        {
            return Err(format!(
                "load.flow_steps {steps}: VoxCPM needs {} to {} solver steps",
                FLOW.steps.0, FLOW.steps.1
            ));
        }
        let header = ggtts_core::gguf_meta::header(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let tokenizer = Tokenizer::from_header(&header).map_err(|e| format!("{}: {e}", path.display()))?;
        let decoder_threads = decoder_threads(threads, settings.decoder_threads)?;
        let mut model = Model::load(
            path,
            Backend::new_with_pool(settings.device, threads, None, settings.persistent_pool)?,
        )?;
        let flow_runtime = choose_flow(&mut model, runtime, threads, LITERT_LIBRARY)?;
        let beside = Some(threads.max(1) as i32);
        let from = decoder.unwrap_or(path);
        let vae = Vae::load(
            from,
            Backend::new_with_pool(settings.device, decoder_threads, beside, settings.persistent_pool)?,
            Some(model.config.version),
        )
        .map_err(|e| {
            // A refusal names the file it is about; one that does not is given it here.
            let at = from.display().to_string();
            if e.contains(&at) {
                e
            } else {
                format!("{at}: {e}")
            }
        })?;
        let (dim, patch, rate) = (vae.latent_dim(), vae.config.patch_size as usize, vae.sample_rate());
        let litert_threads = litert_decoder_threads(decoder_threads, threads, ggtts_ggml_sys::allowed_cpus_now());
        let chosen = choose_decoder(vae, runtime, litert_threads, LITERT_LIBRARY)?;
        let runtime_name = chosen.runtime;
        let voice = match voice {
            Some(at) => {
                let prepared = reference::prepare(&Voice::read(at)?, path, &model.config, threads)?;
                // What every chunk of a read would do again for the voice is done here, once.
                let primed = model.prime(&prepared.prompt())?;
                Some((prepared, primed))
            }
            None => None,
        };
        Ok(Self {
            info: EngineInfo {
                family: FAMILY.into(),
                backend: backend_label(settings.device, runtime_name, flow_runtime),
                // Held to the reference implementation patch by patch on the reference's own history; a free
                // run parts ways with it where its quantiser rounds the other way (DESIGN.md).
                parity: "distribution".into(),
            },
            generator: VoxGenerator {
                model,
                tokenizer,
                settings,
                voice,
                times: None,
                source: (path.to_path_buf(), threads),
                references: Vec::new(),
                reference_encodes: 0,
            },
            decoder: VoxDecoder {
                audio: chosen.part,
                dim,
                patch,
                rate,
            },
        })
    }

    pub fn config(&self) -> &Config {
        self.generator.config()
    }

    /// The generator half, for what it states of itself.
    pub fn generator(&self) -> &VoxGenerator {
        &self.generator
    }
}

/// The decoder `decoder` names, by [`runtime::choose`]: ggml's `vae`, or LiteRT's from `decoder.litert`, held to
/// `vae` on [`runtime::check_decoder`] and dropped for it when it fails and no runtime was named.
/// The engine's `backend`: the device ggml runs on (`ggml-cpu`, or `ggml-cuda`, with the CPU beside it only for ops
/// CUDA lacks), then the decoder's runtime when it is not ggml (`ggml-cpu+litert-gpu-fp16`, as Qwen3-TTS names its
/// codec's), then the flow head's (`+flow-litert-gpu-fp16`).
fn backend_label(device: Device, decoder: &str, flow: &str) -> String {
    let mut out = String::from(match device {
        Device::Cpu => "ggml-cpu",
        Device::Cuda => "ggml-cuda",
    });
    if decoder != runtime::GGML {
        out += &format!("+{decoder}");
    }
    if flow != runtime::GGML {
        out += &format!("+flow-{flow}");
    }
    out
}

/// The flow head `choice` names, by [`runtime::choose`]: ggml's (the model's own), or LiteRT's from
/// `choice.flow_litert`, held to ggml's on [`runtime::check_flow`] and passed over when it fails and no runtime was
/// named. Without a flow head file, ggml's, with nothing tried.
fn choose_flow(
    model: &mut Model,
    choice: &DecoderChoice,
    threads: usize,
    library: &str,
) -> Result<&'static str, String> {
    let Some(file) = choice.flow_litert.as_deref() else {
        return Ok(runtime::GGML);
    };
    if model.config.version != Version::Two {
        return Err(format!(
            "load.file {FLOW_LITERT_ROLE}: only VoxCPM2's flow head has a LiteRT export, and this is {}",
            model.config.version.name()
        ));
    }
    let asked = choice.runtime.as_deref().filter(|r| *r != "auto");
    if asked == Some(runtime::GGML) {
        return Err(format!(
            "load.file {FLOW_LITERT_ROLE}: refused with load.codec_runtime ggml, which runs the flow head without it"
        ));
    }
    let c = &model.config;
    let (patch, steer) = (
        (c.feat_dim * c.patch_size) as usize,
        // VoxCPM2's steering is two tokens of the flow head's width.
        2 * c.flow.hidden as usize,
    );
    let reference: &Model = model;
    let chosen = runtime::choose(
        FLOW_HEAD,
        asked,
        &runtime::auto_tries(cfg!(all(feature = "litert", unix))),
        |name| match name {
            runtime::GGML => Ok(None),
            _ => open_flow(name, file, threads, choice.litert_cache.as_deref(), library).map(Some),
        },
        |_, candidate| match candidate {
            Some(head) => runtime::check_flow(
                head.as_ref(),
                reference,
                patch,
                steer,
                BATCH_ROWS,
                runtime::FLOW_TOLERANCE,
            ),
            None => Ok(()),
        },
    )?;
    if chosen.runtime != runtime::GGML {
        tracing::info!("{FLOW_HEAD} runs on {}", chosen.runtime);
    }
    model.set_flow_head(chosen.part);
    Ok(chosen.runtime)
}

#[cfg(all(feature = "litert", unix))]
fn open_flow(
    name: &'static str,
    file: &Path,
    threads: usize,
    cache: Option<&Path>,
    library: &str,
) -> Result<Box<dyn runtime::FlowHead>, String> {
    // The flow head is part of generation, so it takes the generator's threads, as ggml's flow head does.
    crate::litert_flow::LiteRtFlow::load_with(library, file, litert_accel(name)?, threads as i32, cache)
        .map(|f| Box::new(f) as Box<dyn runtime::FlowHead>)
}

#[cfg(not(all(feature = "litert", unix)))]
fn open_flow(
    name: &'static str,
    _: &Path,
    _: usize,
    _: Option<&Path>,
    _: &str,
) -> Result<Box<dyn runtime::FlowHead>, String> {
    Err(format!(
        "load.codec_runtime {name}: this build has no LiteRT (rebuild with --features litert)"
    ))
}

fn choose_decoder(
    vae: Vae,
    decoder: &DecoderChoice,
    threads: usize,
    library: &str,
) -> Result<runtime::Chosen<Audio>, String> {
    let asked = decoder.runtime.as_deref().filter(|r| *r != "auto");
    let litert = cfg!(all(feature = "litert", unix)) && decoder.litert.is_some();
    // The runtime names where every part with a LiteRT file runs. Given only the flow head's file, it is the flow
    // head's, and the decoder, which has no file to run on LiteRT from, stays on ggml.
    let asked = match asked {
        Some(r) if r.starts_with("litert-") && decoder.litert.is_none() && decoder.flow_litert.is_some() => {
            Some(runtime::GGML)
        }
        other => other,
    };
    if asked.is_some_and(|r| r.starts_with("litert-")) && decoder.litert.is_none() {
        return Err(format!(
            "load.codec_runtime {}: {DECODER} on LiteRT needs load.codec_litert, its LiteRT export",
            asked.unwrap_or_default()
        ));
    }
    if asked == Some(runtime::GGML) && decoder.litert.is_some() {
        return Err("load.codec_litert: refused with load.codec_runtime ggml, which decodes without it".into());
    }
    // The load and the check both reach the ggml decoder: the check as the reference, the load to take it last.
    let vae = std::cell::RefCell::new(Some(vae));
    let chosen = runtime::choose(
        DECODER,
        asked,
        &runtime::auto_tries(litert),
        |name| {
            if name == runtime::GGML {
                return Ok(Audio::Ggml(Box::new(
                    vae.borrow_mut().take().expect("ggml is tried once, last"),
                )));
            }
            open_litert(name, decoder, threads, library)
        },
        |_, candidate| match (candidate, vae.borrow_mut().as_mut()) {
            #[cfg(all(feature = "litert", unix))]
            (Audio::LiteRt(l), Some(reference)) => {
                let (channels, frames) = (reference.latent_dim(), reference.config.patch_size as usize);
                runtime::check_decoder(l.as_mut(), reference, channels, frames, runtime::DECODER_TOLERANCE)
            }
            _ => Ok(()),
        },
    )?;
    if !chosen.passed_over.is_empty() || chosen.runtime != runtime::GGML {
        tracing::info!("{DECODER} runs on {}", chosen.runtime);
    }
    Ok(chosen)
}

/// LiteRT's runtime library, opened by name from the loader's path.
#[cfg(all(feature = "litert", unix))]
const LITERT_LIBRARY: &str = ggtts_litert::LIBRARY;
#[cfg(not(all(feature = "litert", unix)))]
const LITERT_LIBRARY: &str = "libLiteRt.so";

#[cfg(all(feature = "litert", unix))]
fn open_litert(name: &'static str, decoder: &DecoderChoice, threads: usize, library: &str) -> Result<Audio, String> {
    let accel = litert_accel(name)?;
    let file = decoder.litert.as_deref().ok_or("no load.codec_litert file")?;
    crate::litert::LiteRtVae::load_with(library, file, accel, threads as i32, decoder.litert_cache.as_deref())
        .map(|v| Audio::LiteRt(Box::new(v)))
}

/// The LiteRT accelerator a `load.codec_runtime` value names.
#[cfg(all(feature = "litert", unix))]
fn litert_accel(name: &str) -> Result<ggtts_litert::Accel, String> {
    match name {
        "litert-cpu" => Ok(ggtts_litert::Accel::Cpu),
        "litert-gpu" => Ok(ggtts_litert::Accel::Gpu),
        "litert-gpu-fp16" => Ok(ggtts_litert::Accel::GpuFp16),
        other => Err(format!("{other} is not a LiteRT runtime")),
    }
}

#[cfg(not(all(feature = "litert", unix)))]
fn open_litert(name: &'static str, _: &DecoderChoice, _: usize, _: &str) -> Result<Audio, String> {
    Err(format!(
        "load.codec_runtime {name}: this build has no LiteRT (rebuild with --features litert)"
    ))
}

impl Engine for VoxCpm {
    fn info(&self) -> &EngineInfo {
        &self.info
    }

    fn p_stop_semantics(&self) -> Option<&'static str> {
        Some("the stop head's probability that the text has been spoken, read before each patch")
    }

    fn profile(&self) -> &Profile {
        &ggtts_core::engines::VOXCPM_PROFILE
    }

    fn unit_format(&self) -> Option<UnitFormat> {
        let c = self.config();
        Some(UnitFormat {
            kind: UnitKind::Latents,
            width: c.feat_dim as u16,
            frames_per_step: c.patch_size as u16,
            step_audio_s: c.seconds_per_patch(),
            sample_rate: c.out_sample_rate as u32,
        })
    }

    fn component_names(&self) -> &'static [&'static str] {
        COMPONENTS
    }

    fn capabilities(&self) -> Capabilities {
        Capabilities {
            flow: Some(FlowRange {
                default_guidance: f64::from(self.config().guidance),
                ..FLOW
            }),
            // The loaded version says what a voice needs: VoxCPM 1.5 only continues a clip it has the words of.
            reference: Some(Reference {
                transcript: match self.config().version {
                    Version::One => "required",
                    Version::Two => "optional",
                },
                sample_rate: Some(self.config().sample_rate as u32),
            }),
            // VoxCPM2 hears a clip as a reference, so a chunk can take one handed with its request; VoxCPM 1.5
            // only continues a clip it has the words of, and a load that names a voice keeps that voice (the
            // pipeline's `render.anchor` reads this, so it hands no reference where one would be refused).
            chunk_reference: self.config().version == Version::Two && self.generator.voice().is_none(),
            // VoxCPM2 takes a description unless the load continues a clip; the reason travels with a refusal.
            instruction: self.generator.no_instruction_why().is_none(),
            no_instruction_why: self.generator.no_instruction_why(),
            ..Capabilities::of(FAMILY).expect("voxcpm is a registered engine")
        }
        .compiled_codec_runtimes(cfg!(all(feature = "litert", unix)))
        .compiled_devices(cfg!(feature = "cuda"))
    }

    fn generate(&mut self, req: &ChunkRequest<'_>) -> Result<Generated, EngineError> {
        self.generator.generate(req)
    }

    fn supports_cancellation(&self) -> bool {
        true
    }

    fn generate_cancellable(
        &mut self,
        req: &ChunkRequest<'_>,
        signal: &CancelSignal,
    ) -> Result<CancelOutcome<Generated>, EngineError> {
        self.generator.generate_cancellable(req, signal)
    }

    fn generate_traced(&mut self, req: &ChunkRequest<'_>, events: &mut dyn Events) -> Result<Generated, EngineError> {
        self.generator.generate_traced(req, events)
    }

    fn generate_hooked(
        &mut self,
        req: &ChunkRequest<'_>,
        events: &mut dyn Events,
        hooks: &mut Hooks,
    ) -> Result<Generated, EngineError> {
        self.generator.generate_hooked(req, events, hooks)
    }

    fn decode(&mut self, req: &DecodeRequest<'_>) -> Result<Pcm, EngineError> {
        self.decoder.decode(req)
    }

    fn decode_contract(&mut self) -> DecodeContract {
        self.decoder.contract()
    }

    fn split(&mut self) -> Option<Split<'_>> {
        Some(Split {
            generator: &mut self.generator,
            decoder: &mut self.decoder,
        })
    }
}

#[cfg(test)]
mod decoder_thread_tests {
    use super::{decoder_threads, litert_decoder_threads};

    /// LiteRT's decoder takes the count the ggml decoder takes beside the generator, so the two leave each other
    /// the CPUs ggml's would; alone on enough CPUs it keeps its count.
    #[test]
    fn the_litert_decoder_takes_the_ggml_decoders_count_beside_the_generator() {
        for allowed in [1usize, 2, 4, 8] {
            for generator in 1..=allowed {
                for decoder in 1..=allowed {
                    let want = crate::backend::compute_threads(decoder as i32, Some(generator as i32), allowed);
                    assert_eq!(litert_decoder_threads(decoder, generator, allowed), want as usize);
                }
            }
        }
        // Four of each on four CPUs: the decoder gives up what the generator holds.
        assert!(litert_decoder_threads(4, 4, 4) < 4);
        assert_eq!(litert_decoder_threads(2, 2, 8), 2);
        assert_eq!(litert_decoder_threads(0, 0, 1), 1);
    }

    #[test]
    fn the_decoder_takes_the_load_threads_or_the_count_given() {
        assert_eq!(decoder_threads(4, None), Ok(4));
        assert_eq!(decoder_threads(4, Some(2)), Ok(2));
        assert_eq!(decoder_threads(0, None), Ok(1));
        for n in [0, -3] {
            let e = decoder_threads(4, Some(n)).unwrap_err();
            assert!(e.contains("load.decoder_threads") && e.contains("at least one"), "{e}");
        }
    }
}

/// The decoder's runtime choice (#1232). Opt-in: `GGTTS_VOXCPM_DECODER_MODEL` names a VoxCPM2 model file whose
/// decoder is the reference; `GGTTS_VOXCPM_LITERT_FILE` the decoder's LiteRT export, for the test that runs it
/// (with LiteRT's library on the loader's path). Each test without what it needs passes without checking.
#[cfg(test)]
mod backend_name {
    use super::*;

    #[test]
    fn the_backend_names_each_part_that_is_not_on_ggml() {
        assert_eq!(backend_label(Device::Cpu, "ggml", "ggml"), "ggml-cpu");
        assert_eq!(
            backend_label(Device::Cpu, "litert-gpu-fp16", "ggml"),
            "ggml-cpu+litert-gpu-fp16"
        );
        assert_eq!(
            backend_label(Device::Cpu, "ggml", "litert-cpu"),
            "ggml-cpu+flow-litert-cpu"
        );
        assert_eq!(
            backend_label(Device::Cpu, "litert-gpu", "litert-gpu"),
            "ggml-cpu+litert-gpu+flow-litert-gpu"
        );
        // A load on CUDA says so: the render log and the engine's `backend` name the device the graphs ran on.
        assert_eq!(backend_label(Device::Cuda, "ggml", "ggml"), "ggml-cuda");
    }

    #[test]
    fn the_flow_export_is_found_by_its_role_among_file_entries() {
        let entries = [
            "vae_encoder=a.gguf".to_string(),
            "flow_litert=dir/f=1.tflite".to_string(),
        ];
        assert_eq!(role_file(&entries, FLOW_LITERT_ROLE), Some("dir/f=1.tflite".into()));
        assert_eq!(role_file(&entries[..1], FLOW_LITERT_ROLE), None);
    }
}

#[cfg(test)]
mod decoder_choice {
    use super::*;
    use std::path::PathBuf;

    fn vae() -> Option<Vae> {
        let model = std::env::var_os("GGTTS_VOXCPM_DECODER_MODEL")?;
        Some(Vae::load(Path::new(&model), Backend::cpu(2).unwrap(), None).unwrap())
    }

    fn choice(runtime: Option<&str>, litert: Option<PathBuf>) -> DecoderChoice {
        DecoderChoice {
            runtime: runtime.map(str::to_string),
            litert,
            flow_litert: None,
            litert_cache: None,
        }
    }

    /// Any file that exists: the library is opened before the file is read.
    fn some_file() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("Cargo.toml")
    }

    const ABSENT: &str = "libLiteRt-not-here.so";

    #[test]
    fn a_named_runtime_given_only_the_flow_heads_file_keeps_the_decoder_on_ggml() {
        let Some(first) = vae() else { return };
        let only_flow = DecoderChoice {
            flow_litert: Some(some_file()),
            ..choice(Some("litert-cpu"), None)
        };
        let chosen = choose_decoder(first, &only_flow, 1, ABSENT).unwrap();
        assert_eq!(chosen.runtime, runtime::GGML);
        assert!(chosen.passed_over.is_empty(), "{:?}", chosen.passed_over);
        // With neither file the named runtime has nothing to run, and is refused.
        let Some(second) = vae() else { return };
        let err = choose_decoder(second, &choice(Some("litert-cpu"), None), 1, ABSENT)
            .map(|_| ())
            .unwrap_err();
        assert!(err.contains("needs load.codec_litert"), "{err}");
    }

    #[test]
    fn with_no_runtime_named_and_no_litert_the_decoder_is_ggml() {
        let Some(vae) = vae() else { return };
        let chosen = choose_decoder(vae, &choice(None, Some(some_file())), 1, ABSENT).unwrap();
        assert_eq!(chosen.runtime, runtime::GGML);
        assert!(matches!(chosen.part, Audio::Ggml(_)));
        if cfg!(all(feature = "litert", unix)) {
            // Both GPU runtimes were tried and passed over, each saying why.
            let tried: Vec<_> = chosen.passed_over.iter().map(|p| p.runtime).collect();
            assert_eq!(tried, runtime::AUTO_ORDER);
            assert!(
                chosen.passed_over.iter().all(|p| p.why.contains(ABSENT)),
                "{:?}",
                chosen.passed_over
            );
        } else {
            assert!(chosen.passed_over.is_empty());
        }
    }

    #[test]
    fn a_named_litert_runtime_that_cannot_load_is_refused_never_swapped() {
        let Some(vae) = vae() else { return };
        let err = choose_decoder(vae, &choice(Some("litert-gpu"), Some(some_file())), 1, ABSENT)
            .map(|_| ())
            .unwrap_err();
        assert!(err.starts_with("load.codec_runtime litert-gpu"), "{err}");
        if cfg!(all(feature = "litert", unix)) {
            assert!(err.contains(ABSENT), "{err}");
        } else {
            assert!(err.contains("no LiteRT"), "{err}");
        }
    }

    #[test]
    fn a_litert_runtime_needs_the_export_and_ggml_refuses_one() {
        let Some(vae) = vae() else { return };
        let err = choose_decoder(vae, &choice(Some("litert-cpu"), None), 1, ABSENT)
            .map(|_| ())
            .unwrap_err();
        assert!(err.contains("load.codec_litert"), "{err}");
        let vae = self::vae().unwrap();
        let err = choose_decoder(vae, &choice(Some("ggml"), Some(some_file())), 1, ABSENT)
            .map(|_| ())
            .unwrap_err();
        assert!(err.starts_with("load.codec_litert"), "{err}");
    }

    #[cfg(all(feature = "litert", unix))]
    #[test]
    fn a_named_litert_cpu_decoder_loads_and_passes_its_check() {
        let (Some(vae), Some(file)) = (vae(), std::env::var_os("GGTTS_VOXCPM_LITERT_FILE")) else {
            return;
        };
        let chosen = choose_decoder(vae, &choice(Some("litert-cpu"), Some(file.into())), 2, LITERT_LIBRARY).unwrap();
        assert_eq!(chosen.runtime, "litert-cpu");
        assert!(matches!(chosen.part, Audio::LiteRt(_)));
    }
}
