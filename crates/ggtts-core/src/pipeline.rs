//! The story path (render spec sections 2 to 7): chunk, seed per chunk, render, judge, redraw, trim, join, level.
//!
//! One entry point, [`render_plan`], renders a plan with any observers ([`Observers`]) and any output ([`Output`]),
//! and it is [`render_chunk`] per chunk, then join and level. A caller with its own plan, seeds, store and join (a
//! book) calls [`render_chunk`] alone. The four `render_story*` functions are wrappers over [`render_plan`].
//!
//! Every number here comes from the engine's [`Profile`]. Changing one in a published profile is a new protocol
//! version, with a changed set of pipeline cases.

use std::time::{Duration, Instant};

use crate::audio::{judge_f32, trim_edges_f32, Judgement, Verdict};
use crate::engine::{
    ChunkDecoder, ChunkGenerator, ChunkRequest, Codes, Engine, EngineError, Generated, Halves, Pcm, Stop, Units,
    UnitsRef,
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
    /// The verdicts [`redraw`](Self::redraw) applies to; `None` for every rejection ([`Profile::redraw_on`]).
    pub redraw_on: Option<&'static [Verdict]>,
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
    /// How the batched scheduler decodes, by its `render.batch_decode` value (`auto`, `whole` or `carried`, #977):
    /// `carried` (and `auto` where the decoder can) decodes each batched chunk block by block as it is generated.
    pub batch_decode: String,
    /// Whether a read someone hears as it is made runs the live plan (`render.live_plan`, #672): the batched
    /// scheduler then chooses how many first chunks to draw alone from the predicted playback. Off, it keeps the
    /// full-speed rule.
    pub live_plan: bool,
    /// Whether a live plan's streamed read holds unavoidable silence at the marks between its chunks
    /// (`render.pause_holds`, #1003, [`crate::planning::LiveHolds`]). A read returned whole never holds.
    pub pause_holds: bool,
    /// Whether a read anchors its voice on its first chunk (`render.anchor`): on an engine that clones a chunk from
    /// audio handed with its request ([`Capabilities::chunk_reference`](crate::capabilities::Capabilities::chunk_reference),
    /// so a model with no speaker and no voice at load), the first chunk long enough sets the voice and every later
    /// chunk is cloned from its first [`ANCHOR_S`] seconds ([`Work::open_anchor`]). Off, or on any other engine, each
    /// chunk is drawn as before.
    pub anchor: bool,
    /// A voice the read is anchored on from its first chunk, instead of one its first chunk sets: every chunk is
    /// cloned from it and no new anchor is set. A front end that kept a read's anchor ([`Read::anchor`],
    /// [`Observers::on_anchor`]) hands it back here so a resume or a later chapter keeps the narrator. It applies only
    /// where the read anchors at all ([`anchor`](Self::anchor) on an engine with the capability).
    pub anchor_clip: Option<std::sync::Arc<Anchor>>,
    /// A new file the anchor a chunk sets is written to ([`crate::clip::write_float_wav`], exactly), before that
    /// chunk is handed on: a front end keeps the narrator by giving the file back as `render.anchor_clip`. Nothing is
    /// written for a given anchor.
    pub anchor_out: Option<std::path::PathBuf>,
    /// The longest a read's audio may be, in seconds (`render.max_read_s`): the chunk that reaches it is cut there
    /// and is the read's last, and no later chunk is drawn. `None` reads the whole plan. A preview of a voice reads
    /// with one ([#1325](https://github.com/dandelion-love/ggtts/issues/1325)); unlike `load.max_audio_s`, which caps
    /// one chunk's draw and is fixed when the engine loads, it is per read.
    pub max_read_s: Option<f64>,
    /// The language every chunk is prompted with (`render.read_language`), by its `load.language` value; `None` is the
    /// language the engine was loaded with. It is per read, so a loaded engine reads one text in one language and the
    /// next in another. A language the model does not have is refused before anything is drawn.
    pub read_language: Option<String>,
    /// What a live read's opening is chosen for (#1003): the profile's [`objectives`](Profile::objectives), with
    /// `render.max_gap_s`, `render.max_first_audio_s` and `render.rtf_tie` over them. The planner takes the same.
    pub objectives: crate::planning::Objectives,
    /// The clock the holds read each piece's arrival from, in seconds since the read started; the wall clock when
    /// unset. A test drives it with a virtual clock.
    pub clock: ReadClock,
}

/// A clock in seconds since the read started ([`RenderOptions::clock`]).
#[derive(Clone, Default)]
pub struct ReadClock(pub Option<std::sync::Arc<dyn Fn() -> f64 + Send + Sync>>);

impl std::fmt::Debug for ReadClock {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(if self.0.is_some() {
            "ReadClock(given)"
        } else {
            "ReadClock(wall)"
        })
    }
}

impl RenderOptions {
    /// The profile's defaults: its [`redraw`](Profile::redraw) and [`edge_s`](Profile::edge_s), no salt and no
    /// instruction, trimmed and levelled.
    pub fn for_profile(profile: &Profile) -> Self {
        Self {
            redraw: profile.redraw,
            redraw_on: profile.redraw_on,
            seed_salt: String::new(),
            edge_s: profile.edge_s,
            measure_timings: false,
            instruction: None,
            steer: None,
            trim: true,
            level: true,
            scheduler: crate::variants::DEFAULT_SCHEDULER.into(),
            stream_unit: crate::variants::DEFAULT_STREAM_UNIT.into(),
            batch_decode: "auto".into(),
            live_plan: false,
            pause_holds: false,
            anchor: true,
            anchor_clip: None,
            anchor_out: None,
            max_read_s: None,
            read_language: None,
            objectives: profile.objectives,
            clock: ReadClock::default(),
        }
    }

