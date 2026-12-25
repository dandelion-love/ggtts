//! The engine glue every binding shares: the C-ABI (`ggtts-ffi`, and Kotlin over it) and Python (`ggtts-py`) both
//! load, refuse, render and guard through this module, so the two cannot drift.
//!
//! * **Loading** ([`open`]): an engine by name, with a Qwen3-TTS speaker and style instruction, a device, and the
//!   pinned default model files resolved from the cache as `ggtts-render` resolves them. Every refusal comes before any
//!   text is rendered, and a setting an engine does not take is refused before any file is read.
//! * **Rendering** ([`render`], [`render_stream`]): one paragraph per non-empty line, through the story path, with the
//!   options built from a seed and the loaded instruction ([`options`]).
//! * **The guard** ([`guard`], [`with_engine`]): a panic is a code and a message, never an unwind; an engine that is
//!   rendering is [`ERR_BUSY`] to a second call, never a deadlock; an engine that panicked is never used again.
//!
//! What stays in each binding is what only it has: the C-ABI's strings, struct versions and handle registry; Python's
//! handle object, its arguments and its module. Where the two bindings word a refusal differently (each names its own
//! argument), the difference is a field of [`Wording`], so it is stated once rather than found by comparing copies.

use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, TryLockError};

use ggtts_core::capabilities::Capabilities;
use ggtts_core::engine::Engine;
use ggtts_core::hooks::Hooks;
use ggtts_core::languages;
use ggtts_core::options::{self, Options};
use ggtts_core::pipeline::{
    render_plan, render_story, render_story_streamed, DurationJudge, Observers, Output, RenderError, RenderOptions,
    StorySeeds, StreamMode, StreamPiece,
};
use ggtts_core::trace::{emit_header, Events, Header, JsonlEvents, NullEvents};
use ggtts_models::{Cache, Fetch, ModelFile};

static NEXT_TIMING_READ_ID: AtomicU64 = AtomicU64::new(1);

/// How a failed read ends in the log: a user stop (the callback returned false) is `stopped`, a cancel signal is
/// `cancelled`, anything else `failed`.
fn outcome(e: &RenderError, cancelled: bool) -> &'static str {
    match e {
        RenderError::Stopped => "cancelled",
        RenderError::Sink(m) if m == STOPPED => {
            if cancelled {
                "cancelled"
            } else {
                "stopped"
            }
        }
        _ => "failed",
    }
}

// The GGUF header reader `ggtts-render` and the C-ABI use to pick the engine for `"engine": "auto"`.
#[path = "../../ggtts-cli/src/gguf_arch.rs"]
#[allow(dead_code)]
mod gguf_arch;

/// The codes, the C-ABI's (`ggtts.h`): success.
pub const OK: i32 = 0;
/// A NULL, non-UTF-8 or out-of-range argument; a setting the engine does not take; empty or punctuation-only text.
pub const ERR_ARG: i32 = -1;
/// No such engine: never loaded, closed, or dropped after a panic.
pub const ERR_HANDLE: i32 = -2;
/// The engine refused: a missing file, not a GGUF, an unknown engine or speaker, a failed download, a failed render.
pub const ERR_ENGINE: i32 = -3;
/// A panic inside ggtts, caught at the boundary.
pub const ERR_PANIC: i32 = -4;
/// The stream callback asked to stop.
pub const ERR_STOPPED: i32 = -5;
/// The engine is rendering: a call on it from its own stream callback, or from another thread meanwhile.
pub const ERR_BUSY: i32 = -6;

/// A code and a message.
pub type Fail = (i32, String);

/// The story id every binding render uses: the seed of each chunk is derived from it, the text and the seed given, so
/// a render is the same in every binding at the same seed.
pub const STORY: &str = "ggtts-binding";

/// The story seed's salt a binding render uses when given none (Python's and Kotlin's `DEFAULT_SEED`).
pub const DEFAULT_SEED: u64 = 20260905;

/// The CPU threads a load uses when given 0 or less.
pub const DEFAULT_THREADS: i32 = 4;

const STOPPED: &str = "stopped by the callback";

fn arg_err(msg: impl Into<String>) -> Fail {
    (ERR_ARG, msg.into())
}

thread_local! {
    /// The schema key of the last refusal of one option on this thread ([`refusal_err`]), until taken.
    static REFUSED_KEY: std::cell::RefCell<Option<String>> = const { std::cell::RefCell::new(None) };
}

/// A refusal of the one option `key`, as [`ERR_ARG`] with `msg`; the key is kept for [`take_refused_key`].
fn key_err(key: &str, msg: impl Into<String>) -> Fail {
    REFUSED_KEY.with(|k| *k.borrow_mut() = Some(key.to_string()));
    arg_err(msg)
}

/// An options refusal ([`options::Refusal`]) as [`ERR_ARG`], its message as every front end shows it and its schema key kept
/// for [`take_refused_key`].
pub fn refusal_err(r: options::Refusal) -> Fail {
    key_err(&r.key, r.to_string())
}

/// The schema key of the last refusal of one option on this thread, cleared by the taking: a front end clears it before
/// a call and takes it after one that failed with [`ERR_ARG`], so it never reports a key an earlier call left.
pub fn take_refused_key() -> Option<String> {
    REFUSED_KEY.with(|k| k.borrow_mut().take())
}

/// The schema key a failed call refused: the key of the refusal of one option ([`refusal_err`]) when the call failed
/// with [`ERR_ARG`] and its message is that refusal's (`"key: ..."`), else `None`. The message check keeps a key
/// recorded by a refusal the call recovered from off a later, unrelated argument error. `$` (a document that is not
/// JSON, or not an object) is the whole document, not one option, so it is `None` too.
pub fn refused_key(code: i32, msg: &str, key: Option<String>) -> Option<String> {
    key.filter(|k| code == ERR_ARG && !k.is_empty() && k != "$" && msg.starts_with(&format!("{k}: ")))
}

/// [`guard`] that also gives the schema key a failure refused ([`refused_key`]): the key is cleared before `f` runs
/// and taken after, on this thread, so it is never one an earlier call left.
pub fn guard_keyed<T>(f: impl FnOnce() -> Result<T, Fail>) -> Result<T, (Fail, Option<String>)> {
    take_refused_key();
    let result = guard(f);
    let key = take_refused_key();
    result.map_err(|(code, msg)| {
        let key = refused_key(code, &msg, key);
        ((code, msg), key)
    })
}

fn engine_err(msg: impl Into<String>) -> Fail {
    (ERR_ENGINE, msg.into())
}

/// A Qwen3-TTS load failure, as [`engine_err`], except for two refusals of one option ([`key_err`]):
/// - a codec runtime that cannot run here (the LiteRT decoder's errors, `load.codec_runtime litert-gpu: ...`: no GPU
///   accelerator, a library or decoder file missing or unusable) is `load.codec_runtime`'s, so a front end can offer
///   the ggml decoder instead (#758). Its message reads `load.codec_runtime: litert-gpu: ...`.
/// - a language the model does not have ([`ggtts_core::languages`]) is `load.language`'s.
#[cfg_attr(not(feature = "ggml"), allow(dead_code))]
fn qwen_load_err(msg: String) -> Fail {
    const KEY: &str = "load.codec_runtime";
    if is_language_refusal(&msg) {
        return key_err(languages::OPTION, msg);
    }
    match msg.strip_prefix(KEY).and_then(|rest| rest.strip_prefix(' ')) {
        Some(rest) if rest.starts_with("litert-") => key_err(KEY, format!("{KEY}: {rest}")),
        _ => engine_err(msg),
    }
}

/// Whether `msg` is a refusal of `load.language` ([`ggtts_core::languages`]).
#[cfg_attr(not(feature = "ggml"), allow(dead_code))]
fn is_language_refusal(msg: &str) -> bool {
    msg.strip_prefix(languages::OPTION)
        .is_some_and(|rest| rest.starts_with(": "))
}

/// The message of a caught panic.
pub fn panic_message(p: &(dyn std::any::Any + Send)) -> String {
    let msg = p
        .downcast_ref::<&str>()
        .map(|s| s.to_string())
        .or_else(|| p.downcast_ref::<String>().cloned())
        .unwrap_or_else(|| "a panic with no message".into());
    format!("panic inside ggtts: {msg}")
}

/// Run `f`, turning a panic into [`ERR_PANIC`] with its message.
pub fn guard<T>(f: impl FnOnce() -> Result<T, Fail>) -> Result<T, Fail> {
    catch_unwind(AssertUnwindSafe(f)).unwrap_or_else(|p| Err((ERR_PANIC, panic_message(p.as_ref()))))
}

/// Where the graphs run.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Device {
    #[default]
    Cpu,
    /// The first CUDA device. Needs a build with the `cuda` feature; another build refuses it when loading.
    Cuda,
}

impl Device {
    /// `cpu` or `cuda`; anything else is `None`, which each binding refuses in its own words.
    pub fn from_name(s: &str) -> Option<Self> {
        match s {
            "cpu" => Some(Device::Cpu),
            "cuda" => Some(Device::Cuda),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Device::Cpu => "cpu",
            Device::Cuda => "cuda",
        }
    }
}

/// An engine and the style instruction its renders carry. `Engine` has no `Send` bound and the real engines are not
/// `Send` to the compiler (raw ggml pointers; Kitten-TTS 2 shares its backend through `Rc`), so a `Held` is built in
/// one of two ways only: [`Held::checked`], where the compiler proves the engine `Send`, or `Held::assume_send`, whose
/// every caller (in [`open`]) argues it for that one engine.
pub struct Held {
    engine: Box<dyn Engine>,
    instruction: Option<String>,
    /// The engine panicked: it is never used again.
    dead: bool,
}

impl Held {
    /// Any engine the compiler proves `Send`, with the instruction its renders carry (`None` for none).
    pub fn checked(e: Box<dyn Engine + Send>, instruction: Option<&str>) -> Self {
        Held {
            engine: e,
            instruction: instruction.map(String::from),
            dead: false,
        }
    }

    /// # Safety
    /// The engine may be moved to another thread whole and used there by one thread at a time: nothing in it is tied
    /// to the thread that made it, and nothing it shares (an `Rc`, a pointer) is reachable from outside it.
    #[cfg_attr(not(feature = "ggml"), allow(dead_code))]
    unsafe fn assume_send(e: Box<dyn Engine>, instruction: Option<&str>) -> Self {
        Held {
            engine: e,
            instruction: instruction.map(String::from),
            dead: false,
        }
    }

    /// The engine, to read its info.
    pub fn engine(&self) -> &dyn Engine {
        self.engine.as_ref()
    }
}

// SAFETY: every `Held` is `Send` by the compiler's proof or by its constructor's per-engine argument (above), and its
// engine is used under its own mutex, one call at a time.
unsafe impl Send for Held {}

/// An engine behind its own lock, as a binding keeps it.
pub type Slot = Arc<Mutex<Held>>;

/// The slot for a loaded engine.
pub fn slot(held: Held) -> Slot {
    Arc::new(Mutex::new(held))
}

/// Why [`with_engine`] did not run: each binding words these with its own handle.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unusable {
    /// Another call holds the engine: it is rendering.
    Busy,
    /// The engine's lock is poisoned.
    Poisoned,
    /// The engine panicked in an earlier call.
    Panicked,
}

/// Run `f` on the engine in `slot`, with the instruction it was loaded with. The engine's lock is taken with
/// `try_lock`, so a second call while it renders is `unusable(Busy)`, never a deadlock. A panic inside `f` is caught:
/// the engine is marked dead (every later call is `unusable(Panicked)`), `on_panic` runs so the binding can drop its
/// reference, and the result is [`ERR_PANIC`] with the panic's message. `on_panic` runs while the engine's lock is
/// held, so it must not wait on that lock.
pub fn with_engine<T>(
    slot: &Slot,
    unusable: impl FnOnce(Unusable) -> Fail,
    on_panic: impl FnOnce(),
    f: impl FnOnce(&mut dyn Engine, Option<&str>) -> Result<T, Fail>,
) -> Result<T, Fail> {
    let mut held = match slot.try_lock() {
        Ok(h) => h,
        Err(TryLockError::WouldBlock) => return Err(unusable(Unusable::Busy)),
        // Nothing panics while the lock is held (a panic is caught inside it), but a poisoned lock is never used.
        Err(TryLockError::Poisoned(_)) => return Err(unusable(Unusable::Poisoned)),
    };
    if held.dead {
        return Err(unusable(Unusable::Panicked));
    }
    let h = &mut *held;
    match catch_unwind(AssertUnwindSafe(|| f(h.engine.as_mut(), h.instruction.as_deref()))) {
        Ok(r) => r,
        Err(p) => {
            let msg = panic_message(p.as_ref());
            // A call that took the slot before the binding dropped it sees the engine dead, and never uses it.
            held.dead = true;
            on_panic();
            Err((ERR_PANIC, msg))
        }
    }
}

