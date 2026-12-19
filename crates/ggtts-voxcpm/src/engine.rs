//! The VoxCPM engine: the generator and the decoder behind the traits the shared pipeline drives.
//!
//! One engine serves both versions. The model file says which it is, and the two halves are loaded from that one
//! file: [`VoxGenerator`] (text to latent patches) and [`VoxDecoder`] (latent frames to audio). They own disjoint
//! state, each on its own backend, so a scheduler may drive them apart ([`Engine::split`]).
//!
//! What a load may set, and nothing else: the flow's step count and guidance scale, the temperature of each
//! patch's starting noise, and a cap on a draw's length. A request carries the seed, and a draw can be cancelled
//! between patches. The engine takes no style instruction, no steering and no speaker.
//!
//! The units are latent frames, frame by frame ([`Latents`]). One generation step makes one patch of them, and the
//! decoder turns each frame into a fixed number of samples as it arrives, with carried state and no lookahead.

use std::path::Path;

use ggtts_core::cancel::{CancelOutcome, CancelSignal};
use ggtts_core::capabilities::{Capabilities, FlowRange, Reference};
use ggtts_core::components::{ComponentTimings, NamedTiming};
use ggtts_core::engine::{
    refuse_instruction, CarriedState, ChunkDecoder, ChunkGenerator, ChunkRequest, DecodeContract, DecodeRequest,
    Engine, EngineError, EngineInfo, Generated, Latents, Pcm, Split, Stop, UnitFormat, UnitKind, Units, UnitsRef,
};
use ggtts_core::hooks::Hooks;
use ggtts_core::profile::Profile;
use ggtts_core::trace::{Event, Events, NullEvents};

use crate::backend::Backend;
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

/// The parts of a draw the engine times: reading the text, the flow head's solves, the local encoder, and the
/// language models' steps.
pub const COMPONENTS: &[&str] = &["text_read", "flow_solve", "local_encoder", "lm_step"];

const DECODER: &str = "the voxcpm decoder";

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
}

impl VoxGenerator {
    /// The voice the load named, as it was prepared.
    pub fn voice(&self) -> Option<&Prepared> {
        self.voice.as_ref().map(|(v, _)| v)
    }

    /// A request's tokens, and how many of them are the text's own. A voice that is continued puts its
    /// transcript ahead of the text, as one text.
    fn tokens_for(&self, text: &str) -> (Vec<u32>, usize) {
        match self.voice().and_then(|v| v.transcript.as_deref()) {
            Some(said) => (
                self.tokenizer.request(&format!("{said}{text}")),
                self.tokenizer.request(text).len(),
            ),
            None => {
                let t = self.tokenizer.request(text);
                let n = t.len();
                (t, n)
            }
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
    fn settings_for(&self, tokens: usize, own: usize) -> Result<generator::Settings, EngineError> {
        let c = &self.model.config;
        let voice = self
            .voice
            .as_ref()
            .map_or(0, |(_, p)| p.prompt().positions((c.feat_dim * c.patch_size) as usize));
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
        refuse_instruction(req, FAMILY)?;
        ggtts_core::steer::refuse_steer(req, FAMILY)?;
        let c = &self.model.config;
        let (dim, per_patch) = (c.feat_dim as usize, c.patch_size as usize);
        let (tokens, own) = self.tokens_for(req.text);
        let settings = self.settings_for(tokens.len(), own)?;
        let never = CancelSignal::new();
        let mut framed = vec![0f32; dim * per_patch];
        let out = self
            .model
            .generate_one(
                generator::Request {
                    tokens: &tokens,
                    settings: &settings,
                    prompt: None,
                    primed: self.voice.as_ref().map(|(_, p)| p),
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
        self.record(&out, &settings);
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
            refuse_instruction(req, FAMILY)?;
            ggtts_core::steer::refuse_steer(req, FAMILY)?;
            let (t, own) = self.tokens_for(req.text);
            settings.push(self.settings_for(t.len(), own)?);
            tokens.push(t);
        }
        let requests: Vec<generator::Request<'_>> = tokens
            .iter()
            .zip(&settings)
            .map(|(tokens, settings)| generator::Request {
                tokens,
                settings,
                prompt: None,
                primed: self.voice.as_ref().map(|(_, p)| p),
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
            self.record(out, &settings[*i]);
        }
        Ok(match outs {
            Some(outs) => CancelOutcome::Completed(outs.iter().map(|o| self.generated(o)).collect()),
            None => CancelOutcome::Stopped,
        })
    }

    /// Add a draw's times to the ones not yet taken.
    fn record(&mut self, out: &Output, settings: &generator::Settings) {
        let patches = out.patches as u64;
        let evals = settings.steps as u64 * if settings.guidance == 1.0 { 1 } else { 2 };
        let t = &out.timings;
        let named = |i: usize, d: std::time::Duration, calls: u64| NamedTiming {
            name: COMPONENTS[i],
            ns: d.as_nanos(),
            calls,
        };
        ComponentTimings::accumulate(
            &mut self.times,
            Some(ComponentTimings::of_named(&[
                named(0, t.prefill, 1),
                named(1, t.flow, patches * evals),
                named(2, t.encoder, patches.saturating_sub(1)),
                named(3, t.lm_step, patches.saturating_sub(1)),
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

/// The decoder half: latent frames to audio.
pub struct VoxDecoder {
    vae: Vae,
}

impl VoxDecoder {
    fn dim(&self) -> u16 {
        self.vae.latent_dim() as u16
    }

    /// The frames of one carried block: one patch, so a patch is heard as soon as it is made.
    fn block_frames(&self) -> usize {
        self.vae.config.patch_size as usize
    }
}

// SAFETY: a `VoxDecoder` is its `Vae`, and a `Vae` is the only owner of everything it points at: its backend (the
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
            samples: self.vae.decode(&latents.frames).map_err(EngineError)?,
            sample_rate: self.vae.sample_rate(),
        })
    }

    fn contract(&mut self) -> DecodeContract {
        DecodeContract::carried(self.block_frames(), self.vae.sample_rate()).on_another_thread()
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
        self.vae.decode_block(&latents.frames, state).map_err(EngineError)
    }
}

/// The flow settings the engine takes: 1 to 100 solver steps, and a guidance scale from 1 (off) to 10. Ten steps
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
        let header = ggtts_core::gguf_meta::header(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let tokenizer = Tokenizer::from_header(&header).map_err(|e| format!("{}: {e}", path.display()))?;
        let decoder_threads = decoder_threads(threads, settings.decoder_threads)?;
        let model = Model::load(path, Backend::cpu(threads)?)?;
        let beside = Some(threads.max(1) as i32);
        // One runtime today, so this always ends on the CPU; the rule a second one arrives into is `runtime`'s.
        let vae = runtime::choose(
            DECODER,
            None,
            &runtime::auto_tries(false),
            |_| {
                let from = decoder.unwrap_or(path);
                Vae::load(
                    from,
                    Backend::cpu_beside(decoder_threads, beside)?,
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
                })
            },
            |_, _| Ok(()),
        )?
        .part;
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
                backend: "ggml-cpu".into(),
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
            },
            decoder: VoxDecoder { vae },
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
            ..Capabilities::of(FAMILY).expect("voxcpm is a registered engine")
        }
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
    use super::decoder_threads;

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
