//! The story path (render spec sections 2 to 7): chunk, seed per chunk, render, judge, redraw, trim, join, level.
//!
//! One entry point, [`render_plan`], renders a plan with any observers ([`Observers`]) and any output ([`Output`]),
//! and it is [`render_chunk`] per chunk, then join and level. A caller with its own plan, seeds, store and join (a
//! book) calls [`render_chunk`] alone. The four `render_story*` functions are wrappers over [`render_plan`].
//!
//! Every number here comes from the engine's [`Profile`]. Changing one in a published profile is a new protocol
//! version, with a changed set of pipeline cases.

use crate::audio::{judge_f32, trim_edges_f32, Judgement, Verdict};
use crate::engine::{
    ChunkDecoder, ChunkGenerator, ChunkRequest, Codes, Engine, EngineError, Generated, Halves, Pcm, Stop,
};
use crate::hooks::Hooks;
use crate::numeric::{log10, mean_f32, pow};
use crate::profile::Profile;
use crate::seed::seed_of;
use crate::stream::StreamLevel;
use crate::text::{plan, PlannedChunk};
use crate::trace::{Event, Events, NullEvents};

/// Chunk a story's paragraphs at the profile's [`story_ceiling`](Profile::story_ceiling).
pub fn plan_story(profile: &Profile, paragraphs: &[String]) -> Result<Vec<PlannedChunk>, &'static str> {
    plan(profile, paragraphs, profile.story_ceiling)
}

/// The gap after a chunk, in samples: the profile's pause for its mark, plus
/// [`para_extra_s`](Profile::para_extra_s) at a paragraph end, times the rate, truncated.
pub fn gap_samples(profile: &Profile, punct: &str, last_in_para: bool, sample_rate: u32) -> usize {
    let extra = if last_in_para { profile.para_extra_s } else { 0.0 };
    ((profile.pause_s(punct) + extra) * f64::from(sample_rate)) as usize
}

/// How a story is rendered.
#[derive(Debug, Clone)]
pub struct RenderOptions {
    /// Redraws allowed for a chunk the judge rejects.
    pub redraw: u32,
    /// Appended to every seed key when not empty.
    pub seed_salt: String,
    /// Silence kept at each edge of a chunk.
    pub edge_s: f64,
    /// Collect wall-clock stage durations even when tracing is off. Includes observer work inside generation.
    pub measure_timings: bool,
    /// The style instruction every chunk is rendered with ([`ChunkRequest::instruction`]); `None` for none.
    pub instruction: Option<String>,
    /// The steering every chunk is rendered with ([`ChunkRequest::steer`]); `None` for none.
    pub steer: Option<crate::steer::Steering>,
    /// Trim each kept draw's edge silence to [`edge_s`](Self::edge_s). `false` keeps the decoded samples whole and
    /// emits no `trim` event (`ggtts-render --text`).
    pub trim: bool,
    /// Level the joined read once ([`level`]). `false` returns it unlevelled, with [`Read::gain`] `None`
    /// (`ggtts-render --text`). A levelled stream ([`StreamMode::Levelled`]) is levelled either way.
    pub level: bool,
    /// The scheduler [`render_plan`] runs the chunks through, by its `render.scheduler` value
    /// ([`crate::variants`]). An engine that does not run it refuses it before anything is drawn.
    pub scheduler: String,
    /// What the output is handed at a time, by its `render.stream_unit` value ([`crate::variants::STREAM_UNITS`]).
    /// `frame` draws the plan's first chunk through the frame path: decoded as its frames are generated, drawn once
    /// and untrimmed (contract C6 in `docs/render-pipeline.md`). An engine that does not stream by frame refuses it
    /// before anything is drawn.
    pub stream_unit: String,
}

impl RenderOptions {
    /// The profile's defaults: its [`redraw`](Profile::redraw) and [`edge_s`](Profile::edge_s), no salt and no
    /// instruction, trimmed and levelled.
    pub fn for_profile(profile: &Profile) -> Self {
        Self {
            redraw: profile.redraw,
            seed_salt: String::new(),
            edge_s: profile.edge_s,
            measure_timings: false,
            instruction: None,
            steer: None,
            trim: true,
            level: true,
            scheduler: crate::variants::DEFAULT_SCHEDULER.into(),
            stream_unit: crate::variants::DEFAULT_STREAM_UNIT.into(),
        }
    }

    /// Whether any chunk streams by frame (`render.stream_unit` `frame` or `frame_all`).
    pub fn frame_streams(&self) -> bool {
        matches!(self.stream_unit.as_str(), "frame" | "frame_all")
    }

    /// Whether every planned chunk streams by frame.
    pub fn all_frame_streams(&self) -> bool {
        self.stream_unit == "frame_all"
    }
}

/// A render of one chunk at an exact seed (`render.seed`): `ggtts-render --text`, and a binding's render document
/// that gives the seed. The text is one chunk, not planned or split; it is drawn once at [`Given`], with the duration
/// judge's verdict recorded and the draw kept whatever it is (no redraw), untrimmed and unlevelled, so its samples are
/// the decoded draw. Every front end builds it here, so the same text, seed, model and settings give the same samples
/// on each.
pub mod exact {
    use super::{Given, PlannedChunk, RenderOptions};
    use crate::options::Refusal;

    /// The one-chunk plan of `text`. Refused under `render.text` when it is empty or holds no speech.
    pub fn chunks(text: &str) -> Result<Vec<PlannedChunk>, Refusal> {
        if text.chars().all(crate::text::is_strip_space) {
            return Err(Refusal::new("render.text", "the chunk is empty"));
        }
        crate::text::validate_speech(text).map_err(|e| Refusal::new("render.text", e.to_string()))?;
        Ok(vec![PlannedChunk {
            para: 0,
            text: text.to_string(),
            punct: String::new(),
            last_in_para: true,
        }])
    }

    /// `options` for that one draw: no redraw, no trim, no level.
    pub fn options(options: &mut RenderOptions) {
        options.redraw = 0;
        options.trim = false;
        options.level = false;
    }

    /// The seed source: every draw at `seed`.
    pub fn seeds(seed: u64) -> Given {
        Given(seed)
    }
}

/// One chunk of a rendered read.
#[derive(Debug, Clone, PartialEq)]
pub struct ChunkRecord {
    pub i: usize,
    pub text: String,
    /// The seed of the draw that was kept.
    pub seed: u64,
    /// Redraws taken: the kept draw's index.
    pub redraws: u32,
    /// The kept draw only, decoded before edge trimming. Rejected draws are excluded.
    pub decoded_samples: usize,
    /// Decoder-reported rate for this chunk (which may differ from the output rate).
    pub decoded_sample_rate: u32,
    pub first_draw_defect: Option<Verdict>,
    pub final_defect: Option<Verdict>,
    /// The kept draw's seconds of speech per character, unrounded.
    pub s_per_char: f64,
    pub first_s_per_char: f64,
    /// The kept chunk's samples in the read, `[start, end)`.
    pub span: (usize, usize),
    /// Why the kept draw's generation stopped.
    pub stop: Stop,
}

/// A rendered read: the joined, levelled samples and what happened to each chunk.
#[derive(Debug, Clone)]
pub struct Read {
    pub chunks: Vec<ChunkRecord>,
    pub samples: Vec<f32>,
    /// The first chunk's rate. Later chunks are not resampled or checked.
    pub sample_rate: u32,
    /// The linear gain the level step applied, or `None` when no sample was above the floor.
    pub gain: Option<f64>,
    /// Generated codec frames across all draws, including redraws.
    pub frames_generated: u64,
    /// Optional wall-clock stage totals. `None` means timing collection was not requested.
    pub timings: Option<StageTimings>,
    /// What the stream's level step did, when the read was streamed ([`Output::Stream`]).
    pub stream: Option<StreamReport>,
    /// The chunks each batched pass drew together, in the order drawn; empty unless `render.scheduler` `batched`
    /// ran (#814). A chunk drawn alone (the first, a lone last one, a redraw) is in no batch.
    pub batches: Vec<Vec<usize>>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct StageTimings {
    pub generate_ns: u128,
    pub decode_ns: u128,
    pub judge_ns: u128,
    /// The frame-level components' times inside `generate_ns`, summed over the same draws; `None` when the engine
    /// measured none ([`crate::components`]).
    pub components: Option<crate::components::ComponentTimings>,
}

impl Read {
    pub fn seconds(&self) -> f64 {
        self.samples.len() as f64 / f64::from(self.sample_rate)
    }
    pub fn first_draw_defects(&self) -> usize {
        self.chunks.iter().filter(|c| c.first_draw_defect.is_some()).count()
    }
    pub fn final_defects(&self) -> usize {
        self.chunks.iter().filter(|c| c.final_defect.is_some()).count()
    }
}

/// Why a story could not be rendered.
#[derive(Debug)]
pub enum RenderError {
    /// An explicit cancellation was observed; no partial draw is delivered.
    Stopped,
    /// The engine or requested observation mode cannot honor cancellation.
    CancelUnsupported,
    /// The plan has no chunks.
    Empty,
    Engine(EngineError),
    /// The stream sink refused a piece (for example, its writer failed). The render stops there.
    Sink(String),
    /// The engine does not support something the render asks for ([`Capabilities::check_render`]). Nothing was drawn.
    ///
    /// [`Capabilities::check_render`]: crate::capabilities::Capabilities::check_render
    Refused(crate::options::Refusal),
    /// The judge cannot judge any more draws ([`Judge::fault`]): an ASR that died or stopped answering. The chunk
    /// being drawn is not kept; the render stops there.
    Judge(String),
}

impl std::fmt::Display for RenderError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            RenderError::Stopped => write!(f, "render stopped"),
            RenderError::CancelUnsupported => write!(f, "cancellable generation is unsupported"),
            RenderError::Empty => write!(f, "the story has no chunk to render"),
            RenderError::Engine(e) => write!(f, "engine: {e}"),
            RenderError::Sink(e) => write!(f, "stream: {e}"),
            RenderError::Refused(r) => write!(f, "{r}"),
            RenderError::Judge(e) => write!(f, "judge: {e}"),
        }
    }
}

impl std::error::Error for RenderError {}

impl From<EngineError> for RenderError {
    fn from(e: EngineError) -> Self {
        RenderError::Engine(e)
    }
}

/// The seed of a chunk's draw. [`render_chunk`] asks it for each draw it makes.
///
/// [`StorySeeds`] is the story's (render spec section 3), [`Given`] serves a one-chunk plan, and a caller with its
/// own seed key (a book's chapter plan) passes a closure: any `Fn(chunk, text, draw) -> u32` is a seed source. Seeds
/// are `u64`, as [`ChunkRequest::seed`] is; the story's and the book's are `u32` values widened.
pub trait SeedSource {
    /// The seed of chunk `chunk` (its index in the caller's plan), whose text is `text`, at draw `draw`.
    fn seed(&self, chunk: usize, text: &str, draw: u32) -> u64;
}

impl<F: Fn(usize, &str, u32) -> u32> SeedSource for F {
    fn seed(&self, chunk: usize, text: &str, draw: u32) -> u64 {
        u64::from(self(chunk, text, draw))
    }
}

/// A story's seeds: [`seed_of`] with the story's id and the salt ([`RenderOptions::seed_salt`]).
#[derive(Debug, Clone, Copy)]
pub struct StorySeeds<'a> {
    pub story_id: &'a str,
    pub salt: &'a str,
}

impl SeedSource for StorySeeds<'_> {
    fn seed(&self, chunk: usize, text: &str, draw: u32) -> u64 {
        u64::from(seed_of(self.story_id, chunk, text, draw, self.salt))
    }
}

/// One seed for every draw of every chunk: a one-chunk plan whose caller chose the seed. With redraws, every draw
/// gets the same seed.
#[derive(Debug, Clone, Copy)]
pub struct Given(pub u64);