/// Text to the story path's chunks: one paragraph per non-empty line. Empty and punctuation-only text is refused here,
/// before the engine generates anything.
pub fn plan(engine: &dyn Engine, text: &str) -> Result<Vec<ggtts_core::text::PlannedChunk>, Fail> {
    plan_with(engine.profile(), text)
}

/// [`plan`] with a given chunking profile: a render document's ([`Options::chunk_profile`]).
pub fn plan_with(
    profile: &ggtts_core::profile::Profile,
    text: &str,
) -> Result<Vec<ggtts_core::text::PlannedChunk>, Fail> {
    let mut planner = ggtts_core::planning::StoryPlanner::new(*profile, text);
    let mut chunks = Vec::new();
    while let Some(paragraph) = planner
        .next_paragraph(profile.story_ceiling)
        .map_err(|e| arg_err(e.to_string()))?
    {
        chunks.extend(paragraph);
    }
    if chunks.is_empty() {
        return Err(arg_err("text is empty"));
    }
    Ok(chunks)
}

/// The story options: the seed as the salt, and the instruction the engine was loaded with (`None` renders exactly as
/// before instructions existed).
pub fn options(engine: &dyn Engine, seed: u64, instruction: Option<&str>) -> RenderOptions {
    RenderOptions {
        seed_salt: seed.to_string(),
        instruction: instruction.map(String::from),
        ..RenderOptions::for_profile(engine.profile())
    }
}

fn render_error(e: RenderError) -> Fail {
    match e {
        // Only the loaded model knows which languages it has, so this refusal of an option comes from the pipeline and
        // not from the check before it. It carries its key like the others do.
        RenderError::Refused(r) if r.key == "render.read_language" => refusal_err(r),
        RenderError::Stopped => (ERR_STOPPED, "render cancelled".into()),
        RenderError::CancelUnsupported => (ERR_ARG, "cancellable generation is unsupported".into()),
        RenderError::Sink(m) if m == STOPPED => (ERR_STOPPED, "the stream callback asked to stop".into()),
        other => engine_err(other.to_string()),
    }
}

/// Render `text` to mono f32 samples and their rate.
pub fn render(
    engine: &mut dyn Engine,
    text: &str,
    seed: u64,
    instruction: Option<&str>,
) -> Result<(Vec<f32>, u32), Fail> {
    let chunks = plan(engine, text)?;
    let opts = options(engine, seed, instruction);
    let read = render_story(engine, STORY, &chunks, &opts).map_err(render_error)?;
    Ok((read.samples, read.sample_rate))
}

/// Render `text`, handing each kept chunk's piece (samples and rate) to `on_piece` before the level step and before
/// the next chunk is generated. `on_piece` returns false to stop: the render then ends with [`ERR_STOPPED`]. Text that
/// cannot be rendered is refused before the first piece.
pub fn render_stream(
    engine: &mut dyn Engine,
    text: &str,
    seed: u64,
    instruction: Option<&str>,
    on_piece: &mut dyn FnMut(&[f32], u32) -> bool,
) -> Result<(), Fail> {
    let chunks = plan(engine, text)?;
    let opts = options(engine, seed, instruction);
    let mut sink = |p: ggtts_core::pipeline::StreamPiece<'_>| {
        if on_piece(p.samples, p.sample_rate) {
            Ok(())
        } else {
            Err(STOPPED.to_string())
        }
    };
    render_story_streamed(engine, STORY, &chunks, &opts, &mut NullEvents, &mut sink)
        .map(|_| ())
        .map_err(render_error)
}

// ── options documents ──

/// Why a binding refuses the option `key` in a document, or `None` when it takes it: in a load document (`at_load`)
/// the load section and the render defaults; in a render document the render, the trace and the stream.
pub fn document_refusal(key: &str, at_load: bool) -> Option<&'static str> {
    let (section, name) = key.split_once('.').unwrap_or((key, ""));
    let why = match (section, name) {
        ("load", "kitten_full_head") => {
            "the kitten-tts-2 engine reads GGTTS_KITTEN_FULL_HEAD=1 from the environment itself: a binding takes no \
             option for it"
        }
        ("load", _) if at_load => return None,
        ("load", _) => "a load option: it is fixed when the engine loads, so give it in the load document",
        ("render", "text" | "story") => "the text is the render's own argument",
        ("render", "seed") if at_load => "a seed is per render: give it in the render document",
        ("render", "measure_timings") | ("observe", "timing_report" | "duration_report") => {
            "a binding returns the samples, not timings or reports"
        }
        // The level reaches the subscriber the front end installed (`crate::log`); it is the process's, so it is set
        // when an engine loads.
        ("observe", "log_level") if at_load => return None,
        ("observe", "log_level") => "the log level is the process's: give it in the load document",
        ("observe", "log_format") => {
            "a binding's log goes to its platform's own log (logcat, Python's logging, the host's subscriber),              which owns the format"
        }
        ("observe", "trace" | "trace_level") if at_load => "a trace is per render: give it in the render document",
        ("observe", "trace" | "trace_level") => return None,
        ("observe", "codes" | "layer_stats" | "layer_stats_layers" | "feedback_page") => {
            "a binding hands the PCM to its caller and writes no file"
        }
        ("observe", _) => "instruments are out-of-process programs the CLI runs on a finished file",
        ("output", "out" | "stream_format") => "a binding hands the PCM to its caller and writes no file",
        ("output", "adaptive_buffer_ms" | "playback_prebuffer_ms") => {
            "a playback sink owns buffering; this surface does not play audio"
        }
        ("output", "stream" | "stream_raw" | "stream_level_seconds") if at_load => {
            "a stream is per render: give it in the render document"
        }
        ("output", "stream" | "stream_raw" | "stream_level_seconds") => return None,
        ("book", _) => "ggtts-book's own options",
        ("render", "judge") => {
            "the ASR judge starts a Python process beside the render: judge with ggtts-render --story or ggtts-book"
        }
        ("render", _) => return None,
        _ => "not an option of a binding",
    };
    Some(why)
}

/// Refuses an option a binding does not take in this document ([`document_refusal`]), a stream other than
/// `"levelled"` or `"raw"`, and a level hold on a raw stream, as [`ERR_ARG`] naming the option. A load document that
/// passes and names `observe.log_level` sets the process's log level ([`crate::log::set_level`]): every binding's load
/// makes this check, so every binding carries the level.
pub fn check_document(o: &Options, at_load: bool) -> Result<(), Fail> {
    for key in o.marks.sources.keys() {
        if let Some(why) = document_refusal(key, at_load) {
            return Err(key_err(key, format!("{key}: {why}")));
        }
    }
    match o.output.stream.as_deref() {
        None | Some("raw" | "levelled") => {}
        Some(other) => {
            return Err(key_err(
                "output.stream",
                format!(
                    "output.stream: a binding streams to its callback: \"levelled\" (the default) levels the pieces \
                     as ggtts-render --stream does, \"raw\" hands them over before the level step; not {other:?}"
                ),
            ))
        }
    }
    if o.output.stream_level_seconds.is_some() && matches!(stream_mode(o), StreamMode::Raw) {
        return Err(key_err(
            "output.stream_level_seconds",
            "output.stream_level_seconds: a raw stream has no level step to hold",
        ));
    }
    if at_load {
        if let Some(name) = o.observe.log_level.as_deref() {
            let level = ggtts_core::logging::Level::parse(name).ok_or_else(|| {
                key_err(
                    "observe.log_level",
                    format!("observe.log_level: error, warn, info, debug or trace, not {name:?}"),
                )
            })?;
            crate::log::set_level(level);
        }
    }
    Ok(())
}

/// The stream a binding's document asks for, as `ggtts-render --stream` reads its flags: the pieces before the level
/// step when `output.stream` is `"raw"` or `output.stream_raw` is set, else levelled with one gain from the first
/// `output.stream_level_seconds` ([`ggtts_core::stream::DEFAULT_HOLD_S`] when not given). `stream_raw` makes any
/// stream raw, `"levelled"` included, as `ggtts-render --stream FILE --stream-raw` does: `output.stream` says that
/// the call streams, and `stream_raw` how. The pipeline applies it ([`render_plan`]'s [`Output::Stream`]); no front
/// end levels a stream itself.
pub fn stream_mode(o: &Options) -> StreamMode {
    if o.output.stream.as_deref() == Some("raw") || o.output.stream_raw {
        StreamMode::Raw
    } else {
        StreamMode::Levelled {
            hold_s: o
                .output
                .stream_level_seconds
                .unwrap_or(ggtts_core::stream::DEFAULT_HOLD_S),
        }
    }
}

/// Refuses a value a binding was given twice, once as its own argument and once in its options document, naming
/// both: each `(argument, key)` pair whose argument was given and whose key the document `o` gives. Neither wins
/// over the other, so the caller says which it meant.
pub fn refuse_given_twice(o: &Options, given: &[(&str, &str)]) -> Result<(), Fail> {
    for (argument, key) in given {
        if o.marks.sources.contains_key(*key) {
            return Err(refusal_err(options::Refusal {
                key: (*key).to_string(),
                message: format!("given twice, as the argument {argument} and in the options document: give it once"),
            }));
        }
    }
    Ok(())
}

/// The options of a story's render an exact seed cannot be given with, and why.
const EXACT_SEED_EXCLUDES: [(&str, &str); 6] = [
    (
        "render.seed_salt",
        "render.seed renders one chunk at that seed, and render.seed_salt salts a story's seeds (the render call's \
         seed argument is the salt): give one",
    ),
    (
        "render.redraw",
        "render.seed renders one draw and keeps it: redraws are a story's",
    ),
    (
        "render.edge_s",
        "render.seed keeps its one draw whole, untrimmed: an edge is a story's",
    ),
    (
        "render.chunk_ceiling",
        "render.seed renders the text as one chunk, unplanned: chunking is a story's",
    ),
    (
        "render.split_at_sentence_end",
        "render.seed renders the text as one chunk, unplanned: chunking is a story's",
    ),
    (
        "render.first_chunk_ceiling",
        "render.seed renders the text as one chunk, unplanned: chunking is a story's",
    ),
];

/// What an exact seed (`render.seed`: one chunk, one draw, kept whole) cannot be given with, refused under
/// `render.seed`: a story seed's salt (the call's own `seed` argument is one), redraws, and an edge to trim to.
fn refuse_with_exact_seed(o: &Options) -> Result<(), Fail> {
    for (key, message) in EXACT_SEED_EXCLUDES {
        if o.marks.sources.contains_key(key) {
            return Err(key_err("render.seed", format!("render.seed: {message}")));
        }
    }
    Ok(())
}

/// The engine a load document names: `auto` is the model file's GGUF architecture, or `qwen3-tts` when it gives no
/// model, as `ggtts-render` resolves it.
pub fn document_engine(o: &Options) -> Result<String, Fail> {
    if let Some(release) = select_release(&o.load.engine, o.load.model.as_deref())? {
        return Ok(release.engine.to_string());
    }
    match (o.load.engine.as_str(), &o.load.model) {
        ("auto", Some(m)) => {
            gguf_arch::architecture(m).map_err(|e| engine_err(format!("load.model {}: {e}", m.display())))
        }
        ("auto", None) => Ok("qwen3-tts".to_string()),
        (e, _) => Ok(e.to_string()),
    }
}

/// The render defaults a load document gives: its render section, marked as given where the document gave it, so a
/// render document laid over them ([`layer_render`]) replaces only what it gives itself.
pub fn render_defaults(o: &Options) -> Options {
    let mut kept = Options {
        render: o.render.clone(),
        ..Options::default()
    };
    kept.marks.sources = o
        .marks
        .sources
        .iter()
        .filter(|(k, _)| k.starts_with("render."))
        .map(|(k, s)| (k.clone(), *s))
        .collect();
    kept
}

/// Set the install up for the device from an options document (#830): the request it makes
/// ([`crate::profile::Configure::from_options`]) through [`crate::profile::configure`], the one step every front end
/// runs, with `fetch`. The report, as JSON text. An option configure does not take, and a profile that is not one,
/// are [`ERR_ARG`] with their key; a download or a cache that fails is [`ERR_ENGINE`].
pub fn configure_document(json: &str, fetch: &dyn Fetch) -> Result<String, Fail> {
    let o = Options::from_json(json).map_err(refusal_err)?;
    let req = crate::profile::Configure::from_options(&o).map_err(|(k, m)| key_err(&k, m))?;
    crate::profile::configure(&req, fetch, &mut |_| {})
        .map(|r| r.to_string())
        .map_err(|e| {
            if e.starts_with("load.profile") {
                key_err("load.profile", e)
            } else {
                (ERR_ENGINE, e)
            }
        })
}

