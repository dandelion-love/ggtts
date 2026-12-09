//! The architecture plug point: one engine per model family.
//!
//! `generate` (text to codec tokens) and `decode` (tokens to audio) are separate on purpose: the parity ladder
//! checks tokens first and the decoder second, and an engine that only returned audio could not say which half
//! drifted. The instrument events (`--trace`) reach an engine through [`Engine::generate_traced`]; the format and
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
            "the {family} engine takes no style instruction; only qwen3-tts custom_voice (1.7B) and voice_design \
             checkpoints do"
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
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Generated {
    pub codes: Codes,
    pub stop: Stop,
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
    /// Text to codec tokens for one chunk.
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
    /// Codec tokens to PCM.
    fn decode(&mut self, codes: &Codes) -> Result<Pcm, EngineError>;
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
        on_frame: &mut dyn FnMut(&[u16]),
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
        on_frame: &mut dyn FnMut(usize, &[u16]),
        on_row_end: &mut dyn FnMut(usize, &Generated),
    ) -> Result<CancelOutcome<Vec<Generated>>, EngineError> {
        let _ = (reqs, cancel, on_frame, on_row_end);
        Err(EngineError(format!(
            "the {} engine cannot generate chunks in a batch",
            self.family()
        )))
    }
}

/// The decoder half of an engine: codec tokens to PCM ([`Engine::decode`]).
pub trait ChunkDecoder {
    /// [`Engine::decode`].
    fn decode(&mut self, codes: &Codes) -> Result<Pcm, EngineError>;
    /// A decoder for one draw's frames as they arrive (`render.stream_unit` `frame`, #626). The default refuses: an
    /// engine without one does not stream by frame.
    fn frame_stream(&mut self) -> Result<Box<dyn FrameStream + '_>, EngineError> {
        Err(EngineError("this engine has no frame decoder".into()))
    }
    /// This decoder as one that may run on another thread while the generator runs on this one (`render.scheduler`
    /// `overlapped`, #595). The default is `None`: a decoder is not handed to another thread unless its engine says
    /// it may be.
    fn sendable(&mut self) -> Option<&mut (dyn ChunkDecoder + Send)> {
        None
    }
    /// The frames in one carried-state block and the samples' rate, if this decoder can decode several draws block
    /// by block as they are generated, each draw's state held by the caller (`render.batch_decode` `carried`,
    /// #977). `None`, the default: it decodes each draw whole.
    fn carried_block_frames(&mut self) -> Option<(usize, u32)> {
        None
    }
    /// Decode `codes` (at most [`carried_block_frames`](Self::carried_block_frames) frames) at frame `pos` of a draw
    /// whose carried state is `state`: empty at the draw's start, updated after every full block. A short block is the
    /// draw's last. The default refuses.
    fn carried_block(&mut self, state: &mut CarriedState, codes: &Codes, pos: usize) -> Result<Vec<f32>, EngineError> {
        let _ = (state, codes, pos);
        Err(EngineError("this decoder has no carried-state blocks".into()))
    }
}

/// One draw's carried decoder state between [`ChunkDecoder::carried_block`] calls, opaque to the caller; empty before
/// the first block.
pub type CarriedState = Vec<Vec<f32>>;

/// One draw's frames in as they are generated, samples out as they are ready ([`ChunkDecoder::frame_stream`]). The
/// concatenation of every [`push`](Self::push) and the [`finish`](Self::finish) result is the draw's audio.
pub trait FrameStream {
    /// The rate of the samples it returns.
    fn sample_rate(&self) -> u32;
    /// Add one frame (one code per codebook); the samples newly ready, which may be none.
    fn push(&mut self, frame: &[u16]) -> Result<Vec<f32>, EngineError>;
    /// The draw is complete: every sample not yet returned.
    fn finish(&mut self) -> Result<Vec<f32>, EngineError>;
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
    fn decode(&mut self, codes: &Codes) -> Result<Pcm, EngineError> {
        self.0.decode(codes)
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
        }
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
