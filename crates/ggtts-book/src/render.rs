//! Rendering a book through one engine, chapter by chapter, resumable.
//!
//! The engine is passed in already loaded and is used for every chunk of every chapter, so a book loads its model
//! once. Each chunk is rendered by the core chunk step ([`ggtts_core::pipeline::render_chunk`], the step every
//! render is made of) at its planned seeds ([`ChapterPlan::seed_at`]) with the render options (instruction,
//! steering, edge trim) and the observers (the trace), and stored as FLAC through [`run_chapter`], so a killed render
//! resumes where it stopped. A finished chapter is then joined from the stored chunks with the profile's pauses,
//! levelled by the story path's level step, and written as one FLAC.
//!
//! Chunks are joined from the stored files, never from memory, so a chapter rendered in one run and a chapter
//! resumed after a kill are built from the same bytes and come out identical.
//!
//! Instruments run on each chapter FLAC this run wrote, through the same call as `ggtts-render`'s
//! ([`ggtts_instruments::options`]), after every chapter is rendered and the engine is released
//! ([`render_command_options`]).

use sha2::Digest;
use std::io::BufWriter;
use std::path::{Path, PathBuf};

use ggtts_core::engine::{Engine, EngineInfo};
use ggtts_core::flac::encode_flac;
use ggtts_core::hooks::Hooks;
use ggtts_core::options::Options;
use ggtts_core::pipeline::{level, Anchor, DurationJudge, Judge, Observers, RenderOptions};
use ggtts_core::profile::Profile;
use ggtts_core::trace::{emit_header, Events, Header, JsonlEvents, NullEvents};

use crate::book::{Book, Chapter};
use crate::manifest::{run_chapter, ChunkOutput, Draws, Resume, RunError};
use crate::plan::{ChapterPlan, DEFAULT_SEED_ROOT};

/// What happened to one chapter.
#[derive(Debug, Clone, PartialEq)]
pub enum ChapterOutcome {
    /// Rendered (or resumed) and written.
    Written {
        /// The chapter's FLAC.
        file: PathBuf,
        /// Chunks rendered in this run.
        rendered: Vec<usize>,
        /// Chunks taken from an earlier run.
        resumed: usize,
        /// Why an earlier manifest was not used, if one was refused.
        refused: Option<String>,
        /// Done chunks rendered again because the redraw setting changed what a render keeps.
        rejudged: usize,
        /// The chunks whose kept draw the judge found silent, by index: their text was not spoken.
        not_spoken: Vec<usize>,
    },
    /// Front or back matter, left out.
    Skipped { reason: String },
}

/// A chapter's outcome, by its id.
#[derive(Debug, Clone, PartialEq)]
pub struct ChapterReport {
    pub id: String,
    pub outcome: ChapterOutcome,
}

/// How a book renders its chunks: the core step's options, and whether front and back matter are rendered.
#[derive(Debug, Clone)]
pub struct BookRender {
    /// Render front and back matter too.
    pub include_skippable: bool,
    /// The core step's options: instruction, steering, edge trim, and the redraws a chunk the judge rejects gets.
    pub opts: RenderOptions,
}

impl BookRender {
    /// The profile's defaults (its redraws and edge trim), with no instruction and no steering, leaving front and
    /// back matter out.
    pub fn for_profile(profile: &Profile) -> Self {
        Self {
            include_skippable: false,
            opts: RenderOptions::for_profile(profile),
        }
    }
}

/// Render one planned chunk through the core chunk step ([`ggtts_core::pipeline::render_chunk`]) at the plan's seeds
/// ([`ChapterPlan::seed_at`], draw 0, then 1, 2, ... for each redraw) with the render spec's judge, `opts` and the
/// observers `obs`: a draw the judge rejects is redrawn up to `opts.redraw` times, as in a story. The FLAC bytes to
/// store, and the draws made.
pub fn render_chunk(
    engine: &mut dyn Engine,
    plan: &ChapterPlan,
    index: usize,
    opts: &RenderOptions,
    obs: &mut Observers<'_>,
) -> Result<ChunkOutput, String> {
    render_chunk_judged(engine, plan, index, opts, &mut DurationJudge, obs)
}

/// [`render_chunk`] with the caller's `judge` (the options value's, [`ggtts_instruments::judge::judge`]): what a
/// judge that reads back read in each draw is kept in the chunk's [`Draws::reads`].
pub fn render_chunk_judged(
    engine: &mut dyn Engine,
    plan: &ChapterPlan,
    index: usize,
    opts: &RenderOptions,
    judge: &mut dyn Judge,
    obs: &mut Observers<'_>,
) -> Result<ChunkOutput, String> {
    let seeds = |i: usize, _: &str, draw: u32| plan.seed_at(i, draw);
    let kept = ggtts_core::pipeline::render_chunk(engine, &plan.chunks[index].text, index, &seeds, judge, opts, obs)
        .map_err(|e| e.to_string())?;
    chunk_output(kept)
}

/// Where a chapter's anchor goes when one of its chunks sets it ([`crate::anchor`]): handed the chunk's index in the
/// chapter's plan and the anchor.
type SetAnchor<'a> = &'a mut dyn FnMut(usize, &Anchor) -> Result<(), String>;

/// [`render_chunk_judged`] on a read that may anchor its voice: the chunk is cloned from `opts.anchor_clip` where it
/// has one; with none yet on an anchoring read (`anchoring`), a chunk long enough sets it
/// ([`ggtts_core::pipeline::anchor_of`]), `set` is handed it, and `opts` keeps it for the chunks after, so they are
/// drawn as the read's scheduler would have drawn them.
#[allow(clippy::too_many_arguments)]
fn render_chunk_anchoring(
    engine: &mut dyn Engine,
    plan: &ChapterPlan,
    index: usize,
    opts: &mut RenderOptions,
    anchoring: bool,
    judge: &mut dyn Judge,
    obs: &mut Observers<'_>,
    set: SetAnchor<'_>,
) -> Result<ChunkOutput, String> {
    let seeds = |i: usize, _: &str, draw: u32| plan.seed_at(i, draw);
    let kept = ggtts_core::pipeline::render_chunk(engine, &plan.chunks[index].text, index, &seeds, judge, opts, obs)
        .map_err(|e| e.to_string())?;
    if anchoring && opts.anchor_clip.is_none() {
        if let Some(anchor) = ggtts_core::pipeline::anchor_of(&kept) {
            set(index, &anchor)?;
            opts.anchor_clip = Some(std::sync::Arc::new(anchor));
        }
    }
    chunk_output(kept)
}

fn chunk_output(kept: ggtts_core::pipeline::KeptChunk) -> Result<ChunkOutput, String> {
    let pcm: Vec<i16> = kept.samples.iter().map(|&x| to_i16(x)).collect();
    let bytes = encode_flac(&pcm, kept.sample_rate).map_err(|e| e.to_string())?;
    let last = kept.kept();
    if last.stop == ggtts_core::engine::Stop::Abort {
        return Err("aborted chunk cannot be saved as complete".into());
    }
    Ok(ChunkOutput {
        bytes,
        draws: Some(Draws {
            kept: last.draw,
            count: kept.draws.len() as u32,
            stop: Some(last.stop.as_str().to_string()),
            verdict: last.judgement.verdict.map(|v| v.as_str().to_string()),
            reads: kept
                .readings
                .iter()
                .map(|(draw, r)| {
                    let mut r = r.clone();
                    r["draw"] = (*draw).into();
                    r
                })
                .collect(),
        }),
    })
}