/// What a held engine's renders resolve a steering URL with ([`crate::resolve_steer`]): its load's `load.offline`
/// and `load.cache_dir`. A render document cannot give load options, so each binding keeps these per engine from the
/// load, whatever form the load took (a document, a struct, keyword arguments), and lays them into every render.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LoadCache {
    pub offline: bool,
    pub cache_dir: Option<PathBuf>,
}

impl LoadCache {
    /// The load's settings, from the options it loaded with.
    pub fn of(o: &Options) -> Self {
        LoadCache {
            offline: o.load.offline,
            cache_dir: o.load.cache_dir.clone(),
        }
    }

    /// Lays the settings into a render's options, before [`render_document`] resolves a steering URL with them.
    pub fn apply(&self, o: &mut Options) {
        o.load.offline = self.offline;
        o.load.cache_dir.clone_from(&self.cache_dir);
    }
}

/// A render document laid over a load's render defaults ([`render_defaults`]): what the document gives wins. A
/// document that gives `render.seed` (one chunk at an exact seed) is laid over the defaults less those of a story's
/// render that an exact draw has no use for (its seed salt, redraws and edge): a load document's defaults are for
/// stories, and never refuse an exact seed. The render document's own are refused ([`render_document`]).
pub fn layer_render(defaults: &Options, doc: Options) -> Result<Options, Fail> {
    let mut defaults = defaults.clone();
    if doc.render.seed.is_some() {
        // Value and mark together, from the one list, so a key added to it cannot keep its value.
        for (key, _) in EXACT_SEED_EXCLUDES {
            let r = &mut defaults.render;
            match key {
                "render.seed_salt" => r.seed_salt = None,
                "render.redraw" => r.redraw = None,
                "render.edge_s" => r.edge_s = None,
                "render.chunk_ceiling" => r.chunk_ceiling = None,
                "render.split_at_sentence_end" => r.split_at_sentence_end = None,
                "render.first_chunk_ceiling" => r.first_chunk_ceiling = None,
                other => unreachable!("{other} is in EXACT_SEED_EXCLUDES with no reset here"),
            }
            defaults.marks.sources.remove(key);
        }
    }
    defaults.layer(doc).map_err(refusal_err)
}

/// A binding's render call as a render document: `options` (JSON; `None` is the empty document) read and checked
/// ([`check_document`]), the call's own `seed` as its `render.seed_salt` (refused when the document gives the salt
/// too, naming both), and `stream` deciding the stream: a stream call with a document streams as the document says,
/// levelled by default ([`stream_mode`]); a stream call with no document is the old call, the pieces before the
/// level step; a whole-read call refuses `output.stream`. The load's render defaults are not laid under it here.
pub fn render_request(options: Option<&str>, seed: Option<u64>, stream: bool) -> Result<Options, Fail> {
    let mut doc = match options {
        Some(json) => Options::from_render_json(json).map_err(refusal_err)?,
        None => Options::default(),
    };
    check_document(&doc, false)?;
    if let Some(seed) = seed {
        refuse_given_twice(&doc, &[("seed", "render.seed_salt")])?;
        doc.render.seed_salt = Some(seed.to_string());
        doc.marks
            .sources
            .insert("render.seed_salt".into(), options::Source::Document);
    }
    match (stream, doc.output.stream.is_some()) {
        (false, true) => {
            return Err(key_err(
                "output.stream",
                "output.stream: this call returns the whole read: stream with the binding's stream call",
            ))
        }
        (true, false) => {
            let mode = if options.is_none() { "raw" } else { "levelled" };
            doc.output.stream = Some(mode.into());
            doc.marks
                .sources
                .insert("output.stream".into(), options::Source::Document);
        }
        _ => {}
    }
    Ok(doc)
}

/// A stream's callback: a piece's samples and its rate; false stops the render.
pub type PieceSink<'a> = &'a mut dyn FnMut(&[f32], u32) -> bool;

/// Render `text` with an options value: the whole read, or, with `on_piece`, each kept chunk handed to it as the
/// document's stream mode says ([`stream_mode`]: levelled unless it asks for the pieces before the level step;
/// returning false stops the render with [`ERR_STOPPED`]); the whole read's samples and rate either way.
/// An option the engine does not support is refused ([`options::check`]) as [`ERR_ARG`] before anything is
/// rendered, and so is steering it cannot read. `observe.trace` writes the event stream, as `ggtts-render` does.
/// With only `render.seed_salt` and `render.instruction` set, this is [`render`] (and with `on_piece` and
/// `output.stream` `"raw"`, [`render_stream`]) sample for sample.
/// Callback receives borrowed evidence for the duration of the call; false stops the render.
pub type EvidenceSink<'a> = &'a mut dyn FnMut(ggtts_core::pipeline::StreamEvidencePiece<'_>) -> bool;

struct RenderCallbacks<'a> {
    on_piece: Option<PieceSink<'a>>,
    evidence: Option<EvidenceSink<'a>>,
    boundaries: Option<&'a mut dyn FnMut(ggtts_core::pipeline::BoundaryStreamEvent<'_>) -> bool>,
    timing: Option<&'a mut dyn FnMut(&str) -> bool>,
    progress: Option<ggtts_core::pipeline::ProgressObserver<'a>>,
    cancel: Option<&'a ggtts_core::cancel::CancelSignal>,
}

pub fn render_document(
    engine: &mut dyn Engine,
    text: &str,
    options: &Options,
    on_piece: Option<PieceSink<'_>>,
) -> Result<(Vec<f32>, u32), Fail> {
    render_document_inner(
        engine,
        text,
        options,
        RenderCallbacks {
            on_piece,
            evidence: None,
            boundaries: None,
            timing: None,
            progress: None,
            cancel: None,
        },
    )
}

/// A streaming document render with an explicit one-shot cancellation signal.
pub fn render_document_cancellable(
    engine: &mut dyn Engine,
    text: &str,
    options: &Options,
    on_piece: PieceSink<'_>,
    signal: &ggtts_core::cancel::CancelSignal,
) -> Result<(Vec<f32>, u32), Fail> {
    render_document_inner(
        engine,
        text,
        options,
        RenderCallbacks {
            on_piece: Some(on_piece),
            evidence: None,
            boundaries: None,
            timing: None,
            progress: None,
            cancel: Some(signal),
        },
    )
}

/// Stream raw pieces and a versioned timing trace for the same read. The timing
/// callback receives buffered canonical `ggtts-read-timing/1` JSON lines after
/// the render attempt, so timing observers cannot delay live piece callbacks.
/// Returning false stops trace reporting and returns stopped after audio delivery ends.
pub fn render_document_timing_cancellable(
    engine: &mut dyn Engine,
    text: &str,
    options: &Options,
    on_piece: PieceSink<'_>,
    on_timing: &mut dyn FnMut(&str) -> bool,
    signal: &ggtts_core::cancel::CancelSignal,
) -> Result<(Vec<f32>, u32), Fail> {
    if stream_mode(options) != StreamMode::Raw {
        return Err(key_err(
            "output.stream",
            "output.stream: timing trace requires raw streaming",
        ));
    }
    render_document_inner(
        engine,
        text,
        options,
        RenderCallbacks {
            on_piece: Some(on_piece),
            evidence: None,
            boundaries: None,
            timing: Some(on_timing),
            progress: None,
            cancel: Some(signal),
        },
    )
}

/// Render with the same timing events but without a cancellation signal.
pub fn render_document_timing(
    engine: &mut dyn Engine,
    text: &str,
    options: &Options,
    on_piece: PieceSink<'_>,
    on_timing: &mut dyn FnMut(&str) -> bool,
) -> Result<(Vec<f32>, u32), Fail> {
    if stream_mode(options) != StreamMode::Raw {
        return Err(key_err(
            "output.stream",
            "output.stream: timing trace requires raw streaming",
        ));
    }
    render_document_inner(
        engine,
        text,
        options,
        RenderCallbacks {
            on_piece: Some(on_piece),
            evidence: None,
            boundaries: None,
            timing: Some(on_timing),
            progress: None,
            cancel: None,
        },
    )
}

/// Stream raw chunks and optionally report early progress and the completed timing trace.
pub fn render_document_progress<'a>(
    engine: &mut dyn Engine,
    text: &str,
    options: &Options,
    on_piece: PieceSink<'a>,
    on_timing: Option<&'a mut dyn FnMut(&str) -> bool>,
    on_progress: Option<ggtts_core::pipeline::ProgressObserver<'a>>,
    signal: Option<&'a ggtts_core::cancel::CancelSignal>,
) -> Result<(Vec<f32>, u32), Fail> {
    if stream_mode(options) != StreamMode::Raw {
        return Err(key_err(
            "output.stream",
            "output.stream: read progress requires raw streaming",
        ));
    }
    render_document_inner(
        engine,
        text,
        options,
        RenderCallbacks {
            on_piece: Some(on_piece),
            evidence: None,
            boundaries: None,
            timing: on_timing,
            progress: on_progress,
            cancel: signal,
        },
    )
}

/// Render using the evidence stream; evidence is provisional until this call succeeds.
pub fn render_document_evidence(
    engine: &mut dyn Engine,
    text: &str,
    options: &Options,
    sink: EvidenceSink<'_>,
) -> Result<(Vec<f32>, u32), Fail> {
    render_document_inner(
        engine,
        text,
        options,
        RenderCallbacks {
            on_piece: None,
            evidence: Some(sink),
            boundaries: None,
            timing: None,
            progress: None,
            cancel: None,
        },
    )
}

/// Incremental raw story rendering with a caller-supplied planning choice.
/// The caller may read live playback feedback as work is admitted. Output may
/// already have been delivered if later input is invalid.
pub fn render_document_incremental(
    engine: &mut dyn Engine,
    text: &str,
    options: &Options,
    signal: Option<&ggtts_core::cancel::CancelSignal>,
    next_ceiling: &mut dyn FnMut(usize) -> ggtts_core::planning::PlanningChoice,
    sink: &mut dyn FnMut(ggtts_core::pipeline::BoundaryStreamEvent<'_>) -> bool,
) -> Result<ggtts_core::incremental::IncrementalReport, Fail> {
    check_document(options, false)?;
    if options.render.seed.is_some() {
        return Err(key_err(
            "render.seed",
            "render.seed: incremental rendering needs story seeds",
        ));
    }
    if stream_mode(options) != StreamMode::Raw {
        return Err(key_err(
            "output.stream",
            "output.stream: incremental rendering requires raw streaming",
        ));
    }
    if options.observe != Default::default() {
        return Err(key_err("observe", "observe: incremental observation is not supported"));
    }
    let mut checked = options::check(options, &engine.capabilities())
        .map_err(refusal_err)?
        .options;
    crate::resolve_steer(&mut checked, &mut |_| {}).map_err(refusal_err)?;
    checked.read_steering().map_err(refusal_err)?;
    // Interactive playback needs early sentence-sized work. Preserve an
    // explicit caller choice and the engine's own sentence-mark vocabulary.
    checked.render.split_at_sentence_end.get_or_insert(true);
    let profile = checked.chunk_profile(engine.profile());
    let opts = checked.render_options(engine.profile()).map_err(refusal_err)?;
    let seeds = StorySeeds {
        story_id: STORY,
        salt: &opts.seed_salt,
    };
    let mut events = NullEvents;
    let mut hooks = Hooks::new();
    let mut obs = Observers::new(&mut events, &mut hooks);
    if let Some(signal) = signal {
        obs = obs.with_cancel(signal);
    }
    let mut accept = |event: ggtts_core::pipeline::BoundaryStreamEvent<'_>| {
        if sink(event) {
            Ok(())
        } else {
            Err(STOPPED.to_string())
        }
    };
    ggtts_core::incremental::render_incremental(
        engine,
        text,
        &profile,
        &seeds,
        &mut DurationJudge,
        &opts,
        &mut obs,
        next_ceiling,
        &mut accept,
    )
    .map_err(render_error)
}

