//! The latent fake: a scripted engine whose generator hands its decoder continuous latent frames, not codec tokens.
//!
//! It is the pipeline's test engine for an architecture that has no tokens: no model, no compute backend. It differs
//! from [`FakeEngine`](crate::FakeEngine) in every way a continuous engine does:
//!
//! * its units are [`Latents`] of dimension [`DIM`], at [`FRAME_RATE`] frames a second;
//! * one generation step makes [`FRAMES_PER_STEP`] frames, so a frame callback carries more than one;
//! * its audio is at [`SAMPLE_RATE`], which is not the codec engines' rate;
//! * its generator and decoder are separate halves ([`Engine::split`]), and the decoder is a pure function of the
//!   latents: it may run on another thread, decode block by block with carried state, or take frames as they are
//!   generated, and each way gives the samples of the whole decode.
//!
//! A draw is [`LEAD_FRAMES`] silent frames, one frame per 40 ms of speech (a quarter second per CJK character, as
//! the fake), then silent frames to the end, at least [`TAIL_FRAMES`]. A frame's first value is its gain (zero in the
//! silence, a per-draw level in `[0.5, 1)` in the speech); the rest are a function of the seed, the frame and the
//! dimension, so a seed change is visible in the latents. A frame decodes to [`SAMPLES_PER_FRAME`] samples of a
//! [`TONE_HZ`] sine, which is a whole number of cycles, so frames join without a step.
//!
//! It takes a language: each name of [`LANGUAGES`] has a row of its own, which is drawn into the seed, so a front end
//! that drops or changes the value is heard. The default, `zh`, is row 0 and changes nothing.
//!
//! The decoder refuses codec tokens, and latent frames of another dimension, by name.

use ggtts_core::cancel::{CancelOutcome, CancelSignal};
use ggtts_core::capabilities::Capabilities;
use ggtts_core::components::{ComponentTimings, NamedTiming};
use ggtts_core::engine::{
    refuse_instruction, CarriedState, ChunkDecoder, ChunkGenerator, ChunkRequest, DecodeContract, Engine, EngineError,
    EngineInfo, Generated, Latents, Pcm, Split, Stop, UnitFormat, UnitKind, Units, UnitsRef,
};
use ggtts_core::hooks::Hooks;
use ggtts_core::languages::{self, Declared, Identity, Languages, ReleaseLanguages};
use ggtts_core::profile::Profile;
use ggtts_core::trace::{Event, Events};

use crate::{fake_token, FakeEngine};

/// The flow this engine stands in with ([`ggtts_core::engines::FAKE_LATENT_FLOW`]).
pub const FLOW: ggtts_core::capabilities::FlowRange = ggtts_core::engines::FAKE_LATENT_FLOW;

/// The parts of this engine's generation it reports: the language model's step and the flow's solve. Not a
/// talker and a code predictor, so `ggtts-timing/2` has no field for either.
pub const COMPONENTS: &[&str] = &["lm_step", "flow_solve"];

/// The engine's family name.
pub const FAMILY: &str = "fake-latent";
/// Values per latent frame.
pub const DIM: u16 = 8;
/// Latent frames one generation step makes.
pub const FRAMES_PER_STEP: u16 = 2;
/// Latent frames per second of audio.
pub const FRAME_RATE: f64 = 25.0;
/// The decoder's sample rate.
pub const SAMPLE_RATE: u32 = 48_000;
/// Samples one latent frame decodes to.
pub const SAMPLES_PER_FRAME: usize = 1_920;
/// Frames in one carried-state block. Not a multiple of [`FRAMES_PER_STEP`], so a step's frames straddle blocks.
pub const BLOCK_FRAMES: usize = 5;
/// Silent frames before the speech.
pub const LEAD_FRAMES: usize = 8;
/// Silent frames after the speech, at least.
pub const TAIL_FRAMES: usize = 12;
/// The tone: nine cycles per frame.
pub const TONE_HZ: f64 = 225.0;