    /// Whether a draw judged `verdict` is drawn again while redraws are left: it was rejected, and its verdict is one
    /// [`redraw_on`](Self::redraw_on) names (any, when that is `None`).
    pub fn redraws(&self, verdict: Option<Verdict>) -> bool {
        verdict.is_some_and(|v| self.redraw_on.is_none_or(|on| on.contains(&v)))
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
    /// Codec frames across this chunk's draws, including redraws.
    pub frames_generated: u64,
    /// Per-chunk wall-clock stage totals when timing collection was requested.
    pub timings: Option<StageTimings>,
    /// Per-piece observations before batched accounting combines overlapping stages.
    pub stage_timings: Option<PieceStageTimings>,
    /// Raw decoded edge samples removed by the shared trim; zero when trimming was off.
    pub trim_lead_samples: usize,
    pub trim_tail_samples: usize,
    pub trim_applied: bool,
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
    /// How the batched scheduler decoded (`whole` or `carried`, `auto` resolved, #977); `None` unless it ran.
    pub batch_decode: Option<&'static str>,
    /// Predicted output-ready time per piece, from the same live-plan inputs used by hold planning.
    /// `None` when this render had no live playback prediction.
    pub planned_ready_s: Option<Vec<f64>>,
    /// The voice the read was anchored on ([`RenderOptions::anchor`]): the one it was given, or the one its first
    /// chunk long enough set; `None` where the read did not anchor.
    pub anchor: Option<Anchor>,
}

/// A read's voice anchor: the first [`ANCHOR_S`] seconds of the kept chunk that set it, which every later chunk is
/// cloned from ([`RenderOptions::anchor`]).
#[derive(Debug, Clone, PartialEq)]
pub struct Anchor {
    pub samples: Vec<f32>,
    pub sample_rate: u32,
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct StageTimings {
    pub generate_ns: u128,
    pub decode_ns: u128,
    pub judge_ns: u128,
    pub trim_ns: u128,
    /// The frame-level components' times inside `generate_ns`, summed over the same draws; `None` when the engine
    /// measured none ([`crate::components`]).
    pub components: Option<crate::components::ComponentTimings>,
}

/// Timing observations that can be attributed to one piece. An absent stage is
/// unknown, including batched generation whose wall total spans several rows.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PieceStageTimings {
    pub generate_ns: Option<u128>,
    pub decode_ns: Option<u128>,
    pub judge_ns: Option<u128>,
    pub trim_ns: Option<u128>,
    pub(crate) boundaries: PieceBoundaries,
}

/// Monotonic boundaries for the final draw. Legacy summary durations may include redraws.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct PieceBoundaries {
    pub(crate) row_completion: Option<Instant>,
    pub(crate) decode: Option<StageSpan>,
    pub(crate) ordered_wait: Option<StageSpan>,
    pub(crate) judge: Option<StageSpan>,
    pub(crate) ready: Option<Instant>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct StageSpan {
    pub(crate) start: Instant,
    pub(crate) end: Instant,
}

#[derive(Clone, Copy)]
struct DecodeTime {
    span: StageSpan,
    active: Duration,
}

impl DecodeTime {
    fn finish(start: Instant, first_block: Option<Instant>, spent: Duration) -> Self {
        let end = Instant::now();
        Self {
            span: StageSpan {
                start: first_block.unwrap_or(start),
                end,
            },
            active: (end - start) + spent,
        }
    }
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
    /// The chunks whose kept draw is silent: their text was not spoken.
    pub fn not_spoken(&self) -> impl Iterator<Item = &ChunkRecord> {
        self.chunks.iter().filter(|c| c.final_defect == Some(Verdict::Silent))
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

/// What [`Observers::units`] is handed: the chunk's index, the kept draw and its units, of either kind.
pub type UnitsObserver<'a> = &'a mut dyn FnMut(usize, &DrawRecord, &crate::engine::Units);

/// Read-local progress for a known plan streamed as raw chunks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReadProgress {
    Plan {
        chunks: usize,
        predicted_generation_end_ms: Option<u64>,
    },
    Piece {
        index: usize,
        trailing_hold_samples: usize,
        sample_rate: u32,
    },
}

pub type ProgressObserver<'a> = &'a mut dyn FnMut(ReadProgress);

pub struct Observers<'a> {
    pub events: &'a mut dyn Events,
    pub hooks: &'a mut Hooks,
    /// Handed each chunk's kept draw and its codec tokens, as the engine generated them and the decoder read them,
    /// once the chunk is kept: the chunk's index, the kept draw and its codes. It reads only, so no sample changes.
    pub codes: Option<CodesObserver<'a>>,
    /// Handed each chunk's kept draw and its units, codec tokens or latent frames, once the chunk is kept. It reads
    /// only, so no sample changes.
    pub units: Option<UnitsObserver<'a>>,
    pub layer_stats: Option<crate::layer_stats::LayerStats>,
    pub cancel: Option<&'a crate::cancel::CancelSignal>,
    /// Handed the scheduler that will run the read ([`Scheduler::resolve`]: what `auto` picked), once the read is
    /// checked and before any chunk is drawn (#899). A read refused before then never calls it.
    pub on_start: Option<&'a mut dyn FnMut(&'static str)>,
    /// Plan before generation and hold metadata before each raw chunk callback.
    pub on_progress: Option<ProgressObserver<'a>>,
    /// Handed the read's anchor the moment a chunk sets it ([`RenderOptions::anchor`]), with that chunk's index, before
    /// the chunk is kept: a front end that must keep the narrator across a kill stores it here. An error stops the
    /// read. A given anchor ([`RenderOptions::anchor_clip`]) is not handed back.
    pub on_anchor: Option<AnchorObserver<'a>>,
}