fn to_i16(x: f32) -> i16 {
    (f64::from(x).clamp(-1.0, 1.0) * 32767.0).round() as i16
}

/// Render only outstanding chunks with an exact scheduler and persist every
/// kept draw before accepting the next. Original indices determine seeds even
/// when the resumed work is sparse.
#[allow(clippy::too_many_arguments)]
fn run_chapter_scheduled(
    engine: &mut dyn Engine,
    dir: &Path,
    plan: &ChapterPlan,
    opts: &RenderOptions,
    judge: &mut dyn Judge,
    events: &mut dyn Events,
    hooks: &mut Hooks,
    cancel: Option<&ggtts_core::cancel::CancelSignal>,
    rendered: &mut Vec<usize>,
    anchoring: bool,
    set: SetAnchor<'_>,
) -> Result<Resume, String> {
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let start = crate::manifest::resume(dir, plan);
    let mut manifest = start.manifest.clone();
    manifest.save(dir).map_err(|e| e.to_string())?;
    if start.todo.is_empty() {
        return Ok(start);
    }
    // A sparse resume must keep the engine's original chunk indices, not
    // merely their seeds. Until the scheduler accepts an index map, render
    // outstanding chunks directly and reuse the completed files.
    if start.todo.len() != plan.chunks.len() {
        let mut opts = opts.clone();
        for &index in &start.todo {
            if cancel.is_some_and(|signal| signal.is_cancelled()) {
                return Err("offline render cancelled; completed chunks can be resumed".into());
            }
            let mut obs = Observers::new(&mut *events, &mut *hooks);
            if let Some(signal) = cancel {
                obs = obs.with_cancel(signal);
            }
            let started = std::time::Instant::now();
            let output = render_chunk_anchoring(engine, plan, index, &mut opts, anchoring, judge, &mut obs, set)?;
            crate::manifest::save_chunk(
                dir,
                &mut manifest,
                index,
                output,
                Some(started.elapsed().as_millis() as u64),
            )
            .map_err(|e| e.to_string())?;
            rendered.push(index);
        }
        return Ok(start);
    }
    let chunks: Vec<ggtts_core::text::PlannedChunk> = start
        .todo
        .iter()
        .map(|&i| {
            let c = &plan.chunks[i];
            ggtts_core::text::PlannedChunk {
                para: c.paragraph,
                text: c.text.clone(),
                punct: c.punct.clone(),
                last_in_para: c.last_in_para,
            }
        })
        .collect();
    let seeds = |i: usize, _: &str, draw: u32| plan.seed_at(start.todo[i], draw);
    let todo = &start.todo;
    let mut on_anchor = |local: usize, anchor: &Anchor| set(todo[local], anchor);
    let mut obs = Observers::new(events, hooks).with_on_anchor(&mut on_anchor);
    if let Some(signal) = cancel {
        obs = obs.with_cancel(signal);
    }
    ggtts_core::pipeline::render_kept_plan(engine, &chunks, &seeds, judge, opts, &mut obs, &mut |local, kept| {
        if cancel.is_some_and(|signal| signal.is_cancelled()) {
            return Err("offline render cancelled".into());
        }
        let index = start.todo[local];
        let output = chunk_output(kept)?;
        crate::manifest::save_chunk(dir, &mut manifest, index, output, None).map_err(|e| e.to_string())?;
        rendered.push(index);
        Ok(())
    })
    .map_err(|e| format!("render stopped: {e}; completed chunks can be resumed"))?;
    Ok(start)
}

/// The directory a chapter's chunks and manifest live in, and the chapter's FLAC beside it: `NNN-<id>`.
pub fn chapter_stem(index: usize, chapter: &Chapter) -> String {
    let id: String = chapter
        .id
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    format!("{index:03}-{id}")
}

/// Join a finished chapter's stored chunks with the profile's pauses, level it, and write `out` (a `.flac` path)
/// with `tags` in its VORBIS_COMMENT block.
pub fn join_chapter(
    profile: &Profile,
    dir: &Path,
    plan: &ChapterPlan,
    out: &Path,
    tags: &[(String, String)],
) -> Result<PathBuf, String> {
    join_chapter_with_spans(profile, dir, plan, out, tags, None).map(|result| result.0)
}

/// The final level step changes values, not sample positions; gaps are excluded from each span.
fn join_chapter_with_spans(
    profile: &Profile,
    dir: &Path,
    plan: &ChapterPlan,
    out: &Path,
    tags: &[(String, String)],
    cancel: Option<&ggtts_core::cancel::CancelSignal>,
) -> Result<(PathBuf, u32, u64, Vec<crate::manifest::SampleSpan>), String> {
    crate::chapter_join::join(profile, dir, plan, out, tags, cancel)
}

/// The tags a chapter FLAC carries: TITLE (the chapter), ALBUM (the book), one ARTIST per author, TRACKNUMBER (its
/// place among the chapters written), and the ids that tie it to its render.
pub fn chapter_tags(book: &Book, chapter: &Chapter, track: usize, plan: &ChapterPlan) -> Vec<(String, String)> {
    let mut tags = vec![
        ("TITLE".to_string(), chapter.title.clone()),
        ("ALBUM".to_string(), book.title.clone()),
    ];
    tags.extend(book.authors.iter().map(|a| ("ARTIST".to_string(), a.clone())));
    tags.extend([
        ("TRACKNUMBER".to_string(), track.to_string()),
        ("GGTTS_BOOK_ID".to_string(), plan.book_id.clone()),
        ("GGTTS_CHAPTER_ID".to_string(), plan.chapter_id.clone()),
        ("GGTTS_SEED_ROOT".to_string(), plan.seed_root.clone()),
    ]);
    tags
}

/// The file in an output directory that names the book rendered into it.
pub const BOOK_MARKER: &str = "book.json";

/// Refuse an output directory that holds another book; mark a fresh one as this book's. Without this, a second book
/// rendered into the same directory would refuse the first book's manifests and overwrite its chunks.
fn claim_output(out: &Path, book_id: &str) -> Result<(), String> {
    let marker = out.join(BOOK_MARKER);
    match std::fs::read_to_string(&marker) {
        Ok(text) => {
            let held = serde_json::from_str::<serde_json::Value>(&text)
                .ok()
                .and_then(|v| v.get("book_id").and_then(|b| b.as_str()).map(String::from));
            match held {
                Some(id) if id == book_id => Ok(()),
                Some(id) => Err(format!(
                    "{} holds another book ({id}), not {book_id}: render into another --out",
                    out.display()
                )),
                None => Err(format!("{} is not a book marker this tool wrote", marker.display())),
            }
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            let has_entries = std::fs::read_dir(out)
                .map_err(|e| e.to_string())?
                .any(|entry| entry.map_or(true, |e| e.file_name() != crate::work_lock::LOCK_NAME));
            if has_entries {
                return Err(format!(
                    "{} is not empty and holds no {BOOK_MARKER}: render into an empty directory or one this tool wrote",
                    out.display()
                ));
            }
            write_marker(out, book_id, &[], false)
        }
        Err(e) => Err(format!("{}: {e}", marker.display())),
    }
}

