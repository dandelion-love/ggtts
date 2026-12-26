//! The architecture plug point: one engine per model family.
//!
//! `generate` (text to units) and `decode` (units to audio) are separate on purpose: the parity ladder checks the
//! units first and the decoder second, and an engine that only returned audio could not say which half drifted.
//! [`Units`] are what a generator hands its decoder: codec tokens ([`Codes`]) or continuous latent frames
//! ([`Latents`]). An engine declares which, and their timing, in its [`UnitFormat`]. The instrument events (`--trace`) reach an engine through [`Engine::generate_traced`]; the format and
//! its rules are in [`trace`](crate::trace).
//!
//! An engine also declares its [`Profile`]: the protocol numbers the story path renders its output with.
//!
//! A scheduler ([`crate::pipeline::Scheduler`]) drives an engine through its two halves, [`ChunkGenerator`] and
//! [`ChunkDecoder`] ([`Halves`]). Every engine has them: one that does not hand them out ([`Engine::split`]) is wrapped
//! whole ([`Joined`]), and one whose generator and decoder own separate state hands out both, so a scheduler can run
//! them apart.

use crate::cancel::{CancelOutcome, CancelSignal};
use crate::capabilities::Capabilities;
use crate::hooks::Hooks;
use crate::profile::Profile;
use crate::steer::Steering;
use crate::trace::Events;

/// What an engine is, for provenance.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EngineInfo {
    /// The model family, for example `qwen3-tts`, or `fake`.
    pub family: String,
    /// The compute backend, for example `ggml-cpu`, or `none`.
    pub backend: String,
    /// The backend's parity level: `exact`, `distribution`, `unmeasured` for a backend whose parity has not been
    /// measured yet, or `none` for a test engine.
    pub parity: String,
}

/// One chunk to generate.
#[derive(Debug, Clone, Copy)]
pub struct ChunkRequest<'a> {
    /// The text the engine reads, mark included.
    pub text: &'a str,
    /// The sampler seed for this chunk and draw.
    pub seed: u64,
    /// The chunk's index in the story. For events only; never part of the computation.
    pub chunk: u32,
    /// The draw index. For events only; never part of the computation.
    pub draw: u32,
    /// A natural-language style instruction ("speak slowly"), for an engine whose model takes one. `None` and
    /// `Some("")` are the same request: no instruction, rendered exactly as without the field. An engine that cannot
    /// use an instruction refuses a non-empty one ([`refuse_instruction`]) rather than ignoring it.
    pub instruction: Option<&'a str>,
    /// Vectors to add to the talker's hidden state at the output of chosen layers ([`crate::steer`]). `None` is the
    /// render exactly as without the field. An engine that cannot apply steering refuses a request that carries it
    /// ([`refuse_steer`](crate::steer::refuse_steer)) rather than ignoring it.
    pub steer: Option<&'a Steering>,
    /// Audio to clone this chunk's voice from, handed with the request rather than fixed at load. `None` is the
    /// render exactly as without the field. An engine that cannot clone from it ([`Capabilities::chunk_reference`]
    /// false) refuses a request that carries one ([`refuse_reference`]) rather than ignoring it.
    ///
    /// [`Capabilities::chunk_reference`]: crate::capabilities::Capabilities::chunk_reference
    pub reference: Option<ChunkReference<'a>>,
}

/// Audio a chunk's voice is cloned from ([`ChunkRequest::reference`]): mono samples and their rate. The engine
/// brings it to the rate it reads and trims it to the length it takes.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ChunkReference<'a> {
    pub samples: &'a [f32],
    pub sample_rate: u32,
}

impl ChunkReference<'_> {
    /// How long the audio is, in seconds.
    pub fn seconds(&self) -> f64 {
        if self.sample_rate == 0 {
            0.0
        } else {
            self.samples.len() as f64 / f64::from(self.sample_rate)
        }
    }
}

impl<'a> ChunkRequest<'a> {
    /// The instruction, when there is one: `None` for no instruction and for an empty one.
    pub fn instruction(&self) -> Option<&'a str> {
        self.instruction.filter(|i| !i.is_empty())
    }
}

/// The error an engine that takes no style instruction returns for a request that carries one. An empty instruction
/// is no instruction, and passes.
pub fn refuse_instruction(req: &ChunkRequest<'_>, family: &str) -> Result<(), EngineError> {
    match req.instruction() {
        None => Ok(()),
        Some(_) => Err(EngineError(format!(
            "the {family} engine takes no style instruction, which is only supported by {}",
            crate::engines::declaring("instruction")
        ))),
    }
}

/// The error an engine that cannot clone a chunk from audio handed with its request returns for a request that
/// carries some.
pub fn refuse_reference(req: &ChunkRequest<'_>, family: &str) -> Result<(), EngineError> {
    match req.reference {
        None => Ok(()),
        Some(_) => Err(EngineError(format!(
            "the {family} engine takes no chunk reference: it cannot clone a chunk's voice from audio handed with \
             the request"
        ))),
    }
}

/// Codec tokens, frame-major: `frames[f * codebooks + c]`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Codes {
    pub codebooks: u16,
    pub frames: Vec<u16>,
}

impl Codes {
    pub fn n_frames(&self) -> usize {
        if self.codebooks == 0 {
            0
        } else {
            self.frames.len() / usize::from(self.codebooks)
        }
    }
}

/// Continuous latent frames, frame-major: `frames[f * dim + d]`.
#[derive(Debug, Clone, PartialEq)]
pub struct Latents {
    pub dim: u16,
    pub frames: Vec<f32>,
}