const DECODER: &str = "the fake latent decoder";

/// The languages this engine declares, as a model file would, with a row each. Every value of `load.language` but `auto`
/// is here, and no two share a row.
pub const LANGUAGES: &[(&str, i32)] = &[
    ("chinese", 0),
    ("english", 1),
    ("german", 2),
    ("italian", 3),
    ("portuguese", 4),
    ("spanish", 5),
    ("japanese", 6),
    ("korean", 7),
    ("french", 8),
    ("russian", 9),
    ("cantonese", 10),
    ("mandarin", 11),
];

/// This engine's languages, in the shape a model file's are.
fn languages() -> Languages {
    Languages {
        declared: Declared::of_release(&ReleaseLanguages {
            declares: LANGUAGES,
            reads: &[],
        }),
        identity: Identity::Unknown,
    }
}

/// What a language's row does to a draw's seed: nothing for row 0, the default's.
fn row_seed(row: i32) -> u64 {
    u64::from(row.unsigned_abs())
        .wrapping_mul(0x9e37_79b9_7f4a_7c15)
        .rotate_left(u32::from(row < 0))
}

/// What a paced engine ([`LatentFake::paced`]) says a generation step costs: stand-in numbers, not a measurement.
/// A language-model step, each of the flow solver's network evaluations in a step, what each further live row adds
/// to a batched step as a share of it, and the decode per second of audio.
pub const LM_STEP_S: f64 = 0.01;
/// See [`LM_STEP_S`].
pub const FLOW_EVAL_S: f64 = 0.006;
/// See [`LM_STEP_S`].
pub const ROW_STEP_SHARE: f64 = 0.1;
/// See [`LM_STEP_S`].
pub const DECODE_S_PER_AUDIO_S: f64 = 0.05;

/// The opening chunk's ceiling a paced engine's balanced plan uses, as a batching Qwen3-TTS voice's.
pub const OPENING: usize = 12;

/// The cost model of a paced engine whose flow makes `evals` network evaluations a generation step (#1158). The
/// step counts and the audio are what [`latents_of`] draws: [`FRAMES_PER_STEP`] frames a step at [`FRAME_RATE`],
/// [`LEAD_FRAMES`] and [`TAIL_FRAMES`] silent frames at the edges, and a quarter second a CJK character. The step
/// cost follows the flow settings ([`ggtts_core::planning::flow_step_s`]), so a cheaper solve plans a different read.
pub fn stream_rate(evals: u32) -> ggtts_core::planning::StreamRate {
    let per_step = f64::from(FRAMES_PER_STEP);
    let step = ggtts_core::planning::flow_step_s(LM_STEP_S, FLOW_EVAL_S, evals);
    ggtts_core::planning::StreamRate {
        edge_steps: (LEAD_FRAMES + TAIL_FRAMES) as f64 / per_step,
        steps_per_char: 0.25 * FRAME_RATE / per_step,
        step_audio_s: per_step / FRAME_RATE,
        kept_edge_s: 0.0,
        chunk_s: 0.0,
        solo_step_s: step,
        pass_step_s: step,
        row_step_s: step * ROW_STEP_SHARE,
        kv_step_s: 0.0,
        decode_s_per_audio_s: DECODE_S_PER_AUDIO_S,
    }
}

/// The latent value at `(seed, frame, dimension)`, in `[-1, 1)`.
pub fn latent_value(seed: u64, frame: u64, dim: u64) -> f32 {
    f32::from(fake_token(seed, frame, 4096 + dim)) / 1024.0 - 1.0
}

/// The draw's latents for `text` at `seed`: whole steps of [`FRAMES_PER_STEP`] frames.
pub fn latents_of(text: &str, seed: u64) -> Latents {
    latents_spoken(text, seed, 1.0)
}