/// The format of `book.json`.
pub const MARKER_FORMAT: &str = "ggtts-book-output/1";

/// Write `book.json`: the book rendered into `out`, and the chapter directories its latest render planned, in order.
fn write_marker(out: &Path, book_id: &str, chapters: &[String], complete: bool) -> Result<(), String> {
    let marker = out.join(BOOK_MARKER);
    let text =
        serde_json::json!({"format": MARKER_FORMAT, "book_id": book_id, "chapters": chapters, "complete": complete})
            .to_string();
    crate::manifest::write_atomic(&marker, text.as_bytes()).map_err(|e| format!("{}: {e}", marker.display()))
}

/// What a render's chunks come from, recorded in every chapter manifest and checked on resume: the engine family,
/// backend and parity, the profile, each model file's role and SHA-256, the speaker, and the ggtts build.
pub fn provenance(engine: &dyn Engine, files: &[(String, String)], speaker: Option<&str>) -> serde_json::Value {
    let info = engine.info();
    serde_json::json!({
        "family": info.family,
        "backend": info.backend,
        "parity": info.parity,
        "profile": engine.profile().name,
        "files": files.iter().map(|(role, sha)| serde_json::json!({"role": role, "sha256": sha})).collect::<Vec<_>>(),
        "speaker": speaker,
        "ggtts_version": ggtts_core::VERSION,
        "ggtts_commit": ggtts_core::SOURCE_COMMIT,
    })
}

/// The engine, the files it came from (role and SHA-256) and its speaker: what [`render_command`]'s loader returns.
pub struct LoadedEngine {
    pub engine: Box<dyn Engine>,
    pub files: Vec<(String, String)>,
    pub speaker: Option<String>,
}

/// The whole `ggtts-book render`: read the book, load the engine once through `load`, plan every chapter with the
/// engine's own profile, tie the plans to the engine's provenance, and render into `out`. The book is read before the
/// engine is loaded, so a refused book costs no model load.
pub fn render_command(
    book_path: &Path,
    out: &Path,
    seed_root: &str,
    load: impl FnOnce() -> Result<LoadedEngine, String>,
) -> Result<serde_json::Value, String> {
    render_command_with(book_path, out, seed_root, false, load)
}

/// [`render_command`], rendering front and back matter too when `include_skippable`.
pub fn render_command_with(
    book_path: &Path,
    out: &Path,
    seed_root: &str,
    include_skippable: bool,
    load: impl FnOnce() -> Result<LoadedEngine, String>,
) -> Result<serde_json::Value, String> {
    let mut options = Options::default();
    options.output.out = Some(out.to_path_buf());
    options.book.seed_root = Some(seed_root.to_string());
    options.book.include_skippable = include_skippable;
    render_command_options(book_path, &options, load)
}

/// The render options that change the audio, from the provenance record ([`ggtts_core::options::record`]): the
/// style instruction (when not empty), the steering, Kitten-TTS 2's whole output head when it is on, and the Qwen3-TTS
/// sampler settings, frame cap and language given (`sampling`): [`ggtts_core::options::REPORTED`]. `Null` when
/// there are none. Every chapter manifest records it, and a resume under other render options is refused
/// ([`crate::manifest::ManifestError::Mismatch`]).
pub fn render_identity(options: &Options, info: &EngineInfo) -> serde_json::Value {
    let record = ggtts_core::options::record(options, info);
    let mut kept: serde_json::Map<String, serde_json::Value> = ggtts_core::options::REPORTED
        .into_iter()
        .filter_map(|k| record.get(k).map(|v| (k.to_string(), v.clone())))
        .collect();
    // The edge kept at each chunk changes every chunk's audio, so a resume under another one starts the chapter again.
    if let Some(edge) = options.render.edge_s {
        kept.insert("edge_s".into(), edge.into());
    }
    // The anchor changes every chunk after the one that sets it, so a resume with it turned off starts the chapter
    // again. On, the default, it is left out, so a manifest written before it existed still matches: on an engine
    // that does not anchor, nothing changes.
    if options.render.anchor == Some(false) {
        kept.insert("anchor".into(), false.into());
    }
    // A given narrator changes every chunk, so a resume under another clip, or none, starts the chapter again. The
    // clip is named by its content, not its path; with none it is left out, so earlier manifests still match.
    if options.render.anchor != Some(false) {
        if let Some(path) = &options.render.anchor_clip {
            let named = std::fs::read(path)
                .map(|bytes| {
                    sha2::Sha256::digest(&bytes)
                        .iter()
                        .map(|b| format!("{b:02x}"))
                        .collect::<String>()
                })
                .unwrap_or_else(|e| format!("unreadable: {e}"));
            kept.insert("anchor_clip".into(), named.into());
        }
    }
    // A scheduler that is not exact may draw differently (its identity class says how), so a resume under another one
    // starts the chapter again. An exact one (`auto`, the default since #800, `sequential`, `overlapped`) draws the
    // same tokens and samples, so it is left out, and a manifest written under any of them matches the others.
    let exact = ggtts_core::variants::scheduler(&options.render.scheduler)
        .is_some_and(|v| v.identity == ggtts_core::variants::Identity::Exact);
    if !exact {
        kept.insert("scheduler".into(), record["scheduler"].clone());
    }
    // The judge decides which draw is kept, so a resume under another one starts the chapter again. Its ASR and run
    // bar are its identity; the model's path and the device are where it runs, not what it decides.
    if let Some(spec) = options
        .render
        .judge
        .as_deref()
        .and_then(|s| ggtts_instruments::judge::parse(s).ok())
    {
        kept.insert(
            "judge".into(),
            serde_json::json!({"asr": spec.name, "min_run": spec.min_run}),
        );
    }
    if kept.is_empty() {
        serde_json::Value::Null
    } else {
        serde_json::Value::Object(kept)
    }
}