impl SeedSource for Given {
    fn seed(&self, _chunk: usize, _text: &str, _draw: u32) -> u64 {
        self.0
    }
}

/// Decides whether a decoded draw is kept or redrawn. [`DurationJudge`] is the render spec's (section 5): seconds
/// of speech per character against the profile's bars. A judge that also listens (an ASR round trip) implements
/// this and is passed in its place.
pub trait Judge {
    /// Judge one draw of `text`, decoded to `samples` at `sample_rate`. A verdict of `None` keeps the draw.
    fn judge(&mut self, profile: &Profile, samples: &[f32], sample_rate: u32, text: &str) -> Judgement;

    /// What the judge read in the draw it judged last, beyond its verdict (a text judge's transcript and counts), as
    /// a JSON object for the trace's `read` event and the caller's record. The pipeline asks once per
    /// draw, right after judging it.
    /// `None` for a judge that reads nothing, the duration judge included.
    fn take_reading(&mut self) -> Option<serde_json::Value> {
        None
    }

    /// Why the judge cannot judge any more draws (a recogniser process that died or stopped answering), or `None`.
    /// The pipeline asks after every draw and stops the render with [`RenderError::Judge`]: a draw it could not judge
    /// is never kept as if it had passed.
    fn fault(&mut self) -> Option<String> {
        None
    }
}

/// The render spec's judge: [`judge_f32`].
#[derive(Debug, Clone, Copy, Default)]
pub struct DurationJudge;

impl Judge for DurationJudge {
    fn judge(&mut self, profile: &Profile, samples: &[f32], sample_rate: u32, text: &str) -> Judgement {
        judge_f32(profile, samples, sample_rate, text)
    }
}

/// The observers a render feeds: trace events and tensor hooks. Neither changes the audio. They hold references,
/// so they are passed beside the options, never inside them.
/// What [`Observers::codes`] is handed: the chunk's index, the kept draw and its codes.
pub type CodesObserver<'a> = &'a mut dyn FnMut(usize, &DrawRecord, &Codes);

pub struct Observers<'a> {
    pub events: &'a mut dyn Events,
    pub hooks: &'a mut Hooks,
    /// Handed each chunk's kept draw and its codec tokens, as the engine generated them and the decoder read them,
    /// once the chunk is kept: the chunk's index, the kept draw and its codes. It reads only, so no sample changes.
    pub codes: Option<CodesObserver<'a>>,
    pub layer_stats: Option<crate::layer_stats::LayerStats>,
    pub cancel: Option<&'a crate::cancel::CancelSignal>,
    /// Handed the scheduler that will run the read ([`Scheduler::resolve`]: what `auto` picked), once the read is
    /// checked and before any chunk is drawn (#899). A read refused before then never calls it.
    pub on_start: Option<&'a mut dyn FnMut(&'static str)>,
}

impl<'a> Observers<'a> {
    pub fn new(events: &'a mut dyn Events, hooks: &'a mut Hooks) -> Self {
        Self {
            events,
            hooks,
            codes: None,
            layer_stats: None,
            cancel: None,
            on_start: None,
        }
    }

    /// Hand the scheduler that will run the read to `f` before any chunk is drawn ([`Observers::on_start`]).
    pub fn with_on_start(mut self, f: &'a mut dyn FnMut(&'static str)) -> Self {
        self.on_start = Some(f);
        self
    }

    /// Use one explicit per-render signal for cancellable generation.
    pub fn with_cancel(mut self, signal: &'a crate::cancel::CancelSignal) -> Self {
        self.cancel = Some(signal);
        self
    }

    pub fn with_layer_stats(mut self, stats: crate::layer_stats::LayerStats) -> Self {
        self.layer_stats = Some(stats);
        self
    }

    /// The same observers, also handing each kept draw's codes to `codes`.
    pub fn with_codes(mut self, codes: CodesObserver<'a>) -> Self {
        self.codes = Some(codes);
        self
    }
}

/// How a streamed read is levelled on its way out.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum StreamMode {
    /// The pieces before the level step, exactly as the read is joined.
    Raw,
    /// The pieces levelled by [`StreamLevel`] with one gain taken from at least the first `hold_s` seconds.
    Levelled { hold_s: f64 },
}

/// A stream's sink: takes each piece in order, and an error stops the render.
pub type Sink<'a> = &'a mut dyn FnMut(StreamPiece<'_>) -> Result<(), String>;

/// Receives a kept draw and its delivered samples; an error stops the render.
pub type EvidenceSink<'a> = &'a mut dyn FnMut(StreamEvidencePiece<'_>) -> Result<(), String>;

/// A raw streaming event. Frame PCM is provisional until the matching completion;
/// completion does not mean playback, or that the entire render will succeed.
pub enum BoundaryStreamEvent<'a> {
    Pcm {
        chunk: usize,
        text: &'a str,
        start: usize,
        samples: &'a [f32],
        sample_rate: u32,
        provisional: bool,
    },
    ChunkComplete {
        chunk: usize,
        text: &'a str,
        end: usize,
        sentence_end: bool,
        paragraph_end: bool,
        end_of_input: bool,
    },
}

pub type BoundarySink<'a> = &'a mut dyn FnMut(BoundaryStreamEvent<'_>) -> Result<(), String>;

/// Where a read goes besides the returned [`Read`].
pub enum Output<'a> {
    /// Only the returned read.
    Whole,
    /// Each piece to `sink` as soon as its chunk is kept (and, levelled, as soon as the hold allows).
    Stream { sink: Sink<'a>, level: StreamMode },
    /// Raw PCM with ordered planned boundaries.
    StreamBoundaries { sink: BoundarySink<'a> },
    /// Stream with kept draw identity, rejecting aborts and mixed or zero rates.
    StreamEvidence { sink: EvidenceSink<'a>, level: StreamMode },
}

/// What a streamed read's level step did, in [`Read::stream`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StreamReport {
    pub mode: StreamMode,
    /// The stream's gain: `None` when raw, or when no held audio was above the floor.
    pub gain: Option<f64>,
    /// Seconds of audio held when the gain was decided (0 when raw).
    pub held_s: f64,
    /// Wall-clock nanoseconds spent preparing and levelling pieces, outside the sink.
    pub level_ns: u128,
}

/// One draw of a chunk, as [`render_chunk`] made it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DrawRecord {
    pub draw: u32,
    pub seed: u64,
    pub judgement: Judgement,
    /// Codec frames generated.
    pub frames: usize,
    /// Why generation stopped.
    pub stop: Stop,
}

/// A chunk as [`render_chunk`] kept it: the kept draw's samples, trimmed, and every draw it made.
#[derive(Debug, Clone, PartialEq)]
pub struct KeptChunk {
    /// The kept draw, decoded and edge-trimmed to [`RenderOptions::edge_s`].
    pub samples: Vec<f32>,
    /// The decoder's rate for the kept draw.
    pub sample_rate: u32,
    /// The kept draw's samples before trimming.
    pub decoded_samples: usize,
    /// Every draw in order; the last is the kept one.
    pub draws: Vec<DrawRecord>,
    /// What the judge read in each draw that it read ([`Judge::take_reading`]), by draw number. Empty for the duration
    /// judge.
    pub readings: Vec<(u32, serde_json::Value)>,
    /// Stage totals for this chunk's draws, when [`RenderOptions::measure_timings`] is set.
    pub timings: Option<StageTimings>,
}

impl KeptChunk {
    /// The kept draw.
    pub fn kept(&self) -> &DrawRecord {
        self.draws.last().expect("at least one draw")
    }
    /// The first draw.
    pub fn first(&self) -> &DrawRecord {
        &self.draws[0]
    }
    /// Codec frames across every draw.
    pub fn frames(&self) -> u64 {
        self.draws.iter().map(|d| d.frames as u64).sum()
    }
}

/// Where a kept chunk goes in [`Scheduler::run`]: joined, handed to the output and recorded. It is given the
/// observers, which the scheduler's [`Work`] holds, and the chunk's index in the plan; an error stops the render.
pub type Keep<'k, 'o> = dyn FnMut(&mut Observers<'o>, usize, KeptChunk) -> Result<(), RenderError> + 'k;

/// How a plan's chunks are run through the engine's halves ([`Halves`]) in [`render_plan_with`].
///
/// A scheduler decides when each chunk's draws are generated and decoded; [`render_plan_with`] does the rest. It must
/// keep the render pipeline's scheduler contracts (`docs/render-pipeline.md`): hand the chunks to `keep` in plan order,
/// stop at the first error `keep` or the work returns (a failing sink stops the render before the next chunk is
/// generated), take every draw's seed from the plan's seed source, never from the order it runs in, and leave the
/// sampler's draw order inside a chunk alone. [`Sequential`] is the default; [`Overlapped`] decodes on another thread.
pub trait Scheduler {
    /// The scheduler's name, for provenance and tests.
    fn name(&self) -> &'static str;
    /// The scheduler that runs `work`: this one's [`name`](Self::name), except [`Auto`], which names the one it picks
    /// (#899). The pipeline hands it to [`Observers::on_start`] before the run, so a record or log names the
    /// scheduler that ran.
    fn resolve(&self, _work: &mut Work<'_, '_>) -> &'static str {
        self.name()
    }
    /// Render every chunk of `work`, handing each kept chunk to `keep` in plan order.
    fn run<'o>(&mut self, work: &mut Work<'_, 'o>, keep: &mut Keep<'_, 'o>) -> Result<(), RenderError>;
}

/// Today's loop: chunk k is generated, decoded, judged, trimmed and kept before chunk k+1 is generated.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Sequential;

impl Scheduler for Sequential {
    fn name(&self) -> &'static str {
        "sequential"
    }

    fn run<'o>(&mut self, work: &mut Work<'_, 'o>, keep: &mut Keep<'_, 'o>) -> Result<(), RenderError> {
        in_order(work, keep)
    }
}

/// The default scheduler (#800): [`Overlapped`] where it runs, [`Sequential`] where it does not. Both give the same
/// tokens and samples, so the choice changes only wall time. It overlaps when the engine splits into halves with a
/// decoder that may run on another thread, no layer statistics are collected, and the render does not stream every
/// chunk by frame; otherwise it runs sequentially, where a named `overlapped` would refuse.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Auto;

impl Auto {
    /// Whether `work` runs [`Batched`] under this scheduler (#885): the engine asks for it
    /// ([`ChunkGenerator::auto_batches`], from the device profile), the plan has at least three chunks, so at least one
    /// pass draws two or more together, and nothing in the read refuses `batched` ([`batch_refused`]). A read that
    /// cannot batch runs as it did before: overlapped where it can, else sequential.
    pub fn batches(work: &mut Work<'_, '_>) -> bool {
        let asks = match &work.halves {
            Halves::Split(split) => split.generator.auto_batches() && split.generator.batch_rows() > 1,
            Halves::Joined(_) => false,
        };
        asks && work.len() >= 3 && batch_refused(work).is_none()
    }

    /// Whether `work` runs overlapped under this scheduler.
    pub fn overlaps(work: &mut Work<'_, '_>) -> bool {
        work.obs.layer_stats.is_none()
            && !work.opts.all_frame_streams()
            && match &mut work.halves {
                Halves::Split(split) => split.decoder.sendable().is_some(),
                Halves::Joined(_) => false,
            }
    }
}