/// Raw PCM and planned chunk boundaries, with the same one-shot cancellation signal.
pub fn render_document_boundaries_cancellable(
    engine: &mut dyn Engine,
    text: &str,
    options: &Options,
    sink: &mut dyn FnMut(ggtts_core::pipeline::BoundaryStreamEvent<'_>) -> bool,
    signal: &ggtts_core::cancel::CancelSignal,
) -> Result<(Vec<f32>, u32), Fail> {
    if stream_mode(options) != StreamMode::Raw {
        return Err(key_err(
            "output.stream",
            "output.stream: boundary events require raw streaming",
        ));
    }
    render_document_inner(
        engine,
        text,
        options,
        RenderCallbacks {
            on_piece: None,
            evidence: None,
            boundaries: Some(sink),
            timing: None,
            progress: None,
            cancel: Some(signal),
        },
    )
}

/// Stream kept-piece evidence with the same one-shot cancellation contract as the ordinary stream.
pub fn render_document_evidence_cancellable(
    engine: &mut dyn Engine,
    text: &str,
    options: &Options,
    sink: EvidenceSink<'_>,
    signal: &ggtts_core::cancel::CancelSignal,
) -> Result<(Vec<f32>, u32), Fail> {
    render_document_inner(
        engine,
        text,
        options,
        RenderCallbacks {
            on_piece: None,
            evidence: Some(sink),
            boundaries: None,
            timing: None,
            progress: None,
            cancel: Some(signal),
        },
    )
}

fn render_document_inner(
    engine: &mut dyn Engine,
    text: &str,
    options: &Options,
    callbacks: RenderCallbacks<'_>,
) -> Result<(Vec<f32>, u32), Fail> {
    let RenderCallbacks {
        on_piece,
        evidence,
        boundaries,
        timing: timing_sink,
        progress,
        cancel,
    } = callbacks;
    let exact_seed = options.render.seed;
    let chunks = match exact_seed {
        // One chunk at an exact seed, as `ggtts-render --text` renders it.
        Some(_) => {
            refuse_with_exact_seed(options)?;
            ggtts_core::pipeline::exact::chunks(text).map_err(refusal_err)?
        }
        // A read handed to a sink piece by piece is heard as it is made, so it is planned to play without gaps;
        // a read returned whole keeps the full-speed plan (#672).
        None => {
            let live = on_piece.is_some() || evidence.is_some() || boundaries.is_some();
            plan_with(
                &options.chunk_profile_for(engine.profile(), options.planning_mode(live)),
                text,
            )?
        }
    };
    let mut o = options::check(options, &engine.capabilities())
        .map_err(refusal_err)?
        .options;
    // A steering file named by URL is downloaded into the per-user cache first; a binding writes no log, so it is
    // silent, and a failure is the refusal of render.steer.
    crate::resolve_steer(&mut o, &mut |_| {}).map_err(refusal_err)?;
    o.read_steering().map_err(refusal_err)?;
    let mut opts = o.render_options(engine.profile()).map_err(refusal_err)?;
    let timing_enabled = timing_sink.is_some();
    // A timing trace takes whole chunks, so the planner is not left to pick frame streaming under it (#1158).
    if timing_enabled && opts.stream_unit == ggtts_core::variants::AUTO_STREAM_UNIT {
        opts.stream_unit = ggtts_core::variants::DEFAULT_STREAM_UNIT.into();
    }
    if timing_enabled && opts.frame_streams() {
        return Err(key_err(
            "render.stream_unit",
            "render.stream_unit: timing trace does not support frame streaming",
        ));
    }
    let read_id = timing_enabled.then(|| format!("r{}", NEXT_TIMING_READ_ID.fetch_add(1, Ordering::Relaxed)));
    let timing_started = timing_enabled.then(std::time::Instant::now);
    let timing_capacity = if timing_enabled { chunks.len() } else { 0 };
    let mut delivery_offsets_ms = Vec::with_capacity(timing_capacity);
    let mut callback_end_ms = Vec::with_capacity(timing_capacity);
    let mut delivered_piece_samples = Vec::with_capacity(timing_capacity);
    let mut delivery_stage_events = Vec::with_capacity(timing_capacity);
    let timing_sink = std::cell::RefCell::new(timing_sink);
    opts.measure_timings |= timing_enabled;
    if exact_seed.is_some() {
        ggtts_core::pipeline::exact::options(&mut opts);
    }
    let level = o.observe.trace_level.unwrap_or(1);
    // Creating the trace file empties it, so a read the model refuses for its language gets none, and an earlier read's
    // trace stays as it was. The render below refuses it, as any other, with its log and its timing events.
    let taken = ggtts_core::pipeline::begin_read(engine, opts.read_language.as_deref()).is_ok();
    let mut trace = match &o.observe.trace {
        Some(path) if taken => Some(JsonlEvents::new(
            std::fs::File::create(path).map_err(|e| arg_err(format!("observe.trace {}: {e}", path.display())))?,
            level,
        )),
        _ => None,
    };
    let mut null = NullEvents;
    let events: &mut dyn Events = match trace.as_mut() {
        Some(w) => w,
        None => &mut null,
    };
    if events.level() > 0 {
        let mut header = Header::for_engine(engine, level);
        header.set_reported(&options::record(&o, engine.info()));
        emit_header(events, &header);
    }
    // The start event waits for the scheduler the pipeline resolves (`auto`'s pick, #899); the sinks below and the
    // pipeline's start observer share the log, one at a time.
    let log = std::cell::RefCell::new(crate::log::ReadLog::begin(
        || options::record(&o, engine.info()),
        &engine.info().backend,
        &chunks,
    ));
    // A logged read measures its step times for the end event (#991): the timers are a clock read per component call.
    opts.measure_timings |= log.borrow().is_on();
    let mut on_start = |ran: &'static str| log.borrow_mut().started(ran);
    let mut hooks = Hooks::new();
    let mut obs = Observers::new(events, &mut hooks).with_on_start(&mut on_start);
    if let Some(signal) = cancel {
        obs = obs.with_cancel(signal);
    }
    if let Some(progress) = progress {
        obs = obs.with_progress(progress);
    }
    let story = StorySeeds {
        story_id: STORY,
        salt: &opts.seed_salt,
    };
    let given = exact_seed.map(ggtts_core::pipeline::exact::seeds);
    let seeds: &dyn ggtts_core::pipeline::SeedSource = match &given {
        Some(g) => g,
        None => &story,
    };
    let read = match (on_piece, evidence, boundaries) {
        (None, Some(f), None) => {
            let mut sink = |p: ggtts_core::pipeline::StreamEvidencePiece<'_>| {
                if cancel.is_some_and(|signal| signal.is_cancelled()) {
                    return Err(STOPPED.to_string());
                }
                log.borrow_mut().piece(p.samples.len(), p.sample_rate);
                if log.borrow_mut().hand(|| f(p)) {
                    Ok(())
                } else {
                    Err(STOPPED.to_string())
                }
            };
            let output = Output::StreamEvidence {
                sink: &mut sink,
                level: stream_mode(&o),
            };
            render_plan(engine, &chunks, seeds, &mut DurationJudge, &opts, &mut obs, output)
        }
        (None, None, None) => render_plan(
            engine,
            &chunks,
            seeds,
            &mut DurationJudge,
            &opts,
            &mut obs,
            Output::Whole,
        ),
        (Some(f), None, None) => {
            let mut sink = |p: StreamPiece<'_>| {
                if cancel.is_some_and(|signal| signal.is_cancelled()) {
                    return Err(STOPPED.to_string());
                }
                log.borrow_mut().piece(p.samples.len(), p.sample_rate);
                let offset_ms =
                    || timing_started.map(|origin| origin.elapsed().as_millis().min(u64::MAX as u128) as u64);
                let mut callback_start = None;
                let mut callback_end = None;
                let accepted = log.borrow_mut().hand(|| {
                    callback_start = offset_ms();
                    let accepted = f(p.samples, p.sample_rate);
                    callback_end = offset_ms();
                    accepted
                });
                if let Some((start, end)) = callback_start.zip(callback_end) {
                    delivery_offsets_ms.push(start);
                    callback_end_ms.push(end);
                    delivered_piece_samples.push(p.samples.len());
                    for (stage, duration_ms) in [("delivery", None), ("callback", Some(end - start))] {
                        delivery_stage_events.push(ggtts_core::read_timing::Event::PieceStage {
                            read_id: read_id.clone().expect("timing ID"),
                            piece_id: p.chunk.to_string(),
                            order: p.chunk as u32,
                            stage,
                            status: "observed",
                            offset_ms: Some(start),
                            duration_ms,
                        });
                    }
                }
                if accepted {
                    Ok(())
                } else {
                    Err(STOPPED.to_string())
                }
            };
            let output = Output::Stream {
                sink: &mut sink,
                level: stream_mode(&o),
            };
            render_plan(engine, &chunks, seeds, &mut DurationJudge, &opts, &mut obs, output)
        }
        (None, None, Some(f)) => {
            let mut sink = |event: ggtts_core::pipeline::BoundaryStreamEvent<'_>| {
                if cancel.is_some_and(|signal| signal.is_cancelled()) || !log.borrow_mut().hand(|| f(event)) {
                    Err(STOPPED.to_string())
                } else {
                    Ok(())
                }
            };
            render_plan(
                engine,
                &chunks,
                seeds,
                &mut DurationJudge,
                &opts,
                &mut obs,
                Output::StreamBoundaries { sink: &mut sink },
            )
        }
        _ => unreachable!("only one stream sink"),
    }
    .map_err(|e| {
        log.borrow_mut()
            .end(outcome(&e, cancel.is_some_and(|signal| signal.is_cancelled())), None);
        if let Some(sink) = timing_sink.borrow_mut().as_deref_mut() {
            let status = if cancel.is_some_and(|signal| signal.is_cancelled())
                || matches!(e, RenderError::Stopped)
                || matches!(&e, RenderError::Sink(m) if m == STOPPED)
            {
                "cancelled"
            } else {
                "failed"
            };
            let delivered = delivered_piece_samples.iter().sum();
            let mut terminal_events = vec![ggtts_core::read_timing::Event::ReadStart {
                read_id: read_id.clone().expect("timing read ID"),
                offset_ms: 0,
            }];
            terminal_events.append(&mut delivery_stage_events);
            terminal_events.push(ggtts_core::read_timing::Event::ReadEnd {
                read_id: read_id.clone().expect("timing ID"),
                status,
                delivered_samples: Some(delivered),
                generation_ms: None,
            });
            for event in terminal_events {
                if let Ok(line) = event.to_json_line() {
                    if !sink(&line) {
                        break;
                    }
                }
            }
        }
        render_error(e)
    })?;
    if cancel.is_some_and(|signal| signal.is_cancelled()) {
        log.borrow_mut()
            .end("cancelled", Some((read.samples.len(), read.sample_rate)));
        if let Some(sink) = timing_sink.borrow_mut().as_deref_mut() {
            let mut terminal_events = vec![ggtts_core::read_timing::Event::ReadStart {
                read_id: read_id.clone().expect("timing read ID"),
                offset_ms: 0,
            }];
            terminal_events.append(&mut delivery_stage_events);
            terminal_events.push(ggtts_core::read_timing::Event::ReadEnd {
                read_id: read_id.clone().expect("timing ID"),
                status: "cancelled",
                delivered_samples: Some(delivered_piece_samples.iter().sum()),
                generation_ms: None,
            });
            for event in terminal_events {
                if let Ok(line) = event.to_json_line() {
                    if !sink(&line) {
                        break;
                    }
                }
            }
        }
        return Err((ERR_STOPPED, "render cancelled".into()));
    }
    log.borrow_mut().steps(read.timings.as_ref());
    log.borrow_mut()
        .end("done", Some((read.samples.len(), read.sample_rate)));
    if let Some(sink) = timing_sink.borrow_mut().as_deref_mut() {
        let delivered_total: usize = delivered_piece_samples.iter().sum();
        if delivered_total != read.samples.len() {
            return Err(engine_err(format!(
                "timing trace: callbacks delivered {delivered_total} samples, read has {}",
                read.samples.len()
            )));
        }
        let timing_events = ggtts_core::read_timing::events_for_observed_read(
            read_id.expect("timing read ID present"),
            &read,
            &chunks,
            text,
            engine.profile(),
            &delivery_offsets_ms,
            Some(ggtts_core::read_timing::ObservedBoundaries {
                origin: timing_started.expect("timing clock present"),
                callback_end_ms: &callback_end_ms,
            }),
        )
        .map_err(|e| engine_err(format!("timing trace: {e}")))?;
        for event in timing_events {
            let line = event
                .to_json_line()
                .map_err(|e| engine_err(format!("timing trace: {e}")))?;
            if !sink(&line) {
                return Err((ERR_STOPPED, "timing callback asked to stop".into()));
            }
        }
    }
    if let Some(w) = trace {
        w.finish_with_stats()
            .map_err(|e| engine_err(format!("observe.trace: {e}")))?;
    }
    Ok((read.samples, read.sample_rate))
}