/// What a planted draw comes out as ([`LatentFake::planted`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Plant {
    /// As [`latents_of`] draws it.
    Clean,
    /// Every frame silent: no speech at all, at the length a clean draw has.
    Silent,
    /// Speech five times as long as a clean draw's.
    Runaway,
}

/// [`latents_of`] with the speech `scale` times as long.
fn latents_spoken(text: &str, seed: u64, scale: f64) -> Latents {
    let speech = (FakeEngine::default_speech_s(text) * scale * FRAME_RATE).ceil() as usize;
    let step = usize::from(FRAMES_PER_STEP);
    let n = (LEAD_FRAMES + speech + TAIL_FRAMES).div_ceil(step) * step;
    let level = 0.5 + f32::from(fake_token(seed, 0, 4095)) / 4096.0;
    let mut frames = Vec::with_capacity(n * usize::from(DIM));
    for f in 0..n {
        let speaking = (LEAD_FRAMES..LEAD_FRAMES + speech).contains(&f);
        frames.push(if speaking { level } else { 0.0 });
        frames.extend((1..u64::from(DIM)).map(|d| latent_value(seed, f as u64, d)));
    }
    Latents { dim: DIM, frames }
}

/// The samples of latent `frames` (whole frames of [`DIM`] values): the decoder, as a function.
pub fn samples_of(frames: &[f32]) -> Vec<f32> {
    let w = 2.0 * std::f64::consts::PI * TONE_HZ / f64::from(SAMPLE_RATE);
    let mut out = Vec::with_capacity(frames.len() / usize::from(DIM) * SAMPLES_PER_FRAME);
    for frame in frames.chunks_exact(usize::from(DIM)) {
        let gain = 0.3 * f64::from(frame[0]) * (1.0 + 0.05 * f64::from(frame[1]));
        out.extend((0..SAMPLES_PER_FRAME).map(|i| (gain * libm::sin(w * i as f64)) as f32));
    }
    out
}

/// The samples of latent `frames` where a frame's samples also depend on the `left` frames before it and the
/// `lookahead` frames after it, as far as `frames` has them: each frame's tone is scaled by the sum of its
/// neighbours' first values. With neither, this is [`samples_of`] exactly.
pub fn samples_in_context(frames: &[f32], left: usize, lookahead: usize) -> Vec<f32> {
    if left == 0 && lookahead == 0 {
        return samples_of(frames);
    }
    let dim = usize::from(DIM);
    let n = frames.len() / dim;
    let mut out = Vec::with_capacity(n * SAMPLES_PER_FRAME);
    for i in 0..n {
        let (first, end) = (i.saturating_sub(left), (i + lookahead + 1).min(n));
        // Summed in frame order, so a window that holds the same neighbours gives the same bits.
        let around: f64 = (first..end)
            .filter(|&j| j != i)
            .map(|j| f64::from(frames[j * dim]))
            .sum();
        let scale = (1.0 + 0.01 * around) as f32;
        out.extend(
            samples_of(&frames[i * dim..(i + 1) * dim])
                .into_iter()
                .map(|s| s * scale),
        );
    }
    out
}

/// The generator half: text to latent frames.
#[derive(Debug, Default)]
pub struct LatentGenerator {
    rows: usize,
    /// The most frames one draw makes (`load.max_frames`, `load.max_audio_s`); none is no cap.
    pub cap: Option<usize>,
    /// The flow's solver steps per generation step (`load.flow_steps`); none is the model's own.
    pub flow_steps: Option<u32>,
    /// The flow's guidance scale (`load.flow_guidance`); none is the model's own.
    pub flow_guidance: Option<f64>,
    /// The language's row (`load.language`, or the read's `render.read_language`): one of [`LANGUAGES`], or -1 for
    /// `auto`.
    pub language: i32,
    /// The component times since they were last taken.
    pub times: Option<ComponentTimings>,
    /// Every draw, in order: its text and seed.
    pub calls: Vec<(String, u64)>,
    /// Every batched pass, in order: how many chunks it drew together.
    pub batches: Vec<usize>,
    /// Whether it clones a chunk from audio handed with its request ([`LatentFake::anchored`]); otherwise it refuses
    /// a request that carries some.
    pub takes_reference: bool,
    /// The reference each draw carried, in the order of [`calls`](Self::calls): its samples and rate, or none.
    pub references: Vec<Option<(Vec<f32>, u32)>>,
    /// Planted draws by chunk text: what its first, second and later draws come out as (the last repeats).
    pub plants: std::collections::HashMap<String, Vec<Plant>>,
    /// Draws made so far of each planted text.
    pub planted_drawn: std::collections::HashMap<String, usize>,
}