impl Latents {
    pub fn n_frames(&self) -> usize {
        if self.dim == 0 {
            0
        } else {
            self.frames.len() / usize::from(self.dim)
        }
    }
}

/// Which kind of units an engine's generator hands its decoder.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnitKind {
    /// Codec tokens ([`Codes`]).
    Codes,
    /// Continuous latent frames ([`Latents`]).
    Latents,
}

impl UnitKind {
    /// The name records and refusals use.
    pub fn as_str(self) -> &'static str {
        match self {
            UnitKind::Codes => "codec tokens",
            UnitKind::Latents => "latent frames",
        }
    }

    /// The kind as a record's `kind` field writes it: `codes` or `latents`.
    pub fn key(self) -> &'static str {
        match self {
            UnitKind::Codes => "codes",
            UnitKind::Latents => "latents",
        }
    }

    /// The kind a record's `kind` field names.
    pub fn of_key(key: &str) -> Option<Self> {
        [UnitKind::Codes, UnitKind::Latents]
            .into_iter()
            .find(|k| k.key() == key)
    }
}

/// What an engine's units are, declared by the engine ([`Engine::unit_format`]).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct UnitFormat {
    pub kind: UnitKind,
    /// Values per frame: codebooks for codec tokens, the latent dimension for latent frames.
    pub width: u16,
    /// Frames one generation step makes (and one frame callback carries).
    pub frames_per_step: u16,
    /// Seconds of audio one generation step makes.
    pub step_audio_s: f64,
    /// The rate of the audio the decoder returns.
    pub sample_rate: u32,
}

impl UnitFormat {
    /// Seconds of audio one frame is: the unit of every frame count in a record of this engine's render.
    pub fn frame_s(&self) -> f64 {
        self.step_audio_s / f64::from(self.frames_per_step.max(1))
    }

    /// The format as a trace header and a timing report record it (`units`): the kind, the values per frame, the
    /// frames of one generation step, and what a frame and a step are in seconds of audio.
    pub fn record(&self) -> serde_json::Value {
        serde_json::json!({
            "kind": self.kind.key(),
            "width": self.width,
            "frames_per_step": self.frames_per_step,
            "frame_s": self.frame_s(),
            "step_audio_s": self.step_audio_s,
            "sample_rate": self.sample_rate,
        })
    }
}

/// What a generator hands its decoder: one draw's codec tokens or latent frames.
#[derive(Debug, Clone, PartialEq)]
pub enum Units {
    Codes(Codes),
    Latents(Latents),
}

impl From<Codes> for Units {
    fn from(codes: Codes) -> Self {
        Units::Codes(codes)
    }
}

impl From<Latents> for Units {
    fn from(latents: Latents) -> Self {
        Units::Latents(latents)
    }
}

fn wrong_kind(taker: &str, takes: UnitKind, given: UnitKind) -> EngineError {
    EngineError(format!(
        "{taker} takes {} and was handed {}",
        takes.as_str(),
        given.as_str()
    ))
}

impl Units {
    /// No frames of no kind yet: what a draw's units are while they are away at a decoder, and what a buffer is
    /// before its first frame ([`push`](Self::push)).
    pub fn empty() -> Self {
        Units::Codes(Codes {
            codebooks: 0,
            frames: Vec::new(),
        })
    }

    pub fn kind(&self) -> UnitKind {
        match self {
            Units::Codes(_) => UnitKind::Codes,
            Units::Latents(_) => UnitKind::Latents,
        }
    }

    /// Values per frame: codebooks, or the latent dimension.
    pub fn width(&self) -> u16 {
        match self {
            Units::Codes(c) => c.codebooks,
            Units::Latents(l) => l.dim,
        }
    }

    pub fn n_frames(&self) -> usize {
        match self {
            Units::Codes(c) => c.n_frames(),
            Units::Latents(l) => l.n_frames(),
        }
    }

    /// The codec tokens, or `None` for latent frames.
    pub fn as_codes(&self) -> Option<&Codes> {
        match self {
            Units::Codes(c) => Some(c),
            Units::Latents(_) => None,
        }
    }

    /// The latent frames, or `None` for codec tokens.
    pub fn as_latents(&self) -> Option<&Latents> {
        match self {
            Units::Codes(_) => None,
            Units::Latents(l) => Some(l),
        }
    }

    /// The codec tokens for `taker` (a decoder, a file writer), which takes nothing else: a refusal naming what it
    /// takes and what it was handed otherwise.
    pub fn codes_for(&self, taker: &str) -> Result<&Codes, EngineError> {
        self.as_codes()
            .ok_or_else(|| wrong_kind(taker, UnitKind::Codes, self.kind()))
    }

    /// The latent frames for `taker`, of dimension `dim`: a refusal naming what it takes and what it was handed
    /// otherwise.
    pub fn latents_for(&self, taker: &str, dim: u16) -> Result<&Latents, EngineError> {
        let latents = self
            .as_latents()
            .ok_or_else(|| wrong_kind(taker, UnitKind::Latents, self.kind()))?;
        if latents.dim != dim {
            return Err(EngineError(format!(
                "{taker} takes latent frames of dimension {dim} and was handed dimension {}",
                latents.dim
            )));
        }
        Ok(latents)
    }