/// A speaker or an instruction the engine does not take is refused before any file is read, rather than ignored, as
/// [`ERR_ARG`], with [`options::check`]'s refusal: the words `ggtts-render` shows for the same option and engine. An
/// engine name the library does not know is left to the load, which names it.
pub fn refuse_settings(engine: &str, speaker: Option<&str>, instruction: Option<&str>) -> Result<(), Fail> {
    refuse_load_settings(engine, speaker, instruction, None)
}

fn refuse_load_settings(
    engine: &str,
    speaker: Option<&str>,
    instruction: Option<&str>,
    flow_steps: Option<i32>,
) -> Result<(), Fail> {
    let Some(caps) = Capabilities::of(engine) else {
        return Ok(());
    };
    let mut o = Options::default();
    if caps.flow.is_some() {
        o.load.flow_steps = flow_steps;
    }
    o.load.speaker = speaker.map(str::to_string);
    o.render.instruction = instruction.map(str::to_string);
    options::check(&o, &caps).map(|_| ()).map_err(refusal_err)
}

/// The order a load checks the model files given as paths.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileChecks {
    /// The model is needed, then read; then the codec is needed, then read (the C-ABI).
    InTurn,
    /// Both are needed, then both are read (Python).
    NeededFirst,
}

/// The words a binding uses where it names its own arguments in a refusal. Every other message is the same in every
/// binding. A difference here is a difference between the bindings' messages today, kept byte for byte.
#[derive(Debug, Clone, Copy)]
pub struct Wording {
    /// What replaces the library's ". Choose one with --speaker" in an unknown-speaker refusal, which names a CLI flag
    /// a binding caller does not have.
    pub choose_speaker: &'static str,
    /// The binding's name for the device setting, in the refusal of `cuda` by a build without the CUDA backend.
    pub device_setting: &'static str,
    /// The refusal of a device other than the CPU by a test engine (`fake`, and the planted ones).
    pub cpu_only: fn(&str, Device) -> String,
    /// Added to the refusal of a default model by a build without engines.
    pub no_engines_for_defaults: &'static str,
    /// Added to the offline refusal of a default model file missing from the cache.
    pub offline_hint: &'static str,
    /// The order the model files given as paths are checked.
    pub file_checks: FileChecks,
}

/// How a load finds the default model files.
pub struct Models<'a> {
    /// The cache to use (a binding's setting, or the per-user default); its error is the refusal's message.
    pub cache: &'a dyn Fn() -> Result<Cache, String>,
    /// Never download: a default file missing from the cache is refused, naming it.
    pub offline: bool,
    /// How a missing file is downloaded.
    pub fetch: &'a dyn Fetch,
}

/// What to load. A speaker or instruction that is empty is no setting.
pub struct Request<'a> {
    pub engine: &'a str,
    pub model: Option<PathBuf>,
    pub codec: Option<PathBuf>,
    /// Prepared reference for Kitten-TTS 2 or Qwen ICL.
    pub voice: Option<PathBuf>,
    pub speaker: Option<&'a str>,
    pub instruction: Option<&'a str>,
    pub device: Device,
    /// 0 or less is [`DEFAULT_THREADS`].
    pub threads: i32,
    /// `None`: only the paths given are loaded (the C-ABI's version-2 struct and NULL settings). `Some`: a model or
    /// codec not given is the engine's pinned default, from the cache, as `ggtts-render` resolves it.
    pub models: Option<Models<'a>>,
    /// The Qwen3-TTS sampler settings, frame cap and language (an options document's load section); default: none.
    pub tuning: crate::Tuning,
}

/// A loaded engine, the speaker in effect (the one given, or the default model's default speaker; `None` for the
/// engine's own) and the files it was loaded from.
pub struct Opened {
    pub held: Held,
    pub speaker: Option<String>,
    pub files: Vec<ModelFile>,
}

/// The engines a build can load by name, besides the test engines.
pub use crate::model_engines;

/// The release `load.model` names, for `engine` (`auto` for any), refused under `load.model` as every binding shows it
/// ([`ggtts_models::select`]).
pub fn select_release(
    engine: &str,
    model: Option<&std::path::Path>,
) -> Result<Option<&'static ggtts_models::Release>, Fail> {
    ggtts_models::select(engine, model).map_err(|m| key_err("load.model", format!("load.model: {m}")))
}

/// The notice a load gives when it could not use the saved profile: why, and the profile `auto` picked instead.
pub fn saved_ignored_notice(picked: &str, why: &str) -> String {
    format!("profile: the saved profile was not used ({why}); auto picked {picked}")
}

/// The log line for a load refused its device (#1278): every engine's capabilities list `cuda` only where it is
/// built, and no engine falls back to the CPU on its own, so a load that asked for CUDA where none runs is refused,
/// and says so in the log as well as in its error.
fn log_device_refused(engine: &str, message: &str) {
    tracing::warn!(
        target: "ggtts",
        component = "load",
        event = "device_refused",
        fields_json = %serde_json::json!({"engine": engine, "device": "cuda"}),
        "load refused: {engine} on cuda: {message}"
    );
}

/// Load an engine. `notice` receives the download notice and progress of a default model file. Every refusal comes
/// before any text is rendered; a setting the engine does not take, and `cuda` on a build without it, before any file
/// is read or downloaded.
pub fn open(mut req: Request<'_>, wording: &Wording, notice: &mut dyn FnMut(&str)) -> Result<Opened, Fail> {
    let name = req.engine;
    let speaker = req.speaker.filter(|s| !s.is_empty());
    let instruction = req.instruction.filter(|s| !s.is_empty());
    // The device profile (#830), in the step every front end runs: it fills the threads when none are given, and the
    // device when none was given. The request's device is cpu by default, so whether one was given comes from the
    // load's options (`Tuning::device`): an explicit cpu wins over a named desktop-cuda; a request that gave no
    // options document counts a cuda device as given and cpu as the default.
    let given_device = req
        .tuning
        .device
        .clone()
        .or_else(|| (req.device == Device::Cuda).then(|| "cuda".to_string()));
    let mut profiled = ggtts_core::options::Load {
        profile: req.tuning.profile.clone(),
        threads: (req.threads > 0).then_some(req.threads),
        device: given_device,
        cache_dir: req.tuning.cache_dir.clone(),
        ..Default::default()
    };
    let resolved = crate::profile::apply_for(name, &mut profiled).map_err(|e| key_err("load.profile", e))?;
    // A saved profile the load could not use is said through the notice every front end hands its caller (#830),
    // never only in a timing report.
    if let Some(r) = &resolved {
        if let Some(why) = &r.saved_ignored {
            notice(&saved_ignored_notice(r.profile, why));
        }
    }
    // The engine is loaded with the profile resolved here, so its settings (#885: `auto` batching) follow it.
    if resolved.is_some() {
        req.tuning.profile.clone_from(&profiled.profile);
    }
    let threads = profiled.threads.filter(|n| *n > 0).unwrap_or(DEFAULT_THREADS);
    req.device = match profiled.device.as_deref() {
        Some("cuda") => Device::Cuda,
        _ => Device::Cpu,
    };
    // Check the engine's declared speaker, instruction and flow options in the words `ggtts-render` uses.
    refuse_load_settings(name, speaker, instruction, req.tuning.flow_steps)?;
    if let Some(held) = test_engine(name, &req.tuning) {
        if req.device != Device::Cpu {
            return Err(arg_err((wording.cpu_only)(name, req.device)));
        }
        // A scripted engine reads no file; the files given under its roles are still the load's files.
        let files = match ggtts_core::engines::row(name) {
            Some(row) => row
                .files_given(
                    &[
                        ("model", req.model.as_deref()),
                        ("codec", req.codec.as_deref()),
                        ("voice", req.voice.as_deref()),
                    ],
                    &req.tuning.file,
                )
                .map_err(|m| key_err("load.file", format!("load.file: {m}")))?
                .into_iter()
                .filter(|(role, _)| row.role(role).is_some())
                .map(|(role, path)| ModelFile::given(&role, path))
                .collect(),
            None => Vec::new(),
        };
        return Ok(Opened {
            held,
            speaker: None,
            files,
        });
    }
    if ggtts_core::engines::row(name).is_none() {
        return Err(engine_err(ggtts_core::engines::unknown(name)));
    }
    // Refused before any file is read or downloaded.
    if req.device == Device::Cuda && !cfg!(feature = "cuda") {
        let message = format!(
            "this build has no CUDA backend (built without the cuda feature): {} cuda is not available; use cpu",
            wording.device_setting
        );
        log_device_refused(name, &message);
        return Err(engine_err(message));
    }
    let mut speaker = speaker.map(String::from);
    // A model named by release is that release's files, resolved like a default: the name is no path.
    let named = select_release(name, req.model.as_deref())?;
    if named.is_some_and(|release| release.requires_voice) && req.voice.is_none() {
        return Err(key_err(
            "load.voice",
            "load.voice: this model needs a prepared reference voice",
        ));
    }
    #[cfg(feature = "ggml")]
    if named.is_some_and(|release| release.requires_voice) {
        check_prepared_voice(name, req.voice.as_deref().expect("checked above"))?;
    }
    let given_model = if named.is_some() { None } else { req.model.clone() };
    let need = |p: &Option<PathBuf>, what: &str| {
        p.clone()
            .ok_or_else(|| arg_err(format!("the {name} engine needs a {what}")))
    };
    // A release's languages are in its catalogue entry, so one it does not have is refused before its files are
    // fetched. A model given as a path is checked against its own table when it opens.
    if let (Some(_), Some(defaults), None) = (
        &req.models,
        named.or_else(|| ggtts_models::defaults_for(name)),
        &given_model,
    ) {
        defaults
            .check_language(req.tuning.language.as_deref())
            .map_err(|m| key_err(languages::OPTION, m))?;
    }
    // The default codec's LiteRT export (#818), before the default files, so a codec given as a path that is the
    // release's (the Android app's descriptors) takes it too.
    let mut litert = None;
    if let (Some(models), Some(defaults)) = (&req.models, named.or_else(|| ggtts_models::defaults_for(name))) {
        litert = crate::default_codec_litert(
            defaults,
            req.codec.as_deref(),
            req.tuning.codec_litert.is_some(),
            req.tuning.codec_runtime.as_deref(),
            req.device == Device::Cuda,
            models.cache,
            models.offline,
            models.fetch,
            notice,
        );
        if let Some(f) = &litert {
            req.tuning.codec_litert = Some(f.path.clone());
        }
    }
    // An engine loaded from one file has no codec role, or an optional one: its model file is all it needs. An
    // optional one that is given (VoxCPM's decoder from a second file) is read in its place.
    let second = ggtts_core::engines::row(name).and_then(|row| row.role_of_option("codec"));
    let one_file = ggtts_core::engines::row(name).is_some() && second.is_none_or(|codec| !codec.required);
    let second = second.filter(|_| one_file).zip(req.codec.clone());
    let (model, codec, mut files) = match (&req.models, named.or_else(|| ggtts_models::defaults_for(name))) {
        // A file the load does not name is the release's. A one-file engine has only its model to name.
        (Some(models), Some(defaults)) if given_model.is_none() || (!one_file && req.codec.is_none()) => {
            let files = resolve_defaults(
                defaults,
                given_model,
                req.codec.clone(),
                models,
                cfg!(feature = "ggml"),
                wording,
                notice,
            )?;
            if speaker.is_none() && req.voice.is_none() {
                speaker = files.speaker.map(String::from);
            }
            check_gguf("model", &files.model)?;
            match &second {
                // A one-file release read with a second file given for its optional role: that file is used and
                // recorded as given, beside the release's own.
                Some((role, given)) => {
                    check_gguf(role.name, given)?;
                    let mut used = files.files;
                    used.push(ModelFile::given(role.name, given.clone()));
                    (files.model, given.clone(), used)
                }
                None => {
                    check_gguf("codec", &files.codec)?;
                    (files.model, files.codec, files.files)
                }
            }
        }
        _ => {
            if let Some(release) = named {
                return Err(key_err(
                    "load.model",
                    format!(
                        "load.model: {} names a release, and this load takes only file paths (no model cache)",
                        release.name
                    ),
                ));
            }
            let (model, codec) = match wording.file_checks {
                _ if one_file => {
                    let model = need(&req.model, "model")?;
                    check_gguf("model", &model)?;
                    match &second {
                        Some((role, codec)) => {
                            check_gguf(role.name, codec)?;
                            (model, codec.clone())
                        }
                        None => (model.clone(), model),
                    }
                }
                FileChecks::InTurn => {
                    let model = need(&req.model, "model")?;
                    check_gguf("model", &model)?;
                    let codec = need(&req.codec, "codec")?;
                    check_gguf("codec", &codec)?;
                    (model, codec)
                }
                FileChecks::NeededFirst => {
                    let (model, codec) = (need(&req.model, "model")?, need(&req.codec, "codec")?);
                    check_gguf("model", &model)?;
                    check_gguf("codec", &codec)?;
                    (model, codec)
                }
            };
            let mut files = vec![ModelFile::given("model", model.clone())];
            if !one_file {
                files.push(ModelFile::given("codec", codec.clone()));
            }
            if let Some((role, codec)) = &second {
                files.push(ModelFile::given(role.name, codec.clone()));
            }
            (model, codec, files)
        }
    };
    if let Some(v) = &req.voice {
        files.push(ModelFile::given("voice", v.clone()));
    }
    // A manually supplied LiteRT decoder is just as much a part of the
    // loaded model as an automatically resolved one. Preserve its identity for
    // any resumable offline render using this engine.
    if litert.is_none() {
        if let Some(path) = &req.tuning.codec_litert {
            files.push(ModelFile::given("codec_litert", path.clone()));
        }
    }
    files.extend(litert);
    let held = load_real(
        name,
        &model,
        &codec,
        req.voice.as_deref(),
        threads,
        req.device,
        speaker.as_deref(),
        instruction,
        &req.tuning,
        wording,
    )?;
    Ok(Opened { held, speaker, files })
}