impl Scheduler for Auto {
    fn name(&self) -> &'static str {
        "auto"
    }

    fn resolve(&self, work: &mut Work<'_, '_>) -> &'static str {
        if Self::batches(work) {
            "batched"
        } else if Self::overlaps(work) {
            "overlapped"
        } else {
            "sequential"
        }
    }

    /// Runs the scheduler [`resolve`](Scheduler::resolve) names, so the name a record carries and the scheduler that
    /// runs come from one decision (#899).
    fn run<'o>(&mut self, work: &mut Work<'_, 'o>, keep: &mut Keep<'_, 'o>) -> Result<(), RenderError> {
        match self.resolve(work) {
            "batched" => batched(work, keep),
            "overlapped" => overlapped(work, keep, false),
            _ => in_order(work, keep),
        }
    }
}

/// Every chunk in plan order, each kept before the next is drawn.
fn in_order<'o>(work: &mut Work<'_, 'o>, keep: &mut Keep<'_, 'o>) -> Result<(), RenderError> {
    for i in 0..work.len() {
        let kept = work.render_chunk(i)?;
        keep(work.observers(), i, kept)?;
    }
    Ok(())
}

/// The planted `render.scheduler` variant (`plant` builds only, [`crate::variants::planted::SHIFTED_DRAWS`]): today's
/// order, with every draw taken from the seed of the draw after it ([`draw_shift`]).
#[cfg(feature = "plant")]
struct ShiftedDraws;

#[cfg(feature = "plant")]
impl Scheduler for ShiftedDraws {
    fn name(&self) -> &'static str {
        crate::variants::planted::SHIFTED_DRAWS.name
    }

    fn run<'o>(&mut self, work: &mut Work<'_, 'o>, keep: &mut Keep<'_, 'o>) -> Result<(), RenderError> {
        in_order(work, keep)
    }
}

/// `overlapped` (#595): chunk k's draw is decoded on a worker thread while the calling thread generates chunk k+1's
/// first draw. Everything else stays on the calling thread, in the order [`Sequential`] runs it: each chunk's draws
/// are judged in order, a rejected draw is redrawn before the chunk is kept, the observers, hooks and trace see every
/// draw, and `keep` gets the chunks in plan order. Every draw's seed comes from the plan, so the tokens and samples are
/// [`Sequential`]'s; only which thread decodes, and when, changes.
///
/// Its contracts (`docs/render-pipeline.md`): chunk k's piece is handed out before chunk k+2 generates, and a failing
/// sink stops the render there; chunk k+1's first draw, already generated, is discarded unheard. A first chunk that
/// streams by frame is drawn as [`Sequential`] draws it, and the overlap starts at chunk 1. It needs an engine whose
/// generator and decoder are separate halves with a decoder that may run on another thread
/// ([`ChunkDecoder::sendable`]), and refuses layer statistics, which close each draw in the order it is generated.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Overlapped {
    /// The planted fault ([`crate::variants::planted::OVERLAP_NEXT_PCM`]): judge and keep chunk k on chunk k+1's first
    /// draw's samples.
    next_pcm: bool,
}

impl Scheduler for Overlapped {
    fn name(&self) -> &'static str {
        #[cfg(feature = "plant")]
        if self.next_pcm {
            return crate::variants::planted::OVERLAP_NEXT_PCM.name;
        }
        "overlapped"
    }

    fn run<'o>(&mut self, work: &mut Work<'_, 'o>, keep: &mut Keep<'_, 'o>) -> Result<(), RenderError> {
        overlapped(work, keep, self.next_pcm)
    }
}

fn overlap_refusal(why: &str) -> RenderError {
    RenderError::Refused(crate::options::Refusal::new(
        "render.scheduler",
        format!("overlapped {why}; render with sequential"),
    ))
}

/// [`Overlapped`]'s loop.
fn overlapped<'o>(work: &mut Work<'_, 'o>, keep: &mut Keep<'_, 'o>, next_pcm: bool) -> Result<(), RenderError> {
    if work.obs.layer_stats.is_some() {
        return Err(overlap_refusal(
            "cannot collect layer statistics, which close each draw in the order it is generated",
        ));
    }
    if !work.is_split() {
        return Err(overlap_refusal(
            "needs an engine whose generator and decoder run apart, and this one does not split",
        ));
    }
    // Checked before any draw, a frame-streamed first chunk included, so a refusal keeps nothing.
    if let Halves::Split(split) = &mut work.halves {
        if split.decoder.sendable().is_none() {
            return Err(overlap_refusal(
                "needs a decoder that may run on another thread, and this engine's may not",
            ));
        }
    }
    let n = work.len();
    let mut first = 0;
    if work.opts.frame_streams() {
        // Heard as it is generated, the first chunk has nothing to overlap with: draw it as sequential does.
        let kept = work.render_chunk(0)?;
        keep(work.observers(), 0, kept)?;
        first = 1;
    }
    if first >= n {
        return Ok(());
    }
    let Work {
        halves,
        profile,
        chunks,
        seeds,
        judge,
        opts,
        obs,
        stop_on_abort,
        ..
    } = work;
    let (profile, seeds, opts, stop_on_abort) = (&*profile, *seeds, *opts, *stop_on_abort);
    let Halves::Split(split) = halves else {
        unreachable!("checked above")
    };
    let generator = &mut *split.generator;
    let Some(decoder) = split.decoder.sendable() else {
        return Err(overlap_refusal(
            "needs a decoder that may run on another thread, and this engine's may not",
        ));
    };
    let redraws = opts.redraw;
    std::thread::scope(|scope| -> Result<(), RenderError> {
        // One draw's codes in flight at a time; each comes back with its samples and the decode's wall time.
        let (jobs, inbox) = std::sync::mpsc::channel::<Codes>();
        let (done, results) = std::sync::mpsc::channel::<(Codes, Result<Pcm, EngineError>, std::time::Duration)>();
        scope.spawn(move || {
            for codes in inbox {
                let start = std::time::Instant::now();
                let pcm = decoder.decode(&codes);
                if done.send((codes, pcm, start.elapsed())).is_err() {
                    break;
                }
            }
        });
        let lost = || RenderError::Engine(EngineError("the overlapped decoder thread stopped".into()));
        // Send a draw's codes to the worker, and take them back with its samples.
        let send = |draw: &mut GeneratedDraw| -> Result<(), RenderError> {
            let codes = std::mem::replace(
                &mut draw.generated.codes,
                Codes {
                    codebooks: 0,
                    frames: Vec::new(),
                },
            );
            jobs.send(codes).map_err(|_| lost())
        };
        let receive = |draw: &mut GeneratedDraw| -> Result<(Pcm, std::time::Duration), RenderError> {
            let (codes, pcm, elapsed) = results.recv().map_err(|_| lost())?;
            draw.generated.codes = codes;
            Ok((pcm?, elapsed))
        };
        let mut gen = |i: usize, k: u32, acc: &mut ChunkDraws, obs: &mut Observers<'o>| {
            generate_draw(
                &mut *generator,
                None,
                &chunks[i].text,
                i,
                k,
                seeds,
                opts,
                obs,
                stop_on_abort,
                acc,
            )
            .map(|(draw, _)| draw)
        };
        let mut acc = ChunkDraws::new(opts);
        let mut pending = Some(gen(first, 0, &mut acc, obs)?);
        let mut ahead: Option<(GeneratedDraw, ChunkDraws)> = None;
        for i in first..n {
            let text = &chunks[i].text;
            loop {
                let mut draw = pending.take().expect("a generated draw for every chunk");
                send(&mut draw)?;
                // While the worker decodes chunk i, generate chunk i+1's first draw, once.
                if ahead.is_none() && i + 1 < n {
                    let mut next_acc = ChunkDraws::new(opts);
                    let next = gen(i + 1, 0, &mut next_acc, obs)?;
                    ahead = Some((next, next_acc));
                }
                let (mut pcm, elapsed) = receive(&mut draw)?;
                draw.decoded(elapsed, obs, &mut acc)?;
                if next_pcm {
                    if let Some((next, _)) = ahead.as_mut() {
                        send(next)?;
                        pcm = receive(next)?.0;
                    }
                }
                let k = draw.draw;
                if judge_draw(draw, pcm, &mut acc, profile, text, &mut **judge, redraws, obs)? {
                    break;
                }
                pending = Some(gen(i, k + 1, &mut acc, obs)?);
            }
            let kept = finish_chunk(
                std::mem::replace(&mut acc, ChunkDraws::new(opts)),
                i,
                profile,
                opts,
                obs,
                false,
            )?;
            keep(obs, i, kept)?;
            if let Some((next, next_acc)) = ahead.take() {
                pending = Some(next);
                acc = next_acc;
            }
        }
        Ok(())
    })
}

/// `render.scheduler` `batched` (#814): the plan's first chunk drawn alone, so first audio waits for one chunk, then
/// the rest in batches of up to the engine's [`ChunkGenerator::batch_rows`] through
/// [`ChunkGenerator::generate_batch`] (#353), with every chunk decoded on a worker thread as soon as it is drawn.
///
/// Chunks are judged and kept in chunk order, on the calling thread, as their decodes come back: during the next
/// batch's generation (between its steps) as well as after it, so a kept chunk is heard while the next batch draws.
/// A chunk the judge rejects is redrawn alone, with its next draw's seed, as [`Sequential`] redraws it; the chunks
/// after it wait for it. A lone chunk at the end of the plan is drawn alone, never padded into a batch.
///
/// A batched draw has the distribution of a one-row draw at the same seed, not its exact tokens: a row of a batched
/// matrix product is summed in another order. So `auto` picks it only for an engine whose device profile asks for it
/// ([`Auto::batches`], #885), on devices where its codes were measured equal to the one-row draw's.
///
/// It refuses, before anything is drawn: an engine that does not batch or does not split, a decoder that may not run
/// on another thread, a trace, hooks, steering or layer statistics (a batch emits no per-chunk events yet, #813), and
/// every chunk streamed by frame. A first chunk streamed by frame is drawn as [`Sequential`] draws it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Batched;

impl Scheduler for Batched {
    fn name(&self) -> &'static str {
        "batched"
    }

    fn run<'o>(&mut self, work: &mut Work<'_, 'o>, keep: &mut Keep<'_, 'o>) -> Result<(), RenderError> {
        batched(work, keep)
    }
}

fn batch_refusal(why: &str) -> RenderError {
    RenderError::Refused(crate::options::Refusal::new(
        "render.scheduler",
        format!("batched {why}; render with overlapped or sequential"),
    ))
}

/// Why `work` cannot run [`Batched`], or `None` when it can.
fn batch_refused(work: &mut Work<'_, '_>) -> Option<RenderError> {
    if work.obs.layer_stats.is_some() {
        return Some(batch_refusal("cannot collect layer statistics"));
    }
    if work.obs.events.level() > 0 {
        return Some(batch_refusal(
            "cannot trace yet: a batch emits no per-chunk events (#813)",
        ));
    }
    if !work.obs.hooks.is_empty() {
        return Some(batch_refusal("cannot run hooks on a batched pass"));
    }
    if work.opts.steer.is_some() {
        return Some(batch_refusal("cannot steer a batched pass"));
    }
    if work.opts.all_frame_streams() {
        return Some(batch_refusal("cannot stream every chunk by frame"));
    }
    let Halves::Split(split) = &mut work.halves else {
        return Some(batch_refusal(
            "needs an engine whose generator and decoder run apart, and this one does not split",
        ));
    };
    if split.generator.batch_rows() < 2 {
        return Some(batch_refusal(&format!(
            "needs an engine that draws several chunks in one pass, and the {} engine draws one",
            split.generator.family()
        )));
    }
    if split.decoder.sendable().is_none() {
        return Some(batch_refusal(
            "needs a decoder that may run on another thread, and this engine's may not",
        ));
    }
    None
}

/// What [`settle`] stopped at.
enum Settled {
    /// Every waiting chunk is kept.
    Empty,
    /// The front chunk's decode is not back yet.
    Pending,
    /// The front chunk was rejected and has draws left: redraw it with draw `.1`, then keep settling.
    Redraw(usize, u32, Box<ChunkDraws>),
}