    /// Every frame, borrowed.
    pub fn as_ref(&self) -> UnitsRef<'_> {
        match self {
            Units::Codes(c) => UnitsRef::Codes {
                codebooks: c.codebooks,
                frames: &c.frames,
            },
            Units::Latents(l) => UnitsRef::Latents {
                dim: l.dim,
                frames: &l.frames,
            },
        }
    }

    /// Frames `range` (clamped to what there is), as units of the same kind and width.
    pub fn slice(&self, range: std::ops::Range<usize>) -> Units {
        let w = usize::from(self.width());
        let n = self.n_frames();
        let (a, b) = (range.start.min(n) * w, range.end.min(n) * w);
        match self {
            Units::Codes(c) => Units::Codes(Codes {
                codebooks: c.codebooks,
                frames: c.frames[a..b].to_vec(),
            }),
            Units::Latents(l) => Units::Latents(Latents {
                dim: l.dim,
                frames: l.frames[a..b].to_vec(),
            }),
        }
    }

    /// What follows `head` in these units, when they begin with `head`'s values. `None` when they do not, or `head`
    /// is of the other kind. A `head` with no values is followed by everything. The comparison is of values, and the
    /// rest is at `head`'s width, the width its frames were already decoded at, so the rest decodes as `head` did.
    pub fn rest_after(&self, head: &Units) -> Option<Units> {
        if head.as_ref().is_empty() {
            return Some(self.clone());
        }
        match (self, head) {
            (Units::Codes(a), Units::Codes(b)) => a.frames.strip_prefix(&b.frames[..]).map(|rest| {
                Units::Codes(Codes {
                    codebooks: b.codebooks,
                    frames: rest.to_vec(),
                })
            }),
            (Units::Latents(a), Units::Latents(b)) => a.frames.strip_prefix(&b.frames[..]).map(|rest| {
                Units::Latents(Latents {
                    dim: b.dim,
                    frames: rest.to_vec(),
                })
            }),
            _ => None,
        }
    }

    /// Append frames. Units with no frames yet take the kind and width of what is pushed; after that, frames of
    /// another kind or width, or a part frame, are refused.
    pub fn push(&mut self, frames: UnitsRef<'_>) -> Result<(), EngineError> {
        let w = usize::from(frames.width());
        if w == 0 || frames.len() % w != 0 {
            return Err(EngineError(format!(
                "{} values are not whole {} of width {w}",
                frames.len(),
                frames.kind().as_str()
            )));
        }
        if self.n_frames() == 0 {
            *self = match frames {
                UnitsRef::Codes { codebooks, frames } => Units::Codes(Codes {
                    codebooks,
                    frames: frames.to_vec(),
                }),
                UnitsRef::Latents { dim, frames } => Units::Latents(Latents {
                    dim,
                    frames: frames.to_vec(),
                }),
            };
            return Ok(());
        }
        match (self, frames) {
            (Units::Codes(c), UnitsRef::Codes { codebooks, frames }) if c.codebooks == codebooks => {
                c.frames.extend_from_slice(frames);
                Ok(())
            }
            (Units::Latents(l), UnitsRef::Latents { dim, frames }) if l.dim == dim => {
                l.frames.extend_from_slice(frames);
                Ok(())
            }
            (have, given) => Err(EngineError(format!(
                "{} of width {} do not extend {} of width {}",
                given.kind().as_str(),
                given.width(),
                have.kind().as_str(),
                have.width()
            ))),
        }
    }
}

impl Default for Units {
    fn default() -> Self {
        Units::empty()
    }
}

/// Borrowed units: the frames one generation step made, as a generator hands them out, or any run of frames.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum UnitsRef<'a> {
    /// Codec tokens, frame-major, `codebooks` per frame.
    Codes { codebooks: u16, frames: &'a [u16] },
    /// Latent values, frame-major, `dim` per frame.
    Latents { dim: u16, frames: &'a [f32] },
}

impl<'a> UnitsRef<'a> {
    /// One frame of codec tokens: one code per codebook.
    pub fn code_frame(frame: &'a [u16]) -> Self {
        UnitsRef::Codes {
            codebooks: frame.len() as u16,
            frames: frame,
        }
    }

    pub fn kind(self) -> UnitKind {
        match self {
            UnitsRef::Codes { .. } => UnitKind::Codes,
            UnitsRef::Latents { .. } => UnitKind::Latents,
        }
    }

    /// Values per frame.
    pub fn width(self) -> u16 {
        match self {
            UnitsRef::Codes { codebooks, .. } => codebooks,
            UnitsRef::Latents { dim, .. } => dim,
        }
    }

    /// How many values (not frames) it holds.
    pub fn len(self) -> usize {
        match self {
            UnitsRef::Codes { frames, .. } => frames.len(),
            UnitsRef::Latents { frames, .. } => frames.len(),
        }
    }

    pub fn is_empty(self) -> bool {
        self.len() == 0
    }

    /// The codec tokens for `taker`, which takes nothing else.
    pub fn codes_for(self, taker: &str) -> Result<&'a [u16], EngineError> {
        match self {
            UnitsRef::Codes { frames, .. } => Ok(frames),
            UnitsRef::Latents { .. } => Err(wrong_kind(taker, UnitKind::Codes, UnitKind::Latents)),
        }
    }

    /// The latent values for `taker`, which takes only latent frames of dimension `dim`.
    pub fn latents_for(self, taker: &str, dim: u16) -> Result<&'a [f32], EngineError> {
        match self {
            UnitsRef::Latents { dim: d, frames } if d == dim => Ok(frames),
            UnitsRef::Latents { dim: d, .. } => Err(EngineError(format!(
                "{taker} takes latent frames of dimension {dim} and was handed dimension {d}"
            ))),
            UnitsRef::Codes { .. } => Err(wrong_kind(taker, UnitKind::Latents, UnitKind::Codes)),
        }
    }
}