/// The test engines, which need no files: `fake`, and with the `plant` feature `panic` (generating panics), `slow`
/// (each chunk takes a quarter second) and `panic-load` (loading panics).
fn test_engine(name: &str, tuning: &crate::Tuning) -> Option<Held> {
    match name {
        name if ggtts_fake::is_scripted(name) => {
            let settings = ggtts_fake::Settings {
                max_frames: tuning.max_frames,
                max_audio_s: tuning.max_audio_s,
                flow_steps: tuning.flow_steps,
                flow_guidance: tuning.flow_guidance,
                language: ggtts_fake::listed_language(tuning.language.as_deref()),
            };
            ggtts_fake::scripted_with(name, &settings).map(|e| Held::checked(e, None))
        }
        #[cfg(feature = "plant")]
        "panic" => Some(Held::checked(
            Box::new(planted::Panics(ggtts_fake::FakeEngine::default())),
            None,
        )),
        #[cfg(feature = "plant")]
        "slow" => Some(Held::checked(
            Box::new(planted::Slow(ggtts_fake::FakeEngine::default())),
            None,
        )),
        #[cfg(feature = "plant")]
        "panic-load" => panic!("planted panic in load"),
        #[cfg(feature = "plant")]
        "steerable" => Some(Held::checked(
            Box::new(planted::Steerable(ggtts_fake::FakeEngine::default())),
            None,
        )),
        _ => None,
    }
}

/// What [`resolve_defaults`] found: the model and codec paths, the speaker to use when none is given (the default
/// model's default speaker; a given model keeps its own), and every file with where it came from. A release of one
/// file (VoxCPM's) has no codec file: `codec` is then the model's path, as a load by path gives a one-file engine.
#[derive(Debug)]
pub struct DefaultFiles {
    pub model: PathBuf,
    pub codec: PathBuf,
    pub speaker: Option<&'static str>,
    pub files: Vec<ModelFile>,
}

/// The files a load uses when the model or the codec is not given, resolved as `ggtts-render` resolves them with no
/// `--model` or `--codec` (`ggtts_models`): a path given is used as it is; a path not given is the engine's pinned file
/// in the cache, verified against its sha256, and downloaded first unless `models.offline`. Nothing is looked up for a
/// build that cannot render it (`engines_built` false).
pub fn resolve_defaults(
    defaults: &ggtts_models::Defaults,
    model: Option<PathBuf>,
    codec: Option<PathBuf>,
    models: &Models<'_>,
    engines_built: bool,
    wording: &Wording,
    notice: &mut dyn FnMut(&str),
) -> Result<DefaultFiles, Fail> {
    if !engines_built {
        return Err(engine_err(format!(
            "this build has no {} engine (built without the ggml feature){}",
            defaults.engine, wording.no_engines_for_defaults
        )));
    }
    let cache = (models.cache)().map_err(engine_err)?;
    let model_given = model.is_some();
    let mut given = vec![model, codec];
    given.resize(defaults.files.len(), None);
    let files = ggtts_models::resolve(defaults, &given, &cache, models.offline, models.fetch, notice).map_err(|e| {
        if e.contains("offline mode does not download") {
            engine_err(format!("{e}{}", wording.offline_hint))
        } else {
            engine_err(e)
        }
    })?;
    let speaker = if model_given { None } else { defaults.default_speaker };
    let mut paths = files.iter().map(|f| f.path.clone());
    match (paths.next(), paths.next()) {
        (Some(model), Some(codec)) => Ok(DefaultFiles {
            model,
            codec,
            speaker,
            files,
        }),
        (Some(model), None) if defaults.files.len() == 1 => Ok(DefaultFiles {
            codec: model.clone(),
            model,
            speaker,
            files,
        }),
        _ => Err(engine_err(format!(
            "{}: the default files are not a model and a codec",
            defaults.engine
        ))),
    }
}

/// A model file must exist and be a GGUF before any engine is asked to load it.
fn check_gguf(what: &str, path: &Path) -> Result<(), Fail> {
    let mut magic = [0u8; 4];
    let read = ggtts_core::fdpath::open(path).and_then(|mut f| std::io::Read::read_exact(&mut f, &mut magic));
    let path = path.display();
    match read {
        Err(e) => Err(engine_err(format!("{what} {path}: {e}"))),
        Ok(()) if &magic != b"GGUF" => Err(engine_err(format!("{what} {path}: not a GGUF file"))),
        Ok(()) => Ok(()),
    }
}

/// Refuses, before any model file is read, a prepared reference voice its engine cannot clone from: the check a
/// release that requires a voice (`Release::requires_voice`) asks of its engine's crate. Dispatched by engine like
/// [`load_real`]; an engine whose voice needs no check beyond its load passes.
#[cfg(feature = "ggml")]
fn check_prepared_voice(engine: &str, voice: &Path) -> Result<(), Fail> {
    match engine {
        "kitten-tts-2" => {
            let reference = ggtts_kitten::engine::Reference::open(voice)
                .map_err(|error| key_err("load.voice", format!("load.voice: {error}")))?;
            if reference.s3.is_none() {
                return Err(key_err(
                    "load.voice",
                    format!(
                        "load.voice: the reference has no S3Gen conditioning; {}",
                        ggtts_kitten::engine::PREPARE_HINT
                    ),
                ));
            }
            Ok(())
        }
        _ => Ok(()),
    }
}

#[cfg(feature = "ggml")]
#[allow(clippy::too_many_arguments)]
fn load_real(
    engine: &str,
    model: &Path,
    codec: &Path,
    voice: Option<&Path>,
    threads: i32,
    device: Device,
    speaker: Option<&str>,
    instruction: Option<&str>,
    tuning: &crate::Tuning,
    wording: &Wording,
) -> Result<Held, Fail> {
    match engine {
        "qwen3-tts" => {
            let mut v = ggtts_qwen3_tts::engine::Voice {
                device: match device {
                    Device::Cpu => ggtts_qwen3_tts::cpu::Device::Cpu,
                    Device::Cuda => ggtts_qwen3_tts::cpu::Device::Cuda,
                },
                ..Default::default()
            };
            if let Some(s) = speaker {
                v.speaker = s.to_string();
            }
            tuning.apply(&mut v);
            // The library checks both settings while loading, before any text is rendered: an instruction the
            // checkpoint takes none of, then a speaker the model does not have (with the model's speakers).
            ggtts_qwen3_tts::engine::Qwen3Tts::load_with_reference(model, codec, threads, v, instruction, voice)
                // SAFETY: Qwen3-TTS is not `Send` to the compiler only for its raw ggml pointers (contexts, tensors,
                // graphs, backend buffers), every one allocated by this engine and reachable only through it. It holds
                // no `Rc` and no thread-local, and neither of ggml's backends it may run on keeps per-thread state
                // between graph runs: the CPU backend keeps none, and the CUDA backend has no `thread_local` and
                // selects its device on every call (`ggml_cuda_set_device`), so its streams and cuBLAS handles, used by
                // one thread at a time, may be used from any thread. The engine is sound to move whole and use from
                // one thread at a time.
                .map(|e| unsafe { Held::assume_send(Box::new(e), instruction) })
                // The library's unknown-speaker message names the CLI flag, which a binding caller does not have.
                .map_err(|e| qwen_load_err(e.0.replace(". Choose one with --speaker", wording.choose_speaker)))
        }
        "voxcpm" => {
            // Bindings use the model path as the sentinel for a bundled decoder.
            tuning
                .open_voxcpm(model, (codec != model).then_some(codec), voice, threads, device)
                // SAFETY: VoxCPM is not `Send` to the compiler for its raw ggml pointers and for the `Rc<Backend>`
                // each of its halves holds. Every clone of each `Rc` lives inside this engine, and nothing hands out
                // a reference to its parts that outlives a call, so the clones always move together and their
                // counts are only ever touched by the one thread using the engine. Neither backend keeps per-thread
                // state between graph runs (as for Qwen3-TTS). It takes no instruction (refused before loading).
                .map(|e| unsafe { Held::assume_send(Box::new(e), None) })
                .map_err(engine_err)
        }
        _ => {
            let voice = voice.ok_or_else(|| arg_err("the kitten-tts-2 engine needs a voice"))?;
            let device = match device {
                Device::Cpu => ggtts_kitten::backend::Device::Cpu,
                Device::Cuda => ggtts_kitten::backend::Device::Cuda,
            };
            ggtts_kitten::engine::KittenEngine::open(model, codec, voice, threads as usize, device)
                // SAFETY: Kitten-TTS 2 is not `Send` to the compiler for its raw ggml pointers and for the
                // `Rc<Backend>` its parts share. Every clone of that `Rc` lives inside this engine, and nothing hands
                // out a reference to its parts, so the clones always move together and their count is only ever
                // touched by the one thread using the engine. Neither backend keeps per-thread state (as for
                // Qwen3-TTS above). It takes no instruction (refused before loading).
                .map(|e| unsafe { Held::assume_send(Box::new(e), None) })
                .map_err(engine_err)
        }
    }
}

#[cfg(not(feature = "ggml"))]
#[allow(clippy::too_many_arguments)]
fn load_real(
    engine: &str,
    _: &Path,
    _: &Path,
    _: Option<&Path>,
    _: i32,
    _: Device,
    _: Option<&str>,
    _: Option<&str>,
    _: &crate::Tuning,
    _: &Wording,
) -> Result<Held, Fail> {
    Err(engine_err(format!(
        "this build has no {engine} engine (built without the ggml feature)"
    )))
}

#[cfg(feature = "plant")]
mod planted {
    use ggtts_core::engine::{ChunkRequest, Engine, EngineError, EngineInfo, Generated, Pcm};
    use ggtts_core::profile::Profile;

    /// The fake engine, except that generating panics: the planted defect for the boundary tests.
    pub struct Panics(pub ggtts_fake::FakeEngine);

    impl Engine for Panics {
        fn info(&self) -> &EngineInfo {
            self.0.info()
        }
        fn profile(&self) -> &Profile {
            self.0.profile()
        }
        fn generate(&mut self, _req: &ChunkRequest<'_>) -> Result<Generated, EngineError> {
            panic!("planted panic in generate")
        }
        fn decode(&mut self, req: &ggtts_core::engine::DecodeRequest<'_>) -> Result<Pcm, EngineError> {
            self.0.decode(req)
        }
    }

    /// The fake engine stating Qwen3-TTS's capabilities, so a steering option passes the capability check and
    /// reaches the steering file's resolution and reading (it never renders steered audio: the render fails at the
    /// fake engine's own refusal). For the tests of a steering URL through a binding.
    pub struct Steerable(pub ggtts_fake::FakeEngine);

    impl Engine for Steerable {
        fn capabilities(&self) -> ggtts_core::capabilities::Capabilities {
            ggtts_core::capabilities::Capabilities::of("qwen3-tts").expect("qwen3-tts is an engine")
        }
        fn info(&self) -> &EngineInfo {
            self.0.info()
        }
        fn profile(&self) -> &Profile {
            self.0.profile()
        }
        fn generate(&mut self, req: &ChunkRequest<'_>) -> Result<Generated, EngineError> {
            self.0.generate(req)
        }
        fn decode(&mut self, req: &ggtts_core::engine::DecodeRequest<'_>) -> Result<Pcm, EngineError> {
            self.0.decode(req)
        }
    }

    /// The fake engine, taking a quarter second per chunk: long enough for a test to see another thread run.
    pub struct Slow(pub ggtts_fake::FakeEngine);