/// [`render_command`] with the shared options value ([`ggtts_core::options`]): the output directory
/// (`output.out`), the book section (`book.seed_root`, else [`DEFAULT_SEED_ROOT`]; `book.include_skippable`), the
/// render section's instruction and steering, and the trace (`observe.trace`, `observe.trace_level`). The load
/// section is the caller's: `load` opens the engine. The steering file is read before the engine is loaded, so a bad
/// one costs no model load. Options that do not apply to a book are refused by the command line before this
/// ([`crate::options`]).
pub fn render_command_options(
    book_path: &Path,
    options: &Options,
    load: impl FnOnce() -> Result<LoadedEngine, String>,
) -> Result<serde_json::Value, String> {
    if options.output.adaptive_buffer_ms.is_some() {
        return Err(
            "output.adaptive_buffer_ms: a playback sink owns buffering; this surface does not play audio".into(),
        );
    }
    if options.output.playback_prebuffer_ms.is_some() {
        return Err(
            "output.playback_prebuffer_ms: a playback sink owns buffering; this surface does not play audio".into(),
        );
    }
    let out = options.output.out.as_deref().ok_or("render needs --out DIR")?;
    let seed_root = options.book.seed_root.as_deref().unwrap_or(DEFAULT_SEED_ROOT);
    let book = Book::open(book_path).map_err(|e| e.to_string())?;
    let mut options = options.clone();
    // A steering file named by URL is downloaded into the cache first (`ggtts_load::resolve_steer`).
    ggtts_load::resolve_steer(&mut options, &mut |m| eprintln!("ggtts-book: {m}")).map_err(|e| e.to_string())?;
    options.read_steering().map_err(|e| e.to_string())?;
    // An instrument that cannot be found, or a reference a book supplies itself, is refused before the engine
    // loads or any chapter is rendered.
    let instruments = ggtts_instruments::options::config(&options)?;
    if let Some(c) = &instruments {
        refuse_given_reference(c)?;
    }
    // The judge, its ASR started before the engine loads, so one that cannot run costs no model load.
    let mut judge = ggtts_instruments::judge::judge(&options)?;
    let LoadedEngine {
        mut engine,
        files,
        speaker,
    } = load()?;
    // The load section against what the engine supports, in the words every front end shows (`options::check`): a
    // load option it lacks is refused when asked for, and ignored with one warning and listed in the record when it
    // came only from the environment. The render section is checked by `render_plan` before anything is drawn.
    let load_only = Options {
        load: options.load.clone(),
        marks: options.marks.clone(),
        ..Options::default()
    };
    let checked = ggtts_core::options::check(&load_only, &engine.capabilities()).map_err(|r| r.to_string())?;
    for w in &checked.warnings {
        eprintln!("{w}");
    }
    options.load = checked.options.load;
    options.marks = checked.options.marks;
    let profile = *engine.profile();
    let mut opts = options.render_options(&profile).map_err(|e| e.to_string())?;
    // A book's batched chapters decode whole (#977): its resume manifest records the scheduler, not the decode, so a
    // resumed chapter must draw the samples the first pass drew.
    opts.batch_decode = "whole".into();
    let settings = BookRender {
        include_skippable: options.book.include_skippable,
        opts,
    };
    let mut plans = crate::plan::plan_book(&profile, &book, seed_root)?;
    let engine_record = provenance(engine.as_ref(), &files, speaker.as_deref());
    let identity = render_identity(&options, engine.info());
    let reported = ggtts_core::options::reported(&ggtts_core::options::record(&options, engine.info()));
    for plan in &mut plans {
        plan.engine = engine_record.clone();
        plan.render = identity.clone();
    }
    // The output is claimed before the trace file is created, so a render refused for another book's --out leaves an
    // existing trace file as it was.
    std::fs::create_dir_all(out).map_err(|e| format!("{}: {e}", out.display()))?;
    {
        let _work_lock = crate::work_lock::acquire(out)?;
        claim_output(out, &book.book_id())?;
    }
    let trace_level = options.observe.trace_level.unwrap_or(1);
    let mut trace = match &options.observe.trace {
        Some(path) => Some(
            std::fs::File::create(path)
                .map(|f| JsonlEvents::new(BufWriter::new(f), trace_level))
                .map_err(|e| format!("--trace {}: {e}", path.display()))?,
        ),
        None => None,
    };
    let reports = {
        let events: &mut dyn Events = match trace.as_mut() {
            Some(t) => t,
            None => &mut NullEvents,
        };
        let mut header = Header::for_engine(engine.as_ref(), trace_level);
        header.instruction = settings.opts.instruction.clone().filter(|i| !i.is_empty());
        header.steer = settings.opts.steer.as_ref().map(|s| s.record());
        emit_header(events, &header);
        render_book_judged(engine.as_mut(), &book, &plans, out, &settings, judge.as_mut(), events)?
    };
    if let Some(t) = trace {
        t.finish().map_err(|e| format!("--trace: {e}"))?;
    }
    // The engine is released before any instrument runs, as in ggtts-render: an instrument may load a model of its
    // own on the same device.
    drop(engine);
    let measured = match &instruments {
        Some(config) => {
            let models: Vec<serde_json::Value> = files
                .iter()
                .map(|(role, sha)| serde_json::json!({"role": role, "sha256": sha}))
                .collect();
            measure_chapters(config, &options, &reports, &plans, &models, &reported)?
        }
        None => Vec::new(),
    };
    let chapters: Vec<_> = reports
        .iter()
        .map(|r| match &r.outcome {
            ChapterOutcome::Written {
                file,
                rendered,
                resumed,
                refused,
                rejudged,
                not_spoken,
            } => {
                let mut c = serde_json::json!({
                    "id": r.id,
                    "state": "written",
                    "file": file.strip_prefix(out).unwrap_or(file).to_string_lossy(),
                    "rendered": rendered.len(),
                    "resumed": resumed,
                    "refused_manifest": refused,
                });
                if *rejudged > 0 {
                    c["rejudged"] = (*rejudged).into();
                }
                if !not_spoken.is_empty() {
                    let texts = plans.iter().find(|p| p.chapter_id == r.id);
                    c["not_spoken"] = not_spoken
                        .iter()
                        .map(|&i| serde_json::json!({"chunk": i, "text": texts.map(|p| p.chunks[i].text.as_str())}))
                        .collect();
                }
                if let Some(m) = measured.iter().find(|m| m.id == r.id) {
                    c["instruments"] = m.to_json(out);
                }
                c
            }
            ChapterOutcome::Skipped { reason } => serde_json::json!({"id": r.id, "state": "skipped", "reason": reason}),
        })
        .collect();
    let mut report = serde_json::json!({
        "format": "ggtts-book-render/1",
        "book_id": book.book_id(),
        "engine": engine_record,
        "seed_root": seed_root,
        "chapters": chapters,
    });
    if !identity.is_null() {
        report["render"] = identity;
    }
    if let Some(config) = &instruments {
        report["measurement"] = if measurement_complete(config, &measured) {
            "complete"
        } else {
            "incomplete"
        }
        .into();
    }
    Ok(report)
}

/// Whether a chapter was measured, and when.
#[derive(Debug, Clone, PartialEq)]
pub enum Measured {
    /// Measured in this run.
    ThisRun,
    /// Measured by an earlier run with the same chapter FLAC and the same settings: its `measured.json`.
    EarlierRun,
    /// Not measured, for this reason; the next run measures it.
    No(String),
}

/// One written chapter's instrument run: its id, its report directory, when it was measured, and what came of it
/// (the instruments' statuses and why the measurement is incomplete; empty when it was not measured).
pub struct ChapterMeasurement {
    pub id: String,
    pub report_dir: PathBuf,
    pub measured: Measured,
    pub status: serde_json::Map<String, serde_json::Value>,
    pub incomplete: Vec<String>,
}

impl ChapterMeasurement {
    /// The chapter's `instruments` entry in the render report: the report directory (relative to `out` when inside
    /// it), when it was measured, each instrument's status, and why the measurement is incomplete, if it is.
    pub fn to_json(&self, out: &Path) -> serde_json::Value {
        let (measured, reason) = match &self.measured {
            Measured::ThisRun => ("this run", None),
            Measured::EarlierRun => ("earlier run", None),
            Measured::No(why) => ("no", Some(why.clone())),
        };
        let mut v = serde_json::json!({
            "report": self.report_dir.strip_prefix(out).unwrap_or(&self.report_dir).to_string_lossy(),
            "measured": measured,
            "status": self.status,
            "complete": matches!(self.measured, Measured::ThisRun | Measured::EarlierRun) && self.incomplete.is_empty(),
            "incomplete": self.incomplete,
        });
        if let Some(r) = reason {
            v["reason"] = r.into();
        }
        v
    }
}