/// Why generation stopped.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stop {
    /// The end-of-speech token.
    Eos,
    /// The frame cap.
    Cap,
    Abort,
}

impl Stop {
    /// The trace's name for it.
    pub fn as_str(self) -> &'static str {
        match self {
            Stop::Eos => "eos",
            Stop::Cap => "cap",
            Stop::Abort => "abort",
        }
    }
}

/// The result of [`Engine::generate`].
#[derive(Debug, Clone, PartialEq)]
pub struct Generated {
    pub units: Units,
    pub stop: Stop,
}

impl Generated {
    /// A draw of codec tokens.
    pub fn codes(codes: Codes, stop: Stop) -> Self {
        Self {
            units: Units::Codes(codes),
            stop,
        }
    }

    /// The draw's codec tokens, for a caller that knows its engine makes them (a token engine's own tests and
    /// tools). Panics on latent frames; anything that may meet either kind uses [`Units::codes_for`].
    #[track_caller]
    pub fn expect_codes(&self) -> &Codes {
        self.units
            .as_codes()
            .expect("this draw is latent frames, not codec tokens")
    }
}

/// Mono PCM.
#[derive(Debug, Clone, PartialEq)]
pub struct Pcm {
    pub samples: Vec<f32>,
    pub sample_rate: u32,
}

/// An engine failure.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EngineError(pub String);

impl std::fmt::Display for EngineError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for EngineError {}

/// One model family.
pub trait Engine {
    fn info(&self) -> &EngineInfo;
    /// Meaning of `p_stop` emitted by this engine, when known. Absence means unspecified, not zero.
    fn p_stop_semantics(&self) -> Option<&'static str> {
        None
    }
    /// The protocol numbers this engine's output is rendered with: ceilings, pauses, judge bars and level.
    fn profile(&self) -> &Profile;
    /// What this engine's generator hands its decoder, and its timing. `None`, the default, is an engine that has
    /// not declared it (a test engine); a real engine declares it.
    fn unit_format(&self) -> Option<UnitFormat> {
        None
    }
    /// The parts of this engine's generation that it times, by name, in the order a timing report lists them
    /// ([`crate::components`]). The default is none: an engine that times no part of its generation.
    fn component_names(&self) -> &'static [&'static str] {
        &[]
    }
    /// What this engine supports beyond rendering text ([`crate::capabilities`]). The default is nothing optional.
    fn capabilities(&self) -> Capabilities {
        Capabilities::none(&self.info().family)
    }
    /// Whether this engine supports selected talker-layer hooks.
    fn supports_layer_hooks(&self) -> bool {
        false
    }
    /// The named speakers the loaded model has, as a speaker setting names them; empty for an engine or model with
    /// none (the default). [`crate::capabilities::statement`] reports them.
    fn speakers(&self) -> Vec<String> {
        Vec::new()
    }
    /// The languages the loaded model speaks, as `load.language` names them, and why it lacks the rest; empty for an
    /// engine that takes no language (the default). [`crate::capabilities::statement`] reports them. It reads no file.
    fn languages(&self) -> crate::languages::Listing {
        crate::languages::Listing::default()
    }
    /// Sets the language every chunk from here on is prompted with: the row `language` (`render.read_language`) names,
    /// or, for `None`, the one the engine was loaded with. The pipeline calls it once at the start of every read, also
    /// with `None`, so a read never speaks the language of the read before it, however that one ended. A refusal says
    /// why and leaves the engine usable. It opens no file, so it costs a read nothing. An engine that keeps its
    /// languages answers with [`crate::languages::for_read`]; the default is an engine that takes none.
    fn read_in(&mut self, language: Option<&str>) -> Result<(), String> {
        match language {
            None => Ok(()),
            Some(asked) => Err(format!(
                "the {} engine takes no language for a read, so it cannot read in {asked}",
                self.info().family
            )),
        }
    }
    /// Text to units for one chunk.
    fn generate(&mut self, req: &ChunkRequest<'_>) -> Result<Generated, EngineError>;
    /// Whether this loaded engine can poll a cancellation signal during generation.
    fn supports_cancellation(&self) -> bool {
        false
    }
    /// Opt-in generation with a one-shot signal. Engines that cannot poll
    /// during generation return Unsupported without starting work.
    fn generate_cancellable(
        &mut self,
        _req: &ChunkRequest<'_>,
        _signal: &CancelSignal,
    ) -> Result<CancelOutcome<Generated>, EngineError> {
        Ok(CancelOutcome::Unsupported)
    }
    /// [`generate`](Engine::generate), emitting a `step` event per frame into `events` when its level is above 0.
    /// The tokens must be identical to `generate`'s at every level: an instrument reads values the engine already
    /// has and never draws from the sampler's stream ([`check_trace_identity`](crate::trace::check_trace_identity)).
    /// The default emits nothing, for an engine with no instruments yet.
    fn generate_traced(&mut self, req: &ChunkRequest<'_>, events: &mut dyn Events) -> Result<Generated, EngineError> {
        let _ = events;
        self.generate(req)
    }
    /// [`generate_traced`](Engine::generate_traced), handing each generated frame to `hooks` with the values they
    /// ask for ([`Hooks::wants`]) and nothing else. The tokens must be identical with and without hooks.
    ///
    /// The default exports nothing: with no hook that wants anything it is `generate_traced`, and otherwise it
    /// refuses, so a hook is never silently given nothing.
    fn generate_hooked(
        &mut self,
        req: &ChunkRequest<'_>,
        events: &mut dyn Events,
        hooks: &mut Hooks,
    ) -> Result<Generated, EngineError> {
        if hooks.wants().any() || !hooks.layers().is_empty() {
            return Err(EngineError(format!(
                "the {} engine exports nothing to tensor hooks",
                self.info().family
            )));
        }
        self.generate_traced(req, events)
    }
    /// Units to PCM ([`DecodeRequest`]). A decoder handed the other kind of units refuses, naming what it takes.
    fn decode(&mut self, req: &DecodeRequest<'_>) -> Result<Pcm, EngineError>;
    /// How this engine's decoder streams ([`DecodeContract`]). The default is a decoder that takes a whole chunk
    /// on the thread that generated it.
    fn decode_contract(&mut self) -> DecodeContract {
        DecodeContract::whole_chunk(0)
    }
    /// The engine's two halves as separate borrows, for a scheduler that drives them apart ([`Halves`]). The default
    /// is `None`: the engine is one object, and [`Halves::of`] wraps it so its generate and decode methods are the
    /// halves ([`Joined`]). An engine whose generator and decoder own disjoint state returns them here.
    fn split(&mut self) -> Option<Split<'_>> {
        None
    }
}