/// A chunk reference's fingerprint: its rate and every sample's bits.
fn reference_hash(r: &ggtts_core::engine::ChunkReference<'_>) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    r.sample_rate.hash(&mut h);
    for x in r.samples {
        x.to_bits().hash(&mut h);
    }
    h.finish()
}

impl LatentGenerator {
    /// The solver steps and guidance scale in force: the load's, else the model's own.
    pub fn flow(&self) -> (u32, f64) {
        (
            self.flow_steps.unwrap_or(FLOW.default_steps),
            self.flow_guidance.unwrap_or(FLOW.default_guidance),
        )
    }

    /// The solver's network evaluations in one generation step: one a solver step, doubled by guidance, which
    /// solves once with the condition and once without. What the flow settings cost.
    pub fn step_evals(&self) -> u32 {
        let (steps, guidance) = self.flow();
        steps * if guidance == 0.0 { 1 } else { 2 }
    }

    /// What the solve does to a latent frame's level, against the model's own steps and guidance: 1 exactly there.
    fn flow_shaping(&self) -> f32 {
        let (steps, guidance) = self.flow();
        let by_steps = 1.0 + 0.002 * (f64::from(steps) - f64::from(FLOW.default_steps));
        let by_guidance = 0.5 + 0.5 * guidance / FLOW.default_guidance;
        (by_steps * by_guidance) as f32
    }

    /// [`draw`](Self::draw), with one `step` line a generation step into `events` when its level is above 0: the
    /// norm of the step's patch of latents and the probability of stopping, and no token.
    fn draw_traced(&mut self, req: &ChunkRequest<'_>, events: &mut dyn Events) -> Result<Generated, EngineError> {
        let generated = self.draw(req)?;
        if events.level() > 0 {
            let latents = latents_in(&generated);
            let steps = steps_in(&generated);
            for s in 0..steps {
                let UnitsRef::Latents { frames, .. } = step_of(latents, s) else {
                    unreachable!("the latent fake draws latents")
                };
                let norm = frames.iter().map(|x| f64::from(*x) * f64::from(*x)).sum::<f64>().sqrt();
                events.emit(Event::LatentStep {
                    chunk: req.chunk,
                    frame: (s * usize::from(FRAMES_PER_STEP)) as u32,
                    norm,
                    // Rises to 1 on the step the draw stops at.
                    p_stop: Some((s + 1) as f64 / steps as f64),
                });
            }
        }
        Ok(generated)
    }