/// A chunk drawn and sent to the decoder, waiting to be judged and kept.
struct Waiting {
    index: usize,
    draw: GeneratedDraw,
    acc: ChunkDraws,
    // Early batch rows are emitted before batch generation's totals exist.
    // Their decode and judge times are carried to the last row of that batch.
    defer_timing: bool,
    batch_last: bool,
}

/// One draw's decode as the worker hands it back: its codes, its samples and the decode's wall time.
type DecodeResult = (Codes, Result<Pcm, EngineError>, std::time::Duration);

/// A decode tagged with the (chunk, draw) it belongs to.
type TaggedDecode = ((u32, u32), Codes, Result<Pcm, EngineError>, std::time::Duration);

/// Decodes back from the worker, by (chunk, draw), until the chunk they belong to is judged.
type Decoded = std::collections::HashMap<(u32, u32), DecodeResult>;

/// The decode of draw `draw` of `chunk`: from `got` if it is already back, else from `results`, waiting for it when
/// `block`. `None` when not back and not blocking.
fn decode_of(
    chunk: u32,
    draw: u32,
    got: &mut Decoded,
    results: &std::sync::mpsc::Receiver<TaggedDecode>,
    block: bool,
) -> Result<Option<DecodeResult>, RenderError> {
    loop {
        if let Some(r) = got.remove(&(chunk, draw)) {
            return Ok(Some(r));
        }
        let next = if block {
            results.recv().map_err(|_| batch_lost())?
        } else {
            match results.try_recv() {
                Ok(r) => r,
                Err(std::sync::mpsc::TryRecvError::Empty) => return Ok(None),
                Err(std::sync::mpsc::TryRecvError::Disconnected) => return Err(batch_lost()),
            }
        };
        let (key, codes, pcm, elapsed) = next;
        got.insert(key, (codes, pcm, elapsed));
    }
}

fn batch_lost() -> RenderError {
    RenderError::Engine(EngineError("the batched decoder thread stopped".into()))
}

/// Judge and keep the waiting chunks in order while their decodes are back (waiting for each when `block`), until one
/// is rejected with draws left or one is not back.
#[allow(clippy::too_many_arguments)]
fn settle<'o>(
    waiting: &mut std::collections::VecDeque<Waiting>,
    got: &mut Decoded,
    results: &std::sync::mpsc::Receiver<TaggedDecode>,
    deferred: &mut StageTimings,
    block: bool,
    chunks: &[PlannedChunk],
    profile: &Profile,
    opts: &RenderOptions,
    judge: &mut dyn Judge,
    obs: &mut Observers<'o>,
    keep: &mut Keep<'_, 'o>,
) -> Result<Settled, RenderError> {
    loop {
        let Some(front) = waiting.front() else {
            return Ok(Settled::Empty);
        };
        let Some((codes, pcm, elapsed)) = decode_of(front.draw.chunk, front.draw.draw, got, results, block)? else {
            return Ok(Settled::Pending);
        };
        let Waiting {
            index,
            mut draw,
            mut acc,
            defer_timing,
            batch_last,
        } = waiting.pop_front().expect("the front was there");
        if batch_last {
            if let Some(t) = acc.timings.as_mut() {
                t.decode_ns += deferred.decode_ns;
                t.judge_ns += deferred.judge_ns;
            }
            *deferred = StageTimings::default();
        }
        draw.generated.codes = codes;
        draw.decoded(elapsed, obs, &mut acc)?;
        let k = draw.draw;
        if judge_draw(
            draw,
            pcm?,
            &mut acc,
            profile,
            &chunks[index].text,
            judge,
            opts.redraw,
            obs,
        )? {
            let mut kept = finish_chunk(acc, index, profile, opts, obs, false)?;
            if defer_timing {
                if let Some(t) = kept.timings.take() {
                    deferred.decode_ns += t.decode_ns;
                    deferred.judge_ns += t.judge_ns;
                }
            }
            keep(obs, index, kept)?;
        } else {
            return Ok(Settled::Redraw(index, k + 1, Box::new(acc)));
        }
    }
}

/// [`Batched`]'s loop.
fn batched<'o>(work: &mut Work<'_, 'o>, keep: &mut Keep<'_, 'o>) -> Result<(), RenderError> {
    if let Some(refusal) = batch_refused(work) {
        return Err(refusal);
    }
    let n = work.len();
    let mut first = 0;
    if work.opts.frame_streams() {
        // Heard as it is generated, the first chunk has nothing to batch with: draw it as sequential does.
        let kept = work.render_chunk(0)?;
        keep(work.observers(), 0, kept)?;
        first = 1;
    }
    if first >= n {
        return Ok(());
    }
    let Work {
        halves,
        profile,
        chunks,
        seeds,
        judge,
        opts,
        obs,
        stop_on_abort,
        batches,
        ..
    } = work;
    let (profile, chunks, seeds, opts, stop_on_abort) = (&*profile, *chunks, *seeds, *opts, *stop_on_abort);
    let Halves::Split(split) = halves else {
        unreachable!("checked by batch_refused")
    };
    let generator = &mut *split.generator;
    let rows = generator.batch_rows();
    let refills = generator.batch_refills();
    let Some(decoder) = split.decoder.sendable() else {
        unreachable!("checked by batch_refused")
    };
    let judge = &mut **judge;
    let cancel = obs.cancel;
    std::thread::scope(|scope| -> Result<(), RenderError> {
        // Every drawn chunk's codes go to the worker at once, tagged with (chunk, draw); each comes back with its
        // samples and the decode's wall time, in the order sent.
        let (jobs, inbox) = std::sync::mpsc::channel::<((u32, u32), Codes)>();
        let (done, results) = std::sync::mpsc::channel::<TaggedDecode>();
        scope.spawn(move || {
            for (key, codes) in inbox {
                let start = std::time::Instant::now();
                let pcm = decoder.decode(&codes);
                if done.send((key, codes, pcm, start.elapsed())).is_err() {
                    break;
                }
            }
        });
        let send = |draw: &mut GeneratedDraw| -> Result<(), RenderError> {
            let codes = std::mem::replace(
                &mut draw.generated.codes,
                Codes {
                    codebooks: 0,
                    frames: Vec::new(),
                },
            );
            jobs.send(((draw.chunk, draw.draw), codes)).map_err(|_| batch_lost())
        };
        let mut waiting: std::collections::VecDeque<Waiting> = std::collections::VecDeque::new();
        let mut got: Decoded = Decoded::new();
        let mut deferred = StageTimings::default();
        // A chunk drawn alone: its first draw, or a redraw `k` with the draws recorded so far.
        let alone = |generator: &mut dyn ChunkGenerator,
                     i: usize,
                     k: u32,
                     mut acc: ChunkDraws,
                     obs: &mut Observers<'o>|
         -> Result<Waiting, RenderError> {
            let (mut draw, _) = generate_draw(
                generator,
                None,
                &chunks[i].text,
                i,
                k,
                seeds,
                opts,
                obs,
                stop_on_abort,
                &mut acc,
            )?;
            send(&mut draw)?;
            Ok(Waiting {
                index: i,
                draw,
                acc,
                defer_timing: false,
                batch_last: false,
            })
        };
        let first_draw = alone(&mut *generator, first, 0, ChunkDraws::new(opts), obs)?;
        waiting.push_back(first_draw);
        let mut next = first + 1;
        loop {
            // Draw the next batch while the waiting chunks decode, settling them between its steps.
            let mut stalled: Option<(usize, u32, ChunkDraws)> = None;
            if next < n {
                // An engine that refills a stopped chunk's row takes every chunk left at once (#811).
                let take = if refills { n - next } else { rows.min(n - next) };
                if take == 1 {
                    let w = alone(&mut *generator, next, 0, ChunkDraws::new(opts), obs)?;
                    waiting.push_back(w);
                } else {
                    // The callback reports rows as they stop. Decode them immediately,
                    // then enqueue contiguous finished rows in plan order between steps.
                    // The last row stays until return so batch timing can be attributed
                    // once even if every earlier row has already been delivered.
                    let mut sent_early = vec![false; take];
                    let completed = std::cell::RefCell::new(
                        (0..take)
                            .map(|_| None)
                            .collect::<Vec<Option<crate::engine::Generated>>>(),
                    );
                    let mut enqueued = 0usize;
                    let drawn = {
                        let mut on_row_end = |r: usize, generated: &Generated| {
                            if r < take
                                && !sent_early[r]
                                && jobs.send((((next + r) as u32, 0), generated.codes.clone())).is_ok()
                            {
                                sent_early[r] = true;
                                if r + 1 < take {
                                    completed.borrow_mut()[r] = Some(generated.clone());
                                }
                            }
                        };
                        let mut failed: Option<RenderError> = None;
                        let mut on_step = |_: usize, _: &[u16]| {
                            if failed.is_some() || stalled.is_some() {
                                return;
                            }
                            while enqueued + 1 < take {
                                let Some(mut generated) = completed.borrow_mut()[enqueued].take() else {
                                    break;
                                };
                                let index = next + enqueued;
                                generated.codes = Codes {
                                    codebooks: 0,
                                    frames: Vec::new(),
                                };
                                waiting.push_back(Waiting {
                                    index,
                                    draw: GeneratedDraw {
                                        chunk: index as u32,
                                        draw: 0,
                                        seed: seeds.seed(index, &chunks[index].text, draw_shift(opts)),
                                        t0: None,
                                        generated,
                                    },
                                    acc: ChunkDraws::new(opts),
                                    defer_timing: true,
                                    batch_last: false,
                                });
                                enqueued += 1;
                            }
                            match settle(
                                &mut waiting,
                                &mut got,
                                &results,
                                &mut deferred,
                                false,
                                chunks,
                                profile,
                                opts,
                                &mut *judge,
                                obs,
                                &mut *keep,
                            ) {
                                Ok(Settled::Redraw(i, k, acc)) => stalled = Some((i, k, *acc)),
                                Ok(_) => {}
                                Err(e) => failed = Some(e),
                            }
                        };
                        let drawn = batch_draws(
                            &mut *generator,
                            next..next + take,
                            chunks,
                            seeds,
                            opts,
                            cancel,
                            &mut on_step,
                            &mut on_row_end,
                        );
                        if let Some(e) = failed {
                            return Err(e);
                        }
                        drawn?
                    };
                    if stop_on_abort && drawn.iter().any(|(d, _)| d.generated.stop == Stop::Abort) {
                        return Err(EngineError("aborted draw cannot provide complete stream evidence".into()).into());
                    }
                    // The batch's generation and component totals are known only now.
                    // Attribute them to its last row; earlier emitted rows defer their
                    // decoder and judge totals until that row is kept.
                    let mut batch_times = StageTimings::default();
                    for (_, acc) in &drawn {
                        if let Some(t) = acc.timings {
                            batch_times.generate_ns += t.generate_ns;
                            crate::components::ComponentTimings::accumulate(&mut batch_times.components, t.components);
                        }
                    }
                    for (r, (mut draw, mut acc)) in drawn.into_iter().enumerate() {
                        if r < enqueued {
                            continue;
                        }
                        if let Some(t) = acc.timings.as_mut() {
                            t.generate_ns = 0;
                            t.components = None;
                            if r + 1 == take {
                                t.generate_ns = batch_times.generate_ns;
                                t.components = batch_times.components;
                            }
                        }
                        if sent_early[r] {
                            draw.generated.codes = Codes {
                                codebooks: 0,
                                frames: Vec::new(),
                            };
                        } else {
                            send(&mut draw)?;
                        }
                        waiting.push_back(Waiting {
                            index: next + r,
                            draw,
                            acc,
                            defer_timing: r + 1 < take,
                            batch_last: r + 1 == take,
                        });
                    }
                    batches.push((next..next + take).collect());
                }
                next += take;
            }
            if cancel.is_some_and(|signal| signal.is_cancelled()) {
                return Err(RenderError::Stopped);
            }
            // A chunk rejected between steps is redrawn now, ahead of everything waiting behind it.
            if let Some((i, k, acc)) = stalled.take() {
                let w = alone(&mut *generator, i, k, acc, obs)?;
                waiting.push_front(w);
            }
            // With the plan drawn, wait for every decode; otherwise keep what is back and draw the next batch.
            let block = next >= n;
            while let Settled::Redraw(i, k, acc) = settle(
                &mut waiting,
                &mut got,
                &results,
                &mut deferred,
                block,
                chunks,
                profile,
                opts,
                &mut *judge,
                obs,
                &mut *keep,
            )? {
                let w = alone(&mut *generator, i, k, *acc, obs)?;
                waiting.push_front(w);
            }
            if next >= n && waiting.is_empty() {
                return Ok(());
            }
        }
    })
}