    impl Engine for Slow {
        fn info(&self) -> &EngineInfo {
            self.0.info()
        }
        fn profile(&self) -> &Profile {
            self.0.profile()
        }
        fn generate(&mut self, req: &ChunkRequest<'_>) -> Result<Generated, EngineError> {
            std::thread::sleep(std::time::Duration::from_millis(250));
            self.0.generate(req)
        }
        fn decode(&mut self, req: &ggtts_core::engine::DecodeRequest<'_>) -> Result<Pcm, EngineError> {
            self.0.decode(req)
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn incremental_playback_defaults_to_sentence_boundaries_but_honors_override() {
        use ggtts_core::pipeline::BoundaryStreamEvent;
        let run = |split: Option<bool>| {
            let mut engine = ggtts_fake::FakeEngine::default();
            let mut opts = ggtts_core::options::Options::from_render_json(r#"{"output":{"stream":"raw"}}"#).unwrap();
            opts.render.split_at_sentence_end = split;
            let mut chunks = Vec::new();
            super::render_document_incremental(
                &mut engine,
                "甲。乙。",
                &opts,
                None,
                &mut |_| ggtts_core::planning::PlanningChoice {
                    ceiling: 45,
                    opening_ceiling: None,
                },
                &mut |event| {
                    if let BoundaryStreamEvent::ChunkComplete { text, .. } = event {
                        chunks.push(text.to_owned());
                    }
                    true
                },
            )
            .unwrap();
            chunks
        };
        assert_eq!(run(None), ["甲。", "乙。"]);
        assert_eq!(run(Some(false)), ["甲。乙。"]);
    }

    #[test]
    fn incremental_binding_refuses_unsupported_observation() {
        let mut engine = ggtts_fake::FakeEngine::default();
        let opts = ggtts_core::options::Options::from_render_json(
            r#"{"output":{"stream":"raw"},"observe":{"trace":"trace.jsonl"}}"#,
        )
        .unwrap();
        let result = super::render_document_incremental(
            &mut engine,
            "Hello.",
            &opts,
            None,
            &mut |_| ggtts_core::planning::PlanningChoice {
                ceiling: 45,
                opening_ceiling: None,
            },
            &mut |_| true,
        );
        assert!(result.is_err());
    }

    #[test]
    fn incremental_binding_honors_raw_stream_and_chunk_boundaries() {
        use ggtts_core::pipeline::BoundaryStreamEvent;
        let mut engine = ggtts_fake::FakeEngine::default();
        let opts = ggtts_core::options::Options::from_render_json(r#"{"output":{"stream":"raw"}}"#).unwrap();
        let mut samples = 0usize;
        let mut final_boundaries = 0;
        let report = super::render_document_incremental(
            &mut engine,
            "First.\nSecond.",
            &opts,
            None,
            &mut |_| ggtts_core::planning::PlanningChoice {
                ceiling: 45,
                opening_ceiling: None,
            },
            &mut |event| {
                match event {
                    BoundaryStreamEvent::Pcm {
                        start, samples: piece, ..
                    } => {
                        assert_eq!(start, samples);
                        samples += piece.len();
                    }
                    BoundaryStreamEvent::ChunkComplete { end, end_of_input, .. } => {
                        assert_eq!(end, samples);
                        final_boundaries += usize::from(end_of_input);
                    }
                }
                true
            },
        )
        .unwrap();
        assert_eq!(report.samples, samples);
        assert_eq!(final_boundaries, 1);
    }

    /// #758: a LiteRT decoder that cannot load (here, no GPU accelerator) is a refusal of `load.codec_runtime`, with
    /// its key, so the app's decoder picker can offer ggml; any other load failure stays an engine error with no key.
    #[test]
    fn a_litert_load_failure_refuses_the_codec_runtime_by_its_key() {
        for runtime in ["litert-gpu", "litert-gpu-fp16", "litert-cpu"] {
            let engine_message = format!("load.codec_runtime {runtime}: LiteRT registered no GPU accelerator");
            let Err(((code, msg), key)) =
                super::guard_keyed(|| -> Result<(), super::Fail> { Err(super::qwen_load_err(engine_message.clone())) })
            else {
                panic!("refused")
            };
            assert_eq!(code, super::ERR_ARG, "{msg}");
            assert_eq!(key.as_deref(), Some("load.codec_runtime"), "{msg}");
            assert_eq!(
                msg,
                format!("load.codec_runtime: {runtime}: LiteRT registered no GPU accelerator")
            );
        }
        let Err(((code, msg), key)) =
            super::guard_keyed(|| -> Result<(), super::Fail> { Err(super::qwen_load_err("no speaker \"x\"".into())) })
        else {
            panic!("refused")
        };
        assert_eq!((code, key), (super::ERR_ENGINE, None), "{msg}");
    }

    /// Every key EXACT_SEED_EXCLUDES lists is reset, value and mark, when a render document gives render.seed: a key
    /// added to the list without its reset in layer_render fails here, at test time, not in a user's render.
    #[test]
    fn every_excluded_default_is_reset_under_an_exact_seed() {
        let defaults = render_defaults(
            &Options::from_json(
                r#"{"render": {"seed_salt": "x", "redraw": 2, "edge_s": 0.3, "chunk_ceiling": 9,
                    "split_at_sentence_end": true, "first_chunk_ceiling": 12}}"#,
            )
            .unwrap(),
        );
        for (key, _) in EXACT_SEED_EXCLUDES {
            assert!(defaults.marks.sources.contains_key(key), "the fixture sets {key}");
        }
        let doc = Options::from_render_json(r#"{"render": {"seed": 5}}"#).unwrap();
        let o = layer_render(&defaults, doc).unwrap();
        for (key, _) in EXACT_SEED_EXCLUDES {
            assert!(!o.marks.sources.contains_key(key), "{key} is still marked");
            let value = &o.to_json()["render"][&key["render.".len()..]];
            assert!(value.is_null(), "{key} kept its value {value}");
        }
        assert_eq!(o.render.seed, Some(5));
        // Without render.seed the defaults stand.
        let story = layer_render(&defaults, Options::from_render_json("{}").unwrap()).unwrap();
        assert_eq!(story.render.redraw, Some(2));
    }

    use super::*;

    const TEXT: &str = "今日天氣好好，我哋去海邊行下。\n行完之後，去食飯。";

    fn wording() -> Wording {
        Wording {
            choose_speaker: ". Choose one with the test's setting",
            device_setting: "test.device",
            cpu_only: |name, _| format!("the {name} engine runs on the CPU only"),
            no_engines_for_defaults: "",
            offline_hint: "",
            file_checks: FileChecks::InTurn,
        }
    }

    fn fake_slot() -> Slot {
        let opened = open(
            Request {
                engine: "fake",
                model: None,
                codec: None,
                voice: None,
                speaker: None,
                instruction: None,
                device: Device::Cpu,
                threads: 0,
                models: None,
                tuning: Default::default(),
            },
            &wording(),
            &mut |_| {},
        )
        .unwrap_or_else(|e| panic!("{e:?}"));
        slot(opened.held)
    }

    fn open_fake(tuning: crate::Tuning, device: Device) -> Result<Opened, Fail> {
        open(
            Request {
                engine: "fake",
                model: None,
                codec: None,
                voice: None,
                speaker: None,
                instruction: None,
                device,
                threads: 0,
                models: None,
                tuning,
            },
            &wording(),
            &mut |_| {},
        )
    }

    #[test]
    fn voxcpm_refuses_one_flow_step_before_resolving_the_model() {
        let got = open(
            Request {
                engine: "voxcpm",
                model: Some(PathBuf::from("missing.gguf")),
                codec: None,
                voice: None,
                speaker: None,
                instruction: None,
                device: Device::Cpu,
                threads: 1,
                models: None,
                tuning: crate::Tuning {
                    flow_steps: Some(1),
                    ..Default::default()
                },
            },
            &wording(),
            &mut |_| {},
        );
        let (code, error) = got.err().expect("one step must be refused");
        assert_eq!(code, ERR_ARG);
        assert_eq!(take_refused_key().as_deref(), Some("load.flow_steps"));
        assert!(error.contains("2 to 100 steps"), "{error}");
        assert!(refuse_load_settings("voxcpm", None, None, Some(2)).is_ok());
        assert!(refuse_load_settings("fake-latent", None, None, Some(1)).is_ok());
        assert!(refuse_load_settings("qwen3-tts", None, None, Some(1)).is_ok());
    }

    /// #1187: a speaker or an instruction is refused by the engine's capabilities alone, not by its name. The test
    /// engines declare neither, so each takes the refusal its capability row words, under its option's key; Qwen3-TTS
    /// declares both, so the same check passes it; and an empty value is no value.
    #[test]
    fn a_speaker_or_instruction_is_refused_by_capability_not_by_name() {
        for name in ["fake", "fake-latent"] {
            let caps = Capabilities::of(name).expect("a registry engine");
            assert!(!caps.speakers && !caps.instruction, "{name} declares neither");
            for (speaker, instruction, key) in [
                (Some("anyone"), None, "load.speaker"),
                (None, Some("calm"), "render.instruction"),
            ] {
                let _ = take_refused_key();
                let got = open(
                    Request {
                        engine: name,
                        model: None,
                        codec: None,
                        voice: None,
                        speaker,
                        instruction,
                        device: Device::Cpu,
                        threads: 0,
                        models: None,
                        tuning: Default::default(),
                    },
                    &wording(),
                    &mut |_| {},
                );
                let (code, message) = got.err().unwrap_or_else(|| panic!("{name} took {key}"));
                assert_eq!(code, ERR_ARG, "{name} {key}");
                assert_eq!(take_refused_key().as_deref(), Some(key), "{name}");
                let mut o = Options::default();
                o.load.speaker = speaker.map(str::to_string);
                o.render.instruction = instruction.map(str::to_string);
                let Err(refusal) = options::check(&o, &caps) else {
                    panic!("the capability check takes {key} on {name}");
                };
                let words = refusal.to_string();
                assert_eq!(message, words, "{name} {key}");
            }
            let quiet = open(
                Request {
                    engine: name,
                    model: None,
                    codec: None,
                    voice: None,
                    speaker: Some(""),
                    instruction: Some(""),
                    device: Device::Cpu,
                    threads: 0,
                    models: None,
                    tuning: Default::default(),
                },
                &wording(),
                &mut |_| {},
            );
            assert!(quiet.is_ok(), "{name}: an empty speaker and instruction are none");
        }
        assert_eq!(refuse_settings("qwen3-tts", Some("anyone"), Some("calm")), Ok(()));
    }

    /// A binding's load gives its positional files to the engine's roles in order, and a further role by key.
    #[test]
    fn a_bindings_files_take_the_engines_roles_in_order() {
        let open_latent = |model: Option<&str>, codec: Option<&str>, voice: Option<&str>, file: &[&str]| {
            open(
                Request {
                    engine: "fake-latent",
                    model: model.map(PathBuf::from),
                    codec: codec.map(PathBuf::from),
                    voice: voice.map(PathBuf::from),
                    speaker: None,
                    instruction: None,
                    device: Device::Cpu,
                    threads: 0,
                    models: None,
                    tuning: crate::Tuning {
                        file: file.iter().map(|s| s.to_string()).collect(),
                        ..Default::default()
                    },
                },
                &wording(),
                &mut |_| {},
            )
        };
        let roles = |o: &Opened| {
            o.files
                .iter()
                .map(|f| (f.role.clone(), f.path.display().to_string()))
                .collect::<Vec<_>>()
        };
        let pair = |r: &str, p: &str| (r.to_string(), p.to_string());
        let two = open_latent(Some("lm.gguf"), Some("vae.gguf"), None, &[]).ok().unwrap();
        assert_eq!(roles(&two), [pair("model", "lm.gguf"), pair("vae", "vae.gguf")]);
        let three = open_latent(Some("lm.gguf"), Some("vae.gguf"), None, &["vae_encoder=enc.gguf"])
            .ok()
            .unwrap();
        assert_eq!(
            roles(&three),
            [
                pair("model", "lm.gguf"),
                pair("vae", "vae.gguf"),
                pair("vae_encoder", "enc.gguf")
            ]
        );
        assert_eq!(three.held.engine().info().family, "fake-latent");
        // With no file it loads as before, and a third positional file it has no role for is not one of its files.
        assert!(open_latent(None, None, None, &[]).ok().unwrap().files.is_empty());
        let voiced = open_latent(Some("lm.gguf"), None, Some("v.json"), &[]).ok().unwrap();
        assert_eq!(roles(&voiced), [pair("model", "lm.gguf")]);
        // An unknown role is refused under the option's key, naming the engine's roles.
        let (_, message) = open_latent(Some("lm.gguf"), None, None, &["talker=t.gguf"])
            .err()
            .unwrap();
        assert_eq!(
            message,
            "load.file: the fake-latent engine has no file role \"talker\"; its files are: model (optional), vae \
             (optional), vae_encoder (optional)"
        );
    }

    /// #830 review F2: a saved profile the load cannot use is said through the load's notice, which every front end
    /// hands its caller, not only in a timing report.
    #[test]
    fn an_unusable_saved_profile_is_a_notice() {
        let dir = std::env::temp_dir().join(format!("ggtts-saved-notice-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(crate::profile::SAVED_FILE), "not json").unwrap();
        let mut said = Vec::new();
        let opened = open(
            Request {
                engine: "fake",
                model: None,
                codec: None,
                voice: None,
                speaker: None,
                instruction: None,
                device: Device::Cpu,
                threads: 0,
                models: None,
                tuning: crate::Tuning {
                    cache_dir: Some(dir.clone()),
                    ..Default::default()
                },
            },
            &wording(),
            &mut |m| said.push(m.to_string()),
        );
        assert!(opened.is_ok());
        assert!(
            said.iter()
                .any(|m| m.starts_with("profile: the saved profile was not used") && m.contains("not JSON")),
            "{said:?}"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// #830: an explicit cpu device wins over a named desktop-cuda; with no device given, the named profile's cuda is
    /// used. The fake engine runs on cpu only, so cuda reaching it is refused: that refusal is how the test sees it.
    #[test]
    fn an_explicit_cpu_device_wins_over_a_named_cuda_profile() {
        let named = |device: Option<&str>| crate::Tuning {
            profile: Some("desktop-cuda".into()),
            device: device.map(str::to_string),
            ..Default::default()
        };
        assert!(open_fake(named(Some("cpu")), Device::Cpu).is_ok(), "explicit cpu kept");
        let e = open_fake(named(None), Device::Cpu)
            .err()
            .expect("the profile's cuda reaches the engine");
        assert!(e.1.contains("CPU only"), "{e:?}");
        // An explicit cuda is not undone by a cpu profile either.
        let cuda = crate::Tuning {
            profile: Some("desktop-cpu".into()),
            device: Some("cuda".into()),
            ..Default::default()
        };
        assert!(open_fake(cuda, Device::Cuda).is_err(), "explicit cuda kept");
    }

    /// #1278 AC4: VoxCPM's capabilities list `cuda` only where it is built, and it never falls back to the CPU on
    /// its own, so `load.device cuda` on a build without CUDA is refused before any file is read, with a log line.
    #[cfg(not(feature = "cuda"))]
    #[test]
    fn voxcpm_on_cuda_without_cuda_is_refused_with_a_log_line() {
        assert!(!ggtts_core::capabilities::Capabilities::of("voxcpm")
            .unwrap()
            .compiled_devices(false)
            .devices
            .contains(&"cuda"));
        let mut got = None;
        let rows = logged(|| {
            got = Some(open(
                Request {
                    engine: "voxcpm",
                    model: Some(PathBuf::from("/nowhere/voxcpm.gguf")),
                    codec: None,
                    voice: None,
                    speaker: None,
                    instruction: None,
                    device: Device::Cuda,
                    threads: 0,
                    models: None,
                    tuning: crate::Tuning {
                        device: Some("cuda".into()),
                        ..Default::default()
                    },
                },
                &wording(),
                &mut |_| {},
            ));
        });
        let e = got.unwrap().err().expect("cuda without the backend is refused");
        assert_eq!(e.0, ERR_ENGINE, "{e:?}");
        assert!(
            e.1.starts_with("this build has no CUDA backend (built without the cuda feature)"),
            "{e:?}"
        );
        let (_, message, fields) = rows
            .iter()
            .find(|(event, ..)| event == "device_refused")
            .unwrap_or_else(|| panic!("no device_refused line in {rows:?}"));
        assert!(message.contains("voxcpm on cuda"), "{message}");
        assert_eq!(
            (fields["engine"].as_str(), fields["device"].as_str()),
            (Some("voxcpm"), Some("cuda"))
        );
    }

    /// A second call while the engine renders is busy; a panic marks it dead and runs `on_panic` once.
    #[test]
    fn busy_then_panicked() {
        let s = fake_slot();
        let inner = with_engine(
            &s,
            |_| (ERR_HANDLE, "unusable".into()),
            || {},
            |_, _| Ok(with_engine(&s, |u| (ERR_BUSY, format!("{u:?}")), || {}, |_, _| Ok(()))),
        )
        .unwrap();
        assert_eq!(inner.unwrap_err(), (ERR_BUSY, "Busy".to_string()));
        let mut evicted = 0;
        let (code, msg) = with_engine::<()>(
            &s,
            |_| (ERR_HANDLE, "unusable".into()),
            || evicted += 1,
            |_, _| panic!("boom"),
        )
        .unwrap_err();
        assert_eq!(
            (code, msg.as_str(), evicted),
            (ERR_PANIC, "panic inside ggtts: boom", 1)
        );
        let after = with_engine(&s, |u| (ERR_HANDLE, format!("{u:?}")), || {}, |_, _| Ok(()));
        assert_eq!(after.unwrap_err(), (ERR_HANDLE, "Panicked".to_string()));
    }

    /// A render and a stream of the same text and seed give the same samples, in pieces; a stop is ERR_STOPPED.
    #[test]
    fn a_stream_is_the_render_in_pieces() {
        let mut e = ggtts_fake::FakeEngine::default();
        let (whole, _) = render(&mut e, TEXT, 3, None).unwrap();
        let mut len = 0;
        render_stream(&mut e, TEXT, 3, None, &mut |s, _| {
            len += s.len();
            true
        })
        .unwrap();
        assert_eq!(len, whole.len());
        let stopped = render_stream(&mut e, TEXT, 3, None, &mut |_, _| false).unwrap_err();
        assert_eq!(stopped, (ERR_STOPPED, "the stream callback asked to stop".to_string()));
    }

    /// The `ggtts` target's events from a closure, as (event, message, fields_json).
    fn logged(f: impl FnOnce()) -> Vec<(String, String, serde_json::Value)> {
        use std::sync::{Arc, Mutex};
        use tracing::field::{Field, Visit};
        use tracing_subscriber::layer::{Context, SubscriberExt};
        #[derive(Default)]
        struct Row(String, String, String);
        impl Visit for Row {
            fn record_str(&mut self, field: &Field, value: &str) {
                if field.name() == "event" {
                    self.0 = value.into();
                }
            }
            fn record_debug(&mut self, field: &Field, value: &dyn std::fmt::Debug) {
                match field.name() {
                    "message" => self.1 = format!("{value:?}"),
                    "fields_json" => self.2 = format!("{value:?}"),
                    _ => {}
                }
            }
        }
        struct Collect(Arc<Mutex<Vec<Row>>>);
        impl<S: tracing::Subscriber> tracing_subscriber::Layer<S> for Collect {
            fn on_event(&self, event: &tracing::Event<'_>, _: Context<'_, S>) {
                if event.metadata().target() == "ggtts" {
                    let mut row = Row::default();
                    event.record(&mut row);
                    self.0.lock().unwrap().push(row);
                }
            }
        }
        let rows = Arc::new(Mutex::new(Vec::new()));
        let subscriber = tracing_subscriber::registry().with(Collect(rows.clone()));
        tracing::subscriber::with_default(subscriber, f);
        let rows = std::mem::take(&mut *rows.lock().unwrap());
        rows.into_iter()
            .map(|Row(e, m, j)| (e, m, serde_json::from_str(&j).unwrap()))
            .collect()
    }

    /// #865: a streamed document read logs its resolved settings (the scheduler `auto` ran), backend and chunk plan
    /// at the start, each piece with its audio length and time since the start, and the totals at the end.
    #[test]
    fn a_read_logs_its_settings_plan_and_piece_timings() {
        let mut e = ggtts_fake::FakeEngine::default();
        let mut pieces = 0;
        let rows = logged(|| {
            render_document(
                &mut e,
                TEXT,
                &Options::default(),
                Some(&mut |_, _| {
                    pieces += 1;
                    true
                }),
            )
            .unwrap();
        });
        let events: Vec<&str> = rows.iter().map(|r| r.0.as_str()).collect();
        let mut want = vec!["start"];
        want.extend(std::iter::repeat_n("piece", pieces));
        want.push("end");
        assert_eq!(events, want);
        let (_, message, start) = &rows[0];
        assert!(start["settings"]["scheduler"]["name"].is_string(), "{start}");
        assert_eq!(start["backend"], "none");
        assert_eq!(start["chunk_chars"].as_array().unwrap().len(), pieces);
        assert!(
            message.contains("scheduler") && message.contains("backend none"),
            "{message}"
        );
        let end = &rows.last().unwrap().2;
        assert_eq!(
            (end["outcome"].as_str(), end["pieces"].as_u64()),
            (Some("done"), Some(pieces as u64))
        );
        assert!(rows[1].2["at_s"].as_f64().unwrap() >= 0.0 && end["first_piece_s"].is_number());
    }

    /// A read the callback stops logs its end as `stopped`, so a log never shows a read that just stops.
    #[test]
    fn a_stopped_read_logs_its_end() {
        let mut e = ggtts_fake::FakeEngine::default();
        let rows = logged(|| {
            let _ = render_document(&mut e, TEXT, &Options::default(), Some(&mut |_, _| false));
        });
        assert_eq!(
            rows.last().map(|r| (r.0.as_str(), r.2["outcome"].as_str())),
            Some(("end", Some("stopped")))
        );
    }

    /// A read its cancel signal ends logs `cancelled`, whether the engine saw the signal or the sink did; a callback
    /// that returned false is `stopped`; anything else, including an engine that cannot cancel, is `failed`.
    #[test]
    fn a_cancelled_read_logs_cancelled() {
        assert_eq!(outcome(&RenderError::Stopped, false), "cancelled");
        assert_eq!(outcome(&RenderError::Sink(STOPPED.into()), true), "cancelled");
        assert_eq!(outcome(&RenderError::Sink(STOPPED.into()), false), "stopped");
        assert_eq!(outcome(&RenderError::Sink("disk full".into()), false), "failed");
        assert_eq!(outcome(&RenderError::CancelUnsupported, true), "failed");
        assert_eq!(outcome(&RenderError::Empty, false), "failed");
    }

    /// A whole read hands over no pieces, and still logs its audio and RTF from the samples it returns.
    #[test]
    fn a_whole_read_logs_its_totals() {
        let mut e = ggtts_fake::FakeEngine::default();
        let mut got: (Vec<f32>, u32) = (Vec::new(), 1);
        let rows = logged(|| got = render_document(&mut e, TEXT, &Options::default(), None).unwrap());
        let end = &rows.last().unwrap().2;
        let audio = got.0.len() as f64 / f64::from(got.1);
        assert!(audio > 0.0);
        assert_eq!(
            (end["outcome"].as_str(), end["pieces"].as_u64()),
            (Some("done"), Some(0))
        );
        assert!((end["audio_s"].as_f64().unwrap() - audio).abs() < 1e-9, "{end}");
        assert!(end["rtf"].as_f64().is_some_and(|r| r >= 0.0), "{end}");
    }

    /// Time inside the caller's callback (playback backpressure) is not engine time: it is in `wall_s` and kept out of
    /// `total_s`, the RTF and each piece's `at_s`.
    #[test]
    fn callback_time_is_kept_out_of_the_rtf() {
        let mut e = ggtts_fake::FakeEngine::default();
        let wait = std::time::Duration::from_millis(40);
        let mut pieces = 0u32;
        let rows = logged(|| {
            render_document(
                &mut e,
                TEXT,
                &Options::default(),
                Some(&mut |_, _| {
                    pieces += 1;
                    std::thread::sleep(wait);
                    true
                }),
            )
            .unwrap();
        });
        let end = &rows.last().unwrap().2;
        let (wall, engine) = (end["wall_s"].as_f64().unwrap(), end["total_s"].as_f64().unwrap());
        let slept = wait.as_secs_f64() * f64::from(pieces);
        assert!(pieces > 1 && wall - engine >= slept * 0.95, "{end}");
        let rtf_audio = end["rtf"].as_f64().unwrap() * end["audio_s"].as_f64().unwrap();
        assert!(
            engine > 0.0 && (rtf_audio - engine).abs() <= engine * 1e-9,
            "the RTF is engine time over audio: {end}"
        );
        let last_at = rows.iter().rfind(|r| r.0 == "piece").unwrap().2["at_s"]
            .as_f64()
            .unwrap();
        assert!(
            last_at <= engine + 1e-9 && last_at < wall - slept * 0.5,
            "{last_at} {end}"
        );
    }
}