/// [`Observers::on_anchor`].
pub type AnchorObserver<'a> = &'a mut dyn FnMut(usize, &Anchor) -> Result<(), String>;

impl<'a> Observers<'a> {
    pub fn new(events: &'a mut dyn Events, hooks: &'a mut Hooks) -> Self {
        Self {
            events,
            hooks,
            codes: None,
            units: None,
            layer_stats: None,
            cancel: None,
            on_start: None,
            on_progress: None,
            on_anchor: None,
        }
    }

    /// Hand the read's anchor to `f` when a chunk sets it ([`Observers::on_anchor`]).
    pub fn with_on_anchor(mut self, f: AnchorObserver<'a>) -> Self {
        self.on_anchor = Some(f);
        self
    }

    /// Hand the scheduler that will run the read to `f` before any chunk is drawn ([`Observers::on_start`]).
    pub fn with_on_start(mut self, f: &'a mut dyn FnMut(&'static str)) -> Self {
        self.on_start = Some(f);
        self
    }

    pub fn with_progress(mut self, observer: ProgressObserver<'a>) -> Self {
        self.on_progress = Some(observer);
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

    /// The same observers, also handing each kept draw's units, of either kind, to `units`.
    pub fn with_units(mut self, units: UnitsObserver<'a>) -> Self {
        self.units = Some(units);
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
        speech_end: usize,
        end: usize,
        sentence_end: bool,
        paragraph_end: bool,
        end_of_input: bool,
        /// The kept draw was judged silent: `text` was not spoken, and no redraw was left or allowed to speak it.
        not_spoken: bool,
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
    pub trim_lead_samples: usize,
    pub trim_tail_samples: usize,
    pub trim_applied: bool,
    /// Every draw in order; the last is the kept one.
    pub draws: Vec<DrawRecord>,
    /// What the judge read in each draw that it read ([`Judge::take_reading`]), by draw number. Empty for the duration
    /// judge.
    pub readings: Vec<(u32, serde_json::Value)>,
    /// Stage totals for this chunk's draws, when [`RenderOptions::measure_timings`] is set.
    pub timings: Option<StageTimings>,
    /// Stage measurements attributable to this piece, independent of scheduler aggregation.
    pub stage_timings: Option<PieceStageTimings>,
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
/// stop delivering at the first error `keep` or the work returns; work already in flight may have been generated.
/// Take every draw's seed from the plan's seed source, never from the order it runs in, and leave the sampler's
/// draw order inside a chunk alone. Already delivered audio cannot be retracted. [`Sequential`] is the default; [`Overlapped`] decodes on another thread.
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

// Scheduling implementations live separately from the render contract and lifecycle.
mod contract_stream;
mod scheduling;
pub use contract_stream::{decode_kept, frame_stream, ContractStream};
pub(crate) use scheduling::RollingBatched;
pub use scheduling::{scheduler_named, Auto, Batched, Overlapped, Sequential};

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
    index_offset: usize,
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
    /// How the batched scheduler decoded, for [`Read::batch_decode`].
    batch_decode: Option<&'static str>,
    /// Whether someone hears the read as it is made: the output streams to a sink ([`Output`] other than
    /// [`Output::Whole`]). A live batched read chooses how many of its first chunks are drawn alone from the predicted
    /// playback (#672, [`crate::planning::playback_alone`]); a whole read keeps the full-speed rule.
    live: bool,
    /// A live plan's opening, computed once ([`Auto::live_opening`]): the rows the read is predicted on and how many
    /// of its first chunks are drawn alone. The `auto` scheduler draws by it and the read's holds
    /// ([`crate::planning::LiveHolds`]) are planned on it, so the two cannot disagree (#1003). `None` off a live plan.
    opening: Option<(usize, usize)>,
    /// Whether this read anchors its voice ([`RenderOptions::anchor`] on an engine that takes a chunk reference).
    anchoring: bool,
    /// The voice every later chunk is cloned from, once a chunk has set it: its first [`ANCHOR_S`] seconds of kept
    /// samples, and their rate.
    anchor: Option<Anchor>,
}

/// How much of the anchoring chunk's kept audio later chunks are cloned from, in seconds: enough voice to take, and
/// few positions of the model's context.
pub const ANCHOR_S: f64 = 10.0;
/// The shortest kept chunk a read anchors on, in seconds: a shorter one (a chapter's title, say) is kept as it is and
/// the next chunk is tried.
pub const ANCHOR_MIN_S: f64 = 1.0;

/// The first [`ANCHOR_S`] seconds of a kept chunk, when it is at least [`ANCHOR_MIN_S`] long.
/// The anchor `kept` sets: its first [`ANCHOR_S`] seconds, when it is at least [`ANCHOR_MIN_S`] long. A front end
/// that draws chunks one at a time ([`render_chunk`]) asks this, so the rule stays here.
pub fn anchor_of(kept: &KeptChunk) -> Option<Anchor> {
    let rate = kept.sample_rate;
    // A chunk kept silent has no voice to clone; the next spoken chunk sets the anchor instead.
    if kept.kept().judgement.verdict == Some(Verdict::Silent) {
        return None;
    }
    if rate == 0 || (kept.samples.len() as f64) < ANCHOR_MIN_S * f64::from(rate) {
        return None;
    }
    let n = ((ANCHOR_S * f64::from(rate)) as usize).min(kept.samples.len());
    Some(Anchor {
        samples: kept.samples[..n].to_vec(),
        sample_rate: rate,
    })
}

/// Whether a read with `opts` on `engine` anchors its voice: `render.anchor` on, on an engine that takes a chunk
/// reference.
pub fn anchors(engine: &dyn Engine, opts: &RenderOptions) -> bool {
    opts.anchor && engine.capabilities().chunk_reference
}

/// The anchor a read starts with: the one it was given, where it anchors at all.
fn given_anchor(anchoring: bool, opts: &RenderOptions) -> Option<Anchor> {
    anchoring.then(|| opts.anchor_clip.as_deref().cloned()).flatten()
}

/// The chunk reference a request carries for `anchor`.
fn reference_of(anchor: &Option<Anchor>) -> Option<crate::engine::ChunkReference<'_>> {
    anchor.as_ref().map(|a| crate::engine::ChunkReference {
        samples: &a.samples,
        sample_rate: a.sample_rate,
    })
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
        let kept = draw_chunk(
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
            reference_of(&self.anchor),
        )?;
        if self.anchoring && self.anchor.is_none() {
            self.anchor = anchor_of(&kept);
            if let (Some(a), Some(path)) = (&self.anchor, &self.opts.anchor_out) {
                crate::clip::write_float_wav(path, &a.samples, a.sample_rate)
                    .map_err(|e| RenderError::Sink(format!("render.anchor_out: {e}")))?;
            }
            if let (Some(a), Some(f)) = (&self.anchor, self.obs.on_anchor.as_mut()) {
                f(self.index_offset + i, a).map_err(RenderError::Sink)?;
            }
        }
        Ok(kept)
    }

    /// Whether this read anchors its voice and has not yet: a scheduler must not draw ahead of the chunk that sets it.
    pub fn awaits_anchor(&self) -> bool {
        self.anchoring && self.anchor.is_none()
    }

    /// Render and keep chunks from `first`, in order, until one sets the read's anchor (or the plan ends), and return
    /// the next chunk to draw. A scheduler calls it before drawing ahead, so no chunk is requested before the voice
    /// it is cloned from is kept. A read that does not anchor returns `first` at once.
    pub fn open_anchor(&mut self, first: usize, keep: &mut Keep<'_, 'o>) -> Result<usize, RenderError> {
        let mut i = first;
        while self.awaits_anchor() && i < self.len() {
            let kept = self.render_chunk(i)?;
            keep(self.observers(), i, kept)?;
            i += 1;
        }
        Ok(i)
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

/// Refuses what `opts` asks of the loaded engine's decoder that its contract ([`crate::engine::ChunkDecoder::contract`]) lacks,
/// before anything is drawn: frame streaming from a decoder that takes a whole chunk. The engine's capabilities
/// say what its family can do before load; the contract says what the decoder that was loaded does.
pub(crate) fn check_contract(engine: &mut dyn Engine, opts: &RenderOptions) -> Result<(), RenderError> {
    if !opts.frame_streams() {
        return Ok(());
    }
    let mut caps = engine.capabilities();
    let contract = Halves::of(engine).decoder().contract();
    contract.check()?;
    if !contract.streams_by_frame() {
        caps.stream_units
            .retain(|unit| *unit == crate::variants::DEFAULT_STREAM_UNIT);
        return Err(RenderError::Refused(
            caps.refusal("render.stream_unit", Some(&opts.stream_unit)),
        ));
    }
    Ok(())
}

/// What `render.stream_unit` `auto` runs for a read of `chunks` (#1158): `frame` when `frames_ok` (the output takes a
/// first chunk as it is made), the engine and its loaded decoder stream by frame, and the engine's cost model predicts
/// no silence over the read's objective ([`crate::planning::frame_stream_fits`]); `chunk` otherwise. An engine that
/// declares no rate gets `chunk`.
pub fn auto_stream_unit(
    engine: &mut dyn Engine,
    opts: &RenderOptions,
    chunks: &[PlannedChunk],
    frames_ok: bool,
) -> &'static str {
    let profile = *engine.profile();
    let fits = frames_ok
        && profile.stream_rate.is_known()
        && engine.capabilities().stream_units.contains(&"frame")
        && {
            let contract = Halves::of(engine).decoder().contract();
            contract.check().is_ok() && contract.streams_by_frame()
        }
        && crate::planning::frame_stream_fits(
            &crate::planning::Piece::of_plan(&profile, chunks),
            &profile.stream_rate,
            profile.balance_rows.max(1),
            &opts.objectives,
        );
    if fits {
        "frame"
    } else {
        crate::variants::DEFAULT_STREAM_UNIT
    }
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
    check_contract(engine, opts)?;
    if opts.all_frame_streams() {
        return Err(RenderError::Refused(crate::options::Refusal::new(
            "render.stream_unit",
            "frame_all requires an ordered raw PCM stream",
        )));
    }
    begin_read(engine, opts.read_language.as_deref())?;
    let profile = *engine.profile();
    let mut halves = Halves::of(engine);
    // A first chunk that streams by frame is drawn as render_plan would draw it; here nothing takes the pieces.
    let mut nowhere = |_: &[f32], _: u32| Ok(());
    let frame_out: Option<&mut FrameOut<'_>> =
        (opts.frame_streams() && (index == 0 || opts.all_frame_streams())).then_some(&mut nowhere);
    // A chunk drawn alone is cloned from the read's given anchor, as in the read; it never sets one (the caller asks
    // [`anchor_of`] of what it keeps).
    let anchor = given_anchor(opts.anchor && caps.chunk_reference, opts);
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
        reference_of(&anchor),
    )
}