/// The first draws of the chunks `range`, drawn in one batched pass ([`ChunkGenerator::generate_batch`]) with
/// `on_step` called after each of its steps and `on_row_end` as each row stops. The pass's wall time is shared evenly
/// between the chunks' `generate` stages and its component times go to the first chunk's, the others' zero, so the
/// totals are the pass's.
#[allow(clippy::too_many_arguments)]
fn batch_draws(
    generator: &mut dyn ChunkGenerator,
    range: std::ops::Range<usize>,
    chunks: &[PlannedChunk],
    seeds: &dyn SeedSource,
    opts: &RenderOptions,
    cancel: Option<&crate::cancel::CancelSignal>,
    on_step: &mut dyn FnMut(usize, &[u16]),
    on_row_end: &mut dyn FnMut(usize, &Generated),
) -> Result<Vec<(GeneratedDraw, ChunkDraws)>, RenderError> {
    let reqs: Vec<ChunkRequest<'_>> = range
        .clone()
        .map(|i| ChunkRequest {
            text: &chunks[i].text,
            seed: seeds.seed(i, &chunks[i].text, draw_shift(opts)),
            chunk: i as u32,
            draw: 0,
            instruction: opts.instruction.as_deref(),
            steer: None,
        })
        .collect();
    generator.take_component_times();
    let start = std::time::Instant::now();
    let generated = match generator.generate_batch(&reqs, cancel, on_step, on_row_end)? {
        crate::cancel::CancelOutcome::Completed(g) => g,
        crate::cancel::CancelOutcome::Stopped => return Err(RenderError::Stopped),
        crate::cancel::CancelOutcome::Unsupported => return Err(RenderError::CancelUnsupported),
    };
    let elapsed = start.elapsed();
    if generated.len() != reqs.len() {
        return Err(EngineError(format!(
            "a batch of {} chunks returned {} results",
            reqs.len(),
            generated.len()
        ))
        .into());
    }
    let components = generator.take_component_times();
    let share = elapsed.as_nanos() / reqs.len() as u128;
    let mut out = Vec::with_capacity(reqs.len());
    for (j, (req, generated)) in reqs.iter().zip(generated).enumerate() {
        let mut acc = ChunkDraws::new(opts);
        if let Some(t) = acc.timings.as_mut() {
            t.generate_ns += share;
            let share = if j == 0 {
                components
            } else {
                components.map(|c| c.zeroed())
            };
            crate::components::ComponentTimings::accumulate(&mut t.components, share);
        }
        out.push((
            GeneratedDraw {
                chunk: req.chunk,
                draw: 0,
                seed: req.seed,
                t0: None,
                generated,
            },
            acc,
        ));
    }
    Ok(out)
}

/// The scheduler a `render.scheduler` value names, published or planted; `None` for a name that is none.
pub fn scheduler_named(name: &str) -> Option<Box<dyn Scheduler>> {
    match name {
        "auto" => Some(Box::new(Auto)),
        "sequential" => Some(Box::new(Sequential)),
        "overlapped" => Some(Box::new(Overlapped::default())),
        "batched" => Some(Box::new(Batched)),
        #[cfg(feature = "plant")]
        n if n == crate::variants::planted::OVERLAP_NEXT_PCM.name => Some(Box::new(Overlapped { next_pcm: true })),
        #[cfg(feature = "plant")]
        n if n == crate::variants::planted::SHIFTED_DRAWS.name => Some(Box::new(ShiftedDraws)),
        _ => None,
    }
}

/// How many draws later than the plan names each draw's seed is taken from: 1 under the planted
/// [`crate::variants::planted::SHIFTED_DRAWS`] (`plant` builds only), 0 for every published scheduler.
fn draw_shift(opts: &RenderOptions) -> u32 {
    #[cfg(feature = "plant")]
    {
        u32::from(opts.scheduler == crate::variants::planted::SHIFTED_DRAWS.name)
    }
    #[cfg(not(feature = "plant"))]
    {
        let _ = opts;
        0
    }
}

/// What a [`Scheduler`] renders: the plan, the engine's halves and everything a chunk's draws read. Built by
/// [`render_plan_with`].
pub struct Work<'w, 'o> {
    halves: Halves<'w>,
    profile: Profile,
    chunks: &'w [PlannedChunk],
    seeds: &'w dyn SeedSource,
    judge: &'w mut dyn Judge,
    opts: &'w RenderOptions,
    obs: &'w mut Observers<'o>,
    stop_on_abort: bool,
    /// Where the first chunk's samples go as they are decoded, when it streams by frame.
    frame_out: Option<&'w mut FrameOut<'w>>,
    frame_next: &'w std::cell::Cell<usize>,
    frame_active: &'w std::cell::Cell<bool>,
    /// The chunks each batched pass drew together, for [`Read::batches`].
    batches: Vec<Vec<usize>>,
}

/// Where a frame-streamed draw's samples go as they are decoded, with their rate ([`RenderOptions::frame_streams`]).
pub type FrameOut<'a> = dyn FnMut(&[f32], u32) -> Result<(), RenderError> + 'a;

impl<'o> Work<'_, 'o> {
    /// The number of chunks in the plan.
    pub fn len(&self) -> usize {
        self.chunks.len()
    }

    /// Whether the plan has no chunks ([`render_plan_with`] refuses an empty plan before a scheduler runs).
    pub fn is_empty(&self) -> bool {
        self.chunks.is_empty()
    }

    /// Whether the engine's halves are separate borrows ([`Halves::is_split`]), so a scheduler can run them apart.
    pub fn is_split(&self) -> bool {
        self.halves.is_split()
    }

    /// Chunk `i`'s draws, generated, decoded and judged in order, as [`render_chunk`] renders them.
    pub fn render_chunk(&mut self, i: usize) -> Result<KeptChunk, RenderError> {
        if self.opts.all_frame_streams() && (i != self.frame_next.get() || self.frame_active.get()) {
            return Err(RenderError::Engine(EngineError(
                "frame_all requires ordered sequential chunks".into(),
            )));
        }
        if self.opts.all_frame_streams() {
            self.frame_active.set(true);
        }
        let frame_out = if i == 0 || self.opts.all_frame_streams() {
            self.frame_out.as_deref_mut()
        } else {
            None
        };
        draw_chunk(
            &mut self.halves,
            &self.profile,
            &self.chunks[i].text,
            i,
            self.seeds,
            &mut *self.judge,
            self.opts,
            &mut *self.obs,
            self.stop_on_abort,
            frame_out,
        )
    }

    /// The render's observers, for `keep`.
    pub fn observers(&mut self) -> &mut Observers<'o> {
        &mut *self.obs
    }
}

/// Render one story: [`render_plan`] at the story's seeds ([`StorySeeds`]) with the render spec's judge, no observers
/// and the whole read. Each chunk is judged, redrawn up to `opts.redraw` times while the judge rejects it (the last
/// draw is kept either way), trimmed to `opts.edge_s`, joined with the pause table, and levelled once for the whole
/// read. Plan the chunks with the engine's profile ([`plan_story`]).
pub fn render_story(
    engine: &mut dyn Engine,
    story_id: &str,
    chunks: &[PlannedChunk],
    opts: &RenderOptions,
) -> Result<Read, RenderError> {
    render_story_traced(engine, story_id, chunks, opts, &mut NullEvents)
}

/// [`render_story`], emitting the trace's chunk, trim, join and end events into `events`, and the engine's step
/// events through [`Engine::generate_traced`]. Emit the header first ([`crate::trace::emit_header`]). At level 0
/// nothing is emitted or computed for the trace, and at any level the read is the same.
pub fn render_story_traced(
    engine: &mut dyn Engine,
    story_id: &str,
    chunks: &[PlannedChunk],
    opts: &RenderOptions,
    events: &mut dyn Events,
) -> Result<Read, RenderError> {
    render_story_hooked(engine, story_id, chunks, opts, events, &mut Hooks::new())
}

/// [`render_story_traced`], handing every generated frame to `hooks` as well (see [`crate::hooks`]). The read is
/// the same with or without hooks. The caller calls [`Hooks::finish`] and reads [`Hooks::failures`] when the run is
/// done.
pub fn render_story_hooked(
    engine: &mut dyn Engine,
    story_id: &str,
    chunks: &[PlannedChunk],
    opts: &RenderOptions,
    events: &mut dyn Events,
    hooks: &mut Hooks,
) -> Result<Read, RenderError> {
    let seeds = StorySeeds {
        story_id,
        salt: &opts.seed_salt,
    };
    let obs = &mut Observers::new(events, hooks);
    render_plan(engine, chunks, &seeds, &mut DurationJudge, opts, obs, Output::Whole)
}

/// One piece of a streamed read: a kept chunk, trimmed, followed by the gap after it (none after the last).
///
/// The pieces arrive in order, each as soon as its chunk is kept. Under [`StreamMode::Raw`] they are the read
/// **before the level step**: the level's gain is computed over the whole read, so it is known only at the end, as
/// [`Read::gain`]. Concatenated, raw pieces are the batch read's samples before levelling, exactly; [`level`] with
/// the profile over that concatenation gives [`Read::samples`]. Under [`StreamMode::Levelled`] they are the same
/// pieces levelled by [`StreamLevel`], each released once the hold allows.
#[derive(Debug, Clone, Copy)]
pub struct StreamPiece<'a> {
    pub chunk: usize,
    /// The piece's first sample in the read.
    pub start: usize,
    pub samples: &'a [f32],
    /// The read's rate: the first chunk's. Later chunks are not resampled or checked.
    pub sample_rate: u32,
}

/// Kept identity for an exact delivered piece. Samples include the gap after
/// speech; speech occupies [start, speech_end). Borrowed data lives only during
/// the callback. Evidence is complete only when the render succeeds.
#[derive(Debug, Clone, Copy)]
pub struct StreamEvidencePiece<'a> {
    pub chunk: usize,
    pub text: &'a str,
    pub seed: u64,
    pub draw: u32,
    pub stop: Stop,
    pub start: usize,
    pub speech_end: usize,
    pub samples: &'a [f32],
    pub sample_rate: u32,
}