/// The generator half of an engine: text to codec tokens for one chunk. The methods are [`Engine`]'s generate
/// methods, with the same contracts and the same defaults.
pub trait ChunkGenerator {
    /// The model family, for the refusals the defaults return.
    fn family(&self) -> &str;
    /// [`Engine::generate`].
    fn generate(&mut self, req: &ChunkRequest<'_>) -> Result<Generated, EngineError>;
    /// [`Engine::supports_cancellation`].
    fn supports_cancellation(&self) -> bool {
        false
    }
    /// [`Engine::generate_cancellable`].
    fn generate_cancellable(
        &mut self,
        _req: &ChunkRequest<'_>,
        _signal: &CancelSignal,
    ) -> Result<CancelOutcome<Generated>, EngineError> {
        Ok(CancelOutcome::Unsupported)
    }
    /// [`Engine::generate_traced`].
    fn generate_traced(&mut self, req: &ChunkRequest<'_>, events: &mut dyn Events) -> Result<Generated, EngineError> {
        let _ = events;
        self.generate(req)
    }
    /// [`Engine::generate_hooked`].
    fn generate_hooked(
        &mut self,
        req: &ChunkRequest<'_>,
        events: &mut dyn Events,
        hooks: &mut Hooks,
    ) -> Result<Generated, EngineError> {
        if hooks.wants().any() || !hooks.layers().is_empty() {
            return Err(EngineError(format!(
                "the {} engine exports nothing to tensor hooks",
                self.family()
            )));
        }
        self.generate_traced(req, events)
    }
    /// The frame-level component times this half measured since the last call, and resets them
    /// ([`crate::components`]). `None` by default: an engine without frame-level components, or one built without
    /// their timers, reports none rather than zeros. The pipeline takes them before and after each draw's generation.
    fn take_component_times(&mut self) -> Option<crate::components::ComponentTimings> {
        None
    }
    /// [`generate_hooked`](Self::generate_hooked) with each frame handed to `on_frame` as it is generated
    /// (`render.stream_unit` `frame`, #626), and `cancel` polled as [`generate_cancellable`](Self::generate_cancellable)
    /// polls it. The tokens are those `generate_hooked` gives at the same seed. The default refuses: an engine that
    /// cannot hand out frames as it generates them does not stream by frame, and its capabilities say so before
    /// anything is drawn.
    fn generate_framed(
        &mut self,
        req: &ChunkRequest<'_>,
        events: &mut dyn Events,
        hooks: &mut Hooks,
        cancel: Option<&CancelSignal>,
        on_frame: &mut dyn FnMut(UnitsRef<'_>),
    ) -> Result<CancelOutcome<Generated>, EngineError> {
        let _ = (req, events, hooks, cancel, on_frame);
        Err(EngineError(format!(
            "the {} engine cannot hand out frames as it generates them",
            self.family()
        )))
    }
    /// How many chunks [`generate_batch`](Self::generate_batch) runs in one pass. 1, the default, means the engine
    /// does not batch.
    fn batch_rows(&self) -> usize {
        1
    }
    /// Whether `render.scheduler` `auto` runs this engine's reads through [`generate_batch`](Self::generate_batch)
    /// (the `batched` scheduler) where the read allows it, rather than overlapped (#885). Set by the load from the
    /// device profile ([`load.profile`](crate::options::Load::profile)); `false`, the default, keeps `auto` overlapped.
    fn auto_batches(&self) -> bool {
        false
    }
    /// Whether [`generate_batch`](Self::generate_batch) takes more requests than [`batch_rows`](Self::batch_rows),
    /// starting each later one in the row of the first chunk to stop (#811). The `batched` scheduler then hands it
    /// every chunk left to draw in one call, so no row runs dead while a chunk waits. `false`, the default: it gets
    /// batches of at most `batch_rows`.
    fn batch_refills(&self) -> bool {
        false
    }
    /// Generates up to [`batch_rows`](Self::batch_rows) chunks together (any number, where
    /// [`batch_refills`](Self::batch_refills)), each weight read once per step for all of
    /// them (#353), handing each chunk's frames to `on_frame(i, frame)` as they are drawn and polling `cancel` once
    /// per step. One result per request, in order; a chunk that ends early waits for the batch's longest. Each chunk
    /// keeps its own seed, and its tokens are those it gives in any batch of the same rows, padding included: the
    /// same distribution as [`generate`](Self::generate), and the same draw where the engine's kernels agree. The
    /// default refuses.
    ///
    /// `on_row_end(i, generated)` is called once per request, as soon as its chunk stops, with what the call will
    /// return for it, so a caller can decode it while the batch's longer chunks are still drawn; `on_frame` is not
    /// called for that request after it. A cancelled batch returns no final results. Row-end callbacks have already happened and callers may have delivered completed rows before cancellation; callbacks cannot be retracted.
    fn generate_batch(
        &mut self,
        reqs: &[ChunkRequest<'_>],
        cancel: Option<&CancelSignal>,
        on_frame: &mut dyn FnMut(usize, UnitsRef<'_>),
        on_row_end: &mut dyn FnMut(usize, &Generated),
    ) -> Result<CancelOutcome<Vec<Generated>>, EngineError> {
        let _ = (reqs, cancel, on_frame, on_row_end);
        Err(EngineError(format!(
            "the {} engine cannot generate chunks in a batch",
            self.family()
        )))
    }
}

/// The decoder half of an engine: units to PCM ([`Engine::decode`]).
pub trait ChunkDecoder {
    /// [`Engine::decode`].
    fn decode(&mut self, req: &DecodeRequest<'_>) -> Result<Pcm, EngineError>;
    /// How this decoder streams, as data ([`DecodeContract`]): what a scheduler reads to choose carried block
    /// decode, decode on another thread and frame streaming. It may depend on the files the decoder loaded, never
    /// on the engine's name. The default is a decoder that takes a whole chunk on the generating thread.
    fn contract(&mut self) -> DecodeContract {
        DecodeContract::whole_chunk(0)
    }
    /// The decoder's own stream for one draw's frames as they arrive, where it has one faster than the stream its
    /// contract describes ([`crate::pipeline::frame_stream`] builds that one). The default has none.
    fn native_frame_stream(&mut self, seed: u64) -> Option<Result<Box<dyn FrameStream + '_>, EngineError>> {
        let _ = seed;
        None
    }
    /// Whether [`native_frame_stream`](Self::native_frame_stream) gives a stream. Asked before it, so the stream
    /// is built once.
    fn has_native_frame_stream(&self) -> bool {
        false
    }
    /// This decoder as one that may run on another thread while the generator runs on this one (`render.scheduler`
    /// `overlapped`, #595): `Some` exactly when its contract says [`sendable`](DecodeContract::sendable). The default
    /// is `None`.
    fn sendable(&mut self) -> Option<&mut (dyn ChunkDecoder + Send)> {
        None
    }
    /// Decode `units` (at most the contract's [`block_frames`](DecodeContract::block_frames) frames, where it
    /// names a size) at frame `pos` of a draw whose carried state is `state`: empty at the draw's start, updated
    /// after every full block. A short block is the draw's last. Only a decoder whose contract has
    /// [`carried_state`](DecodeContract::carried_state) takes it. The default refuses.
    fn carried_block(&mut self, state: &mut CarriedState, units: &Units, pos: usize) -> Result<Vec<f32>, EngineError> {
        let _ = (state, units, pos);
        Err(EngineError("this decoder has no carried-state blocks".into()))
    }
}

/// One draw's carried decoder state between [`ChunkDecoder::carried_block`] calls, opaque to the caller; empty before
/// the first block.
pub type CarriedState = Vec<Vec<f32>>;

/// One draw's frames in as they are generated, samples out as they are ready ([`crate::pipeline::frame_stream`]). The
/// concatenation of every [`push`](Self::push) and the [`finish`](Self::finish) result is the draw's audio.
pub trait FrameStream {
    /// The rate of the samples it returns.
    fn sample_rate(&self) -> u32;
    /// Add one step's frame (one code per codebook, or one step's latent values); the samples newly ready, which
    /// may be none. A frame of the other kind is refused.
    fn push(&mut self, frame: UnitsRef<'_>) -> Result<Vec<f32>, EngineError>;
    /// The draw is complete: every sample not yet returned.
    fn finish(&mut self) -> Result<Vec<f32>, EngineError>;
}

/// A decoder whose contract says it may run on another thread and that hands out no such decoder: its own fault.
pub const NOT_SENDABLE: &str =
    "this decoder's contract says it may run on another thread, and it hands out no decoder that can";

/// The refusal of `render.batch_decode` `carried` on a decoder whose contract has no carried state.
pub const NO_CARRIED_BLOCKS: &str =
    "carried needs a decoder whose contract declares carried state, and this one decodes each chunk whole; render \
     with whole or auto";

/// What a decoder is handed for one draw: its units, and the draw's seed for a decoder that draws noise of its own
/// (a flow solve, a vocoder's source). A decoder that draws none ignores the seed.
#[derive(Debug, Clone, Copy)]
pub struct DecodeRequest<'a> {
    pub units: &'a Units,
    /// The seed the draw was generated with ([`ChunkRequest::seed`]).
    pub seed: u64,
}

impl<'a> DecodeRequest<'a> {
    pub fn new(units: &'a Units, seed: u64) -> Self {
        Self { units, seed }
    }
}

/// How a decoder streams, declared as data instead of discovered by engine name. A scheduler reads it to choose
/// carried block decode (`render.batch_decode` `carried`), decode on another thread (`render.scheduler`
/// `overlapped` and `batched`) and frame streaming (`render.stream_unit` `frame`).
///
/// A decoder without carried state streams by windows: to emit the frames of a block it decodes the block with
/// [`left_context_frames`](Self::left_context_frames) before it and
/// [`lookahead_frames`](Self::lookahead_frames) after it, and keeps the block's samples.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DecodeContract {
    /// Each block is decoded once through [`ChunkDecoder::carried_block`], its state held by the caller. Such a
    /// decoder keeps any lookahead in that state, so its `lookahead_frames` is 0.
    pub carried_state: bool,
    /// The frames in one block of a carried or windowed decode; 0 for any size.
    pub block_frames: usize,
    /// Frames it must see past a block before the block's samples are final; [`ALL`](Self::ALL) when it needs the
    /// whole chunk, so it does not stream by frame.
    pub lookahead_frames: usize,
    /// Frames before a block it re-reads when it has no carried state; [`ALL`](Self::ALL) for every earlier frame.
    pub left_context_frames: usize,
    /// It may run on another thread while the generator runs ([`ChunkDecoder::sendable`] is `Some`).
    pub sendable: bool,
    /// The rate of the samples it returns; 0 when only a decode tells.
    pub sample_rate: u32,
}

impl DecodeContract {
    /// Every frame: the whole chunk as lookahead, or every earlier frame as left context.
    pub const ALL: usize = usize::MAX;

    /// A decoder that takes a whole chunk at once on the generating thread, at `sample_rate`.
    pub const fn whole_chunk(sample_rate: u32) -> Self {
        Self {
            carried_state: false,
            block_frames: 0,
            lookahead_frames: Self::ALL,
            left_context_frames: 0,
            sendable: false,
            sample_rate,
        }
    }

    /// A decoder that decodes each frame on its own as it arrives, at `sample_rate`.
    pub const fn each_frame(sample_rate: u32) -> Self {
        Self {
            lookahead_frames: 0,
            ..Self::whole_chunk(sample_rate)
        }
    }

    /// A decoder that decodes blocks of `block_frames` frames with carried state, at `sample_rate`.
    pub const fn carried(block_frames: usize, sample_rate: u32) -> Self {
        Self {
            carried_state: true,
            block_frames,
            lookahead_frames: 0,
            ..Self::whole_chunk(sample_rate)
        }
    }

    /// The same contract for a decoder that may run on another thread.
    pub const fn on_another_thread(mut self) -> Self {
        self.sendable = true;
        self
    }

    /// Whether a draw's frames can be decoded as they arrive: every decoder but one that needs the whole chunk.
    pub fn streams_by_frame(&self) -> bool {
        self.lookahead_frames != Self::ALL
    }

    /// What the contract cannot mean, as a decoder's own fault: carried state with a lookahead.
    pub fn check(&self) -> Result<(), EngineError> {
        if self.carried_state && self.lookahead_frames != 0 {
            return Err(EngineError(format!(
                "a decoder with carried state keeps its lookahead in that state; its contract declares {} frames",
                self.lookahead_frames
            )));
        }
        Ok(())
    }
}

/// An engine's halves as two borrows that do not alias ([`Engine::split`]).
pub struct Split<'a> {
    pub generator: &'a mut dyn ChunkGenerator,
    pub decoder: &'a mut dyn ChunkDecoder,
}

/// An engine that does not split, as both halves: generating calls its generate methods and decoding its `decode`,
/// so a render through [`Halves`] is the render through the engine. The halves share one `&mut`, so only one of them
/// runs at a time.
pub struct Joined<'a>(&'a mut dyn Engine);

impl ChunkGenerator for Joined<'_> {
    fn family(&self) -> &str {
        &self.0.info().family
    }
    fn generate(&mut self, req: &ChunkRequest<'_>) -> Result<Generated, EngineError> {
        self.0.generate(req)
    }
    fn supports_cancellation(&self) -> bool {
        self.0.supports_cancellation()
    }
    fn generate_cancellable(
        &mut self,
        req: &ChunkRequest<'_>,
        signal: &CancelSignal,
    ) -> Result<CancelOutcome<Generated>, EngineError> {
        self.0.generate_cancellable(req, signal)
    }
    fn generate_traced(&mut self, req: &ChunkRequest<'_>, events: &mut dyn Events) -> Result<Generated, EngineError> {
        self.0.generate_traced(req, events)
    }
    fn generate_hooked(
        &mut self,
        req: &ChunkRequest<'_>,
        events: &mut dyn Events,
        hooks: &mut Hooks,
    ) -> Result<Generated, EngineError> {
        self.0.generate_hooked(req, events, hooks)
    }
}