/// Whether the book's measurement is complete: every measured chapter is, and, when an instrument is required, no
/// written chapter was left unmeasured (as `ggtts-render` counts a required instrument that never ran).
pub fn measurement_complete(config: &ggtts_instruments::Config, measured: &[ChapterMeasurement]) -> bool {
    measured.iter().all(|m| match m.measured {
        Measured::ThisRun | Measured::EarlierRun => m.incomplete.is_empty(),
        Measured::No(_) => config.require.is_empty(),
    })
}

/// Refuse a `reference_file` given for a book: the book gives each chapter its own text, and one file cannot be every
/// chapter's.
pub fn refuse_given_reference(config: &ggtts_instruments::Config) -> Result<(), String> {
    use ggtts_instruments::catalogue::REFERENCE_ARG;
    match config
        .instruments
        .iter()
        .find(|e| e.args.iter().any(|(k, _)| k == REFERENCE_ARG))
    {
        Some(e) => Err(format!(
            "--instrument {}: arg.{REFERENCE_ARG} is refused by ggtts-book render: a book gives each chapter its own \
             text as the reference, so leave it out",
            e.name
        )),
        None => Ok(()),
    }
}

/// A chapter's spoken text, as its reference: its chunks, a line per paragraph.
pub fn chapter_reference(plan: &ChapterPlan) -> String {
    let mut text = String::new();
    for c in &plan.chunks {
        text.push_str(&c.text);
        if c.last_in_para {
            text.push('\n');
        }
    }
    if !text.ends_with('\n') {
        text.push('\n');
    }
    text
}

/// The file in a chapter's report directory that records a finished measurement.
pub const MEASURED_STAMP: &str = "measured.json";
/// Its format.
pub const MEASURED_FORMAT: &str = "ggtts-book-measured/1";

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

/// Measure every written chapter not yet measured with the same chapter FLAC and the same settings. A chapter whose
/// report directory holds a matching `measured.json` is taken from it ([`Measured::EarlierRun`]); any other is
/// measured now, and stamped when no instrument failed. So a resumed book measures the chapters an interrupted run never measured, and a re-run
/// with other instruments measures every chapter again.
///
/// Each chapter is one render of the run (its id is the chapter's directory name), with its report beside its FLAC
/// (`NNN-<id>.report`), or under `observe.report` when given (`<report>/NNN-<id>`). The run is `observe.run`, else
/// `book-<unix seconds>`, one for the whole book. An instrument that takes a reference (an ASR) is given the chapter's
/// own text, written to `reference.txt` in its report directory. The book's trace covers every chapter, so no chapter
/// is given an event stream, and an instrument that needs one is `skipped` with that reason. Under
/// `on_instrument_error: abort`, a chapter where an instrument failed stops the measuring of the chapters after it
/// ([`Measured::No`]); a later chapter with a matching stamp is still taken from it. The stamp's signature covers the
/// chapter FLAC, the settings, and each instrument's version and program ([`ggtts_instruments::runner::identity`]).
pub fn measure_chapters(
    config: &ggtts_instruments::Config,
    options: &Options,
    reports: &[ChapterReport],
    plans: &[ChapterPlan],
    models: &[serde_json::Value],
    reported: &serde_json::Map<String, serde_json::Value>,
) -> Result<Vec<ChapterMeasurement>, String> {
    use ggtts_instruments::catalogue::{find, REFERENCE_ARG};
    let run = ggtts_instruments::options::run_id(options, "book");
    let mut measured = Vec::new();
    let mut aborted: Option<String> = None;
    for (r, plan) in reports.iter().zip(plans) {
        let ChapterOutcome::Written { file, .. } = &r.outcome else {
            continue;
        };
        let stem = file.file_stem().and_then(|s| s.to_str()).unwrap_or(&r.id).to_string();
        let report_dir = options
            .observe
            .report
            .as_ref()
            .map_or_else(|| file.with_extension("report"), |d| d.join(&stem));
        let entry = |measured, status, incomplete| ChapterMeasurement {
            id: r.id.clone(),
            report_dir: report_dir.clone(),
            measured,
            status,
            incomplete,
        };
        // The chapter's own config: every reference-taking instrument reads the chapter's text.
        let reference = report_dir.join("reference.txt");
        let mut chapter_config = config.clone();
        let mut needs_reference = false;
        for e in &mut chapter_config.instruments {
            if find(&e.name).is_some_and(|k| k.takes_reference) {
                e.args
                    .push((REFERENCE_ARG.to_string(), reference.to_string_lossy().into_owned()));
                e.args.sort();
                needs_reference = true;
            }
        }
        let flac = std::fs::read(file).map_err(|e| format!("{}: {e}", file.display()))?;
        // What the measurement depends on: the audio, the settings, and each instrument's version and program, so an
        // instrument updated in place (a new catalogue version, an edited command script) measures again.
        let instruments: Vec<String> = chapter_config
            .instruments
            .iter()
            .map(ggtts_instruments::runner::identity)
            .collect();
        let signature = hex(&ggtts_core::seed::sha256(
            format!(
                "{}\n{chapter_config:?}\n{}",
                hex(&ggtts_core::seed::sha256(&flac)),
                instruments.join("\n")
            )
            .as_bytes(),
        ));
        let stamp_path = report_dir.join(MEASURED_STAMP);
        let stamp = std::fs::read(&stamp_path)
            .ok()
            .and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok())
            .filter(|v| v["format"] == MEASURED_FORMAT && v["signature"] == signature.as_str());
        if let Some(v) = stamp {
            let status = v["status"].as_object().cloned().unwrap_or_default();
            let incomplete = v["incomplete"]
                .as_array()
                .map(|a| a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect())
                .unwrap_or_default();
            measured.push(entry(Measured::EarlierRun, status, incomplete));
            continue;
        }
        // After an abort, a chapter with no kept measurement is not measured; one with a kept one is taken above.
        if let Some(why) = &aborted {
            measured.push(entry(Measured::No(why.clone()), serde_json::Map::new(), Vec::new()));
            continue;
        }
        // A stamp that no longer matches is removed before the run, so an interrupted run leaves none.
        let _ = std::fs::remove_file(&stamp_path);
        if needs_reference {
            std::fs::create_dir_all(&report_dir).map_err(|e| format!("{}: {e}", report_dir.display()))?;
            std::fs::write(&reference, chapter_reference(plan)).map_err(|e| format!("{}: {e}", reference.display()))?;
        }
        let finished = ggtts_instruments::options::Finished {
            run: run.clone(),
            render: stem,
            audio: file.clone(),
            audio_state: ggtts_core::report::AudioState::Trimmed,
            audio_seconds: flac_seconds(file),
            events: None,
            models: Some(models.to_vec()),
            reported: reported.clone(),
            default_report_dir: report_dir.clone(),
        };
        let (_, summary) = ggtts_instruments::options::run(
            &chapter_config,
            &finished,
            None,
            ggtts_core::logging::Settings::default(),
        )
        .map_err(|e| format!("chapter {}: instruments: {e}", r.id))?;
        let status: serde_json::Map<String, serde_json::Value> = summary
            .envelopes
            .iter()
            .map(|e| (e.name.clone(), e.status.as_str().into()))
            .collect();
        // Only a measurement in which no instrument failed is kept for later runs: a failure (a crash, a timeout, an
        // invalid envelope) or an abort is measured again next time.
        if summary.failures() == 0 && !summary.aborted {
            let stamp = serde_json::json!({
                "format": MEASURED_FORMAT,
                "signature": signature,
                "run": run,
                "status": status,
                "incomplete": summary.incomplete,
            });
            crate::manifest::write_atomic(&stamp_path, stamp.to_string().as_bytes())
                .map_err(|e| format!("{}: {e}", stamp_path.display()))?;
        }
        if summary.aborted {
            aborted = Some(format!(
                "an instrument failed on chapter {} and on_instrument_error is abort",
                r.id
            ));
        }
        measured.push(entry(Measured::ThisRun, status, summary.incomplete.clone()));
    }
    Ok(measured)
}