    fn draw(&mut self, req: &ChunkRequest<'_>) -> Result<Generated, EngineError> {
        refuse_instruction(req, FAMILY)?;
        ggtts_core::steer::refuse_steer(req, FAMILY)?;
        if !self.takes_reference {
            ggtts_core::engine::refuse_reference(req, FAMILY)?;
        }
        self.calls.push((req.text.to_string(), req.seed));
        self.references
            .push(req.reference.map(|r| (r.samples.to_vec(), r.sample_rate)));
        // A cloned chunk is another voice: its latents are drawn from the seed and the reference together.
        let seed = req
            .reference
            .as_ref()
            .map_or(req.seed, |r| req.seed ^ reference_hash(r))
            ^ row_seed(self.language);
        let plant = self.plants.get(req.text).map(|plan| {
            let n = self.planted_drawn.entry(req.text.to_string()).or_insert(0);
            *n += 1;
            plan[(*n - 1).min(plan.len() - 1)]
        });
        let mut latents = match plant {
            Some(Plant::Runaway) => latents_spoken(req.text, seed, 5.0),
            _ => latents_of(req.text, seed),
        };
        if plant == Some(Plant::Silent) {
            for frame in latents.frames.chunks_exact_mut(usize::from(DIM)) {
                frame[0] = 0.0;
            }
        }
        // The solve shapes the latents: at the model's own steps and guidance they are `latents_of` exactly.
        let shaping = self.flow_shaping();
        if shaping != 1.0 {
            for frame in latents.frames.chunks_exact_mut(usize::from(DIM)) {
                frame[0] *= shaping;
            }
        }
        // A capped draw stops at the cap's last whole step and says so.
        let step = usize::from(FRAMES_PER_STEP);
        let capped = self
            .cap
            .map(|cap| (cap / step).max(1) * step)
            .filter(|cap| *cap < latents.frames.len() / usize::from(DIM));
        if let Some(cap) = capped {
            latents.frames.truncate(cap * usize::from(DIM));
        }
        // What the draw's parts did: a language-model step a generation step, and the solver's evaluations.
        let steps = (latents.frames.len() / usize::from(DIM) / step) as u64;
        let evals = u64::from(self.step_evals());
        ComponentTimings::accumulate(
            &mut self.times,
            Some(ComponentTimings::of_named(&[
                NamedTiming {
                    name: COMPONENTS[0],
                    ns: 0,
                    calls: steps,
                },
                NamedTiming {
                    name: COMPONENTS[1],
                    ns: 0,
                    calls: steps * evals,
                },
            ])),
        );
        Ok(Generated {
            units: Units::Latents(latents),
            stop: if capped.is_some() { Stop::Cap } else { Stop::Eos },
        })
    }
}

/// One step's frames of `latents`: step `s`.
fn step_of(latents: &Latents, s: usize) -> UnitsRef<'_> {
    let n = usize::from(FRAMES_PER_STEP) * usize::from(DIM);
    UnitsRef::Latents {
        dim: DIM,
        frames: &latents.frames[s * n..(s + 1) * n],
    }
}

fn steps_in(generated: &Generated) -> usize {
    generated.units.n_frames() / usize::from(FRAMES_PER_STEP)
}

fn latents_in(generated: &Generated) -> &Latents {
    generated.units.as_latents().expect("the latent fake draws latents")
}

impl ChunkGenerator for LatentGenerator {
    fn family(&self) -> &str {
        FAMILY
    }

    fn generate(&mut self, req: &ChunkRequest<'_>) -> Result<Generated, EngineError> {
        self.draw(req)
    }

    fn generate_traced(&mut self, req: &ChunkRequest<'_>, events: &mut dyn Events) -> Result<Generated, EngineError> {
        self.draw_traced(req, events)
    }

    fn take_component_times(&mut self) -> Option<ComponentTimings> {
        self.times.take()
    }

    fn supports_cancellation(&self) -> bool {
        true
    }

    fn generate_cancellable(
        &mut self,
        req: &ChunkRequest<'_>,
        signal: &CancelSignal,
    ) -> Result<CancelOutcome<Generated>, EngineError> {
        if signal.is_cancelled() {
            return Ok(CancelOutcome::Stopped);
        }
        self.draw(req).map(CancelOutcome::Completed)
    }