/// [`render_story_traced`], handing each raw [`StreamPiece`] to `sink` as soon as its chunk is kept, before the next
/// chunk is generated. The read it returns is the batch read: identical with any sink that accepts every piece.
/// A sink that returns an error stops the render before the next chunk is generated, as
/// [`RenderError::Sink`]: a stream nobody can receive is not worth the rest of the generation.
pub fn render_story_streamed(
    engine: &mut dyn Engine,
    story_id: &str,
    chunks: &[PlannedChunk],
    opts: &RenderOptions,
    events: &mut dyn Events,
    sink: &mut dyn FnMut(StreamPiece<'_>) -> Result<(), String>,
) -> Result<Read, RenderError> {
    let seeds = StorySeeds {
        story_id,
        salt: &opts.seed_salt,
    };
    let mut hooks = Hooks::new();
    let obs = &mut Observers::new(events, &mut hooks);
    let output = Output::Stream {
        sink,
        level: StreamMode::Raw,
    };
    render_plan(engine, chunks, &seeds, &mut DurationJudge, opts, obs, output)
}

/// Render one planned chunk: each draw at `seeds`' seed for (`index`, draw), generated, decoded and judged, redrawn up
/// to `opts.redraw` times while `judge` rejects it (the last draw is kept either way), then trimmed to `opts.edge_s`
/// (unless `opts.trim` is off).
///
/// This is the step every render is made of. [`render_plan`] calls it per chunk and joins; a caller with its own plan,
/// seeds, store and join (a book) calls it alone. `index` is the chunk's number in the caller's plan: the request's
/// [`chunk`](ChunkRequest::chunk) and the trace's. Emits each draw's `chunk_begin`, the engine's steps, the stage
/// timings and `chunk_end`, then the kept draw's `trim`, into `obs.events`, and hands each frame to `obs.hooks`.
pub fn render_chunk(
    engine: &mut dyn Engine,
    text: &str,
    index: usize,
    seeds: &dyn SeedSource,
    judge: &mut dyn Judge,
    opts: &RenderOptions,
    obs: &mut Observers<'_>,
) -> Result<KeptChunk, RenderError> {
    check_layer_hooks(engine, obs)?;
    // A chunk is drawn as its scheduler would draw it, so a scheduler the engine does not run is refused here too.
    let caps = engine.capabilities();
    caps.check_scheduler(&opts.scheduler).map_err(RenderError::Refused)?;
    caps.check_stream_unit(&opts.stream_unit)
        .map_err(RenderError::Refused)?;
    let profile = *engine.profile();
    let mut halves = Halves::of(engine);
    if opts.all_frame_streams() {
        return Err(RenderError::Refused(crate::options::Refusal::new(
            "render.stream_unit",
            "frame_all requires an ordered raw PCM stream",
        )));
    }
    // A first chunk that streams by frame is drawn as render_plan would draw it; here nothing takes the pieces.
    let mut nowhere = |_: &[f32], _: u32| Ok(());
    let frame_out: Option<&mut FrameOut<'_>> =
        (opts.frame_streams() && (index == 0 || opts.all_frame_streams())).then_some(&mut nowhere);
    draw_chunk(
        &mut halves,
        &profile,
        text,
        index,
        seeds,
        judge,
        opts,
        obs,
        false,
        frame_out,
    )
}

/// Talker layer hooks on an engine that cannot take them are refused before anything is drawn.
fn check_layer_hooks(engine: &dyn Engine, obs: &Observers<'_>) -> Result<(), RenderError> {
    if !obs.hooks.layers().is_empty() && !engine.supports_layer_hooks() {
        return Err(EngineError(format!(
            "the {} engine does not support talker layer hooks",
            engine.info().family
        ))
        .into());
    }
    Ok(())
}

// The draws of one chunk through the engine's halves: render_chunk's work, after its checks. Evidence streaming
// additionally refuses aborted draws.
#[allow(clippy::too_many_arguments)]
fn draw_chunk(
    halves: &mut Halves<'_>,
    profile: &Profile,
    text: &str,
    index: usize,
    seeds: &dyn SeedSource,
    judge: &mut dyn Judge,
    opts: &RenderOptions,
    obs: &mut Observers<'_>,
    stop_on_abort: bool,
    mut frame_out: Option<&mut FrameOut<'_>>,
) -> Result<KeptChunk, RenderError> {
    // A chunk streamed by frame is heard as it is generated, before the judge sees it: it is drawn once, kept
    // whatever the verdict, and not trimmed, since the trim reads the whole draw's loudest window (contract C6).
    let framed = frame_out.is_some();
    let redraws = if framed { 0 } else { opts.redraw };
    let mut acc = ChunkDraws::new(opts);
    for k in 0..=redraws {
        let (draw, framed_pcm) = match frame_out.as_deref_mut() {
            Some(out) => {
                let (generator, decoder) = halves.both().ok_or_else(|| {
                    EngineError("streaming by frame needs an engine whose generator and decoder run apart".into())
                })?;
                let (draw, pcm) = generate_draw(
                    generator,
                    Some((decoder, out)),
                    text,
                    index,
                    k,
                    seeds,
                    opts,
                    obs,
                    stop_on_abort,
                    &mut acc,
                )?;
                (draw, pcm)
            }
            None => generate_draw(
                halves.generator(),
                None,
                text,
                index,
                k,
                seeds,
                opts,
                obs,
                stop_on_abort,
                &mut acc,
            )?,
        };
        // Streamed by frame, the decode ran inside the generation and its time is in the generate stage.
        let pcm = match framed_pcm {
            Some(pcm) => pcm,
            None => {
                let start = std::time::Instant::now();
                let pcm = halves.decoder().decode(&draw.generated.codes)?;
                draw.decoded(start.elapsed(), obs, &mut acc)?;
                pcm
            }
        };
        if judge_draw(draw, pcm, &mut acc, profile, text, judge, redraws, obs)? {
            break;
        }
    }
    finish_chunk(acc, index, profile, opts, obs, framed)
}

/// What one chunk's draws have made so far, as [`draw_chunk`] and the overlapped scheduler accumulate them.
struct ChunkDraws {
    draws: Vec<DrawRecord>,
    readings: Vec<(u32, serde_json::Value)>,
    timings: Option<StageTimings>,
    /// The last judged draw's samples and codes: the kept one once the chunk is done.
    kept: Option<(Pcm, Codes)>,
}

impl ChunkDraws {
    fn new(opts: &RenderOptions) -> Self {
        Self {
            draws: Vec::new(),
            readings: Vec::new(),
            timings: opts.measure_timings.then(StageTimings::default),
            kept: None,
        }
    }
}

/// One draw generated and not yet judged: what its decode and its judgement need.
struct GeneratedDraw {
    chunk: u32,
    draw: u32,
    seed: u64,
    /// When the draw began, when tracing (its `chunk_end` reports the draw's wall time).
    t0: Option<std::time::Instant>,
    generated: crate::engine::Generated,
}

impl GeneratedDraw {
    /// Record the draw's decode, which took `elapsed` wherever it ran: its `decode` timing event and stage total, after
    /// the cancel check the decode is followed by.
    fn decoded(
        &self,
        elapsed: std::time::Duration,
        obs: &mut Observers<'_>,
        acc: &mut ChunkDraws,
    ) -> Result<(), RenderError> {
        if obs.cancel.is_some_and(|signal| signal.is_cancelled()) {
            return Err(RenderError::Stopped);
        }
        if obs.events.level() > 0 || acc.timings.is_some() {
            stage_record(
                elapsed,
                "decode",
                self.chunk,
                self.draw,
                &mut *obs.events,
                acc.timings.as_mut().map(|t| &mut t.decode_ns),
            );
        }
        Ok(())
    }
}

/// Generate draw `k` of chunk `index` on `generator`: its `chunk_begin`, the engine's steps, the `generate` stage and
/// its component times. With `framed`, the draw's frames are decoded as they are generated and handed to the frame
/// output, and the decoded draw is returned with it; otherwise the draw is returned undecoded.
#[allow(clippy::too_many_arguments)]
fn generate_draw(
    generator: &mut dyn ChunkGenerator,
    framed: Option<(&mut dyn ChunkDecoder, &mut FrameOut<'_>)>,
    text: &str,
    index: usize,
    k: u32,
    seeds: &dyn SeedSource,
    opts: &RenderOptions,
    obs: &mut Observers<'_>,
    stop_on_abort: bool,
    acc: &mut ChunkDraws,
) -> Result<(GeneratedDraw, Option<Pcm>), RenderError> {
    let cancel = obs.cancel;
    let events = &mut *obs.events;
    let tracing = events.level() > 0;
    let seed = seeds.seed(index, text, k + draw_shift(opts));
    let req = ChunkRequest {
        text,
        seed,
        chunk: index as u32,
        draw: k,
        instruction: opts.instruction.as_deref(),
        steer: opts.steer.as_ref(),
    };
    let t0 = tracing.then(std::time::Instant::now);
    if tracing {
        events.emit(Event::ChunkBegin {
            chunk: req.chunk,
            draw: k,
            text,
            seed: req.seed,
            n_text_tokens: None,
            instruction: req.instruction(),
        });
    }
    // Discard component times from anything the generator ran before this draw, so the draw reports its own.
    generator.take_component_times();
    let stage_start = (tracing || acc.timings.is_some()).then(std::time::Instant::now);
    let mut framed_pcm: Option<Pcm> = None;
    let generated = if let Some((decoder, out)) = framed {
        if let Some(signal) = cancel {
            if signal.is_cancelled() {
                return Err(RenderError::Stopped);
            }
            if tracing || !obs.hooks.is_empty() {
                return Err(RenderError::CancelUnsupported);
            }
        }
        let mut stream = decoder.frame_stream()?;
        let rate = stream.sample_rate();
        let mut samples: Vec<f32> = Vec::new();
        let mut failed: Option<RenderError> = None;
        let mut on_frame = |frame: &[u16]| {
            if failed.is_some() {
                return;
            }
            match stream.push(frame) {
                Ok(piece) if piece.is_empty() => {}
                Ok(piece) => {
                    samples.extend_from_slice(&piece);
                    if let Err(e) = out(&piece, rate) {
                        failed = Some(e);
                    }
                }
                Err(e) => failed = Some(e.into()),
            }
        };
        let outcome = generator.generate_framed(&req, events, obs.hooks, cancel, &mut on_frame)?;
        if let Some(e) = failed {
            return Err(e);
        }
        let generated = match outcome {
            crate::cancel::CancelOutcome::Completed(generated) => generated,
            crate::cancel::CancelOutcome::Stopped => return Err(RenderError::Stopped),
            crate::cancel::CancelOutcome::Unsupported => return Err(RenderError::CancelUnsupported),
        };
        let tail = stream.finish()?;
        if !tail.is_empty() {
            samples.extend_from_slice(&tail);
            out(&tail, rate)?;
        }
        framed_pcm = Some(Pcm {
            samples,
            sample_rate: rate,
        });
        generated
    } else if let Some(signal) = cancel {
        if signal.is_cancelled() {
            return Err(RenderError::Stopped);
        }
        if tracing || !obs.hooks.is_empty() {
            return Err(RenderError::CancelUnsupported);
        }
        match generator.generate_cancellable(&req, signal)? {
            crate::cancel::CancelOutcome::Completed(generated) => generated,
            crate::cancel::CancelOutcome::Stopped => return Err(RenderError::Stopped),
            crate::cancel::CancelOutcome::Unsupported => return Err(RenderError::CancelUnsupported),
        }
    } else {
        generator.generate_hooked(&req, events, obs.hooks)?
    };
    if cancel.is_some_and(|signal| signal.is_cancelled()) {
        return Err(RenderError::Stopped);
    }
    if stop_on_abort && generated.stop == Stop::Abort {
        return Err(EngineError("aborted draw cannot provide complete stream evidence".into()).into());
    }
    stage_end(
        stage_start,
        "generate",
        &req,
        events,
        acc.timings.as_mut().map(|t| &mut t.generate_ns),
    );
    let components = generator.take_component_times();
    if let Some(t) = acc.timings.as_mut() {
        crate::components::ComponentTimings::accumulate(&mut t.components, components);
    }
    if tracing {
        for (stage, ms, calls) in components.map(|c| c.trace_stages()).unwrap_or_default() {
            events.emit(Event::ComponentTiming {
                stage,
                chunk: req.chunk,
                draw: k,
                ms,
                calls,
            });
        }
    }
    Ok((
        GeneratedDraw {
            chunk: req.chunk,
            draw: k,
            seed,
            t0,
            generated,
        },
        framed_pcm,
    ))
}

/// Judge a decoded draw on the calling thread: the `judge` stage, its `chunk_end` and reading, its record and layer
/// statistics. The draw becomes the chunk's kept one so far. True when the chunk is done: the draw is clean, or it is
/// the last (`redraws`).
#[allow(clippy::too_many_arguments)]
fn judge_draw(
    draw: GeneratedDraw,
    pcm: Pcm,
    acc: &mut ChunkDraws,
    profile: &Profile,
    text: &str,
    judge: &mut dyn Judge,
    redraws: u32,
    obs: &mut Observers<'_>,
) -> Result<bool, RenderError> {
    let cancel = obs.cancel;
    let events = &mut *obs.events;
    let tracing = events.level() > 0;
    let GeneratedDraw {
        chunk,
        draw: k,
        seed,
        t0,
        generated,
    } = draw;
    let stage_start = (tracing || acc.timings.is_some()).then(std::time::Instant::now);
    let j = judge.judge(profile, &pcm.samples, pcm.sample_rate, text);
    if cancel.is_some_and(|signal| signal.is_cancelled()) {
        return Err(RenderError::Stopped);
    }
    let reading = judge.take_reading();
    if let Some(e) = judge.fault() {
        return Err(RenderError::Judge(e));
    }
    if let Some(start) = stage_start {
        stage_record(
            start.elapsed(),
            "judge",
            chunk,
            k,
            events,
            acc.timings.as_mut().map(|t| &mut t.judge_ns),
        );
    }
    let frames = generated.codes.n_frames();
    if let Some(t0) = t0 {
        events.emit(Event::ChunkEnd {
            chunk,
            draw: k,
            frames: frames as u32,
            stop: generated.stop,
            spc: Some(j.s_per_char),
            verdict: j.verdict.map(|v| v.as_str()),
            ms: t0.elapsed().as_millis() as u64,
        });
        if let Some(r) = &reading {
            events.emit(Event::Read {
                chunk,
                draw: k,
                reading: r,
            });
        }
    }
    if let Some(r) = reading {
        acc.readings.push((k, r));
    }
    acc.draws.push(DrawRecord {
        draw: k,
        seed,
        judgement: j,
        frames,
        stop: generated.stop,
    });
    let clean = j.verdict.is_none();
    if let Some(stats) = &obs.layer_stats {
        if !obs.hooks.failures().is_empty() {
            return Err(EngineError("layer hook failed".into()).into());
        }
        stats
            .end_draw(chunk, k, seed, generated.stop, clean || k == redraws)
            .map_err(|e| RenderError::Engine(EngineError(e)))?;
    }
    if cancel.is_some_and(|signal| signal.is_cancelled()) {
        return Err(RenderError::Stopped);
    }
    acc.kept = Some((pcm, generated.codes));
    Ok(clean || k == redraws)
}

/// The chunk's kept draw, handed to the codes observer and trimmed (unless streamed by frame or `opts.trim` is off).
fn finish_chunk(
    acc: ChunkDraws,
    index: usize,
    profile: &Profile,
    opts: &RenderOptions,
    obs: &mut Observers<'_>,
    framed: bool,
) -> Result<KeptChunk, RenderError> {
    let ChunkDraws {
        draws,
        readings,
        timings,
        kept,
    } = acc;
    let (pcm, codes) = kept.expect("at least one draw");
    if obs.cancel.is_some_and(|signal| signal.is_cancelled()) {
        return Err(RenderError::Stopped);
    }
    if let Some(observe) = obs.codes.as_mut() {
        observe(index, draws.last().expect("at least one draw"), &codes);
    }
    let decoded_samples = pcm.samples.len();
    let mut samples = pcm.samples;
    if opts.trim && !framed {
        let t = trim_edges_f32(profile, &samples, pcm.sample_rate, opts.edge_s);
        if obs.events.level() > 0 {
            obs.events.emit(Event::Trim {
                chunk: index as u32,
                lead_s: t.lead_cut_s,
                tail_s: t.tail_cut_s,
                start: t.start_sample,
                end: t.end_sample,
            });
        }
        samples.truncate(t.end_sample);
        samples.drain(..t.start_sample);
    }
    Ok(KeptChunk {
        samples,
        sample_rate: pcm.sample_rate,
        decoded_samples,
        draws,
        readings,
        timings,
    })
}

/// Close one timed stage: add its wall clock to `total` and, when tracing, emit its `timing` event.
fn stage_end(
    start: Option<std::time::Instant>,
    stage: &'static str,
    req: &ChunkRequest<'_>,
    events: &mut dyn Events,
    total: Option<&mut u128>,
) {
    let Some(start) = start else { return };
    stage_record(start.elapsed(), stage, req.chunk, req.draw, events, total);
}

/// A stage of draw `draw` of chunk `chunk` that took `elapsed`: added to `total` and, when tracing, its `timing` event.
fn stage_record(
    elapsed: std::time::Duration,
    stage: &'static str,
    chunk: u32,
    draw: u32,
    events: &mut dyn Events,
    total: Option<&mut u128>,
) {
    if let Some(t) = total {
        *t += elapsed.as_nanos();
    }
    if events.level() > 0 {
        events.emit(Event::Timing {
            stage,
            chunk: Some(chunk),
            draw: Some(draw),
            ms: elapsed.as_millis() as u64,
        });
    }
}

/// Render a plan: [`render_chunk`] for each chunk in order, joined with the pause table as each is kept, handed to
/// `output`, and levelled once for the whole read. The judge's bars, the pauses and the level read the engine's
/// [`profile`](Engine::profile); plan the chunks with the same profile ([`plan_story`]).
///
/// Every combination of observers and output gives the same read. A streamed output gets each piece before the
/// next chunk is generated ([`StreamMode::Raw`]) or as soon as the hold allows ([`StreamMode::Levelled`]); a sink
/// that returns an error stops the render there, as [`RenderError::Sink`].
///
/// The chunks run through the scheduler `opts.scheduler` names ([`scheduler_named`]; [`Auto`] by default),
/// refused before anything is drawn when there is none by that name or the engine does not run it.
/// [`render_plan_with`] takes a scheduler value instead.
pub fn render_plan(
    engine: &mut dyn Engine,
    chunks: &[PlannedChunk],
    seeds: &dyn SeedSource,
    judge: &mut dyn Judge,
    opts: &RenderOptions,
    obs: &mut Observers<'_>,
    output: Output<'_>,
) -> Result<Read, RenderError> {
    let Some(mut scheduler) = scheduler_named(&opts.scheduler) else {
        return Err(RenderError::Refused(
            engine.capabilities().refusal("render.scheduler", Some(&opts.scheduler)),
        ));
    };
    render_plan_with(scheduler.as_mut(), engine, chunks, seeds, judge, opts, obs, output)
}

/// [`render_plan`] with the chunks run through `scheduler`. The join, the output and the level are the same for every
/// scheduler; a scheduler decides only when each chunk's draws are generated and decoded ([`Scheduler`]).
#[allow(clippy::too_many_arguments)]
pub fn render_plan_with(
    scheduler: &mut dyn Scheduler,
    engine: &mut dyn Engine,
    chunks: &[PlannedChunk],
    seeds: &dyn SeedSource,
    judge: &mut dyn Judge,
    opts: &RenderOptions,
    obs: &mut Observers<'_>,
    output: Output<'_>,
) -> Result<Read, RenderError> {
    if let Some(stats) = &obs.layer_stats {
        stats.begin().map_err(|e| RenderError::Engine(EngineError(e)))?;
    }
    let tracing = obs.events.level() > 0;
    let mut total_frames: u64 = 0;
    let mut timings = opts.measure_timings.then(StageTimings::default);
    if chunks.is_empty() {
        return Err(RenderError::Empty);
    }
    // What the engine does not support is refused before anything is drawn.
    engine
        .capabilities()
        .check_render(opts, obs.hooks.wants())
        .map_err(RenderError::Refused)?;
    // `auto` runs every-chunk frame streaming in order, as sequential does (#800).
    if opts.all_frame_streams() && !matches!(scheduler.name(), "sequential" | "auto") {
        return Err(RenderError::Refused(crate::options::Refusal::new(
            "render.scheduler",
            "frame_all requires ordered sequential scheduling",
        )));
    }
    if opts.all_frame_streams()
        && !matches!(
            output,
            Output::Stream {
                level: StreamMode::Raw,
                ..
            } | Output::StreamBoundaries { .. }
        )
    {
        return Err(RenderError::Refused(crate::options::Refusal::new(
            "render.stream_unit",
            "frame_all requires a raw PCM stream",
        )));
    }
    let profile = *engine.profile();
    // Evidence names each piece's kept draw and why it stopped, which a piece streamed by frame precedes.
    if opts.frame_streams() && matches!(output, Output::StreamEvidence { .. }) {
        return Err(RenderError::Refused(crate::options::Refusal::new(
            "render.stream_unit",
            "a stream that carries evidence names each piece's kept draw and why it stopped, which a piece \
             streamed by frame is heard before; stream by chunk",
        )));
    }
    let stream = std::cell::RefCell::new(match output {
        Output::Whole => None,
        Output::Stream { sink, level } => Some(Streamer::new(StreamSink::Plain(sink), level, &profile)),
        Output::StreamEvidence { sink, level } => Some(Streamer::new(StreamSink::Evidence(sink), level, &profile)),
        Output::StreamBoundaries { sink } => {
            Some(Streamer::new(StreamSink::Boundaries(sink), StreamMode::Raw, &profile))
        }
    });
    check_layer_hooks(engine, obs)?;
    let n = chunks.len();
    let mut samples: Vec<f32> = Vec::new();
    let mut sample_rate = 0;
    let mut records = Vec::with_capacity(chunks.len());
    let stop_on_abort = stream.borrow().as_ref().is_some_and(|s| s.evidence());
    // The first chunk's pieces, when it streams by frame: handed to the output as they are decoded, at their place
    // in the read (it starts at 0). Its gap follows when the chunk is kept.
    let streamed = std::cell::Cell::new(0usize);
    let frame_next = std::cell::Cell::new(0usize);
    let frame_active = std::cell::Cell::new(false);
    let frame_rate = std::cell::Cell::new(0u32);
    let frame_cancel = obs.cancel;
    let mut frame_sink = |piece: &[f32], rate: u32| -> Result<(), RenderError> {
        if frame_cancel.is_some_and(|signal| signal.is_cancelled()) {
            return Err(RenderError::Stopped);
        }
        if opts.all_frame_streams() || stream.borrow().as_ref().is_some_and(|s| s.evidence()) {
            if rate == 0 || (frame_rate.get() != 0 && frame_rate.get() != rate) {
                return Err(RenderError::Engine(EngineError(
                    "boundary stream requires one nonzero sample rate".into(),
                )));
            }
            frame_rate.set(rate);
        }
        let start = streamed.get();
        streamed.set(start + piece.len());
        let mut stream = stream.borrow_mut();
        let Some(s) = stream.as_mut() else { return Ok(()) };
        s.push(
            PieceIdentity {
                chunk: frame_next.get(),
                text: chunks[frame_next.get()].text.clone(),
                seed: 0,
                draw: 0,
                stop: Stop::Eos,
                start,
                speech_end: start + piece.len(),
                provisional: true,
            },
            piece,
            rate,
        )
    };
    let frame_out: Option<&mut FrameOut<'_>> = opts.frame_streams().then_some(&mut frame_sink);
    let mut work = Work {
        halves: Halves::of(&mut *engine),
        profile,
        chunks,
        seeds,
        judge: &mut *judge,
        opts,
        obs: &mut *obs,
        stop_on_abort,
        frame_out,
        frame_next: &frame_next,
        frame_active: &frame_active,
        batches: Vec::new(),
    };
    // Join as each chunk is kept, in plan order, whatever order the scheduler draws in.
    let mut keep = |obs: &mut Observers<'_>, i: usize, kept: KeptChunk| -> Result<(), RenderError> {
        if opts.all_frame_streams() && (i != frame_next.get() || !frame_active.get()) {
            return Err(RenderError::Engine(EngineError(
                "frame_all requires ordered sequential chunks".into(),
            )));
        }
        let c = &chunks[i];
        total_frames += kept.frames();
        if let (Some(t), Some(k)) = (timings.as_mut(), kept.timings) {
            t.generate_ns += k.generate_ns;
            t.decode_ns += k.decode_ns;
            t.judge_ns += k.judge_ns;
            crate::components::ComponentTimings::accumulate(&mut t.components, k.components);
        }
        if i == 0 {
            sample_rate = kept.sample_rate;
        }
        let (first, last) = (kept.first().judgement, *kept.kept());
        let mut stream = stream.borrow_mut();
        if opts.all_frame_streams() || stream.as_ref().is_some_and(|s| s.evidence()) {
            if kept.sample_rate != sample_rate
                || sample_rate == 0
                || ((i == 0 || opts.all_frame_streams()) && frame_rate.get() != 0 && frame_rate.get() != sample_rate)
            {
                return Err(RenderError::Engine(EngineError(
                    "stream evidence requires one nonzero sample rate".into(),
                )));
            }
            // An empty first frame draw establishes a sample rate without invoking frame_sink.
            // Remember it before the next chunk can deliver PCM at a different rate.
            if opts.all_frame_streams() && frame_rate.get() == 0 {
                frame_rate.set(sample_rate);
            }
            if last.stop == Stop::Abort {
                return Err(RenderError::Engine(EngineError(
                    "aborted draw cannot provide complete stream evidence".into(),
                )));
            }
        }
        // Join as each chunk is kept: the chunk, then its gap unless it is the last.
        let start = samples.len();
        samples.extend_from_slice(&kept.samples);
        let span = (start, samples.len());
        // A frame boundary must never claim samples that did not pass through the callback.
        if (i == 0 || opts.all_frame_streams())
            && opts.frame_streams()
            && (opts.all_frame_streams()
                || stream
                    .as_ref()
                    .is_some_and(|s| matches!(s.sink, StreamSink::Boundaries(_))))
            && streamed.get() != span.1
        {
            return Err(RenderError::Engine(EngineError(
                "frame and kept sample counts differ".into(),
            )));
        }
        if i + 1 < n {
            let gap = gap_samples(&profile, &c.punct, c.last_in_para, sample_rate);
            samples.resize(samples.len() + gap, 0.0);
        }
        if obs.cancel.is_some_and(|signal| signal.is_cancelled()) {
            return Err(RenderError::Stopped);
        }
        // A chunk streamed by frame has had its samples handed out already: only its gap is left.
        let from = if (i == 0 || opts.all_frame_streams()) && opts.frame_streams() {
            span.1
        } else {
            start
        };
        if let Some(s) = stream.as_mut().filter(|_| from < samples.len() || from == start) {
            s.push(
                PieceIdentity {
                    chunk: i,
                    text: c.text.clone(),
                    seed: last.seed,
                    draw: last.draw,
                    stop: last.stop,
                    start: from,
                    speech_end: span.1,
                    provisional: false,
                },
                &samples[from..],
                sample_rate,
            )?;
        }
        if obs.cancel.is_some_and(|signal| signal.is_cancelled()) {
            return Err(RenderError::Stopped);
        }
        if let Some(s) = stream.as_mut() {
            let boundary = c.boundary(&profile);
            s.complete(
                i,
                &c.text,
                samples.len(),
                boundary.sentence_end,
                boundary.paragraph_end,
                i + 1 == n,
            )?;
        }
        if opts.all_frame_streams() {
            streamed.set(samples.len());
            frame_next.set(i + 1);
            frame_active.set(false);
        }
        if tracing {
            obs.events.emit(Event::Emit {
                chunk: i as u32,
                start,
                samples: samples.len() - start,
            });
        }
        records.push(ChunkRecord {
            i,
            text: c.text.clone(),
            seed: last.seed,
            redraws: last.draw,
            decoded_samples: kept.decoded_samples,
            decoded_sample_rate: kept.sample_rate,
            first_draw_defect: first.verdict,
            final_defect: last.judgement.verdict,
            s_per_char: last.judgement.s_per_char,
            first_s_per_char: first.s_per_char,
            span,
            stop: last.stop,
        });
        Ok(())
    };
    let ran = scheduler.resolve(&mut work);
    if let Some(f) = work.obs.on_start.as_mut() {
        f(ran);
    }
    scheduler.run(&mut work, &mut keep)?;
    let batches = std::mem::take(&mut work.batches);
    if opts.all_frame_streams() && (frame_active.get() || frame_next.get() != n) {
        return Err(RenderError::Engine(EngineError(
            "frame_all scheduler did not complete every chunk".into(),
        )));
    }
    // A read shorter than the hold leaves here, levelled over all of it.
    if obs.cancel.is_some_and(|signal| signal.is_cancelled()) {
        return Err(RenderError::Stopped);
    }
    let stream = stream.into_inner().map(|s| s.finish(sample_rate)).transpose()?;

    let gain = if opts.level {
        level(&profile, &mut samples)
    } else {
        None
    };
    if tracing {
        obs.events.emit(Event::Join {
            chunks: n as u32,
            samples: samples.len(),
            gain_db: gain.map(|g| 20.0 * log10(g)),
        });
        obs.events.emit(Event::End {
            frames: total_frames,
            seconds: samples.len() as f64 / f64::from(sample_rate),
        });
    }
    if let Some(stats) = &obs.layer_stats {
        stats.complete().map_err(|e| RenderError::Engine(EngineError(e)))?;
    }
    Ok(Read {
        chunks: records,
        samples,
        sample_rate,
        gain,
        frames_generated: total_frames,
        timings,
        stream,
        batches,
    })
}

/// The stream side of [`render_plan`]: the sink, and the leveller with the pieces it holds.
enum StreamSink<'a> {
    Plain(Sink<'a>),
    Evidence(EvidenceSink<'a>),
    Boundaries(BoundarySink<'a>),
}
struct PieceIdentity {
    chunk: usize,
    text: String,
    seed: u64,
    draw: u32,
    stop: Stop,
    start: usize,
    speech_end: usize,
    provisional: bool,
}
struct Streamer<'a> {
    sink: StreamSink<'a>,
    mode: StreamMode,
    leveller: Option<StreamLevel>,
    held: std::collections::VecDeque<PieceIdentity>,
    level_ns: u128,
}
impl<'a> Streamer<'a> {
    fn new(sink: StreamSink<'a>, mode: StreamMode, profile: &Profile) -> Self {
        let leveller = match mode {
            StreamMode::Raw => None,
            StreamMode::Levelled { hold_s } => Some(StreamLevel::new(profile, hold_s)),
        };
        Self {
            sink,
            mode,
            leveller,
            held: std::collections::VecDeque::new(),
            level_ns: 0,
        }
    }
    fn evidence(&self) -> bool {
        matches!(self.sink, StreamSink::Evidence(_) | StreamSink::Boundaries(_))
    }
    fn deliver(&mut self, id: &PieceIdentity, samples: &[f32], sample_rate: u32) -> Result<(), RenderError> {
        match &mut self.sink {
            StreamSink::Plain(sink) => sink(StreamPiece {
                chunk: id.chunk,
                start: id.start,
                samples,
                sample_rate,
            }),
            StreamSink::Boundaries(sink) => sink(BoundaryStreamEvent::Pcm {
                chunk: id.chunk,
                text: &id.text,
                start: id.start,
                samples,
                sample_rate,
                provisional: id.provisional,
            }),
            StreamSink::Evidence(sink) => sink(StreamEvidencePiece {
                chunk: id.chunk,
                text: &id.text,
                seed: id.seed,
                draw: id.draw,
                stop: id.stop,
                start: id.start,
                speech_end: id.speech_end,
                samples,
                sample_rate,
            }),
        }
        .map_err(RenderError::Sink)
    }
    fn complete(
        &mut self,
        chunk: usize,
        text: &str,
        end: usize,
        sentence_end: bool,
        paragraph_end: bool,
        end_of_input: bool,
    ) -> Result<(), RenderError> {
        if let StreamSink::Boundaries(sink) = &mut self.sink {
            sink(BoundaryStreamEvent::ChunkComplete {
                chunk,
                text,
                end,
                sentence_end,
                paragraph_end,
                end_of_input,
            })
            .map_err(RenderError::Sink)?;
        }
        Ok(())
    }
    fn push(&mut self, id: PieceIdentity, samples: &[f32], sample_rate: u32) -> Result<(), RenderError> {
        let Some(lv) = self.leveller.as_mut() else {
            return self.deliver(&id, samples, sample_rate);
        };
        let started = std::time::Instant::now();
        let ready = lv.push(samples, sample_rate);
        self.level_ns += started.elapsed().as_nanos();
        self.held.push_back(id);
        self.release(ready, sample_rate)
    }
    fn release(&mut self, ready: Vec<Vec<f32>>, sample_rate: u32) -> Result<(), RenderError> {
        for piece in ready {
            let id = self
                .held
                .pop_front()
                .expect("the leveller releases only pieces it holds");
            self.deliver(&id, &piece, sample_rate)?;
        }
        Ok(())
    }
    fn finish(mut self, sample_rate: u32) -> Result<StreamReport, RenderError> {
        if let Some(lv) = self.leveller.as_mut() {
            let started = std::time::Instant::now();
            let ready = lv.finish();
            self.level_ns += started.elapsed().as_nanos();
            self.release(ready, sample_rate)?;
        }
        Ok(StreamReport {
            mode: self.mode,
            gain: self.leveller.as_ref().and_then(StreamLevel::gain),
            held_s: self.leveller.as_ref().map_or(0.0, StreamLevel::held_seconds),
            level_ns: self.level_ns,
        })
    }
}

/// Level a read in place: one gain to the profile's [`target_rms_db`](Profile::target_rms_db) over the samples
/// above its [`level_floor`](Profile::level_floor), then a clip to ±[`clip`](Profile::clip), rounded to float32.
/// Returns the gain, or `None` (and leaves the read alone) when no sample is above the floor.
pub fn level(profile: &Profile, read: &mut [f32]) -> Option<f64> {
    let gain = level_gain(profile, read)?;
    apply_gain(profile, read, gain);
    Some(gain)
}

/// The gain [`level`] applies to `read`: to the profile's [`target_rms_db`](Profile::target_rms_db) over the samples
/// above its [`level_floor`](Profile::level_floor). `None` when no sample is above the floor.
pub fn level_gain(profile: &Profile, read: &[f32]) -> Option<f64> {
    let floor = profile.level_floor;
    let squares: Vec<f32> = read.iter().filter(|x| x.abs() > floor).map(|x| x * x).collect();
    if squares.is_empty() {
        return None;
    }
    let rms = f64::from(mean_f32(&squares).sqrt());
    Some(pow(10.0, (profile.target_rms_db - 20.0 * log10(rms + 1e-9)) / 20.0))
}

/// Multiply by `gain`, clip to ±[`clip`](Profile::clip), and round to float32: [`level`]'s arithmetic, per sample.
pub fn apply_gain(profile: &Profile, read: &mut [f32], gain: f64) {
    let clip = profile.clip;
    for x in read.iter_mut() {
        *x = (f64::from(*x) * gain).clamp(-clip, clip) as f32;
    }
}