/// Tells the engine the language of the read about to start ([`Engine::read_in`]): [`RenderOptions::read_language`].
/// Every way into a render calls it, after its own checks and before anything is drawn, whether or not the read gives a
/// language: an engine keeps the last one it was told. A front end that opens files for the read calls it before it
/// opens them, so a read refused for its language leaves them as they were.
pub fn begin_read(engine: &mut dyn Engine, language: Option<&str>) -> Result<(), RenderError> {
    engine
        .read_in(language)
        .map_err(|why| RenderError::Refused(crate::options::Refusal::new("render.read_language", why)))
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
    reference: Option<crate::engine::ChunkReference<'_>>,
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
                    None,
                    reference,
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
                None,
                reference,
            )?,
        };
        // Streamed by frame, the decode ran inside the generation: its time is in the generate stage, and is
        // written as the draw's `decode_in_generate` line, its share of that stage.
        let pcm = match framed_pcm {
            Some((pcm, decoding)) => {
                stage_record(
                    decoding,
                    "decode_in_generate",
                    draw.chunk,
                    draw.draw,
                    &mut *obs.events,
                    None,
                );
                pcm
            }
            None => {
                let start = std::time::Instant::now();
                let pcm = halves
                    .decoder()
                    .decode(&crate::engine::DecodeRequest::new(&draw.generated.units, draw.seed))?;
                draw.decoded(DecodeTime::finish(start, None, Duration::ZERO), obs, &mut acc)?;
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
    /// Batched generation time covers more than one row and must not be reported per piece.
    shared_generate_timing: bool,
    boundaries: PieceBoundaries,
    /// The last judged draw's samples and units: the kept one once the chunk is done.
    kept: Option<(Pcm, Units)>,
    /// The verdicts a draw is redrawn for ([`RenderOptions::redraw_on`]).
    redraw_on: Option<&'static [Verdict]>,
}

impl ChunkDraws {
    fn new(opts: &RenderOptions) -> Self {
        Self {
            draws: Vec::new(),
            readings: Vec::new(),
            timings: opts.measure_timings.then(StageTimings::default),
            shared_generate_timing: false,
            boundaries: PieceBoundaries::default(),
            kept: None,
            redraw_on: opts.redraw_on,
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
    row_completion: Option<Instant>,
}

impl GeneratedDraw {
    /// Record the decoder's clock and active duration after checking for cancellation.
    fn decoded(&self, timing: DecodeTime, obs: &mut Observers<'_>, acc: &mut ChunkDraws) -> Result<(), RenderError> {
        if obs.cancel.is_some_and(|signal| signal.is_cancelled()) {
            return Err(RenderError::Stopped);
        }
        if acc.timings.is_some() {
            acc.boundaries.decode = Some(timing.span);
            acc.boundaries.ordered_wait = Some(StageSpan {
                start: timing.span.end,
                end: Instant::now(),
            });
        }
        if obs.events.level() > 0 || acc.timings.is_some() {
            stage_record(
                timing.active,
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
/// output, and the decoded draw is returned with it and the time spent decoding it; otherwise the draw is returned
/// undecoded.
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
    request_index: Option<usize>,
    reference: Option<crate::engine::ChunkReference<'_>>,
) -> Result<(GeneratedDraw, Option<(Pcm, Duration)>), RenderError> {
    let cancel = obs.cancel;
    let events = &mut *obs.events;
    let tracing = events.level() > 0;
    let seed = seeds.seed(index, text, k + draw_shift(opts));
    let req = ChunkRequest {
        text,
        seed,
        chunk: u32::try_from(request_index.unwrap_or(index))
            .map_err(|_| EngineError("chunk index exceeds engine request range".into()))?,
        draw: k,
        instruction: opts.instruction.as_deref(),
        steer: opts.steer.as_ref(),
        reference,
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
    let mut framed_pcm: Option<(Pcm, Duration)> = None;
    let generated = if let Some((decoder, out)) = framed {
        if let Some(signal) = cancel {
            if signal.is_cancelled() {
                return Err(RenderError::Stopped);
            }
            if tracing || !obs.hooks.is_empty() {
                return Err(RenderError::CancelUnsupported);
            }
        }
        let mut stream = frame_stream(decoder, req.seed)?;
        let rate = stream.sample_rate();
        let mut samples: Vec<f32> = Vec::new();
        let mut failed: Option<RenderError> = None;
        // Only the decoder's own work: not the generator's, nor the output's.
        let mut decoding = Duration::ZERO;
        let mut on_frame = |frame: UnitsRef<'_>| {
            if failed.is_some() {
                return;
            }
            let started = Instant::now();
            let pushed = stream.push(frame);
            decoding += started.elapsed();
            match pushed {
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
        let started = Instant::now();
        let tail = stream.finish()?;
        decoding += started.elapsed();
        if !tail.is_empty() {
            samples.extend_from_slice(&tail);
            out(&tail, rate)?;
        }
        framed_pcm = Some((
            Pcm {
                samples,
                sample_rate: rate,
            },
            decoding,
        ));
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
    let row_completion = (acc.timings.is_some() && framed_pcm.is_none()).then(Instant::now);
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
            chunk: u32::try_from(index).map_err(|_| EngineError("local chunk index exceeds range".into()))?,
            draw: k,
            seed,
            t0,
            generated,
            row_completion,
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
        row_completion,
    } = draw;
    acc.boundaries.row_completion = row_completion;
    let stage_start = (tracing || acc.timings.is_some()).then(std::time::Instant::now);
    let j = judge.judge(profile, &pcm.samples, pcm.sample_rate, text);
    if acc.timings.is_some() {
        acc.boundaries.judge = stage_start.map(|start| StageSpan {
            start,
            end: Instant::now(),
        });
    }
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
    let frames = generated.units.n_frames();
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
    // Settled: passed, rejected for a verdict this render does not redraw, or out of redraws.
    let settled = !j
        .verdict
        .is_some_and(|v| acc.redraw_on.is_none_or(|on| on.contains(&v)))
        || k == redraws;
    if let Some(stats) = &obs.layer_stats {
        if !obs.hooks.failures().is_empty() {
            return Err(EngineError("layer hook failed".into()).into());
        }
        stats
            .end_draw(chunk, k, seed, generated.stop, settled)
            .map_err(|e| RenderError::Engine(EngineError(e)))?;
    }
    if cancel.is_some_and(|signal| signal.is_cancelled()) {
        return Err(RenderError::Stopped);
    }
    acc.kept = Some((pcm, generated.units));
    Ok(settled)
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
        mut timings,
        shared_generate_timing,
        mut boundaries,
        kept,
        redraw_on: _,
    } = acc;
    let (pcm, units) = kept.expect("at least one draw");
    if obs.cancel.is_some_and(|signal| signal.is_cancelled()) {
        return Err(RenderError::Stopped);
    }
    if let Some(observe) = obs.codes.as_mut() {
        // The codes observer writes codec tokens; latent frames get their own record, not a mislabelled one.
        let codes = units.codes_for("the codes observer").map_err(RenderError::Engine)?;
        observe(index, draws.last().expect("at least one draw"), codes);
    }
    if let Some(observe) = obs.units.as_mut() {
        observe(index, draws.last().expect("at least one draw"), &units);
    }
    let decoded_samples = pcm.samples.len();
    let mut samples = pcm.samples;
    let mut trim_lead_samples = 0;
    let mut trim_tail_samples = 0;
    if opts.trim && !framed {
        let trim_started = timings.as_ref().map(|_| std::time::Instant::now());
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
        trim_lead_samples = t.start_sample;
        trim_tail_samples = decoded_samples - t.end_sample;
        samples.truncate(t.end_sample);
        samples.drain(..t.start_sample);
        if let (Some(timings), Some(started)) = (&mut timings, trim_started) {
            timings.trim_ns += started.elapsed().as_nanos();
        }
    }
    let stage_timings = timings.map(|t| {
        boundaries.ready = Some(Instant::now());
        PieceStageTimings {
            generate_ns: (!shared_generate_timing).then_some(t.generate_ns),
            decode_ns: Some(t.decode_ns),
            judge_ns: Some(t.judge_ns),
            trim_ns: Some(t.trim_ns),
            boundaries,
        }
    });
    Ok(KeptChunk {
        samples,
        sample_rate: pcm.sample_rate,
        decoded_samples,
        trim_lead_samples,
        trim_tail_samples,
        trim_applied: opts.trim && !framed,
        draws,
        readings,
        timings,
        stage_timings,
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

/// Render ordered kept chunks without joining or playback pacing. This is for
/// resumable sinks that must persist each kept draw before accepting the next.
/// It returns the read's anchor ([`Read::anchor`]).
/// `auto` selects an exact scheduler; batched output has a different identity
/// and is refused until its resume contract can preserve batch composition.
#[allow(clippy::too_many_arguments)]
pub fn render_kept_plan(
    engine: &mut dyn Engine,
    chunks: &[PlannedChunk],
    seeds: &dyn SeedSource,
    judge: &mut dyn Judge,
    opts: &RenderOptions,
    obs: &mut Observers<'_>,
    sink: &mut dyn FnMut(usize, KeptChunk) -> Result<(), String>,
) -> Result<Option<Anchor>, RenderError> {
    if chunks.is_empty() {
        return Err(RenderError::Empty);
    }
    if obs.events.level() > 0
        || !obs.hooks.is_empty()
        || obs.codes.is_some()
        || obs.units.is_some()
        || obs.layer_stats.is_some()
    {
        return Err(RenderError::Refused(crate::options::Refusal::new(
            "observe",
            "kept-chunk scheduling does not yet support observers",
        )));
    }
    if opts.frame_streams() {
        return Err(RenderError::Refused(crate::options::Refusal::new(
            "render.stream_unit",
            "kept chunks cannot stream provisional frames",
        )));
    }
    if !matches!(opts.scheduler.as_str(), "auto" | "sequential" | "overlapped") {
        return Err(RenderError::Refused(crate::options::Refusal::new(
            "render.scheduler",
            "kept-chunk resume supports exact schedulers only",
        )));
    }
    engine
        .capabilities()
        .check_render(opts, obs.hooks.wants())
        .map_err(RenderError::Refused)?;
    check_contract(engine, opts)?;
    check_layer_hooks(engine, obs)?;
    begin_read(engine, opts.read_language.as_deref())?;
    let profile = *engine.profile();
    let frame_next = std::cell::Cell::new(0usize);
    let frame_active = std::cell::Cell::new(false);
    let anchoring = opts.anchor && engine.capabilities().chunk_reference;
    let mut work = Work {
        halves: Halves::of(engine),
        profile,
        chunks,
        index_offset: 0,
        seeds,
        judge,
        opts,
        obs,
        stop_on_abort: true,
        frame_out: None,
        frame_next: &frame_next,
        frame_active: &frame_active,
        batches: Vec::new(),
        batch_decode: None,
        live: false,
        opening: None,
        anchoring,
        anchor: given_anchor(anchoring, opts),
    };
    let mut scheduler: Box<dyn Scheduler> = if opts.scheduler == "auto" {
        if Auto::overlaps(&mut work) {
            Box::new(Overlapped::default())
        } else {
            Box::new(Sequential)
        }
    } else {
        scheduler_named(&opts.scheduler).expect("validated exact scheduler")
    };
    let ran = scheduler.resolve(&mut work);
    if let Some(f) = work.obs.on_start.as_mut() {
        f(ran);
    }
    scheduler.run(&mut work, &mut |_, index, kept| {
        sink(index, kept).map_err(RenderError::Sink)
    })?;
    // The anchor the read was given, or the one a chunk set ([`Read::anchor`]).
    Ok(work.anchor.take())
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
    render_plan_with_offset(scheduler, engine, chunks, seeds, judge, opts, obs, output, 0)
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn render_plan_with_offset(
    scheduler: &mut dyn Scheduler,
    engine: &mut dyn Engine,
    chunks: &[PlannedChunk],
    seeds: &dyn SeedSource,
    judge: &mut dyn Judge,
    opts: &RenderOptions,
    obs: &mut Observers<'_>,
    output: Output<'_>,
    index_offset: usize,
) -> Result<Read, RenderError> {
    if !chunks.is_empty() {
        let last = index_offset
            .checked_add(chunks.len() - 1)
            .ok_or_else(|| EngineError("chunk index overflow".into()))?;
        u32::try_from(last).map_err(|_| EngineError("chunk index exceeds engine request range".into()))?;
    }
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
    // `auto` is settled here, once the plan and the output are known (#1158): the first chunk streams by frame only
    // into a raw stream with no read progress, and only where the engine's rate predicts no silence.
    let settled;
    let opts = if opts.stream_unit == crate::variants::AUTO_STREAM_UNIT {
        // A capped read is cut where a kept chunk reaches the cap, so it streams by chunk.
        let frames_ok = obs.on_progress.is_none()
            && opts.max_read_s.is_none()
            && matches!(
                output,
                Output::Stream {
                    level: StreamMode::Raw,
                    ..
                }
            );
        settled = RenderOptions {
            stream_unit: auto_stream_unit(engine, opts, chunks, frames_ok).into(),
            ..opts.clone()
        };
        &settled
    } else {
        opts
    };
    check_contract(engine, opts)?;
    if opts.max_read_s.is_some() && opts.frame_streams() {
        return Err(RenderError::Refused(crate::options::Refusal::new(
            "render.max_read_s",
            "a capped read is cut where a kept chunk reaches the cap, and a chunk streamed by frame is heard before \
             it is kept: stream by chunk",
        )));
    }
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
    if obs.on_progress.is_some()
        && (opts.frame_streams()
            || !matches!(
                output,
                Output::Stream {
                    level: StreamMode::Raw,
                    ..
                }
            ))
    {
        return Err(RenderError::Refused(crate::options::Refusal::new(
            "render.stream_unit",
            "read progress requires a raw chunk stream",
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
    let engine_anchors = engine.capabilities().chunk_reference;
    check_layer_hooks(engine, obs)?;
    begin_read(engine, opts.read_language.as_deref())?;
    let n = chunks.len();
    // A live plan's streamed read holds the silence it cannot avoid at the marks between its chunks, planned again as
    // each piece arrives (#1003). A read returned whole, or streamed by frame, holds nothing, so its samples are
    // unchanged.
    let began = std::time::Instant::now();
    let now_s = || match &opts.clock.0 {
        Some(clock) => clock(),
        None => began.elapsed().as_secs_f64(),
    };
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
        index_offset,
        seeds,
        judge: &mut *judge,
        opts,
        obs: &mut *obs,
        stop_on_abort,
        frame_out,
        frame_next: &frame_next,
        frame_active: &frame_active,
        batches: Vec::new(),
        batch_decode: None,
        live: stream.borrow().is_some(),
        opening: None,
        anchoring: opts.anchor && engine_anchors,
        anchor: given_anchor(opts.anchor && engine_anchors, opts),
    };
    work.opening = Auto::live_opening(&work);
    // A live plan's streamed read holds the silence it cannot avoid at the marks between its chunks, planned again as
    // each piece arrives (#1003), on the opening the scheduler draws by. A read returned whole, or streamed by frame,
    // holds nothing, so its samples are unchanged.
    let mut holds = match work.opening {
        Some((rows, alone)) if opts.pause_holds && stream.borrow().is_some() && !opts.frame_streams() => {
            let pieces = crate::planning::Piece::of_plan(&profile, chunks);
            crate::planning::LiveHolds::new(&pieces, &profile.stream_rate, rows, alone)
        }
        _ => None,
    };
    // Join as each chunk is kept, in plan order, whatever order the scheduler draws in.
    // Where a capped read ends (`max_read_s`): set by the chunk that reaches the cap, which then stops the scheduler.
    let capped = std::cell::Cell::new(false);
    let mut keep = |obs: &mut Observers<'_>, i: usize, mut kept: KeptChunk| -> Result<(), RenderError> {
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
        // The holds before and after this piece, from when it arrived (#1003).
        let (lead_s, hold_s) = match holds.as_mut() {
            Some(h) if kept.sample_rate > 0 => {
                let speech_s = kept.samples.len() as f64 / f64::from(kept.sample_rate);
                h.on_piece(i, now_s(), speech_s)
            }
            _ => (0.0, 0.0),
        };
        let held = |seconds: f64| (seconds.max(0.0) * f64::from(kept.sample_rate)).round() as usize;
        // What the marks cannot absorb is held before the first piece.
        let lead_from = samples.len();
        if i == 0 && lead_s > 0.0 {
            samples.resize(samples.len() + held(lead_s), 0.0);
        }
        // A capped read keeps what fits: the chunk that reaches the cap is cut there and is the last.
        let cap = opts
            .max_read_s
            .map(|s| (s * f64::from(kept.sample_rate)).round() as usize);
        let mut capped_here = false;
        if let Some(cap) = cap {
            let room = cap.saturating_sub(samples.len());
            if kept.samples.len() >= room {
                kept.samples.truncate(room);
                capped_here = true;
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
        let trailing_hold_samples = if i + 1 < n && !capped_here { held(hold_s) } else { 0 };
        if i + 1 < n && !capped_here {
            let mut gap = gap_samples(&profile, &c.punct, c.last_in_para, sample_rate) + trailing_hold_samples;
            // A gap that reaches the cap ends the read there too.
            if let Some(cap) = cap {
                let room = cap.saturating_sub(samples.len());
                if gap >= room {
                    gap = room;
                    capped_here = true;
                }
            }
            samples.resize(samples.len() + gap, 0.0);
        }
        let is_last = i + 1 == n || capped_here;
        if obs.cancel.is_some_and(|signal| signal.is_cancelled()) {
            return Err(RenderError::Stopped);
        }
        // A chunk streamed by frame has had its samples handed out already: only its gap is left.
        let from = if (i == 0 || opts.all_frame_streams()) && opts.frame_streams() {
            span.1
        } else {
            lead_from
        };
        if let Some(s) = stream.as_mut().filter(|_| from < samples.len() || from == start) {
            if let Some(progress) = obs.on_progress.as_mut() {
                progress(ReadProgress::Piece {
                    index: i,
                    trailing_hold_samples,
                    sample_rate,
                });
                if obs.cancel.is_some_and(|signal| signal.is_cancelled()) {
                    return Err(RenderError::Stopped);
                }
            }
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
                (span.1, samples.len()),
                boundary.sentence_end,
                boundary.paragraph_end,
                is_last,
                last.judgement.verdict == Some(Verdict::Silent),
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
            frames_generated: kept.frames(),
            timings: kept.timings,
            stage_timings: kept.stage_timings,
            trim_lead_samples: kept.trim_lead_samples,
            trim_tail_samples: kept.trim_tail_samples,
            trim_applied: kept.trim_applied,
            first_draw_defect: first.verdict,
            final_defect: last.judgement.verdict,
            s_per_char: last.judgement.s_per_char,
            first_s_per_char: first.s_per_char,
            span,
            stop: last.stop,
        });
        if capped_here {
            // Ends the scheduler: no later chunk is drawn, and the read is returned as it stands.
            capped.set(true);
            return Err(RenderError::Stopped);
        }
        Ok(())
    };
    let ran = scheduler.resolve(&mut work);
    if let Some(f) = work.obs.on_start.as_mut() {
        f(ran);
    }
    let opening = work.opening;
    let predict = || {
        opening.map(|(rows, alone)| {
            let pieces = crate::planning::Piece::of_plan(&profile, chunks);
            crate::planning::predict_playback(&pieces, &profile.stream_rate, rows, alone)
        })
    };
    let mut prediction = None;
    if let Some(progress) = work.obs.on_progress.as_mut() {
        if work.obs.cancel.is_some_and(|signal| signal.is_cancelled()) {
            return Err(RenderError::Stopped);
        }
        prediction = predict();
        progress(ReadProgress::Plan {
            chunks: n,
            predicted_generation_end_ms: prediction.as_ref().map(|p| (p.generated_s() * 1_000.0).round() as u64),
        });
        if work.obs.cancel.is_some_and(|signal| signal.is_cancelled()) {
            return Err(RenderError::Stopped);
        }
    }
    match scheduler.run(&mut work, &mut keep) {
        Err(RenderError::Stopped) if capped.get() => {}
        r => r?,
    }
    let batches = std::mem::take(&mut work.batches);
    let batch_decode = work.batch_decode;
    let anchor = work.anchor.take();
    let planned_ready_s = if opts.measure_timings {
        prediction.or_else(predict).map(|p| p.ready_s)
    } else {
        None
    };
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
        batch_decode,
        planned_ready_s,
        anchor,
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
    #[allow(clippy::too_many_arguments)]
    fn complete(
        &mut self,
        chunk: usize,
        text: &str,
        (speech_end, end): (usize, usize),
        sentence_end: bool,
        paragraph_end: bool,
        end_of_input: bool,
        not_spoken: bool,
    ) -> Result<(), RenderError> {
        if let StreamSink::Boundaries(sink) = &mut self.sink {
            sink(BoundaryStreamEvent::ChunkComplete {
                chunk,
                text,
                speech_end,
                end,
                sentence_end,
                paragraph_end,
                end_of_input,
                not_spoken,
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