    fn generate_framed(
        &mut self,
        req: &ChunkRequest<'_>,
        _events: &mut dyn Events,
        hooks: &mut Hooks,
        cancel: Option<&CancelSignal>,
        on_frame: &mut dyn FnMut(UnitsRef<'_>),
    ) -> Result<CancelOutcome<Generated>, EngineError> {
        if hooks.wants().any() || !hooks.layers().is_empty() {
            return Err(EngineError(format!(
                "the {FAMILY} engine exports nothing to tensor hooks"
            )));
        }
        let generated = self.draw(req)?;
        for s in 0..steps_in(&generated) {
            if cancel.is_some_and(CancelSignal::is_cancelled) {
                return Ok(CancelOutcome::Stopped);
            }
            on_frame(step_of(latents_in(&generated), s));
        }
        Ok(CancelOutcome::Completed(generated))
    }

    fn batch_rows(&self) -> usize {
        self.rows.max(1)
    }

    fn generate_batch(
        &mut self,
        reqs: &[ChunkRequest<'_>],
        cancel: Option<&CancelSignal>,
        on_frame: &mut dyn FnMut(usize, UnitsRef<'_>),
        on_row_end: &mut dyn FnMut(usize, &Generated),
    ) -> Result<CancelOutcome<Vec<Generated>>, EngineError> {
        if reqs.len() > self.batch_rows() {
            return Err(EngineError(format!(
                "the {FAMILY} engine draws {} chunks in a batch and was handed {}",
                self.batch_rows(),
                reqs.len()
            )));
        }
        let out = reqs.iter().map(|r| self.draw(r)).collect::<Result<Vec<_>, _>>()?;
        self.batches.push(out.len());
        let longest = out.iter().map(steps_in).max().unwrap_or(0);
        for s in 0..longest {
            if cancel.is_some_and(CancelSignal::is_cancelled) {
                return Ok(CancelOutcome::Stopped);
            }
            for (i, generated) in out.iter().enumerate() {
                let steps = steps_in(generated);
                if s < steps {
                    on_frame(i, step_of(latents_in(generated), s));
                }
                if s + 1 == steps {
                    on_row_end(i, generated);
                }
            }
        }
        Ok(CancelOutcome::Completed(out))
    }
}

/// The decoder half: latent frames to audio. It holds nothing between calls.
///
/// Its contract ([`ChunkDecoder::contract`]) is one of four, chosen when the engine is built: each frame on its own
/// (the default), carried-state blocks ([`LatentFake::carried`]), a lookahead ([`LatentFake::lookahead`]), or a left
/// context with no carried state ([`LatentFake::left_context`]). With a lookahead or a left context a frame's
/// samples depend on its neighbours ([`samples_in_context`]), so a stream that hands the decoder the wrong window
/// is heard.
#[derive(Debug, Default)]
pub struct LatentDecoder {
    /// Whether it decodes block by block with carried state.
    pub carried: bool,
    /// Frames after a frame that its samples depend on.
    pub lookahead: usize,
    /// Frames before a frame that its samples depend on.
    pub left_context: usize,
    /// Whether it takes a whole chunk at once and so does not stream by frame.
    pub whole: bool,
    /// How many whole-draw decodes and carried blocks it ran.
    pub decodes: usize,
    pub blocks: usize,
}

impl ChunkDecoder for LatentDecoder {
    fn decode(&mut self, req: &ggtts_core::engine::DecodeRequest<'_>) -> Result<Pcm, EngineError> {
        let units = req.units;
        let latents = units.latents_for(DECODER, DIM)?;
        self.decodes += 1;
        Ok(Pcm {
            samples: samples_in_context(&latents.frames, self.left_context, self.lookahead),
            sample_rate: SAMPLE_RATE,
        })
    }

    fn sendable(&mut self) -> Option<&mut (dyn ChunkDecoder + Send)> {
        Some(self)
    }

    fn contract(&mut self) -> DecodeContract {
        DecodeContract {
            carried_state: self.carried,
            block_frames: if self.carried { BLOCK_FRAMES } else { 0 },
            lookahead_frames: if self.whole {
                DecodeContract::ALL
            } else {
                self.lookahead
            },
            left_context_frames: self.left_context,
            sendable: true,
            sample_rate: SAMPLE_RATE,
        }
    }

    /// The carried state is the number of frames decoded so far: a block out of place is refused, so a scheduler
    /// that loses or reorders one is seen.
    fn carried_block(&mut self, state: &mut CarriedState, units: &Units, pos: usize) -> Result<Vec<f32>, EngineError> {
        let latents = units.latents_for(DECODER, DIM)?;
        if latents.n_frames() > BLOCK_FRAMES {
            return Err(EngineError(format!(
                "{DECODER} takes blocks of {BLOCK_FRAMES} frames and was handed {}",
                latents.n_frames()
            )));
        }
        if state.is_empty() {
            state.push(vec![0.0]);
        }
        if state[0][0] as usize != pos {
            return Err(EngineError(format!(
                "{DECODER} was handed the block at frame {pos} with {} frames decoded",
                state[0][0]
            )));
        }
        state[0][0] += latents.n_frames() as f32;
        self.blocks += 1;
        Ok(samples_of(&latents.frames))
    }
}

/// The latent fake engine: [`LatentGenerator`] and [`LatentDecoder`] as separate halves.
#[derive(Debug)]
pub struct LatentFake {
    info: EngineInfo,
    profile: Profile,
    /// Whether it declares a step cost ([`paced`](Self::paced)).
    paced: bool,
    /// The row of the load's own language, which a read that gives none is drawn in ([`Engine::read_in`]).
    loaded_language: i32,
    pub generator: LatentGenerator,
    pub decoder: LatentDecoder,
}

impl Default for LatentFake {
    fn default() -> Self {
        Self::new(1)
    }
}

impl LatentFake {
    /// An engine whose batched pass draws `rows` chunks together; 1 does not batch. It declares the profile the
    /// fake declares.
    pub fn new(rows: usize) -> Self {
        Self {
            info: EngineInfo {
                family: FAMILY.into(),
                backend: "none".into(),
                parity: "none".into(),
            },
            profile: ggtts_qwen3_tts::PROFILE,
            paced: false,
            loaded_language: LatentGenerator::default().language,
            generator: LatentGenerator {
                rows,
                ..LatentGenerator::default()
            },
            decoder: LatentDecoder::default(),
        }
    }

    /// The same engine, its flow solved in `steps` steps at guidance scale `guidance` (`None`: the model's own).
    pub fn flow(mut self, steps: Option<i32>, guidance: Option<f64>) -> Self {
        self.generator.flow_steps = steps.and_then(|n| u32::try_from(n).ok());
        self.generator.flow_guidance = guidance;
        self.declare();
        self
    }

    /// The same engine, prompted with a value of `load.language`; `None` is the default, `zh`.
    pub fn language(mut self, asked: Option<&str>) -> Self {
        let Languages { declared, identity } = languages();
        self.loaded_language = languages::resolve(asked.unwrap_or(languages::DEFAULT), &declared, &identity)
            .expect("the latent fake declares every language of the option");
        self.generator.language = self.loaded_language;
        self
    }

    /// The same engine, declaring what a generation step costs at its flow settings ([`stream_rate`]), so a read
    /// someone hears as it is made is planned against it (#1158): batched passes of its rows, with Qwen3-TTS's holds
    /// at the marks. Without this it declares no rate, and every read gets the balanced plan.
    pub fn paced(mut self) -> Self {
        self.paced = true;
        self.declare();
        self
    }

    /// The profile a paced engine declares, from the load's flow settings: the rate is computed here, at load, so a
    /// setting that changes a step's cost changes the plan.
    fn declare(&mut self) {
        if !self.paced {
            return;
        }
        let rows = self.generator.rows.max(1);
        self.profile = Profile {
            balance_rows: if rows > 1 { rows } else { 0 },
            balance_opening: OPENING,
            stream_rate: stream_rate(self.generator.step_evals()),
            hold_clause_s: ggtts_qwen3_tts::BATCH_HOLDS.0,
            hold_sentence_s: ggtts_qwen3_tts::BATCH_HOLDS.1,
            ..ggtts_qwen3_tts::PROFILE
        };
    }

    /// The same engine, cloning a chunk from audio handed with its request, as VoxCPM2 with no voice does: it
    /// declares [`Capabilities::chunk_reference`], records each draw's reference, and draws a referenced chunk from
    /// its seed and the reference together, so the voice it was cloned from is heard.
    pub fn anchored(mut self) -> Self {
        self.generator.takes_reference = true;
        self
    }

    /// The same engine declaring `profile` (its judge's bars, redraws and silence floor) in place of its own.
    pub fn with_profile(mut self, profile: Profile) -> Self {
        self.profile = profile;
        self
    }

    /// The same engine, each listed text's draws coming out as planted, in order (the last repeats).
    pub fn planted(mut self, plants: &[(&str, &[Plant])]) -> Self {
        self.generator.plants = plants.iter().map(|(t, p)| (t.to_string(), p.to_vec())).collect();
        self
    }

    /// The same engine, each draw stopped at `frames` frames (`None`: no cap).
    pub fn capped(mut self, frames: Option<usize>) -> Self {
        self.generator.cap = frames;
        self
    }

    /// The same engine, decoding batched draws block by block with carried state.
    pub fn carried(mut self) -> Self {
        self.decoder.carried = true;
        self
    }

    /// The same engine with a decoder that needs `frames` frames after a frame before its samples are final, and
    /// carries no state.
    pub fn lookahead(mut self, frames: usize) -> Self {
        self.decoder.carried = false;
        self.decoder.lookahead = frames;
        self
    }

    /// The same engine with a decoder that re-reads `frames` frames before a block, and carries no state.
    pub fn left_context(mut self, frames: usize) -> Self {
        self.decoder.carried = false;
        self.decoder.left_context = frames;
        self
    }

    /// The same engine with a decoder that takes a whole chunk at once: its contract does not stream by frame and
    /// has no carried state.
    pub fn whole_chunk(mut self) -> Self {
        self.decoder.carried = false;
        self.decoder.whole = true;
        self
    }
}

impl Engine for LatentFake {
    fn info(&self) -> &EngineInfo {
        &self.info
    }

    fn profile(&self) -> &Profile {
        &self.profile
    }

    fn languages(&self) -> languages::Listing {
        languages::listing(&languages())
    }

    fn read_in(&mut self, language: Option<&str>) -> Result<(), String> {
        self.generator.language = languages::for_read(language, self.loaded_language, &languages())?;
        Ok(())
    }

    /// Every scheduler and every stream unit; no instruction, steering, speaker, hook or sampler setting.
    fn capabilities(&self) -> Capabilities {
        Capabilities {
            carried_blocks: self.decoder.carried,
            chunk_reference: self.generator.takes_reference,
            ..Capabilities::of(FAMILY).expect("the latent fake is a named engine")
        }
    }

    fn unit_format(&self) -> Option<UnitFormat> {
        Some(UnitFormat {
            kind: UnitKind::Latents,
            width: DIM,
            frames_per_step: FRAMES_PER_STEP,
            step_audio_s: f64::from(FRAMES_PER_STEP) / FRAME_RATE,
            sample_rate: SAMPLE_RATE,
        })
    }

    fn component_names(&self) -> &'static [&'static str] {
        COMPONENTS
    }

    fn generate(&mut self, req: &ChunkRequest<'_>) -> Result<Generated, EngineError> {
        self.generator.generate(req)
    }

    fn generate_traced(&mut self, req: &ChunkRequest<'_>, events: &mut dyn Events) -> Result<Generated, EngineError> {
        self.generator.draw_traced(req, events)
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

    fn decode(&mut self, req: &ggtts_core::engine::DecodeRequest<'_>) -> Result<Pcm, EngineError> {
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