/// The chapter's length in seconds, from its FLAC's stream info.
fn flac_seconds(path: &Path) -> Option<f64> {
    let info = claxon::FlacReader::open(path).ok()?.streaminfo();
    let samples = info.samples?;
    (info.sample_rate > 0).then(|| samples as f64 / f64::from(info.sample_rate))
}

/// Render every chapter of `book` into `out`, with `engine` loaded once for all of them.
///
/// Skippable chapters (front and back matter) are left out. A chapter whose chunk fails stops the render with that
/// chunk named; what was finished is kept, and the next run resumes from it.
pub fn render_book(
    engine: &mut dyn Engine,
    book: &Book,
    plans: &[ChapterPlan],
    out: &Path,
) -> Result<Vec<ChapterReport>, String> {
    render_book_with(engine, book, plans, out, false)
}

/// [`render_book`], rendering front and back matter too when `include_skippable`.
pub fn render_book_with(
    engine: &mut dyn Engine,
    book: &Book,
    plans: &[ChapterPlan],
    out: &Path,
    include_skippable: bool,
) -> Result<Vec<ChapterReport>, String> {
    let settings = BookRender {
        include_skippable,
        ..BookRender::for_profile(engine.profile())
    };
    render_book_observed(engine, book, plans, out, &settings, &mut NullEvents)
}

/// [`render_book`] with `settings` (the core step's options and whether front and back matter are rendered), feeding
/// every rendered chunk's trace events into `events`. Chunks resumed from an earlier run are not rendered, so they are
/// not traced.
pub fn render_book_observed(
    engine: &mut dyn Engine,
    book: &Book,
    plans: &[ChapterPlan],
    out: &Path,
    settings: &BookRender,
    events: &mut dyn Events,
) -> Result<Vec<ChapterReport>, String> {
    render_book_judged(engine, book, plans, out, settings, &mut DurationJudge, events)
}

/// [`render_book_observed`] with the caller's `judge` for every chunk.
pub fn render_book_judged(
    engine: &mut dyn Engine,
    book: &Book,
    plans: &[ChapterPlan],
    out: &Path,
    settings: &BookRender,
    judge: &mut dyn Judge,
    events: &mut dyn Events,
) -> Result<Vec<ChapterReport>, String> {
    render_book_judged_cancellable(engine, book, plans, out, settings, judge, events, None)
}

/// Render without playback pacing. A cancellation
/// signal, when supplied, stops generation and leaves completed chunks resumable.
#[allow(clippy::too_many_arguments)]
pub fn render_book_judged_cancellable(
    engine: &mut dyn Engine,
    book: &Book,
    plans: &[ChapterPlan],
    out: &Path,
    settings: &BookRender,
    judge: &mut dyn Judge,
    events: &mut dyn Events,
    cancel: Option<&ggtts_core::cancel::CancelSignal>,
) -> Result<Vec<ChapterReport>, String> {
    if cancel.is_some_and(|signal| signal.is_cancelled()) {
        return Err("offline render cancelled".into());
    }
    let planned: Vec<String> = book
        .chapters
        .iter()
        .zip(plans)
        .enumerate()
        .filter(|(_, (c, p))| (settings.include_skippable || !c.skippable) && !p.chunks.is_empty())
        .map(|(i, (c, _))| chapter_stem(i, c))
        .collect();
    render_book_from_planner(
        engine,
        book,
        out,
        settings,
        judge,
        events,
        cancel,
        &planned,
        plans.len(),
        false,
        &mut |i, _| Ok(plans[i].clone()),
    )
}

/// Render an EPUB without planning every chapter in advance. The book marker
/// names all speakable chapters before output begins, so incomplete work is
/// never mistaken for a finished export. A later planning failure can occur
/// after earlier chapters have been saved and can be resumed.
///
/// Every chunk's seed comes from `seed_root` and its place in the book
/// ([`DEFAULT_SEED_ROOT`] where the caller has none). A chapter saved under
/// another seed root, engine or render identity does not match its new plan,
/// so it is rendered again rather than refused.
#[allow(clippy::too_many_arguments)]
pub fn render_book_lazy_cancellable(
    engine: &mut dyn Engine,
    book: &Book,
    profile: &Profile,
    engine_identity: &serde_json::Value,
    render_identity: &serde_json::Value,
    seed_root: &str,
    out: &Path,
    settings: &BookRender,
    judge: &mut dyn Judge,
    events: &mut dyn Events,
    cancel: Option<&ggtts_core::cancel::CancelSignal>,
) -> Result<Vec<ChapterReport>, String> {
    if cancel.is_some_and(|signal| signal.is_cancelled()) {
        return Err("offline render cancelled".into());
    }
    if events.level() > 0 {
        return Err("offline kept-chunk scheduling does not yet support tracing".into());
    }
    if settings.opts.frame_streams() {
        return Err("offline kept-chunk scheduling requires chunk delivery".into());
    }
    if !matches!(settings.opts.scheduler.as_str(), "auto" | "sequential" | "overlapped") {
        return Err("offline kept-chunk scheduling supports exact schedulers only".into());
    }
    let book_id = book.book_id();
    let planned: Vec<String> = book
        .chapters
        .iter()
        .enumerate()
        .filter(|(_, c)| {
            (settings.include_skippable || !c.skippable)
                && c.blocks
                    .iter()
                    .any(|b| ggtts_core::text::validate_speech(b.text()).is_ok())
        })
        .map(|(i, c)| chapter_stem(i, c))
        .collect();
    render_book_from_planner(
        engine,
        book,
        out,
        settings,
        judge,
        events,
        cancel,
        &planned,
        book.chapters.len(),
        true,
        &mut |_, chapter| {
            let mut plan = crate::plan::plan_chapter(profile, &book_id, chapter, seed_root)?;
            plan.engine = engine_identity.clone();
            plan.render = render_identity.clone();
            Ok(plan)
        },
    )
}