impl ChunkDecoder for Joined<'_> {
    fn decode(&mut self, req: &DecodeRequest<'_>) -> Result<Pcm, EngineError> {
        self.0.decode(req)
    }
    fn contract(&mut self) -> DecodeContract {
        self.0.decode_contract()
    }
}

/// The generator and decoder halves of one engine, as a scheduler drives them: [`Split`] when the engine hands them
/// out ([`Engine::split`]), otherwise the engine [`Joined`].
pub enum Halves<'a> {
    Joined(Joined<'a>),
    Split(Split<'a>),
}

impl<'a> Halves<'a> {
    /// The halves of `engine`: its own split if it has one, else the engine joined.
    pub fn of(engine: &'a mut dyn Engine) -> Self {
        // Asked twice: returning the first answer's borrow on one branch and reusing `engine` on the other is a
        // conditional borrow the borrow checker refuses. A split only borrows fields, so the second ask is free.
        if engine.split().is_some() {
            Halves::Split(engine.split().expect("the engine split a moment ago"))
        } else {
            Halves::Joined(Joined(engine))
        }
    }

    /// Whether the halves are separate borrows, so they can run apart.
    pub fn is_split(&self) -> bool {
        matches!(self, Halves::Split(_))
    }

    /// The generator half.
    pub fn generator(&mut self) -> &mut dyn ChunkGenerator {
        match self {
            Halves::Joined(j) => j,
            Halves::Split(s) => &mut *s.generator,
        }
    }

    /// The decoder half.
    pub fn decoder(&mut self) -> &mut dyn ChunkDecoder {
        match self {
            Halves::Joined(j) => j,
            Halves::Split(s) => &mut *s.decoder,
        }
    }

    /// Both halves at once, for frame-level streaming, where the decoder takes each frame while the generator runs;
    /// `None` for an engine that does not split.
    pub fn both(&mut self) -> Option<(&mut dyn ChunkGenerator, &mut dyn ChunkDecoder)> {
        match self {
            Halves::Joined(_) => None,
            Halves::Split(s) => Some((&mut *s.generator, &mut *s.decoder)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn req(instruction: Option<&str>) -> ChunkRequest<'_> {
        ChunkRequest {
            text: "好。",
            seed: 1,
            chunk: 0,
            draw: 0,
            instruction,
            steer: None,
            reference: None,
        }
    }

    #[test]
    fn units_buffer_frames_of_one_kind_and_refuse_the_other() {
        let mut u = Units::empty();
        assert_eq!((u.n_frames(), u.width()), (0, 0));
        let step = |frames| UnitsRef::Latents { dim: 3, frames };
        u.push(step(&[0.5, 1.0, 1.5, 2.0, 2.5, 3.0])).unwrap();
        u.push(step(&[4.0, 4.5, 5.0])).unwrap();
        assert_eq!((u.kind(), u.width(), u.n_frames()), (UnitKind::Latents, 3, 3));
        let e = u.push(UnitsRef::code_frame(&[1, 2, 3])).unwrap_err();
        assert!(e.0.contains("codec tokens") && e.0.contains("latent frames"), "{e}");
        assert!(u.push(step(&[1.0, 2.0])).is_err(), "a part frame is refused");
        assert!(
            u.push(UnitsRef::Latents {
                dim: 6,
                frames: &[0.0; 6]
            })
            .is_err(),
            "another width is refused"
        );
        assert_eq!(
            u.slice(1..9),
            Units::Latents(Latents {
                dim: 3,
                frames: vec![2.0, 2.5, 3.0, 4.0, 4.5, 5.0]
            })
        );
        assert_eq!(u.rest_after(&u.slice(0..1)), Some(u.slice(1..u.n_frames())));
        assert_eq!(u.rest_after(&Units::empty()), Some(u.clone()));
        assert_eq!(u.rest_after(&u.slice(1..2)), None);
        assert_eq!(u.as_ref().len(), 9);
    }

    #[test]
    fn a_taker_of_one_kind_names_both_when_handed_the_other() {
        let latents = Units::Latents(Latents {
            dim: 4,
            frames: vec![0.0; 8],
        });
        let e = latents.codes_for("the fake decoder").unwrap_err();
        assert_eq!(e.0, "the fake decoder takes codec tokens and was handed latent frames");
        let e = latents.latents_for("the fake decoder", 8).unwrap_err();
        assert!(e.0.contains("dimension 8") && e.0.contains("dimension 4"), "{e}");
        assert!(latents.latents_for("the fake decoder", 4).is_ok());
        let codes = Units::from(Codes {
            codebooks: 2,
            frames: vec![1, 2],
        });
        let e = codes.latents_for("the fake decoder", 4).unwrap_err();
        assert_eq!(e.0, "the fake decoder takes latent frames and was handed codec tokens");
        assert!(UnitsRef::code_frame(&[1]).latents_for("x", 1).is_err());
        assert!(codes.as_ref().codes_for("x").is_ok());
        assert!(latents.as_ref().codes_for("x").is_err());
        assert!(latents.as_ref().latents_for("x", 4).is_ok() && latents.as_ref().latents_for("x", 2).is_err());
    }

    #[test]
    fn an_engine_without_chunk_references_refuses_one_and_names_itself() {
        assert!(refuse_reference(&req(None), "fake").is_ok());
        let samples = [0.0f32; 8];
        let mut r = req(None);
        r.reference = Some(ChunkReference {
            samples: &samples,
            sample_rate: 4,
        });
        assert_eq!(r.reference.unwrap().seconds(), 2.0);
        let e = refuse_reference(&r, "qwen3-tts").unwrap_err();
        assert!(e.0.contains("qwen3-tts") && e.0.contains("no chunk reference"), "{e}");
    }

    #[test]
    fn an_empty_instruction_is_no_instruction() {
        assert_eq!(req(None).instruction(), None);
        assert_eq!(req(Some("")).instruction(), None);
        assert_eq!(req(Some("speak slowly")).instruction(), Some("speak slowly"));
    }

    #[test]
    fn an_engine_without_instructions_refuses_one_and_names_itself() {
        assert!(refuse_instruction(&req(None), "fake").is_ok());
        assert!(refuse_instruction(&req(Some("")), "fake").is_ok());
        let e = refuse_instruction(&req(Some("speak slowly")), "kitten-tts-2").unwrap_err();
        assert!(
            e.0.contains("kitten-tts-2") && e.0.contains("no style instruction"),
            "{e}"
        );
    }
}