#[allow(clippy::too_many_arguments)]
fn render_book_from_planner(
    engine: &mut dyn Engine,
    book: &Book,
    out: &Path,
    settings: &BookRender,
    judge: &mut dyn Judge,
    events: &mut dyn Events,
    cancel: Option<&ggtts_core::cancel::CancelSignal>,
    planned: &[String],
    count: usize,
    scheduled: bool,
    make_plan: &mut dyn FnMut(usize, &Chapter) -> Result<ChapterPlan, String>,
) -> Result<Vec<ChapterReport>, String> {
    if cancel.is_some_and(|signal| signal.is_cancelled()) {
        return Err("offline render cancelled".into());
    }
    let include_skippable = settings.include_skippable;
    let mut hooks = Hooks::new();
    std::fs::create_dir_all(out).map_err(|e| format!("{}: {e}", out.display()))?;
    let _work_lock = crate::work_lock::acquire(out)?;
    claim_output(out, &book.book_id())?;
    write_marker(out, &book.book_id(), planned, false)?;
    // The narrator a chunk of the book set, kept across chapters and resumes ([`crate::anchor`]).
    let anchoring = ggtts_core::pipeline::anchors(engine, &settings.opts);
    let mut stored = match settings.opts.anchor_clip.as_deref().filter(|_| anchoring) {
        // A book given its narrator stores it as the anchor from the first chapter, over any it kept.
        Some(clip) => {
            let given = crate::anchor::Stored::given(clip.clone());
            crate::anchor::save(out, &given)?;
            Some(given)
        }
        None if anchoring => match crate::anchor::load(out) {
            // An anchor a clip gave is not the book's own: with no clip, the book anchors on its own chunk again.
            Some(s) if s.given.is_some() => {
                crate::anchor::discard(out)?;
                None
            }
            kept => kept,
        },
        None => None,
    };
    let mut reports = Vec::new();
    let mut track = 0;
    for (i, chapter) in book.chapters.iter().take(count).enumerate() {
        if cancel.is_some_and(|signal| signal.is_cancelled()) {
            return Err("offline render cancelled; completed chunks can be resumed".into());
        }
        let mut plan = make_plan(i, chapter)?;
        plan.redraw = settings.opts.redraw;
        plan.redraw_on = settings.opts.redraw_on;
        if let Some(reason) = chapter
            .skip_reason
            .clone()
            .filter(|_| chapter.skippable && !include_skippable)
        {
            reports.push(ChapterReport {
                id: chapter.id.clone(),
                outcome: ChapterOutcome::Skipped { reason },
            });
            continue;
        }
        if plan.chunks.is_empty() {
            let reason = "nothing to speak".to_string();
            reports.push(ChapterReport {
                id: chapter.id.clone(),
                outcome: ChapterOutcome::Skipped { reason },
            });
            continue;
        }
        let stem = chapter_stem(i, chapter);
        let dir = out.join(&stem);
        // The chapter that set the stored anchor keeps it only while the chunk that set it is still saved under this
        // plan; otherwise that chunk is drawn again and sets it again.
        if stored.as_ref().is_some_and(|s| {
            s.given.is_none() && s.chapter == i && crate::manifest::resume(&dir, &plan).todo.contains(&s.chunk)
        }) {
            crate::anchor::discard(out)?;
            stored = None;
        }
        let mut opts = settings.opts.clone();
        // Chapters before the one that set it were drawn unanchored, and are again.
        opts.anchor_clip = stored
            .as_ref()
            .filter(|s| s.chapter <= i)
            .map(|s| std::sync::Arc::new(s.anchor.clone()));
        let mut set_anchor = |chunk: usize, anchor: &Anchor| {
            let s = crate::anchor::Stored {
                chapter: i,
                chunk,
                anchor: anchor.clone(),
                given: None,
            };
            crate::anchor::save(out, &s)?;
            stored = Some(s);
            Ok(())
        };
        let mut rendered = Vec::new();
        let start: Resume = if scheduled {
            run_chapter_scheduled(
                engine,
                &dir,
                &plan,
                &opts,
                judge,
                events,
                &mut hooks,
                cancel,
                &mut rendered,
                anchoring,
                &mut set_anchor,
            )
            .map_err(|e| format!("chapter {}: {e}", chapter.id))?
        } else {
            run_chapter(&dir, &plan, |p, index| {
                if cancel.is_some_and(|signal| signal.is_cancelled()) {
                    return Err("offline render cancelled".into());
                }
                rendered.push(index);
                let mut obs = Observers::new(&mut *events, &mut hooks);
                if let Some(signal) = cancel {
                    obs = obs.with_cancel(signal);
                }
                render_chunk_anchoring(
                    engine,
                    p,
                    index,
                    &mut opts,
                    anchoring,
                    &mut *judge,
                    &mut obs,
                    &mut set_anchor,
                )
            })
            .map_err(|e| match e {
                RunError::Render { index, reason } => format!(
                    "render stopped at chapter {}, chunk {index}: {reason}; completed chunks can be resumed",
                    chapter.id
                ),
                RunError::Io(e) => format!("chapter {}: {e}", chapter.id),
            })?
        };
        if cancel.is_some_and(|signal| signal.is_cancelled()) {
            return Err("offline render cancelled; completed chunks can be resumed".into());
        }
        let profile = *engine.profile();
        track += 1;
        let tags = chapter_tags(book, chapter, track, &plan);
        let (file, sample_rate, sample_count, spans) =
            join_chapter_with_spans(&profile, &dir, &plan, &out.join(format!("{stem}.flac")), &tags, cancel)?;
        let hash = crate::chapter_join::hash_file(&file, cancel)?;
        crate::manifest::Manifest::record_chapter_with_spans_hash(
            &dir,
            &plan,
            &format!("{stem}.flac"),
            &hash,
            sample_rate,
            sample_count,
            spans,
        )
        .map_err(|e| format!("chapter {}: {e}", chapter.id))?;
        let not_spoken = crate::manifest::Manifest::load(&dir, &plan)
            .map(|m| m.not_spoken())
            .map_err(|e| format!("chapter {}: {e}", chapter.id))?;
        reports.push(ChapterReport {
            id: chapter.id.clone(),
            outcome: ChapterOutcome::Written {
                file,
                resumed: plan.chunks.len() - start.todo.len(),
                rendered,
                refused: start.refused.map(|e| e.to_string()),
                rejudged: start.rejudged.len(),
                not_spoken,
            },
        });
    }
    if cancel.is_some_and(|signal| signal.is_cancelled()) {
        return Err("offline render cancelled; completed chunks can be resumed".into());
    }
    write_marker(out, &book.book_id(), planned, true)?;
    Ok(reports)
}

/// Create a feedback page from a completed chapter and its verified final PCM.
pub fn feedback_chapter(dir: &Path, page: &Path) -> Result<(), String> {
    use ggtts_core::feedback::{from_heard_pcm, render_html, HeardChunk};
    use ggtts_core::seed::{hex, sha256};
    use serde_json::{json, Value};
    use std::io::Write;

    fn field<'a>(v: &'a Value, name: &str) -> Result<&'a str, String> {
        v.get(name)
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| format!("missing {name}"))
    }
    fn number(v: &Value, name: &str) -> Result<u64, String> {
        v.get(name)
            .and_then(Value::as_u64)
            .ok_or_else(|| format!("missing {name}"))
    }
    fn filename(s: &str) -> Result<&Path, String> {
        let p = Path::new(s);
        if p.components().count() != 1 || !matches!(p.components().next(), Some(std::path::Component::Normal(_))) {
            return Err("invalid chapter filename".into());
        }
        Ok(p)
    }
    let body = crate::manifest::Manifest::read_body(dir).map_err(|e| e.to_string())?;
    let book_id = field(&body, "book_id")?;
    let chapter_id = field(&body, "chapter_id")?;
    let seed_root = field(&body, "seed_root")?;
    let chapter = body.get("chapter_file").ok_or("missing chapter file")?;
    let path = dir
        .parent()
        .ok_or("chapter directory has no parent")?
        .join(filename(field(chapter, "file")?)?);
    let bytes = std::fs::read(&path).map_err(|e| format!("cannot read chapter: {e}"))?;
    let hash = hex(&sha256(&bytes));
    if field(chapter, "sha256")? != hash {
        return Err("chapter hash mismatch".into());
    }
    let spans = body.get("chapter_spans").ok_or("missing chapter spans")?;
    if field(spans, "chapter_sha256")? != hash {
        return Err("chapter span hash mismatch".into());
    }
    let rate = u32::try_from(number(spans, "sample_rate")?).map_err(|_| "invalid sample rate")?;
    let mut reader = claxon::FlacReader::new(std::io::Cursor::new(bytes)).map_err(|e| e.to_string())?;
    let info = reader.streaminfo();
    if info.sample_rate != rate || info.channels != 1 || info.bits_per_sample != 16 {
        return Err("chapter audio format mismatch".into());
    }
    let pcm: Vec<i16> = reader
        .samples()
        .map(|s| i16::try_from(s.map_err(|e| e.to_string())?).map_err(|_| "invalid PCM sample".to_string()))
        .collect::<Result<_, _>>()?;
    if number(spans, "sample_count")? != pcm.len() as u64 {
        return Err("chapter sample count mismatch".into());
    }
    let chunks = body.get("chunks").and_then(Value::as_array).ok_or("missing chunks")?;
    let ranges = spans.get("chunks").and_then(Value::as_array).ok_or("missing spans")?;
    if chunks.is_empty() || chunks.len() != ranges.len() {
        return Err("chunk/span count mismatch".into());
    }
    let mut heard = Vec::new();
    let mut reconstructed = vec![0.0f32; pcm.len()];
    for (i, (c, span)) in chunks.iter().zip(ranges).enumerate() {
        if number(c, "index")? != i as u64 || field(c, "state")? != "done" {
            return Err("invalid chunk state".into());
        }
        let text = field(c, "text")?;
        let text_hash = hex(&sha256(text.as_bytes()));
        if field(c, "text_sha256")? != text_hash {
            return Err("chunk text hash mismatch".into());
        }
        let draw = u32::try_from(number(c, "kept_draw")?).map_err(|_| "invalid kept draw")?;
        let count = number(c, "draws")?;
        if count != u64::from(draw) + 1 {
            return Err("invalid draw count".into());
        }
        let paragraph = usize::try_from(number(c, "paragraph")?).map_err(|_| "invalid paragraph")?;
        let chunk = usize::try_from(number(c, "chunk")?).map_err(|_| "invalid chunk index")?;
        let key = crate::plan::SeedKey {
            seed_root,
            book_id,
            chapter_id,
            paragraph,
            chunk,
            draw: 0,
            text_sha256: &text_hash,
        };
        if number(c, "seed")? != u64::from(crate::plan::seed(&key)) {
            return Err("chunk seed mismatch".into());
        }
        let seed = u64::from(crate::plan::seed(&crate::plan::SeedKey { draw, ..key }));
        let stop = match field(c, "kept_stop")? {
            "eos" => ggtts_core::engine::Stop::Eos,
            "cap" => ggtts_core::engine::Stop::Cap,
            _ => return Err("invalid kept stop".into()),
        };
        let span = span.as_array().filter(|v| v.len() == 2).ok_or("invalid span")?;
        let start = usize::try_from(span[0].as_u64().ok_or("invalid span start")?).map_err(|_| "invalid span start")?;
        let end = usize::try_from(span[1].as_u64().ok_or("invalid span end")?).map_err(|_| "invalid span end")?;
        if start >= end || end > pcm.len() {
            return Err("invalid span bounds".into());
        }
        let output = c.get("output").ok_or("missing chunk output")?;
        let source = dir.join(filename(field(output, "file")?)?);
        let source_bytes = std::fs::read(&source).map_err(|e| e.to_string())?;
        if field(output, "sha256")? != hex(&sha256(&source_bytes)) {
            return Err("chunk audio hash mismatch".into());
        }
        let mut source_reader =
            claxon::FlacReader::new(std::io::Cursor::new(source_bytes)).map_err(|e| e.to_string())?;
        let source_info = source_reader.streaminfo();
        if source_info.sample_rate != rate || source_info.channels != 1 || source_info.bits_per_sample != 16 {
            return Err("chunk audio format mismatch".into());
        }
        let source_pcm: Vec<i32> = source_reader
            .samples()
            .collect::<Result<_, _>>()
            .map_err(|e| e.to_string())?;
        if source_pcm.len() != end - start {
            return Err("chunk span length mismatch".into());
        }
        for (dst, sample) in reconstructed[start..end].iter_mut().zip(source_pcm) {
            *dst = sample as f32 / 32768.0;
        }
        heard.push(HeardChunk {
            text,
            draw,
            seed,
            stop,
            start,
            end,
        });
    }
    let profile_name = field(&body, "profile")?;
    let profile = crate::plan::engine_profile("fake")?;
    if profile.name != profile_name {
        return Err("unsupported chapter profile".into());
    }
    level(&profile, &mut reconstructed);
    if reconstructed
        .iter()
        .map(|&v| ggtts_core::flac::to_i16(v))
        .ne(pcm.iter().copied())
    {
        return Err("chapter audio does not match its chunks and spans".into());
    }
    let id = format!("chapter-{}", &hash[..24]);
    let render = json!({"audio":{"path":path.to_string_lossy(),"sha256":hash},
        "book_id":book_id,"chapter_id":chapter_id,"seed_root":seed_root,
        "engine":body.get("engine"),"settings":body.get("render")});
    let bundle = from_heard_pcm(&pcm, rate, &heard, &id, &hash, render)?;
    let html = render_html(&bundle.input)?;
    let companion = PathBuf::from(format!("{}.provenance.json", page.display()));
    if page == companion || page.exists() || companion.exists() {
        return Err("feedback destination already exists".into());
    }
    let parent = page
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let mut staged = Vec::new();
    for (dest, data) in [
        (
            companion.as_path(),
            serde_json::to_vec_pretty(&bundle.provenance).map_err(|e| e.to_string())?,
        ),
        (page, html.into_bytes()),
    ] {
        let temp = parent.join(format!(".ggtts-feedback-{}-{}", std::process::id(), staged.len()));
        let mut created = false;
        let result = (|| -> Result<(), String> {
            let mut f = std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&temp)
                .map_err(|e| e.to_string())?;
            created = true;
            f.write_all(&data)
                .and_then(|_| f.sync_all())
                .map_err(|e| e.to_string())?;
            std::fs::hard_link(&temp, dest).map_err(|e| e.to_string())?;
            Ok(())
        })();
        if created {
            let _ = std::fs::remove_file(&temp);
        }
        if let Err(e) = result {
            for p in &staged {
                let _ = std::fs::remove_file(p);
            }
            return Err(format!("cannot publish feedback: {e}"));
        }
        staged.push(dest.to_path_buf());
    }
    Ok(())
}
