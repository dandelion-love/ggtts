//! The capability conformance test: every option of the options table (`ggtts_core::options::TABLE`), for every front
//! end, is carried, refused with a reason, or a known gap from a baseline that can only shrink.
//!
//! * **The table** ([`FRONT_ENDS`]) gives each front end one cell per option: [`Cell::Carried`],
//!   [`Cell::Refused`] with the reason, or [`Cell::Gap`] with the issue that closes it. An option with no cell on a
//!   front end fails, naming the option, and so does a cell for an option the table does not have.
//! * **Declared is not exercised.** A cell is exercised when a probe ([`probes`]) drives the front end with the option
//!   set and sees it where it is read (an output file, a trace line, the seed a trace records) or sees the refusal. A
//!   probe that sees `Carried` closes a gap: the test then fails until the gap's line leaves the baseline. Every other
//!   cell is declared, and the test prints how many.
//! * **The gap baseline**, `conformance/gaps.txt`: exactly the table's gaps, one line each. A gap missing from it
//!   fails (so a new option cannot enter as a gap), and so does a line whose cell is no longer a gap.
//!   `scripts/check_conformance_base.py --base REF` refuses a line that is not in the file at `REF`, so the file
//!   only shrinks.
//! * **Binding surface snapshots**, `conformance/surfaces.txt`: the pyo3 `load`, `render` and `render_stream`
//!   parameters, `ggtts.h`'s `ggtts_settings` fields and exported functions, and `Ggtts.kt`'s `external fun`s. Any
//!   change fails, naming each added name and whether a row of the options table spells it.
//! * **The render path**: nothing outside the shared pipeline calls an engine's `generate`, `generate_traced`,
//!   `generate_hooked` or `decode` to render, except the files in `conformance/render-path-exceptions.txt`, which the
//!   same `--base` check keeps shrinking. See [`engine_calls`] for what the scan counts and leaves out.
//!
//! The counts are written to stderr directly (libtest captures only the print macros), so they reach the CI log.

#[path = "../../ggtts-core/tests/surfaces/mod.rs"]
mod surfaces;

#[path = "../../ggtts-book/tests/common/mod.rs"]
mod book_fixtures;

use std::collections::{BTreeMap, BTreeSet};
use std::ffi::{CStr, CString};
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

use ggtts_core::options::{Descriptor, Kind, LANGUAGES, TABLE};
use surfaces::{known, read, root, Entry, Surface};

// ── the table ──────────────────────────────────────────────────────────────────────────────────────────────────────

/// What a front end does with an option.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Cell {
    /// Passed through to where it is read.
    Carried,
    /// Refused, for this reason.
    Refused(&'static str),
    /// Not carried yet: the issue that closes it (a story of the one-render-surface epic, or the bug that tracks it).
    Gap(u32),
}

use Cell::{Carried, Gap, Refused};

/// One front end and its cells: groups of option keys (`section.name`), each group sharing a cell.
struct FrontEnd {
    id: &'static str,
    cells: &'static [(&'static [&'static str], Cell)],
}

const LOAD: &[&str] = &[
    "load.engine",
    "load.model",
    "load.codec",
    "load.voice",
    "load.speaker",
    "load.device",
    "load.threads",
    "load.offline",
    "load.cache_dir",
];
const KITTEN_HEAD: &[&str] = &["load.kitten_full_head"];
/// The device profile (#830): resolved in `ggtts_load::profile`, the one step every front end runs before loading.
const PROFILE: &[&str] = &["load.profile"];
/// A model file by its role in the engine's registry row: checked against the roles in `options::check`, and
/// resolved in the loader's one step.
const FILE_BY_ROLE: &[&str] = &["load.file"];
const SAMPLER: &[&str] = &ggtts_core::options::SAMPLER;
const STEER: &[&str] = &[
    "render.steer",
    "render.steer_scale",
    "render.steer_layers",
    "render.steer_scales",
];
const TRACE: &[&str] = &["observe.trace", "observe.trace_level"];
const CODES: &[&str] = &["observe.codes"];
const FEEDBACK: &[&str] = &["observe.feedback_page"];
const LAYER_STATS: &[&str] = &["observe.layer_stats", "observe.layer_stats_layers"];
const REPORTS: &[&str] = &[
    "observe.timing_report",
    "observe.timing_version",
    "observe.duration_report",
];
const LOG: &[&str] = &["observe.log_level", "observe.log_format"];
const INSTRUMENTS: &[&str] = &[
    "observe.instruments",
    "observe.instrument",
    "observe.require",
    "observe.on_instrument_error",
    "observe.instrument_timeout",
    "observe.instrument_device",
    "observe.report",
    "observe.run",
];
const PLAYBACK_POLICY: &[&str] = &["output.adaptive_buffer_ms", "output.playback_prebuffer_ms"];
const NO_PLAYBACK_POLICY: &str = "a playback sink owns buffering; this surface does not play audio";
const STREAM_LEVEL: &[&str] = &["output.stream_raw", "output.stream_level_seconds"];
const STREAM: &[&str] = &[
    "output.stream",
    "output.stream_format",
    "output.stream_raw",
    "output.stream_level_seconds",
];
const BOOK: &[&str] = &["book.seed_root", "book.include_skippable"];
/// The scheduler variant (#609): every front end carries it through the options value to the engine's capabilities,
/// which refuse a value the engine does not run before anything is drawn.
const SCHEDULER: &[&str] = &["render.scheduler"];
const BATCH_DECODE: &[&str] = &["render.batch_decode"];
/// The stream unit variant (#626): carried to the engine's capabilities as the scheduler is; the fake engine every
/// probe loads refuses `frame` in their words.
const STREAM_UNIT: &[&str] = &["render.stream_unit"];

const BOOK_BATCH_DECODE: &str = "a book's batched chapters decode whole, so a resumed chapter draws the same samples";
const NOT_A_BOOK: &str = "ggtts-book's own options: ggtts-render renders a text or a story, not a book";
const ONE_OF: &str = "--text and --story are one or the other";
const TEXT_SALT: &str = "a one-chunk plan renders at --seed: there is no story seed to salt";
const NO_INSTRUMENTS: &str =
    "instruments are programs run on a finished file; run them with `ggtts-render` or on the file";
const NO_FILE: &str = "a binding hands the PCM to its caller and writes no file";
const NO_STORY_FILE: &str = "a binding renders the text it is given; a story file is ggtts-render --story's";
const NOT_BOOK_FRONT: &str = "ggtts-book's own options";
const NO_TIMINGS: &str = "a binding returns the samples, not timings or reports";
/// The level is carried (`ggtts_load::log`, #865); the format belongs to the platform's log.
const LOG_LEVEL: &[&str] = &["observe.log_level"];
const LOG_FORMAT: &[&str] = &["observe.log_format"];
const NO_LOG_FORMAT: &str = "a binding's log goes to its platform's own log (logcat, Python's logging, the host's                              subscriber), which owns the format";
const ANDROID_TRACE: &str = "the trace is a desktop observer: refused on Android";
const CPU_ONLY: &str = "the Android build is CPU only";
const ENGINE_READS_ENV: &str =
    "the kitten-tts-2 engine reads GGTTS_KITTEN_FULL_HEAD=1 from the environment itself: a binding takes no option for it";
const NEVER_DOWNLOADS: &str = "the app never downloads: its models are installed with it";
const PARITY_TOOL: &str = "an engine parity tool; render with ggtts-render --engine kitten-tts-2";
const TEXT_HOLD: &str =
    "--text renders one chunk, and the stream levels it by its own gain whatever the hold; give it with --story";
const TEXT_JUDGE: &str = "--text renders one draw and keeps it; the judge redraws a story's chunks (--story)";
const TEXT_REDRAW: &str = "--text renders one draw and keeps it; redraws are a story's (--story)";
const NO_JUDGE: &str =
    "the ASR judge starts a Python process beside the render: judge with ggtts-render --story or ggtts-book";
// `ggtts_book::options::refusal`'s reasons, word for word (checked by `book_refusals_are_the_books_own`).
const BOOK_TEXT: &str = "a book renders its chapters, not a text or a story file";
const BOOK_SEED: &str = "a book's seeds come from --seed-root and each chunk's place in the book";
const BOOK_STREAM: &str = "a book is written as one FLAC per chapter, not streamed";
const BOOK_REPORTS: &str = "a book writes no timing or duration report";
const BOOK_LOG: &str = "a book writes no log";
const BOOK_CODES: &str = "a book writes no codes file: render a chapter's text with ggtts-render --codes";
const BOOK_TIMINGS: &str = "a book does not take it";
const BOOK_ANCHOR_OUT: &str =
    "a book keeps its narrator in its work directory (anchor.f32), so it writes no anchor file";
const BOOK_PREVIEW: &str = "a book renders whole chapters: cap a preview with ggtts-render or a binding";
const BOOK_LANGUAGE: &str = "a book is read in one language, fixed when its engine loads: use --language";
const BOOK_CHUNK: &str =
    "a book is chunked by its model's profile, recorded in its plan so a resume reads the same chunks";
const TEXT_CHUNK: &str = "--text renders its text as one chunk, unplanned";

/// Every front end of the direction document (`docs/architecture-direction.md`), with `ggtts-render`'s two modes
/// apart because they carry different options.
const FRONT_ENDS: &[FrontEnd] = &[
    FrontEnd {
        id: "render-story",
        cells: &[
            (LOAD, Carried),
            (KITTEN_HEAD, Carried),
            (PROFILE, Carried),
            (FILE_BY_ROLE, Carried),
            (SAMPLER, Carried),
            (
                &[
                    "render.story",
                    "render.instruction",
                    "render.redraw",
                    "render.judge",
                    "render.measure_timings",
                ],
                Carried,
            ),
            (STEER, Carried),
            (&["render.text"], Refused(ONE_OF)),
            (&["render.seed"], Gap(215)),
            (&["render.seed_salt", "render.edge_s"], Carried),
            (
                &[
                    "render.chunk_ceiling",
                    "render.split_at_sentence_end",
                    "render.first_chunk_ceiling",
                    "render.live_plan",
                    "render.pause_holds",
                    "render.anchor",
                    "render.anchor_clip",
                    "render.anchor_out",
                    "render.max_read_s",
                    "render.read_language",
                    "render.max_gap_s",
                    "render.max_first_audio_s",
                    "render.rtf_tie",
                ],
                Carried,
            ),
            (TRACE, Carried),
            (CODES, Carried),
            (FEEDBACK, Carried),
            (LAYER_STATS, Carried),
            (REPORTS, Carried),
            (LOG, Carried),
            (INSTRUMENTS, Carried),
            (&["output.out"], Carried),
            (STREAM, Carried),
            (PLAYBACK_POLICY, Refused(NO_PLAYBACK_POLICY)),
            (SCHEDULER, Carried),
            (BATCH_DECODE, Carried),
            (STREAM_UNIT, Carried),
            (BOOK, Refused(NOT_A_BOOK)),
        ],
    },
    FrontEnd {
        id: "render-text",
        cells: &[
            (LOAD, Carried),
            (KITTEN_HEAD, Carried),
            (PROFILE, Carried),
            (FILE_BY_ROLE, Carried),
            (SAMPLER, Carried),
            (
                &[
                    "render.text",
                    "render.seed",
                    "render.instruction",
                    "render.measure_timings",
                ],
                Carried,
            ),
            (STEER, Carried),
            (&["render.story"], Refused(ONE_OF)),
            (&["render.seed_salt"], Refused(TEXT_SALT)),
            (&["render.judge"], Refused(TEXT_JUDGE)),
            (&["render.redraw"], Refused(TEXT_REDRAW)),
            (&["render.edge_s"], Gap(180)),
            (
                &[
                    "render.chunk_ceiling",
                    "render.split_at_sentence_end",
                    "render.first_chunk_ceiling",
                ],
                Refused(TEXT_CHUNK),
            ),
            // One chunk has nothing to plan, so the live plan changes nothing; it is taken, as a whole read takes it.
            (
                &[
                    "render.live_plan",
                    "render.pause_holds",
                    "render.anchor",
                    "render.anchor_clip",
                    "render.anchor_out",
                    "render.max_read_s",
                    "render.read_language",
                    "render.max_gap_s",
                    "render.max_first_audio_s",
                    "render.rtf_tie",
                ],
                Carried,
            ),
            (TRACE, Carried),
            (CODES, Carried),
            (FEEDBACK, Carried),
            (LAYER_STATS, Carried),
            (REPORTS, Carried),
            (LOG, Carried),
            (INSTRUMENTS, Carried),
            (&["output.out", "output.stream", "output.stream_format"], Carried),
            (&["output.stream_raw"], Carried),
            (&["output.stream_level_seconds"], Refused(TEXT_HOLD)),
            (PLAYBACK_POLICY, Refused(NO_PLAYBACK_POLICY)),
            (SCHEDULER, Carried),
            (BATCH_DECODE, Carried),
            (STREAM_UNIT, Carried),
            (BOOK, Refused(NOT_A_BOOK)),
        ],
    },
    FrontEnd {
        id: "book",
        cells: &[
            (LOAD, Carried),
            (KITTEN_HEAD, Carried),
            (PROFILE, Carried),
            (FILE_BY_ROLE, Carried),
            (SAMPLER, Carried),
            (&["render.instruction", "render.redraw", "render.judge"], Carried),
            (STEER, Carried),
            (&["render.text", "render.story"], Refused(BOOK_TEXT)),
            (&["render.seed", "render.seed_salt"], Refused(BOOK_SEED)),
            // Declared here, not probed: a book render needs an EPUB, which this test does not build. The book's own
            // test shows it carried and recorded: the_edge_reaches_every_chapter_and_a_resume_under_another_starts_again.
            (&["render.edge_s"], Carried),
            (
                &[
                    "render.chunk_ceiling",
                    "render.split_at_sentence_end",
                    "render.first_chunk_ceiling",
                    "render.live_plan",
                    "render.pause_holds",
                    "render.max_gap_s",
                    "render.max_first_audio_s",
                    "render.rtf_tie",
                ],
                Refused(BOOK_CHUNK),
            ),
            // Declared here, not probed, as edge_s: the book's own test renders two chapters and a resume with it.
            (&["render.anchor"], Carried),
            // Declared here, not probed, as edge_s: the book's own test gives a clip, resumes under another and none.
            (&["render.anchor_clip"], Carried),
            (&["render.anchor_out"], Refused(BOOK_ANCHOR_OUT)),
            (&["render.max_read_s"], Refused(BOOK_PREVIEW)),
            (&["render.read_language"], Refused(BOOK_LANGUAGE)),
            (&["render.measure_timings"], Refused(BOOK_TIMINGS)),
            (TRACE, Carried),
            (CODES, Refused(BOOK_CODES)),
            (FEEDBACK, Refused("a book does not produce a feedback page yet")),
            (LAYER_STATS, Refused("a book writes no layer statistics artifact")),
            (REPORTS, Refused(BOOK_REPORTS)),
            (LOG, Refused(BOOK_LOG)),
            (INSTRUMENTS, Carried),
            (&["output.out"], Carried),
            (STREAM, Refused(BOOK_STREAM)),
            (PLAYBACK_POLICY, Refused(NO_PLAYBACK_POLICY)),
            (SCHEDULER, Carried),
            (BATCH_DECODE, Refused(BOOK_BATCH_DECODE)),
            (STREAM_UNIT, Refused(BOOK_STREAM)),
            (BOOK, Carried),
        ],
    },
    FrontEnd {
        id: "c-abi",
        cells: &[
            (LOAD, Carried),
            (KITTEN_HEAD, Refused(ENGINE_READS_ENV)),
            (PROFILE, Carried),
            (FILE_BY_ROLE, Carried),
            (SAMPLER, Carried),
            (&["render.text", "render.seed_salt", "render.instruction"], Carried),
            (&["render.story"], Refused(NO_STORY_FILE)),
            (&["render.seed"], Carried),
            (&["render.judge"], Refused(NO_JUDGE)),
            (STEER, Carried),
            (
                &[
                    "render.redraw",
                    "render.edge_s",
                    "render.chunk_ceiling",
                    "render.split_at_sentence_end",
                    "render.first_chunk_ceiling",
                    "render.live_plan",
                    "render.pause_holds",
                    "render.anchor",
                    "render.anchor_clip",
                    "render.anchor_out",
                    "render.max_read_s",
                    "render.read_language",
                    "render.max_gap_s",
                    "render.max_first_audio_s",
                    "render.rtf_tie",
                ],
                Carried,
            ),
            (&["render.measure_timings"], Refused(NO_TIMINGS)),
            (TRACE, Carried),
            (CODES, Refused(NO_FILE)),
            (FEEDBACK, Refused(NO_FILE)),
            (LAYER_STATS, Refused(NO_FILE)),
            (REPORTS, Refused(NO_TIMINGS)),
            (LOG_LEVEL, Carried),
            (LOG_FORMAT, Refused(NO_LOG_FORMAT)),
            (INSTRUMENTS, Refused(NO_INSTRUMENTS)),
            (&["output.out", "output.stream_format"], Refused(NO_FILE)),
            (&["output.stream"], Carried),
            (STREAM_LEVEL, Carried),
            (PLAYBACK_POLICY, Refused(NO_PLAYBACK_POLICY)),
            (SCHEDULER, Carried),
            (BATCH_DECODE, Carried),
            (STREAM_UNIT, Carried),
            (BOOK, Refused(NOT_BOOK_FRONT)),
        ],
    },
    FrontEnd {
        id: "python",
        cells: &[
            (
                &[
                    "load.engine",
                    "load.model",
                    "load.codec",
                    "load.voice",
                    "load.speaker",
                    "load.device",
                    "load.threads",
                    "load.offline",
                ],
                Carried,
            ),
            (&["load.cache_dir"], Carried),
            (KITTEN_HEAD, Refused(ENGINE_READS_ENV)),
            (PROFILE, Carried),
            (FILE_BY_ROLE, Carried),
            (SAMPLER, Carried),
            (&["render.text", "render.seed_salt", "render.instruction"], Carried),
            (&["render.story"], Refused(NO_STORY_FILE)),
            (&["render.seed"], Carried),
            (&["render.judge"], Refused(NO_JUDGE)),
            (STEER, Carried),
            (
                &[
                    "render.edge_s",
                    "render.redraw",
                    "render.chunk_ceiling",
                    "render.split_at_sentence_end",
                    "render.first_chunk_ceiling",
                    "render.live_plan",
                    "render.pause_holds",
                    "render.anchor",
                    "render.anchor_clip",
                    "render.anchor_out",
                    "render.max_read_s",
                    "render.read_language",
                    "render.max_gap_s",
                    "render.max_first_audio_s",
                    "render.rtf_tie",
                ],
                Carried,
            ),
            (&["render.measure_timings"], Refused(NO_TIMINGS)),
            (TRACE, Carried),
            (CODES, Refused(NO_FILE)),
            (FEEDBACK, Refused(NO_FILE)),
            (LAYER_STATS, Refused(NO_FILE)),
            (REPORTS, Refused(NO_TIMINGS)),
            (LOG_LEVEL, Carried),
            (LOG_FORMAT, Refused(NO_LOG_FORMAT)),
            (INSTRUMENTS, Refused(NO_INSTRUMENTS)),
            (&["output.out", "output.stream_format"], Refused(NO_FILE)),
            (&["output.stream"], Carried),
            (STREAM_LEVEL, Carried),
            (PLAYBACK_POLICY, Refused(NO_PLAYBACK_POLICY)),
            (SCHEDULER, Carried),
            (BATCH_DECODE, Carried),
            (STREAM_UNIT, Carried),
            (BOOK, Refused(NOT_BOOK_FRONT)),
        ],
    },
    FrontEnd {
        id: "kotlin",
        cells: &[
            (
                &[
                    "load.engine",
                    "load.model",
                    "load.codec",
                    "load.voice",
                    "load.speaker",
                    "load.threads",
                    "load.offline",
                    "load.cache_dir",
                ],
                Carried,
            ),
            (&["load.device"], Refused(CPU_ONLY)),
            (KITTEN_HEAD, Refused(ENGINE_READS_ENV)),
            (PROFILE, Carried),
            (FILE_BY_ROLE, Carried),
            (SAMPLER, Carried),
            (&["render.text", "render.seed_salt", "render.instruction"], Carried),
            (&["render.story"], Refused(NO_STORY_FILE)),
            (&["render.seed"], Carried),
            (&["render.judge"], Refused(NO_JUDGE)),
            (&["render.steer"], Carried),
            // Probed on `Recorder`, an engine that steers and redraws, loaded through `kotlin::load_over`.
            (
                &["render.steer_scale", "render.steer_layers", "render.steer_scales"],
                Carried,
            ),
            (&["render.edge_s"], Carried),
            (&["render.redraw"], Carried),
            (
                &[
                    "render.chunk_ceiling",
                    "render.split_at_sentence_end",
                    "render.first_chunk_ceiling",
                    "render.live_plan",
                    "render.pause_holds",
                    "render.anchor",
                    "render.anchor_clip",
                    "render.anchor_out",
                    "render.max_read_s",
                    "render.read_language",
                    "render.max_gap_s",
                    "render.max_first_audio_s",
                    "render.rtf_tie",
                ],
                Carried,
            ),
            (&["render.measure_timings"], Refused(NO_TIMINGS)),
            (TRACE, Refused(ANDROID_TRACE)),
            (CODES, Refused(NO_FILE)),
            (FEEDBACK, Refused(NO_FILE)),
            (LAYER_STATS, Refused(NO_FILE)),
            (REPORTS, Refused(NO_TIMINGS)),
            (LOG_LEVEL, Carried),
            (LOG_FORMAT, Refused(NO_LOG_FORMAT)),
            (INSTRUMENTS, Refused(NO_INSTRUMENTS)),
            (&["output.out", "output.stream_format"], Refused(NO_FILE)),
            (&["output.stream"], Carried),
            (STREAM_LEVEL, Carried),
            (PLAYBACK_POLICY, Refused(NO_PLAYBACK_POLICY)),
            (SCHEDULER, Carried),
            (BATCH_DECODE, Carried),
            (STREAM_UNIT, Carried),
            (BOOK, Refused(NOT_BOOK_FRONT)),
        ],
    },
    FrontEnd {
        id: "android",
        // The app's request, its saved voices and its render calls hold the options document and hand it to the
        // Kotlin binding unread (android/system/.../TtsBinding.kt, GgttsBinding), so it carries and refuses what the
        // binding does, by the binding's own refusal; `android_probes` checks the hand-over and takes the Kotlin
        // probes' verdicts. The app's own choices: it never downloads, and it streams raw unless the document says.
        cells: &[
            (
                &[
                    "load.engine",
                    "load.model",
                    "load.codec",
                    "load.voice",
                    "load.speaker",
                    "load.threads",
                    "load.cache_dir",
                ],
                Carried,
            ),
            (&["load.device"], Refused(CPU_ONLY)),
            (&["load.offline"], Refused(NEVER_DOWNLOADS)),
            (KITTEN_HEAD, Refused(ENGINE_READS_ENV)),
            (PROFILE, Carried),
            (FILE_BY_ROLE, Carried),
            // The app hands its options document to the Kotlin binding, which carries them.
            (SAMPLER, Carried),
            (&["render.text", "render.seed_salt", "render.instruction"], Carried),
            (&["render.story"], Refused(NO_STORY_FILE)),
            (&["render.seed"], Carried),
            (&["render.judge"], Refused(NO_JUDGE)),
            (
                &[
                    "render.steer",
                    "render.edge_s",
                    "render.steer_scales",
                    "render.chunk_ceiling",
                    "render.split_at_sentence_end",
                    "render.first_chunk_ceiling",
                    "render.live_plan",
                    "render.pause_holds",
                    "render.anchor",
                    "render.anchor_clip",
                    "render.anchor_out",
                    "render.max_read_s",
                    "render.read_language",
                    "render.max_gap_s",
                    "render.max_first_audio_s",
                    "render.rtf_tie",
                ],
                Carried,
            ),
            // Handed to the binding in the document like the rest, so the app carries them exactly when the Kotlin
            // binding does (its probes on `Recorder`). The app cannot carry more than the binding:
            // `the_app_carries_no_more_than_its_binding` holds the two rows together.
            (&["render.steer_scale", "render.steer_layers", "render.redraw"], Carried),
            (&["render.measure_timings"], Refused(NO_TIMINGS)),
            (TRACE, Refused(ANDROID_TRACE)),
            (CODES, Refused(NO_FILE)),
            (FEEDBACK, Refused(NO_FILE)),
            (LAYER_STATS, Refused(NO_FILE)),
            (REPORTS, Refused(NO_TIMINGS)),
            (LOG_LEVEL, Carried),
            (LOG_FORMAT, Refused(NO_LOG_FORMAT)),
            (INSTRUMENTS, Refused(NO_INSTRUMENTS)),
            (&["output.out", "output.stream_format"], Refused(NO_FILE)),
            (&["output.stream"], Carried),
            (STREAM_LEVEL, Carried),
            (PLAYBACK_POLICY, Refused(NO_PLAYBACK_POLICY)),
            (SCHEDULER, Carried),
            (BATCH_DECODE, Carried),
            (STREAM_UNIT, Carried),
            (BOOK, Refused(NOT_BOOK_FRONT)),
        ],
    },
    FrontEnd {
        id: "kitten",
        cells: &[
            (LOAD, Refused(PARITY_TOOL)),
            (KITTEN_HEAD, Refused(PARITY_TOOL)),
            (PROFILE, Refused(PARITY_TOOL)),
            (FILE_BY_ROLE, Refused(PARITY_TOOL)),
            (SAMPLER, Refused(PARITY_TOOL)),
            (
                &[
                    "render.text",
                    "render.story",
                    "render.seed",
                    "render.seed_salt",
                    "render.instruction",
                    "render.redraw",
                    "render.judge",
                    "render.edge_s",
                    "render.chunk_ceiling",
                    "render.split_at_sentence_end",
                    "render.first_chunk_ceiling",
                    "render.live_plan",
                    "render.pause_holds",
                    "render.anchor",
                    "render.anchor_clip",
                    "render.anchor_out",
                    "render.max_read_s",
                    "render.read_language",
                    "render.max_gap_s",
                    "render.max_first_audio_s",
                    "render.rtf_tie",
                    "render.measure_timings",
                ],
                Refused(PARITY_TOOL),
            ),
            (STEER, Refused(PARITY_TOOL)),
            (TRACE, Refused(PARITY_TOOL)),
            (CODES, Refused(PARITY_TOOL)),
            (FEEDBACK, Refused(PARITY_TOOL)),
            (LAYER_STATS, Refused(PARITY_TOOL)),
            (REPORTS, Refused(PARITY_TOOL)),
            (LOG, Refused(PARITY_TOOL)),
            (INSTRUMENTS, Refused(PARITY_TOOL)),
            (&["output.out"], Refused(PARITY_TOOL)),
            (STREAM, Refused(PARITY_TOOL)),
            (PLAYBACK_POLICY, Refused(NO_PLAYBACK_POLICY)),
            (SCHEDULER, Refused(PARITY_TOOL)),
            (BATCH_DECODE, Refused(PARITY_TOOL)),
            (STREAM_UNIT, Refused(PARITY_TOOL)),
            (BOOK, Refused(PARITY_TOOL)),
        ],
    },
];

// ── introspection ──────────────────────────────────────────────────────────────────────────────────────────────

/// What the C ABI states about itself since version 5: the options schema (`ggtts_options_schema`), a loaded engine's
/// capability statement (`ggtts_capabilities`) and the key of a refused option (`ggtts_last_error_key`).
const INTROSPECTION: [&str; 3] = ["options_schema", "capabilities", "refused_key"];

const CLI_SCHEMA: &str = "a command-line tool takes flags, which its --help lists; the schema to read is the library's";
const CLI_CAPABILITIES: &str =
    "a command-line tool refuses an option its engine lacks before rendering; the statement to read is the library's";
const CLI_KEY: &str = "a command-line tool prints the refusal and exits; there is no error value to carry a key";
const APP: &str = "the app is not a programming interface: it sets its options on its own screens";

/// Each front end's cell for the three, in [`INTROSPECTION`]'s order. Carried or refused, never a gap.
const INTROSPECTION_CELLS: &[(&str, [Cell; 3])] = &[
    (
        "render-story",
        [Refused(CLI_SCHEMA), Refused(CLI_CAPABILITIES), Refused(CLI_KEY)],
    ),
    (
        "render-text",
        [Refused(CLI_SCHEMA), Refused(CLI_CAPABILITIES), Refused(CLI_KEY)],
    ),
    (
        "book",
        [Refused(CLI_SCHEMA), Refused(CLI_CAPABILITIES), Refused(CLI_KEY)],
    ),
    ("c-abi", [Carried, Carried, Carried]),
    ("python", [Carried, Carried, Carried]),
    ("kotlin", [Carried, Carried, Carried]),
    ("android", [Refused(APP), Refused(APP), Refused(APP)]),
    (
        "kitten",
        [Refused(PARITY_TOOL), Refused(PARITY_TOOL), Refused(PARITY_TOOL)],
    ),
];

/// What each binding states, beside the C ABI's own: the schema, the fake engine's statement and the key of a
/// refused option, through the binding's own core. A binding carries one only when it equals the C ABI's.
fn introspection_probes() -> Vec<(&'static str, &'static str, bool)> {
    use ggtts_ffi::{ggtts_capabilities, ggtts_load, ggtts_options_schema, ggtts_string_free};
    let value = |t: &str| -> serde_json::Value { serde_json::from_str(t).unwrap() };
    let c_schema = value(unsafe { CStr::from_ptr(ggtts_options_schema()) }.to_str().unwrap());
    let c_statement = {
        let e = CString::new("fake").unwrap();
        let (mut h, null) = (0u64, std::ptr::null());
        assert_eq!(unsafe { ggtts_load(e.as_ptr(), null, null, null, 0, &mut h) }, 0);
        let _freed = Freed(h);
        let mut json = std::ptr::null_mut();
        assert_eq!(unsafe { ggtts_capabilities(h, &mut json) }, 0);
        let text = unsafe { CStr::from_ptr(json) }.to_str().unwrap().to_string();
        unsafe { ggtts_string_free(json) };
        value(&text)
    };
    let steer = r#"{"render": {"steer": "s.safetensors"}}"#;
    let mut out = Vec::new();
    // The C ABI: its schema is the table's, its statement the shared one's, and a refusal leaves its key.
    out.push(("c-abi", "options_schema", c_schema == ggtts_core::options::schema()));
    out.push((
        "c-abi",
        "capabilities",
        c_statement["format"] == ggtts_core::capabilities::STATEMENT_FORMAT,
    ));
    let doc = CString::new(r#"{"load": {"engine": "fake"}}"#).unwrap();
    let mut h = 0u64;
    assert_eq!(unsafe { ggtts_ffi::ggtts_load_opts(doc.as_ptr(), &mut h) }, 0);
    let freed = Freed(h);
    let (text, steer_c) = (CString::new("你好。").unwrap(), CString::new(steer).unwrap());
    let (mut p, mut n, mut r) = (std::ptr::null_mut(), 0usize, 0u32);
    let code = unsafe {
        ggtts_ffi::ggtts_render_opts(
            h,
            text.as_ptr(),
            steer_c.as_ptr(),
            None,
            std::ptr::null_mut(),
            &mut p,
            &mut n,
            &mut r,
        )
    };
    let key = ggtts_ffi::ggtts_last_error_key();
    let c_key = (!key.is_null()).then(|| unsafe { CStr::from_ptr(key) }.to_string_lossy().into_owned());
    out.push((
        "c-abi",
        "refused_key",
        code != 0 && c_key.as_deref() == Some("render.steer"),
    ));
    drop(freed);
    // Python, through its core.
    {
        use ggtts_py::core::{guard_keyed, load, LoadRequest};
        out.push((
            "python",
            "options_schema",
            value(&ggtts_py::core::options_schema()) == c_schema,
        ));
        let req = LoadRequest {
            engine: Some("fake".into()),
            ..Default::default()
        };
        let (handle, _) = load(&req, &mut |_| {}).unwrap();
        out.push((
            "python",
            "capabilities",
            value(&handle.capabilities().unwrap()) == c_statement,
        ));
        let refused = guard_keyed(|| handle.render_with("你好。", None, Some(steer)));
        out.push((
            "python",
            "refused_key",
            matches!(refused, Err((_, Some(k))) if k == "render.steer"),
        ));
    }
    // Kotlin, through the core under its JNI layer.
    {
        use ggtts_ffi::kotlin;
        out.push(("kotlin", "options_schema", value(&kotlin::options_schema()) == c_schema));
        let h = kotlin::load(r#"{"load": {"engine": "fake"}}"#, &kotlin::LoadArgs::default()).unwrap();
        let _freed = Freed(h);
        out.push((
            "kotlin",
            "capabilities",
            value(&kotlin::capabilities(h).unwrap()) == c_statement,
        ));
        let refused = ggtts_py::core::guard_keyed(|| kotlin::render_opts(h, "你好。", Some(steer), None));
        out.push((
            "kotlin",
            "refused_key",
            matches!(refused, Err((_, Some(k))) if k == "render.steer"),
        ));
    }
    out
}

/// #369 AC4: every front end has a cell for each of the three, carried or refused with a reason, and every carried
/// cell is probed and seen: the binding states what the C ABI states.
#[test]
fn every_front_end_carries_or_refuses_the_introspection() {
    let ids: BTreeSet<&str> = FRONT_ENDS.iter().map(|f| f.id).collect();
    let rows: BTreeSet<&str> = INTROSPECTION_CELLS.iter().map(|(id, _)| *id).collect();
    assert_eq!(ids, rows, "every front end has one introspection row, and only they do");
    let probes = introspection_probes();
    for (id, cells) in INTROSPECTION_CELLS {
        for (item, cell) in INTROSPECTION.iter().zip(cells) {
            match cell {
                Carried => {
                    let seen = probes.iter().find(|(f, i, _)| f == id && i == item);
                    assert!(
                        matches!(seen, Some((_, _, true))),
                        "{id}: {item} is Carried and the probe saw {seen:?}"
                    );
                }
                Refused(why) => assert!(!why.is_empty(), "{id}: {item} is refused with no reason"),
                Gap(i) => panic!("{id}: {item} is a gap (#{i}): the introspection is carried or refused"),
            }
        }
    }
    report(&format!(
        "introspection: {} front ends x {} = {} cells, {} probed",
        INTROSPECTION_CELLS.len(),
        INTROSPECTION.len(),
        INTROSPECTION_CELLS.len() * INTROSPECTION.len(),
        probes.len()
    ));
}

// ── a named model ──────────────────────────────────────────────────────────────────────────────────────────────────

/// `load.model` naming a release (`ggtts_models::RELEASES`) instead of a file: a value of an option every front end
/// already carries, so it is checked here, beside the option cells, as a capability of its own. Each front end carries
/// it (the name reaches `ggtts_models::select`, the one rule) or refuses it with a reason, never a gap.
const NAMED_MODEL_CELLS: &[(&str, Cell)] = &[
    ("render-story", Carried),
    ("render-text", Carried),
    ("book", Carried),
    ("c-abi", Carried),
    ("python", Carried),
    ("kotlin", Carried),
    (
        "android",
        Refused("the app never downloads: its models are installed with it, so it names files, not releases"),
    ),
    ("kitten", Refused(PARITY_TOOL)),
];

/// The Flutter app is not a row of [`FRONT_ENDS`] (it has no options table cells yet), but it hands `load.model` to
/// the C ABI's options document, so it carries a name when its settings check lets one through: a value that reads as
/// a name is not held to be a readable file. This is the source line that does so (`apps/flutter/lib/settings_store.dart`).
const FLUTTER_NAMED_MODEL: &str = "if (key == 'model' && readsAsModelName(path)) continue;";

/// What a front end did with `load.model` set to a release name: a load refused because it is an unknown name must
/// list the known names, and a load of the release itself (offline, on an empty cache) must have resolved it to that
/// release, not to a file of that name: refused naming the release's first file (a build with engines, which looked it
/// up in the cache), or for want of the engines (a build without them, which refuses before any lookup and never reads
/// a path). A name read as a path fails as a missing file instead, naming neither.
fn named_model_seen(unknown: &str, known: &str) -> bool {
    let release = ggtts_models::named("hk-cantonese-1.7b").expect("the table names hk-cantonese-1.7b");
    unknown.contains("hk-cantonese-9b")
        && unknown.contains(&ggtts_models::known_names())
        && (known.contains(release.files[0].file_name) || known.contains("ggml"))
}

/// The probes: each front end driven with an unknown name and with `hk-cantonese-1.7b`, offline, on an empty cache.
fn named_model_probes() -> Vec<(&'static str, bool)> {
    let cache = unique_dir("named-model-cache");
    let cache_s = cache.to_string_lossy().into_owned();
    let mut out = Vec::new();
    // ggtts-render, in both modes.
    for (id, mode) in [("render-story", "--story"), ("render-text", "--text")] {
        let run = |model: &str| {
            let dir = scratch(&format!("named-{id}"));
            let input = if mode == "--story" { "s.txt" } else { "你好。" };
            let out = Command::new(env!("CARGO_BIN_EXE_ggtts-render"))
                .args([
                    "--offline",
                    "--model",
                    model,
                    mode,
                    input,
                    "--out",
                    "o.flac",
                    "--log-level",
                    "error",
                ])
                .current_dir(&dir)
                .env("GGTTS_CACHE_DIR", &cache)
                .env_remove("GGTTS_LOG_LEVEL")
                .env_remove("GGTTS_LOG_FORMAT")
                .output()
                .unwrap();
            let _ = std::fs::remove_dir_all(&dir);
            assert!(
                !out.status.success(),
                "{id}: an offline render of {model} on an empty cache succeeded"
            );
            String::from_utf8_lossy(&out.stderr).into_owned()
        };
        out.push((id, named_model_seen(&run("hk-cantonese-9b"), &run("hk-cantonese-1.7b"))));
    }
    // ggtts-book: its parsed options through the loader it renders with (`ggtts_load::resolve`).
    {
        let run = |model: &str| {
            let args: Vec<String> = ["b.epub", "--offline", "--model", model].map(String::from).to_vec();
            let (_, mut o) = ggtts_book::options::parse("render", &args, &|_| None).unwrap();
            let root = cache.clone();
            ggtts_load::resolve(
                &mut o.load,
                &|| Ok(ggtts_models::Cache::new(root.clone())),
                &ggtts_models::Http::default(),
                &mut |_| {},
            )
            .unwrap_err()
        };
        out.push((
            "book",
            named_model_seen(&run("hk-cantonese-9b"), &run("hk-cantonese-1.7b")),
        ));
    }
    // The C ABI's load document; a refused name leaves its key, load.model.
    {
        use ggtts_ffi::{ggtts_last_error_key, ggtts_load_opts};
        let run = |model: &str| {
            let doc = serde_json::json!({"load": {"model": model, "offline": true, "cache_dir": cache_s}});
            let doc = CString::new(doc.to_string()).unwrap();
            let mut h = 0u64;
            let code = unsafe { ggtts_load_opts(doc.as_ptr(), &mut h) };
            assert_ne!(code, 0, "c-abi: an offline load of {model} on an empty cache succeeded");
            let key = ggtts_last_error_key();
            let key = (!key.is_null()).then(|| unsafe { CStr::from_ptr(key) }.to_string_lossy().into_owned());
            (last_error(), key)
        };
        let (unknown, key) = run("hk-cantonese-9b");
        let (known, _) = run("hk-cantonese-1.7b");
        out.push((
            "c-abi",
            named_model_seen(&unknown, &known) && key.as_deref() == Some("load.model"),
        ));
    }
    // Python, through its core: the model argument.
    {
        use ggtts_py::core::{load, LoadRequest};
        let run = |model: &str| {
            let req = LoadRequest {
                model: Some(PathBuf::from(model)),
                offline: Some(true),
                options: Some(serde_json::json!({"load": {"cache_dir": cache_s}}).to_string()),
                ..Default::default()
            };
            match load(&req, &mut |_| {}) {
                Ok(_) => panic!("python: an offline load of {model} on an empty cache succeeded"),
                Err((_, message)) => message,
            }
        };
        out.push((
            "python",
            named_model_seen(&run("hk-cantonese-9b"), &run("hk-cantonese-1.7b")),
        ));
    }
    // Kotlin, through the core under its JNI layer: the model argument.
    {
        use ggtts_ffi::kotlin;
        let run = |model: &str| {
            let args = kotlin::LoadArgs {
                model: Some(model.into()),
                cache_dir: Some(cache_s.clone()),
                allow_download: Some(false),
                ..Default::default()
            };
            match kotlin::load("{}", &args) {
                Ok(h) => {
                    ggtts_ffi::ggtts_free(h);
                    panic!("kotlin: an offline load of {model} on an empty cache succeeded")
                }
                Err((_, message)) => message,
            }
        };
        out.push((
            "kotlin",
            named_model_seen(&run("hk-cantonese-9b"), &run("hk-cantonese-1.7b")),
        ));
    }
    let _ = std::fs::remove_dir_all(&cache);
    out
}

/// #578 AC2: every front end carries a release name in `load.model` or refuses it with a reason, and every carried
/// cell is probed and seen. A front end added to [`FRONT_ENDS`] without a row here fails.
#[test]
fn every_front_end_carries_or_refuses_a_named_model() {
    let ids: BTreeSet<&str> = FRONT_ENDS.iter().map(|f| f.id).collect();
    let rows: BTreeSet<&str> = NAMED_MODEL_CELLS.iter().map(|(id, _)| *id).collect();
    assert_eq!(ids, rows, "every front end has one named-model row, and only they do");
    let probes = named_model_probes();
    for (id, cell) in NAMED_MODEL_CELLS {
        match cell {
            Carried => {
                let seen = probes.iter().find(|(f, _)| f == id);
                assert!(
                    matches!(seen, Some((_, true))),
                    "{id}: a named model is Carried and the probe saw {seen:?}"
                );
            }
            Refused(why) => assert!(!why.is_empty(), "{id}: a named model is refused with no reason"),
            Gap(i) => panic!("{id}: a named model is a gap (#{i}): it is carried or refused"),
        }
    }
    assert!(
        read("apps/flutter/lib/settings_store.dart").contains(FLUTTER_NAMED_MODEL),
        "the Flutter app's settings check no longer lets a model name through to the C ABI"
    );
    report(&format!(
        "named model: {} front ends, {} probed, and the Flutter settings check",
        NAMED_MODEL_CELLS.len(),
        probes.len()
    ));
}

// ── the default codec's LiteRT export ──────────────────────────────────────────────────────────────────────────────

/// On an Android build with LiteRT, a load whose codec is the release's takes the codec's LiteRT export as
/// `load.codec_litert` (#818), through one step (`ggtts_load::default_codec_litert`). Each front end takes the step
/// or refuses it with a reason, never a gap. The probes force the Android flag on (the loader's `plant`), so a
/// desktop build shows it, and off, so a desktop build never takes it.
const LITERT_DEFAULT_CELLS: &[(&str, Cell)] = &[
    ("render-story", Carried),
    ("render-text", Carried),
    ("book", Carried),
    ("c-abi", Carried),
    ("python", Carried),
    ("kotlin", Carried),
    ("android", Carried),
    (
        "kitten",
        Refused("the LiteRT export is the Qwen3-TTS codec's, and this front end is the Kitten parity tool"),
    ),
];

/// The Flutter app binds its release files as descriptors after checking each one's pin against the release, so its
/// codec is a path the step counts as the release's by its bytes. This is the source line that checks the pin
/// (`apps/flutter/lib/shared_model_binding.dart`).
const FLUTTER_RELEASE_CODEC: &str = "pin.sha256 != entry.value.sha256";

/// The Flutter app loads offline from the release files it installed itself, so the step alone never gave it the
/// export (an S9 install decoded on ggml). It installs the files the engine's catalog lists, which on an Android
/// LiteRT build include the export ([`ggtts_ffi::model_catalog_text`]), and binds that file as `load.codec_litert`:
/// these are the source lines that map the role (`shared_model_inventory.dart`, `shared_model_binding.dart`).
const FLUTTER_LITERT_ROLE: &str = "'codec_litert' => 'codec_litert',";

/// The source line by which an install without the optional export still loads (`shared_model_inventory.dart`).
const FLUTTER_OPTIONAL_FILE: &str = "if (file.optional) continue;";

/// What ggtts-render printed when the step took the default offline on an empty cache: its notice names the file.
fn litert_notice(stderr: &str) -> bool {
    stderr.contains(ggtts_models::QWEN3_TTS_CODEC_LITERT.file_name)
}

/// Run `load` with the Android flag forced on, then off: seen when it took the step forced and not unforced.
fn litert_taken(load: &dyn Fn()) -> bool {
    let _ = ggtts_load::plant::taken();
    ggtts_load::plant::force_android_litert(true);
    load();
    let forced = ggtts_load::plant::taken();
    ggtts_load::plant::force_android_litert(false);
    load();
    let unforced = ggtts_load::plant::taken();
    forced == ["qwen3-tts"] && unforced.is_empty()
}

/// The probes: each front end loading the default Qwen3-TTS model offline on an empty cache, the flag forced on and
/// off. A load fails (no model files), after the step.
fn litert_default_probes() -> Vec<(&'static str, bool)> {
    let cache = unique_dir("litert-default-cache");
    let cache_s = cache.to_string_lossy().into_owned();
    let mut out = Vec::new();
    // ggtts-render, in both modes: a child process, forced by its environment; the notice is on stderr.
    for (id, mode) in [("render-story", "--story"), ("render-text", "--text")] {
        let run = |forced: bool| {
            let dir = scratch(&format!("litert-{id}"));
            let input = if mode == "--story" { "s.txt" } else { "你好。" };
            let mut cmd = Command::new(env!("CARGO_BIN_EXE_ggtts-render"));
            cmd.args(["--offline", mode, input, "--out", "o.flac", "--log-level", "error"])
                .current_dir(&dir)
                .env("GGTTS_CACHE_DIR", &cache)
                .env_remove("GGTTS_LOG_LEVEL")
                .env_remove("GGTTS_LOG_FORMAT");
            if forced {
                cmd.env(ggtts_load::plant::ENV, "1");
            } else {
                cmd.env_remove(ggtts_load::plant::ENV);
            }
            let out = cmd.output().unwrap();
            let _ = std::fs::remove_dir_all(&dir);
            assert!(
                !out.status.success(),
                "{id}: an offline render on an empty cache succeeded"
            );
            String::from_utf8_lossy(&out.stderr).into_owned()
        };
        out.push((id, litert_notice(&run(true)) && !litert_notice(&run(false))));
    }
    // ggtts-book: its parsed options through the loader it renders with (`ggtts_load::resolve`).
    out.push((
        "book",
        litert_taken(&|| {
            let args: Vec<String> = ["b.epub", "--offline"].map(String::from).to_vec();
            let (_, mut o) = ggtts_book::options::parse("render", &args, &|_| None).unwrap();
            let root = cache.clone();
            let _ = ggtts_load::resolve(
                &mut o.load,
                &|| Ok(ggtts_models::Cache::new(root.clone())),
                &ggtts_models::Http::default(),
                &mut |_| {},
            );
        }),
    ));
    // The C ABI's load document.
    let c_abi = |load: serde_json::Value| {
        use ggtts_ffi::ggtts_load_opts;
        let doc = CString::new(serde_json::json!({ "load": load }).to_string()).unwrap();
        let mut h = 0u64;
        let code = unsafe { ggtts_load_opts(doc.as_ptr(), &mut h) };
        assert_ne!(code, 0, "c-abi: an offline load on an empty cache succeeded");
    };
    out.push((
        "c-abi",
        litert_taken(&|| c_abi(serde_json::json!({"offline": true, "cache_dir": cache_s}))),
    ));
    // Python, through its core.
    out.push((
        "python",
        litert_taken(&|| {
            use ggtts_py::core::{load, LoadRequest};
            let req = LoadRequest {
                offline: Some(true),
                options: Some(serde_json::json!({"load": {"cache_dir": cache_s}}).to_string()),
                ..Default::default()
            };
            assert!(
                load(&req, &mut |_| {}).is_err(),
                "python: an offline load on an empty cache succeeded"
            );
        }),
    ));
    // Kotlin, through the core under its JNI layer.
    out.push((
        "kotlin",
        litert_taken(&|| {
            use ggtts_ffi::kotlin;
            let args = kotlin::LoadArgs {
                cache_dir: Some(cache_s.clone()),
                allow_download: Some(false),
                ..Default::default()
            };
            if let Ok(h) = kotlin::load("{}", &args) {
                ggtts_ffi::ggtts_free(h);
                panic!("kotlin: an offline load on an empty cache succeeded");
            }
        }),
    ));
    // The Android app: its release files given as paths through the C ABI (descriptors on a device), the codec
    // counted as the release's by its bytes (here planted, as no real codec is at hand). A codec that is not the
    // release's never takes the step.
    {
        let dir = scratch("litert-android");
        let (model, codec) = (dir.join("talker.gguf"), dir.join("codec.gguf"));
        std::fs::write(&model, b"not a model").unwrap();
        std::fs::write(&codec, b"not a codec").unwrap();
        let load = || {
            c_abi(serde_json::json!({
                "engine": "qwen3-tts", "model": model, "codec": codec, "offline": true, "cache_dir": cache_s,
            }))
        };
        ggtts_load::plant::count_as_release_codec(Some(codec.clone()));
        let release = litert_taken(&load);
        ggtts_load::plant::count_as_release_codec(None);
        ggtts_load::plant::force_android_litert(true);
        load();
        let other = ggtts_load::plant::taken();
        ggtts_load::plant::force_android_litert(false);
        let _ = std::fs::remove_dir_all(&dir);
        out.push(("android", release && other.is_empty()));
    }
    let _ = std::fs::remove_dir_all(&cache);
    out
}

/// #818: every front end takes the default codec's LiteRT export or refuses it with a reason, every carried cell is
/// probed and seen, and none takes it on a desktop build. A front end added to [`FRONT_ENDS`] without a row fails.
#[test]
fn every_front_end_takes_or_refuses_the_default_codec_litert_export() {
    let ids: BTreeSet<&str> = FRONT_ENDS.iter().map(|f| f.id).collect();
    let rows: BTreeSet<&str> = LITERT_DEFAULT_CELLS.iter().map(|(id, _)| *id).collect();
    assert_eq!(
        ids, rows,
        "every front end has one LiteRT-default row, and only they do"
    );
    assert!(
        !ggtts_load::android_litert(),
        "a desktop build is not an Android LiteRT build"
    );
    let probes = litert_default_probes();
    for (id, cell) in LITERT_DEFAULT_CELLS {
        match cell {
            Carried => {
                let seen = probes.iter().find(|(f, _)| f == id);
                assert!(
                    matches!(seen, Some((_, true))),
                    "{id}: the LiteRT default is Carried and the probe saw {seen:?}"
                );
            }
            Refused(why) => assert!(!why.is_empty(), "{id}: the LiteRT default is refused with no reason"),
            Gap(i) => panic!("{id}: the LiteRT default is a gap (#{i}): it is carried or refused"),
        }
    }
    assert!(
        read("apps/flutter/lib/shared_model_binding.dart").contains(FLUTTER_RELEASE_CODEC),
        "the Flutter app no longer checks its codec's pin against the release before binding it"
    );
    // The app's install: the catalog it installs from lists the export on an Android LiteRT build only, for the
    // default release, by the one pin; and the app installs and binds that role.
    let catalog_files = |android: bool| -> Vec<serde_json::Value> {
        let catalog: serde_json::Value = serde_json::from_str(&ggtts_ffi::model_catalog_text(android)).unwrap();
        let default = catalog["models"]
            .as_array()
            .unwrap()
            .iter()
            .find(|m| m["default"] == true)
            .cloned()
            .unwrap();
        let files = default["files"].as_array().unwrap().clone();
        let sum: u64 = files
            .iter()
            .filter(|f| f["optional"] != true)
            .map(|f| f["size_bytes"].as_u64().unwrap())
            .sum();
        assert_eq!(
            default["size_bytes"].as_u64(),
            Some(sum),
            "the default release's size is its required files'"
        );
        files
    };
    let litert = &ggtts_models::QWEN3_TTS_CODEC_LITERT;
    let has_export = |files: &[serde_json::Value]| {
        files.iter().any(|f| {
            f["role"] == litert.role
                && f["sha256"] == litert.sha256
                && f["url"] == litert.url
                && f["optional"] == true
                // The engine's own rule for which loads take it, so the app leases and binds it only under those.
                && f["codec_runtimes"] == serde_json::json!(ggtts_models::CODEC_LITERT_RUNTIMES)
        })
    };
    assert!(
        has_export(&catalog_files(true)),
        "an Android LiteRT build's catalog does not list the codec's LiteRT export, so the app never installs it"
    );
    assert!(
        !has_export(&catalog_files(false)),
        "a desktop build's catalog lists the LiteRT export"
    );
    for file in ["shared_model_inventory.dart", "shared_model_binding.dart"] {
        assert!(
            read(&format!("apps/flutter/lib/{file}")).contains(FLUTTER_LITERT_ROLE),
            "the Flutter app's {file} no longer takes the release's LiteRT export"
        );
    }
    assert!(
        read("apps/flutter/lib/shared_model_inventory.dart").contains(FLUTTER_OPTIONAL_FILE),
        "an app install without the optional LiteRT export no longer loads"
    );
    report(&format!(
        "LiteRT default: {} front ends, {} probed, the Flutter pin check and its install of the export",
        LITERT_DEFAULT_CELLS.len(),
        probes.len()
    ));
}

/// Each front end's cell per option key, or every defect of the table against `table`: an option with no cell, a key
/// given twice, a key the options table does not have, a refusal with no reason.
fn cells(table: &[Descriptor], front_ends: &[FrontEnd]) -> Result<BTreeMap<(String, String), Cell>, Vec<String>> {
    let keys: BTreeSet<String> = table.iter().map(Descriptor::key).collect();
    let mut out = BTreeMap::new();
    let mut errors = Vec::new();
    for fe in front_ends {
        for (group, cell) in fe.cells {
            for key in *group {
                if !keys.contains(*key) {
                    errors.push(format!("{}: {key} is not an option of the table", fe.id));
                }
                if matches!(cell, Refused(r) if r.trim().is_empty()) {
                    errors.push(format!("{}: {key} is refused with no reason", fe.id));
                }
                if out.insert((fe.id.to_string(), key.to_string()), *cell).is_some() {
                    errors.push(format!("{}: {key} has two cells", fe.id));
                }
            }
        }
        for key in &keys {
            if !out.contains_key(&(fe.id.to_string(), key.clone())) {
                errors.push(format!(
                    "{}: {key} has no cell: say Carried or Refused(\"why\") (a new option never enters as a gap)",
                    fe.id
                ));
            }
        }
    }
    if errors.is_empty() {
        Ok(out)
    } else {
        Err(errors)
    }
}

// ── the gap baseline ───────────────────────────────────────────────────────────────────────────────────────────────

const GAPS: &str = "conformance/gaps.txt";
const EXCEPTIONS: &str = "conformance/render-path-exceptions.txt";
const SNAPSHOT: &str = "conformance/surfaces.txt";

/// A list file's entries: its lines less blank lines and `# ` comments.
fn entries(text: &str) -> Vec<&str> {
    text.lines()
        .map(str::trim_end)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .collect()
}

fn gap_line(front_end: &str, key: &str, issue: u32) -> String {
    format!("{front_end}\t{key}\t#{issue}")
}

/// The baseline's defects against the table's cells: a gap not in it, and a line whose cell is no longer that gap.
fn check_gaps(cells: &BTreeMap<(String, String), Cell>, baseline: &str) -> Vec<String> {
    let listed: BTreeSet<&str> = entries(baseline).into_iter().collect();
    let mut want = BTreeSet::new();
    let mut errors = Vec::new();
    for ((fe, key), cell) in cells {
        if let Gap(issue) = cell {
            let line = gap_line(fe, key, *issue);
            if !listed.contains(line.as_str()) {
                errors.push(format!(
                    "{fe}: {key} is a gap not in {GAPS} (a new option enters only as Carried or Refused): {line:?}"
                ));
            }
            want.insert(line);
        }
    }
    for line in listed {
        if !want.contains(line) {
            errors.push(format!(
                "{GAPS} lists {line:?}, which is no longer a gap of the table: remove the line"
            ));
        }
    }
    errors
}

// ── probes: a front end driven with the option set ─────────────────────────────────────────────────────────────────

/// What a probe saw.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Seen {
    /// The option reached where it is read, or the engine's refusal of it.
    Carried,
    /// The front end refused it, naming it.
    Refused,
    /// Accepted with no effect.
    Dropped,
}

/// Whether what a probe saw is what the cell says: `Carried` must be seen carried, `Refused` refused, and a gap must
/// not be carried (a carried gap is closed, and its baseline line must go).
fn verdict(front_end: &str, key: &str, cell: Cell, seen: Seen) -> Result<(), String> {
    match (cell, seen) {
        (Carried, Seen::Carried) | (Refused(_), Seen::Refused) => Ok(()),
        (Gap(_), Seen::Refused | Seen::Dropped) => Ok(()),
        (Gap(i), Seen::Carried) => Err(format!(
            "{front_end}: {key} is carried now, so gap #{i} is closed: mark it Carried and remove its line from {GAPS}"
        )),
        (cell, seen) => Err(format!(
            "{front_end}: {key} is {cell:?} in the table, and the probe saw it {seen:?}"
        )),
    }
}

struct Run {
    ok: bool,
    stderr: String,
    dir: PathBuf,
}

// Tests in this file run at the same time and call the same probes. What they share, and why it is safe:
// - scratch folders: one per call (`unique_dir`), removed only by the call that made it;
// - C-ABI and Kotlin handles: one per probe, held by `Freed`, so a panic leaves none in the registry. The
//   registry and its per-handle defaults and load cache are keyed by handle id, so separate handles never meet;
// - the last error and the refused key: thread-local;
// - the process environment: never written here. A probe that needs an environment value must pass it to the
//   child process (`Command::env`), never `std::env::set_var`.

/// A scratch folder path unique to this call: the process id, a counter and `name`. Tests run at the same time
/// (several of them call the same probes) so a folder per process would be shared, and one probe's clean-up could
/// remove another's files.
fn unique_dir(name: &str) -> PathBuf {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    std::env::temp_dir().join(format!("ggtts-conformance-{}-{n}-{name}", std::process::id()))
}

/// A C-ABI or Kotlin handle, freed when this goes out of scope, so a probe that panics while holding one leaves
/// nothing in the handle registry for the tests still running.
struct Freed(u64);

impl Drop for Freed {
    fn drop(&mut self) {
        ggtts_ffi::ggtts_free(self.0);
    }
}

#[test]
fn each_call_gets_its_own_scratch_folder() {
    let (a, b) = (unique_dir("x"), unique_dir("x"));
    assert_ne!(a, b);
    assert!(a.to_string_lossy().contains(&std::process::id().to_string()));
}

/// A fresh directory with a one-paragraph story in it.
fn scratch(name: &str) -> PathBuf {
    let dir = unique_dir(name);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("s.txt"), "Title\n你好。\n").unwrap();
    dir
}

/// `ggtts-render` on the fake engine, in `mode` (`story` or `text`), with `extra`; `--out o.flac` unless `extra`
/// names its own output.
fn render(name: &str, mode: &str, extra: &[&str]) -> Run {
    let dir = scratch(name);
    let mut args: Vec<&str> = vec!["--engine", "fake", "--log-level", "error"];
    match mode {
        "story" => args.extend(["--story", "s.txt"]),
        _ => args.extend(["--text", "你好。"]),
    }
    if !extra.iter().any(|a| *a == "--stream" || *a == "--out") {
        args.extend(["--out", "o.flac"]);
    }
    args.extend(extra);
    let out = Command::new(env!("CARGO_BIN_EXE_ggtts-render"))
        .args(&args)
        .current_dir(&dir)
        .env_remove("GGTTS_LOG_LEVEL")
        .env_remove("GGTTS_LOG_FORMAT")
        .output()
        .unwrap();
    Run {
        ok: out.status.success(),
        stderr: String::from_utf8_lossy(&out.stderr).into_owned(),
        dir,
    }
}

fn nonempty(path: &Path) -> bool {
    std::fs::metadata(path).is_ok_and(|m| m.len() > 0)
}

/// A run whose success shows the option by a non-empty file.
fn by_file(run: &Run, file: &str, name: &str) -> Seen {
    if !run.ok {
        return if run.stderr.contains(name) {
            Seen::Refused
        } else {
            panic!("the probe's render failed: {}", run.stderr)
        };
    }
    if nonempty(&run.dir.join(file)) {
        Seen::Carried
    } else {
        Seen::Dropped
    }
}

/// A run on an engine without the option: the engine's refusal naming it shows it was carried there.
fn by_engine_refusal(run: &Run, name: &str) -> Seen {
    match (run.ok, run.stderr.contains(name)) {
        (false, true) => Seen::Carried,
        (false, false) => panic!("the probe's render failed: {}", run.stderr),
        (true, _) => Seen::Dropped,
    }
}

/// A run that sets a flag the front end does not take: refused, naming the flag.
fn by_front_end_refusal(run: &Run, flag: &str) -> Seen {
    match (run.ok, run.stderr.contains(flag)) {
        (false, true) => Seen::Refused,
        (false, false) => panic!("refused, but not naming {flag}: {}", run.stderr),
        (true, _) => Seen::Dropped,
    }
}

/// The `seed` of every `chunk_begin` in a trace.
fn trace_seeds(path: &Path) -> Vec<u64> {
    std::fs::read_to_string(path)
        .unwrap_or_default()
        .lines()
        .filter_map(|l| serde_json::from_str::<serde_json::Value>(l).ok())
        .filter(|v| v["ev"] == "chunk_begin")
        .filter_map(|v| v["seed"].as_u64())
        .collect()
}

/// The planted `render.scheduler` value (`ggtts-core`'s test-only `plant` feature, which this crate's tests enable):
/// declared for the qwen3-tts engine only, so the fake engine every probe loads refuses it in its capabilities' words.
const PLANTED_SCHEDULER: &str = ggtts_core::variants::planted::SHIFTED_DRAWS.name;

/// A render document that gives one read a language.
const READ_LANGUAGE_DOCUMENT: &str = r#"{"render": {"read_language": "cmn"}}"#;

/// The fake engine's refusal of a language for a read, as every front end shows it.
fn read_language_refusal() -> String {
    ggtts_core::capabilities::Capabilities::of("fake")
        .unwrap()
        .refusal("render.read_language", None)
        .to_string()
}

/// The fake engine's refusal of [`PLANTED_SCHEDULER`], as every front end shows it.
fn scheduler_refusal() -> String {
    ggtts_core::capabilities::Capabilities::of("fake")
        .unwrap()
        .refusal("render.scheduler", Some(PLANTED_SCHEDULER))
        .to_string()
}

/// A render document that selects [`PLANTED_SCHEDULER`].
fn scheduler_document() -> String {
    format!(r#"{{"render": {{"scheduler": "{PLANTED_SCHEDULER}"}}}}"#)
}

/// A binding render of [`PLANTED_SCHEDULER`] on the fake engine: carried when the engine's capabilities refuse it by
/// its key in exactly their words, refused when the binding refuses the key itself, dropped when the render goes ahead.
fn scheduler_seen<T>(fe: &str, r: Keyed<T>) -> Seen {
    match r {
        Err(((_, msg), Some(k))) if k == "render.scheduler" && msg == scheduler_refusal() => Seen::Carried,
        Err(((_, _), Some(k))) if k == "render.scheduler" => Seen::Refused,
        Err(e) => panic!("{fe}: render.scheduler gave {e:?}"),
        Ok(_) => Seen::Dropped,
    }
}

/// The fake engine's refusal of `render.stream_unit` `frame`, as every front end shows it: frame streaming is the
/// qwen3-tts engine's.
fn stream_unit_refusal() -> String {
    ggtts_core::capabilities::Capabilities::of("fake")
        .unwrap()
        .refusal("render.stream_unit", Some("frame"))
        .to_string()
}

/// The fake engine's refusal of `render.batch_decode` `carried`, as every front end shows it: carried-state blocks
/// are the qwen3-tts decoder's (#977).
fn batch_decode_refusal() -> String {
    ggtts_core::capabilities::Capabilities::of("fake")
        .unwrap()
        .refusal("render.batch_decode", Some("carried"))
        .to_string()
}

/// A render document that decodes batched chunks in carried-state blocks.
const BATCH_DECODE_DOCUMENT: &str = r#"{"render": {"batch_decode": "carried"}}"#;

/// A binding render of [`BATCH_DECODE_DOCUMENT`] on the fake engine: carried when the engine's capabilities refuse it
/// by its key in exactly their words, refused when the binding refuses the key itself, dropped when the render goes
/// ahead.
fn batch_decode_seen<T>(fe: &str, r: Keyed<T>) -> Seen {
    match r {
        Err(((_, msg), Some(k))) if k == "render.batch_decode" && msg == batch_decode_refusal() => Seen::Carried,
        Err(((_, _), Some(k))) if k == "render.batch_decode" => Seen::Refused,
        Err(e) => panic!("{fe}: render.batch_decode gave {e:?}"),
        Ok(_) => Seen::Dropped,
    }
}

/// A render document that streams by frame.
const STREAM_UNIT_DOCUMENT: &str = r#"{"render": {"stream_unit": "frame"}}"#;

/// A binding render of [`STREAM_UNIT_DOCUMENT`] on the fake engine: carried when the engine's capabilities refuse it
/// by its key in exactly their words, refused when the binding refuses the key itself, dropped when the render goes
/// ahead.
fn stream_unit_seen<T>(fe: &str, r: Keyed<T>) -> Seen {
    match r {
        Err(((_, msg), Some(k))) if k == "render.stream_unit" && msg == stream_unit_refusal() => Seen::Carried,
        Err(((_, _), Some(k))) if k == "render.stream_unit" => Seen::Refused,
        Err(e) => panic!("{fe}: render.stream_unit gave {e:?}"),
        Ok(_) => Seen::Dropped,
    }
}

/// A value to give a flag of `d` in a probe.
fn sample_value(d: &Descriptor) -> Option<&'static str> {
    match d.kind {
        Kind::Bool => None,
        // The smallest value a ranged whole number takes, where 1 is below it.
        Kind::Int { min: 2, .. } => Some("2"),
        Kind::Int { .. } | Kind::Number { .. } | Kind::Seed => Some("1"),
        Kind::Choice(choices) => choices.first().copied(),
        Kind::Layers => Some("0"),
        Kind::Numbers => Some("1.5"),
        _ => Some("x"),
    }
}

/// Each sampler setting's key, with a load document on the fake engine that gives it.
fn sampler_documents() -> Vec<(String, String)> {
    TABLE
        .iter()
        .filter(|d| SAMPLER.contains(&d.key().as_str()))
        .map(|d| {
            let value = match d.kind {
                Kind::Choice(c) => format!("{:?}", c[0]),
                Kind::Path => "\"x\"".to_string(),
                _ => "1".to_string(),
            };
            (
                d.key(),
                format!(r#"{{"load": {{"engine": "fake", "{}": {value}}}}}"#, d.name),
            )
        })
        .collect()
}

/// A probe: the front end, the option key, and what it saw.
type Probe = (&'static str, String, Seen);

#[test]
fn layer_stats_requires_distinct_durable_artifacts() {
    let missing = render(
        "layer-stats-missing",
        "text",
        &["--layer-stats", "layers.json", "--layer-stats-layers", "0"],
    );
    assert!(
        !missing.ok && missing.stderr.contains("requires --out, --trace and --codes"),
        "{}",
        missing.stderr
    );
    let collision = render(
        "layer-stats-collision",
        "text",
        &[
            "--layer-stats",
            "layers.json",
            "--layer-stats-layers",
            "0",
            "--trace",
            "same.jsonl",
            "--codes",
            "same.jsonl",
        ],
    );
    assert!(
        !collision.ok && collision.stderr.contains("distinct output paths"),
        "{}",
        collision.stderr
    );
}

#[test]
fn layer_stats_refuses_flac_extension_and_stream_collisions_before_writes() {
    let extension = render(
        "layer-extension",
        "text",
        &[
            "--out",
            "audio.wav",
            "--trace",
            "audio.flac",
            "--codes",
            "c.jsonl",
            "--layer-stats",
            "layers.json",
            "--layer-stats-layers",
            "0",
        ],
    );
    assert!(
        !extension.ok && extension.stderr.contains("distinct output paths"),
        "{}",
        extension.stderr
    );
    assert!(!extension.dir.join("audio.flac").exists());
    let stats = render(
        "layer-extension-stats",
        "text",
        &[
            "--out",
            "audio.wav",
            "--trace",
            "t.jsonl",
            "--codes",
            "c.jsonl",
            "--layer-stats",
            "audio.flac",
            "--layer-stats-layers",
            "0",
        ],
    );
    assert!(
        !stats.ok && stats.stderr.contains("distinct output paths"),
        "{}",
        stats.stderr
    );
    assert!(!stats.dir.join("audio.flac").exists());
    let stream = render(
        "layer-stream",
        "text",
        &[
            "--out",
            "audio.wav",
            "--trace",
            "t.jsonl",
            "--codes",
            "c.jsonl",
            "--stream",
            "t.jsonl",
            "--layer-stats",
            "layers.json",
            "--layer-stats-layers",
            "0",
        ],
    );
    assert!(
        !stream.ok && stream.stderr.contains("distinct output paths"),
        "{}",
        stream.stderr
    );
    assert!(!stream.dir.join("t.jsonl").exists());
}

#[cfg(unix)]
#[test]
fn layer_stats_refuses_existing_symlink_and_hardlink_outputs() {
    use std::os::unix::fs::symlink;
    let dir = scratch("layer-existing-alias");
    std::fs::write(dir.join("source"), b"preserve").unwrap();
    symlink("source", dir.join("trace.jsonl")).unwrap();
    std::fs::hard_link(dir.join("source"), dir.join("codes.jsonl")).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_ggtts-render"))
        .current_dir(&dir)
        .args([
            "--engine",
            "fake",
            "--text",
            "hello",
            "--out",
            "o.flac",
            "--trace",
            "trace.jsonl",
            "--codes",
            "codes.jsonl",
            "--layer-stats",
            "layers.json",
            "--layer-stats-layers",
            "0",
        ])
        .output()
        .unwrap();
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("already exists"));
    assert_eq!(std::fs::read(dir.join("source")).unwrap(), b"preserve");
    assert!(!dir.join("o.flac").exists());
    std::fs::remove_file(dir.join("trace.jsonl")).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_ggtts-render"))
        .current_dir(&dir)
        .args([
            "--engine",
            "fake",
            "--text",
            "hello",
            "--out",
            "o.flac",
            "--trace",
            "trace.jsonl",
            "--codes",
            "codes.jsonl",
            "--layer-stats",
            "layers.json",
            "--layer-stats-layers",
            "0",
        ])
        .output()
        .unwrap();
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("already exists"));
    assert_eq!(std::fs::read(dir.join("source")).unwrap(), b"preserve");
    assert!(!dir.join("trace.jsonl").exists());
}

#[test]
fn layer_stats_refuses_outputs_inside_instrument_report_directories() {
    for (name, report, codes) in [
        ("explicit", Some("reports"), "reports/duration.json"),
        ("default", None, "o.report/duration.json"),
    ] {
        let dir = scratch(&format!("layer-report-{name}"));
        let report_dir = dir.join(report.unwrap_or("o.report"));
        std::fs::create_dir_all(&report_dir).unwrap();
        let mut args = vec![
            "--engine",
            "fake",
            "--text",
            "hello",
            "--out",
            "o.flac",
            "--trace",
            "t.jsonl",
            "--codes",
            codes,
            "--layer-stats",
            "layers.json",
            "--layer-stats-layers",
            "0",
            "--instrument",
            "example",
        ];
        if let Some(report) = report {
            args.extend(["--report", report]);
        }
        let out = Command::new(env!("CARGO_BIN_EXE_ggtts-render"))
            .current_dir(&dir)
            .args(args)
            .output()
            .unwrap();
        assert!(!out.status.success());
        assert!(
            String::from_utf8_lossy(&out.stderr).contains("outside the instrument report directory"),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        assert!(!dir.join(codes).exists());
        assert!(!dir.join("o.flac").exists());
    }
}

#[test]
fn feedback_page_requires_out_and_refuses_aliased_outputs() {
    let missing = render(
        "feedback-missing-out",
        "text",
        &["--stream", "-", "--feedback-page", "page.html"],
    );
    assert!(
        !missing.ok && missing.stderr.contains("requires --out"),
        "{}",
        missing.stderr
    );
    let collision = render(
        "feedback-alias",
        "text",
        &["--out", "page.wav", "--feedback-page", "page.flac"],
    );
    assert!(
        !collision.ok && collision.stderr.contains("distinct output paths"),
        "{}",
        collision.stderr
    );
    assert!(!collision.dir.join("page.flac").exists());
}

#[test]
fn feedback_page_refuses_raw_and_levelled_stream_before_writes() {
    for (name, extra) in [
        (
            "feedback-stream-levelled",
            vec![
                "--out",
                "audio.flac",
                "--stream",
                "stream.wav",
                "--feedback-page",
                "page.html",
            ],
        ),
        (
            "feedback-stream-raw",
            vec![
                "--out",
                "audio.flac",
                "--stream",
                "stream.wav",
                "--stream-raw",
                "--feedback-page",
                "page.html",
            ],
        ),
    ] {
        let r = render(name, "text", &extra);
        assert!(!r.ok && r.stderr.contains("does not support --stream"), "{}", r.stderr);
        for path in ["audio.flac", "stream.wav", "page.html", "page.html.provenance.json"] {
            assert!(!r.dir.join(path).exists(), "{name}: unexpectedly wrote {path}");
        }
    }
}

fn render_probes() -> Vec<Probe> {
    let mut out = Vec::new();
    for mode in ["story", "text"] {
        let fe: &'static str = if mode == "story" { "render-story" } else { "render-text" };
        let p = |name: &str| format!("{mode}-{name}");
        let mut push = |key: &str, seen: Seen| out.push((fe, key.to_string(), seen));

        let r = render(&p("instruction"), mode, &["--instruction", "slowly"]);
        push("render.instruction", by_engine_refusal(&r, "instruction"));
        let r = render(&p("steer"), mode, &["--steer", "none.safetensors"]);
        push("render.steer", by_engine_refusal(&r, "steer"));
        let r = render(&p("read-language"), mode, &["--read-language", "cmn"]);
        push("render.read_language", by_engine_refusal(&r, &read_language_refusal()));
        // The planted qwen3-tts-only scheduler reaches the fake engine's capabilities, which refuse it in their words.
        let r = render(&p("scheduler"), mode, &["--scheduler", PLANTED_SCHEDULER]);
        push("render.scheduler", by_engine_refusal(&r, &scheduler_refusal()));
        // Frame streaming reaches the fake engine's capabilities, which refuse it in their words.
        let r = render(&p("stream-unit"), mode, &["--stream-unit", "frame"]);
        push("render.stream_unit", by_engine_refusal(&r, &stream_unit_refusal()));
        // Carried-state batch decoding reaches the fake engine's capabilities, which refuse it in their words.
        let r = render(&p("batch-decode"), mode, &["--batch-decode", "carried"]);
        push("render.batch_decode", by_engine_refusal(&r, &batch_decode_refusal()));
        let r = render(&p("kitten-head"), mode, &["--kitten-full-head"]);
        push("load.kitten_full_head", by_engine_refusal(&r, "load.kitten_full_head"));
        // The sampler settings, frame cap and language reach the fake engine's capabilities, which refuse each by name.
        for d in TABLE.iter().filter(|d| SAMPLER.contains(&d.key().as_str())) {
            let mut extra = vec![d.flags[0]];
            extra.extend(sample_value(d));
            let r = render(&p(d.name), mode, &extra);
            push(&d.key(), by_engine_refusal(&r, &d.key()));
        }
        let r = render(&p("out"), mode, &[]);
        push("output.out", by_file(&r, "o.flac", "--out"));
        push(
            if mode == "story" { "render.story" } else { "render.text" },
            by_file(&r, "o.flac", "--out"),
        );
        let r = render(&p("trace"), mode, &["--trace", "t.jsonl"]);
        push("observe.trace", by_file(&r, "t.jsonl", "--trace"));
        let r = render(&p("codes"), mode, &["--codes", "c.jsonl"]);
        push("observe.codes", by_file(&r, "c.jsonl", "--codes"));
        let r = render(&p("feedback-page"), mode, &["--feedback-page", "feedback.html"]);
        push("observe.feedback_page", by_file(&r, "feedback.html", "--feedback-page"));
        // The fake engine refuses layer hooks; reaching that refusal proves both options reached the render.
        let r = render(
            &p("layer-stats"),
            mode,
            &[
                "--layer-stats",
                "layers.json",
                "--layer-stats-layers",
                "0",
                "--trace",
                "t.jsonl",
                "--codes",
                "c.jsonl",
            ],
        );
        let seen = by_engine_refusal(&r, "does not support talker layer hooks");
        push("observe.layer_stats", seen);
        push("observe.layer_stats_layers", seen);
        let r = render(&p("level"), mode, &["--trace", "t.jsonl", "--trace-level", "2"]);
        let header = std::fs::read_to_string(r.dir.join("t.jsonl")).unwrap_or_default();
        push(
            "observe.trace_level",
            if header.lines().next().is_some_and(|l| l.contains("\"trace_level\":2")) {
                Seen::Carried
            } else {
                Seen::Dropped
            },
        );
        let r = render(&p("timing"), mode, &["--timing-report", "tr.json"]);
        push("observe.timing_report", by_file(&r, "tr.json", "--timing-report"));
        let r = render(&p("duration"), mode, &["--duration-report", "dr.json"]);
        push("observe.duration_report", by_file(&r, "dr.json", "--duration-report"));
        let r = render(&p("stream"), mode, &["--stream", "st.wav"]);
        push("output.stream", by_file(&r, "st.wav", "--stream"));
        let levelled = std::fs::read(r.dir.join("st.wav")).unwrap_or_default();
        let r = render(&p("stream-raw"), mode, &["--stream", "st.wav", "--stream-raw"]);
        let before_level = std::fs::read(r.dir.join("st.wav")).unwrap_or_default();
        push(
            "output.stream_raw",
            if !r.ok {
                by_front_end_refusal(&r, "--stream-raw")
            } else if !before_level.is_empty() && before_level != levelled {
                Seen::Carried
            } else {
                Seen::Dropped
            },
        );
        if mode == "text" {
            let r = render(&p("hold"), mode, &["--stream", "st.wav", "--stream-level-seconds", "0"]);
            push(
                "output.stream_level_seconds",
                by_front_end_refusal(&r, "--stream-level-seconds"),
            );
        }

        // The judge, through the stand-in ASR worker: carried when the trace records what it read back.
        let model = scratch(&p("judge-model"));
        let spec = format!(
            "asr-qwen,model={},command={},interpreter=python",
            model.display(),
            root().join("fixtures/judge/fake_judge_worker.py").display()
        );
        let r = render(
            &p("judge"),
            mode,
            &["--judge", &spec, "--redraw", "1", "--trace", "t.jsonl"],
        );
        let trace = std::fs::read_to_string(r.dir.join("t.jsonl")).unwrap_or_default();
        push(
            "render.judge",
            if !r.ok {
                by_front_end_refusal(&r, "--judge")
            } else if trace.contains("\"ev\":\"read\"") {
                Seen::Carried
            } else {
                Seen::Dropped
            },
        );

        // Redraws on --text: refused by name (a story's redraws are probed by the judge above).
        if mode == "text" {
            let r = render(&p("redraw"), mode, &["--redraw", "1"]);
            push("render.redraw", by_front_end_refusal(&r, "--redraw"));
        }

        // The seed: two renders with the trace, at two seeds. Carried when the chunks' recorded seeds differ.
        let seeds = |n: &str| {
            let r = render(&p(&format!("seed{n}")), mode, &["--seed", n, "--trace", "t.jsonl"]);
            assert!(r.ok, "{}", r.stderr);
            trace_seeds(&r.dir.join("t.jsonl"))
        };
        if mode == "story" {
            let (a, b) = (seeds("1"), seeds("2"));
            assert!(!a.is_empty(), "the story trace records chunk seeds");
            push("render.seed", if a != b { Seen::Carried } else { Seen::Dropped });
            // The salt: two salts give the chunks different recorded seeds.
            let salted = |salt: &str| {
                let r = render(
                    &p(&format!("salt{salt}")),
                    mode,
                    &["--seed-salt", salt, "--trace", "t.jsonl"],
                );
                assert!(r.ok, "{}", r.stderr);
                trace_seeds(&r.dir.join("t.jsonl"))
            };
            let (a, b) = (salted("a"), salted("b"));
            push("render.seed_salt", if a != b { Seen::Carried } else { Seen::Dropped });
            // The edge: a longer edge kept at each chunk makes a longer read.
            let flac_len = |edge: &str| {
                let r = render(&p(&format!("edge{edge}")), mode, &["--edge-s", edge]);
                assert!(r.ok, "{}", r.stderr);
                std::fs::metadata(r.dir.join("o.flac")).map(|m| m.len()).unwrap_or(0)
            };
            push(
                "render.edge_s",
                if flac_len("0") != flac_len("1.5") {
                    Seen::Carried
                } else {
                    Seen::Dropped
                },
            );
        } else {
            let r = render(&p("salt"), mode, &["--seed-salt", "a"]);
            push("render.seed_salt", by_front_end_refusal(&r, "--seed-salt"));
            let r = render(&p("edge"), mode, &["--edge-s", "1"]);
            push("render.edge_s", by_front_end_refusal(&r, "--edge-s"));
        }

        // The options ggtts-render does not take: refused by name.
        for d in TABLE.iter().filter(|d| BOOK.contains(&d.key().as_str())) {
            let flag = d.flags[0];
            let mut extra = vec![flag];
            extra.extend(sample_value(d));
            let r = render(&p(d.name), mode, &extra);
            push(&d.key(), by_front_end_refusal(&r, flag));
        }
        let other = if mode == "story" {
            ["--text", "你好。"]
        } else {
            ["--story", "s.txt"]
        };
        let r = render(&p("other"), mode, &other);
        push(
            if mode == "story" { "render.text" } else { "render.story" },
            by_front_end_refusal(&r, "--text"),
        );
    }
    out
}

/// `ggtts-book render`'s options parser: every option with a flag that the book does not take is refused by name.
fn book_probes() -> Vec<Probe> {
    let mut out = Vec::new();
    for d in TABLE.iter().filter(|d| !d.flags.is_empty()) {
        let key = d.key();
        if ggtts_book::options::RENDER_TAKES.contains(&key.as_str()) {
            continue;
        }
        let mut args = vec!["b.epub".to_string()];
        // An option that needs another (`--stream-format` needs `--stream`) is given with it; the book may then
        // refuse the one it needs first, which refuses both.
        let parent = d
            .requires
            .and_then(|name| TABLE.iter().find(|p| p.name == name && p.section == d.section));
        for o in parent.into_iter().chain([d]) {
            args.push(o.flags[0].to_string());
            args.extend(sample_value(o).map(str::to_string));
        }
        let named = |e: &str| e.contains(d.flags[0]) || parent.is_some_and(|p| e.contains(p.flags[0]));
        let seen = match ggtts_book::options::parse("render", &args, &|_| None) {
            Err(e) if named(&e) => Seen::Refused,
            Err(e) => panic!("book: {key} refused without naming {}: {e}", d.flags[0]),
            Ok(_) => Seen::Dropped,
        };
        out.push(("book", key, seen));
    }
    out
}

fn last_error() -> String {
    unsafe { CStr::from_ptr(ggtts_ffi::ggtts_last_error()) }
        .to_string_lossy()
        .into_owned()
}

/// The C ABI on the fake engine: a style instruction reaches the engine's refusal; a text comes back as samples.
fn c_abi_probes() -> Vec<Probe> {
    use ggtts_ffi::{ggtts_free, ggtts_load_with, ggtts_pcm_free, ggtts_render, GgttsSettings, GGTTS_OK};
    let engine = CString::new("fake").unwrap();
    let load = |instruction: Option<&CString>| {
        let settings = GgttsSettings {
            size: std::mem::size_of::<GgttsSettings>(),
            speaker: std::ptr::null(),
            instruction: instruction.map_or(std::ptr::null(), |s| s.as_ptr()),
            device: std::ptr::null(),
            cache_dir: std::ptr::null(),
            allow_download: 0,
        };
        let mut h = 0u64;
        let null = std::ptr::null();
        let code = unsafe { ggtts_load_with(engine.as_ptr(), null, null, null, 0, &settings, &mut h) };
        (code, h)
    };
    let mut out = Vec::new();
    let slowly = CString::new("slowly").unwrap();
    let (code, h) = load(Some(&slowly));
    out.push((
        "c-abi",
        "render.instruction".to_string(),
        if code == GGTTS_OK {
            ggtts_free(h);
            Seen::Dropped
        } else if last_error().contains("instruction") {
            Seen::Carried
        } else {
            panic!("c-abi: the load failed: {}", last_error())
        },
    ));
    let (code, h) = load(None);
    assert_eq!(code, GGTTS_OK, "{}", last_error());
    let freed = Freed(h);
    let text = CString::new("你好。").unwrap();
    let (mut p, mut n, mut r) = (std::ptr::null_mut(), 0usize, 0u32);
    let code = unsafe { ggtts_render(h, text.as_ptr(), 7, &mut p, &mut n, &mut r) };
    assert_eq!(code, GGTTS_OK, "{}", last_error());
    if !p.is_null() {
        unsafe { ggtts_pcm_free(p, n) };
    }
    drop(freed);
    out.push((
        "c-abi",
        "render.text".to_string(),
        if n > 0 { Seen::Carried } else { Seen::Dropped },
    ));
    out.extend(c_abi_document_probes(n));
    out
}

/// The C ABI's options documents (`ggtts_load_opts`, `ggtts_render_opts`) on the fake engine: each option where it
/// is read, or its refusal by name. `plain` is the sample count of the same text rendered with no document.
/// Render documents naming a missing anchor clip and an existing anchor file under `dir`, each with the refusal the
/// core gives when it reads the document ([`ggtts_core::options::Options::render_options`]): a front end carries the
/// option when its render is refused with exactly that, not with a refusal of its own.
fn anchor_file_documents(dir: &Path) -> Vec<(&'static str, String, String)> {
    let missing = dir.join("no-narrator.wav");
    let taken = dir.join("narrator-taken.wav");
    std::fs::write(&taken, b"x").unwrap();
    let json = |p: &Path| serde_json::to_string(&p.to_string_lossy()).unwrap();
    vec![
        (
            "render.anchor_clip",
            format!(r#"{{"render": {{"anchor_clip": {}}}}}"#, json(&missing)),
            format!("render.anchor_clip: {}: ", missing.display()),
        ),
        (
            "render.anchor_out",
            format!(r#"{{"render": {{"anchor_out": {}}}}}"#, json(&taken)),
            format!("render.anchor_out: {} exists: give a new file", taken.display()),
        ),
    ]
}

fn c_abi_document_probes(plain: usize) -> Vec<Probe> {
    use ggtts_ffi::{ggtts_load_opts, ggtts_pcm_free, ggtts_render_opts, GGTTS_ERR_ARG, GGTTS_OK};
    let dir = unique_dir("c-abi");
    std::fs::create_dir_all(&dir).unwrap();
    let mut h = 0u64;
    let load = CString::new(r#"{"load": {"engine": "fake"}}"#).unwrap();
    assert_eq!(
        unsafe { ggtts_load_opts(load.as_ptr(), &mut h) },
        GGTTS_OK,
        "{}",
        last_error()
    );
    let _freed = Freed(h);
    let text = CString::new("你好。").unwrap();
    // A whole read with `doc`: its code and sample count.
    let render = |doc: &str| {
        let doc = CString::new(doc).unwrap();
        let (mut p, mut n, mut r) = (std::ptr::null_mut(), 0usize, 0u32);
        let code = unsafe {
            ggtts_render_opts(
                h,
                text.as_ptr(),
                doc.as_ptr(),
                None,
                std::ptr::null_mut(),
                &mut p,
                &mut n,
                &mut r,
            )
        };
        if !p.is_null() {
            unsafe { ggtts_pcm_free(p, n) };
        }
        (code, n)
    };
    // Refused by name, or carried to where the engine refuses it by name.
    let named = |doc: &str, key: &str, carried: bool| match render(doc) {
        (GGTTS_ERR_ARG, _) if last_error().starts_with(&format!("{key}: ")) => {
            if carried {
                Seen::Carried
            } else {
                Seen::Refused
            }
        }
        (code, _) => panic!("c-abi: {doc} gave {code}: {}", last_error()),
    };
    let mut out = Vec::new();
    let mut push = |key: &str, seen| out.push(("c-abi", key.to_string(), seen));
    let head = CString::new(r#"{"load": {"engine": "fake", "kitten_full_head": true}}"#).unwrap();
    let mut refused_handle = 0u64;
    push(
        "load.kitten_full_head",
        match unsafe { ggtts_load_opts(head.as_ptr(), &mut refused_handle) } {
            GGTTS_ERR_ARG if last_error().starts_with("load.kitten_full_head: ") => Seen::Refused,
            code => panic!(
                "c-abi: a load document with load.kitten_full_head gave {code}: {}",
                last_error()
            ),
        },
    );
    // The sampler settings, frame cap and language in a load document reach the fake engine's capabilities: carried
    // only when the refusal is exactly theirs, not a binding's own refusal of the key.
    let fake = ggtts_core::capabilities::Capabilities::of("fake").unwrap();
    for (key, doc) in sampler_documents() {
        let doc = CString::new(doc).unwrap();
        let want = fake.refusal(&key, None).to_string();
        let mut h = 0u64;
        push(
            &key,
            match unsafe { ggtts_load_opts(doc.as_ptr(), &mut h) } {
                GGTTS_ERR_ARG if last_error() == want => Seen::Carried,
                GGTTS_ERR_ARG if last_error().starts_with(&format!("{key}: ")) => Seen::Refused,
                code => panic!("c-abi: a load document with {key} gave {code}: {}", last_error()),
            },
        );
    }
    // The anchor files reach the core, which reads the document and refuses a missing clip or a taken file.
    for (key, doc, core) in anchor_file_documents(&dir) {
        push(
            key,
            match render(&doc) {
                (GGTTS_ERR_ARG, _) if last_error().starts_with(&core) => Seen::Carried,
                (GGTTS_ERR_ARG, _) if last_error().starts_with(&format!("{key}: ")) => Seen::Refused,
                (code, _) => panic!("c-abi: {key} gave {code}: {}", last_error()),
            },
        );
    }
    // Steering reaches the engine's capabilities, which refuse it on the fake engine: carried only when the refusal
    // is exactly that one, not a binding's own refusal of the key.
    let capability = ggtts_core::capabilities::Capabilities::of("fake")
        .unwrap()
        .refusal("render.steer", None)
        .to_string();
    push(
        "render.steer",
        match render(r#"{"render": {"steer": "s.safetensors"}}"#) {
            (GGTTS_ERR_ARG, _) if last_error() == capability => Seen::Carried,
            (GGTTS_ERR_ARG, _) if last_error().starts_with("render.steer: ") => Seen::Refused,
            (code, _) => panic!("c-abi: steering gave {code}: {}", last_error()),
        },
    );
    // So does the language of a read.
    push(
        "render.read_language",
        match render(READ_LANGUAGE_DOCUMENT) {
            (GGTTS_ERR_ARG, _) if last_error() == read_language_refusal() => Seen::Carried,
            (GGTTS_ERR_ARG, _) if last_error().starts_with("render.read_language: ") => Seen::Refused,
            (GGTTS_OK, _) => Seen::Dropped,
            (code, _) => panic!("c-abi: a read's language gave {code}: {}", last_error()),
        },
    );
    // The planted scheduler reaches the engine's capabilities the same way.
    push(
        "render.scheduler",
        match render(&format!(r#"{{"render": {{"scheduler": "{PLANTED_SCHEDULER}"}}}}"#)) {
            (GGTTS_ERR_ARG, _) if last_error() == scheduler_refusal() => Seen::Carried,
            (GGTTS_ERR_ARG, _) if last_error().starts_with("render.scheduler: ") => Seen::Refused,
            (GGTTS_OK, _) => Seen::Dropped,
            (code, _) => panic!("c-abi: the scheduler gave {code}: {}", last_error()),
        },
    );
    push(
        "render.stream_unit",
        match render(STREAM_UNIT_DOCUMENT) {
            (GGTTS_ERR_ARG, _) if last_error() == stream_unit_refusal() => Seen::Carried,
            (GGTTS_ERR_ARG, _) if last_error().starts_with("render.stream_unit: ") => Seen::Refused,
            (GGTTS_OK, _) => Seen::Dropped,
            (code, _) => panic!("c-abi: the stream unit gave {code}: {}", last_error()),
        },
    );
    push(
        "render.batch_decode",
        match render(BATCH_DECODE_DOCUMENT) {
            (GGTTS_ERR_ARG, _) if last_error() == batch_decode_refusal() => Seen::Carried,
            (GGTTS_ERR_ARG, _) if last_error().starts_with("render.batch_decode: ") => Seen::Refused,
            (GGTTS_OK, _) => Seen::Dropped,
            (code, _) => panic!("c-abi: the batch decode gave {code}: {}", last_error()),
        },
    );
    // The edge kept at each chunk changes the read's length.
    let (code, n) = render(r#"{"render": {"edge_s": 1.5}}"#);
    assert_eq!(code, GGTTS_OK, "{}", last_error());
    push("render.edge_s", if n != plain { Seen::Carried } else { Seen::Dropped });
    // The trace file, and its level in the header.
    let trace = dir.join("t.jsonl");
    let doc = format!(
        r#"{{"observe": {{"trace": {}, "trace_level": 2}}}}"#,
        serde_json::to_string(&trace.to_string_lossy()).unwrap()
    );
    assert_eq!(render(&doc).0, GGTTS_OK, "{}", last_error());
    let header = std::fs::read_to_string(&trace).unwrap_or_default();
    push(
        "observe.trace",
        if header.lines().count() > 1 {
            Seen::Carried
        } else {
            Seen::Dropped
        },
    );
    push(
        "observe.trace_level",
        if header.lines().next().is_some_and(|l| l.contains("\"trace_level\":2")) {
            Seen::Carried
        } else {
            Seen::Dropped
        },
    );
    // The stream: pieces reach the callback.
    extern "C" fn count(user: *mut std::ffi::c_void, _: *const f32, _: usize, _: u32) -> i32 {
        unsafe { *(user as *mut usize) += 1 };
        0
    }
    let mut pieces = 0usize;
    let doc = CString::new(r#"{"output": {"stream": "raw"}}"#).unwrap();
    let null = std::ptr::null_mut();
    let code = unsafe {
        ggtts_render_opts(
            h,
            text.as_ptr(),
            doc.as_ptr(),
            Some(count),
            &mut pieces as *mut usize as *mut std::ffi::c_void,
            null,
            null as *mut usize,
            null as *mut u32,
        )
    };
    assert_eq!(code, GGTTS_OK, "{}", last_error());
    push("output.stream", if pieces > 0 { Seen::Carried } else { Seen::Dropped });
    // The options a binding does not take, refused by name.
    for (key, doc) in [
        ("render.measure_timings", r#"{"render": {"measure_timings": true}}"#),
        ("observe.timing_report", r#"{"observe": {"timing_report": "t.json"}}"#),
        (
            "observe.duration_report",
            r#"{"observe": {"duration_report": "d.json"}}"#,
        ),
        ("observe.log_format", r#"{"observe": {"log_format": "json"}}"#),
        ("observe.codes", r#"{"observe": {"codes": "c.jsonl"}}"#),
        (
            "observe.feedback_page",
            r#"{"observe": {"feedback_page": "feedback.html"}}"#,
        ),
        (
            "observe.layer_stats",
            r#"{"observe": {"layer_stats": "layers.json", "layer_stats_layers": [0]}}"#,
        ),
        ("output.out", r#"{"output": {"out": "o.flac"}}"#),
        ("render.judge", r#"{"render": {"judge": "asr-qwen,model=m"}}"#),
    ] {
        push(key, named(doc, key, false));
    }
    push(
        "observe.log_level",
        log_level_seen(|doc| {
            let doc = CString::new(doc).unwrap();
            let mut h = 0u64;
            let code = unsafe { ggtts_ffi::ggtts_load_opts(doc.as_ptr(), &mut h) };
            (code == ggtts_ffi::GGTTS_OK).then(|| Freed(h)).is_some()
        }),
    );
    let _ = std::fs::remove_dir_all(dir);
    out
}

/// Whether a front end's load of a document naming `observe.log_level` `debug` set the process's engine log level
/// (`ggtts_load::log`, #865), which every front end's subscriber reads on each event. `load` loads the fake engine
/// from the document and says whether it loaded. The level is the process's, so the probes take turns.
fn log_level_seen(load: impl Fn(&str) -> bool) -> Seen {
    use ggtts_core::logging::Level;
    static TURN: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _turn = TURN.lock().unwrap_or_else(|e| e.into_inner());
    ggtts_load::log::set_level(Level::Info);
    let loaded = load(r#"{"load": {"engine": "fake"}, "observe": {"log_level": "debug"}}"#);
    let seen = match (loaded, ggtts_load::log::level()) {
        (false, _) => Seen::Refused,
        (true, Level::Debug) => Seen::Carried,
        (true, _) => Seen::Dropped,
    };
    ggtts_load::log::set_level(Level::Info);
    seen
}

/// A binding call's result: the value, or the failure (code and message) and the refused key.
type Keyed<T> = Result<T, ((i32, String), Option<String>)>;

/// Python's `options=` on the fake engine, through the binding's own core (`ggtts_py::core`, the plain Rust under
/// the pyo3 module): each option where it is read, or its refusal by its key. Each render is on a fresh engine, since
/// the fake engine's output depends on what it rendered before.
fn python_probes() -> Vec<Probe> {
    use ggtts_py::core::{guard_keyed, load, LoadRequest, ERR_ARG};
    let dir = unique_dir("python");
    std::fs::create_dir_all(&dir).unwrap();
    let fresh = |options: Option<&str>| {
        let req = LoadRequest {
            options: Some(options.unwrap_or(r#"{"load": {"engine": "fake"}}"#).to_string()),
            ..Default::default()
        };
        guard_keyed(|| load(&req, &mut |_| {})).map(|(h, _)| h)
    };
    let text = "你好。";
    // A whole read with the render document `doc`: its samples, or the failure and the refused key.
    let render = |doc: &str| guard_keyed(|| fresh(None).map_err(|(e, _)| e)?.render_with(text, None, Some(doc)));
    let by_key = |r: Keyed<(Vec<f32>, u32)>, key: &str| match r {
        Err(((ERR_ARG, msg), Some(k))) if k == key && msg.starts_with(&format!("{key}: ")) => Seen::Refused,
        other => panic!("python: {key} gave {:?}", other.map(|(s, _)| s.len())),
    };
    let mut out = Vec::new();
    let mut push = |key: &str, seen| out.push(("python", key.to_string(), seen));
    let plain = render("{}").unwrap().0;
    // The sampler settings, frame cap and language in a load document reach the fake engine's capabilities, which
    // refuse each by its key: carried only when the refusal is exactly theirs.
    for (key, doc) in sampler_documents() {
        let capability = ggtts_core::capabilities::Capabilities::of("fake")
            .unwrap()
            .refusal(&key, None)
            .to_string();
        push(
            &key,
            match fresh(Some(&doc)) {
                Err(((ERR_ARG, msg), Some(k))) if k == key && msg == capability => Seen::Carried,
                Err(((ERR_ARG, _), Some(k))) if k == key => Seen::Refused,
                Err(e) => panic!("python: {key} gave {e:?}"),
                Ok(_) => Seen::Dropped,
            },
        );
    }
    // The anchor files reach the core, which reads the document and refuses a missing clip or a taken file.
    for (key, doc, core) in anchor_file_documents(&dir) {
        push(
            key,
            match render(&doc) {
                Err(((ERR_ARG, msg), Some(k))) if k == key && msg.starts_with(&core) => Seen::Carried,
                Err(((ERR_ARG, _), Some(k))) if k == key => Seen::Refused,
                other => panic!("python: {key} gave {:?}", other.map(|(s, _)| s.len())),
            },
        );
    }
    // Steering and a style instruction reach the engine's capabilities, which refuse them on the fake engine: carried
    // only when the refusal is exactly that one, not a binding's own refusal of the key.
    let caps = ggtts_core::capabilities::Capabilities::of("fake").unwrap();
    for (key, doc) in [
        ("render.steer", r#"{"render": {"steer": "s.safetensors"}}"#),
        ("render.instruction", r#"{"render": {"instruction": "Speak slowly."}}"#),
        ("render.read_language", READ_LANGUAGE_DOCUMENT),
    ] {
        let capability = caps.refusal(key, None).to_string();
        push(
            key,
            match render(doc) {
                Err(((ERR_ARG, msg), Some(k))) if k == key && msg == capability => Seen::Carried,
                Err(((ERR_ARG, _), Some(k))) if k == key => Seen::Refused,
                other => panic!("python: {key} gave {:?}", other.map(|(s, _)| s.len())),
            },
        );
    }
    // The planted scheduler, in a render document, reaches the engine's capabilities.
    push(
        "render.scheduler",
        scheduler_seen("python", render(&scheduler_document())),
    );
    push(
        "render.stream_unit",
        stream_unit_seen("python", render(STREAM_UNIT_DOCUMENT)),
    );
    push(
        "render.batch_decode",
        batch_decode_seen("python", render(BATCH_DECODE_DOCUMENT)),
    );
    // The edge kept at each chunk, given in a render document, changes the read's length.
    let edged = render(r#"{"render": {"edge_s": 1.5}}"#).unwrap().0;
    push(
        "render.edge_s",
        if edged.len() != plain.len() {
            Seen::Carried
        } else {
            Seen::Dropped
        },
    );
    // The salt moves every chunk's sampler seed, as the trace records it.
    let seeds = |salt: &str| {
        let trace = dir.join(format!("salt-{salt}.jsonl"));
        let doc = format!(
            r#"{{"render": {{"seed_salt": "{salt}"}}, "observe": {{"trace": {}}}}}"#,
            serde_json::to_string(&trace.to_string_lossy()).unwrap()
        );
        render(&doc).unwrap();
        trace_seeds(&trace)
    };
    let (seven, eight) = (seeds("7"), seeds("8"));
    push(
        "render.seed_salt",
        if !seven.is_empty() && seven != eight {
            Seen::Carried
        } else {
            Seen::Dropped
        },
    );
    // The load document's engine is the engine loaded: "fake", where the document's default ("auto", with no model)
    // would be qwen3-tts.
    let named = load(
        &LoadRequest {
            options: Some(r#"{"load": {"engine": "fake"}}"#.into()),
            ..Default::default()
        },
        &mut |_| {},
    );
    push(
        "load.engine",
        match named {
            Ok((_, loaded)) if loaded.engine == "fake" && loaded.family == "fake" => Seen::Carried,
            _ => Seen::Dropped,
        },
    );
    // The trace file, and its level in the header.
    let trace = dir.join("t.jsonl");
    let doc = format!(
        r#"{{"observe": {{"trace": {}, "trace_level": 2}}}}"#,
        serde_json::to_string(&trace.to_string_lossy()).unwrap()
    );
    render(&doc).unwrap();
    let header = std::fs::read_to_string(&trace).unwrap_or_default();
    push(
        "observe.trace",
        if header.lines().count() > 1 {
            Seen::Carried
        } else {
            Seen::Dropped
        },
    );
    push(
        "observe.trace_level",
        if header.lines().next().is_some_and(|l| l.contains("\"trace_level\":2")) {
            Seen::Carried
        } else {
            Seen::Dropped
        },
    );
    // The stream: pieces reach the callback.
    let mut pieces = 0usize;
    let streamed = guard_keyed(|| {
        fresh(None).map_err(|(e, _)| e)?.render_stream_with(
            text,
            None,
            Some(r#"{"output": {"stream": "raw"}}"#),
            &mut |_, _| {
                pieces += 1;
                true
            },
        )
    });
    assert!(streamed.is_ok(), "python: the stream failed: {streamed:?}");
    push("output.stream", if pieces > 0 { Seen::Carried } else { Seen::Dropped });
    // The options a binding does not take, refused by their keys.
    for (key, doc) in [
        ("render.measure_timings", r#"{"render": {"measure_timings": true}}"#),
        ("observe.timing_report", r#"{"observe": {"timing_report": "t.json"}}"#),
        (
            "observe.duration_report",
            r#"{"observe": {"duration_report": "d.json"}}"#,
        ),
        ("observe.log_format", r#"{"observe": {"log_format": "json"}}"#),
        ("observe.codes", r#"{"observe": {"codes": "c.jsonl"}}"#),
        (
            "observe.feedback_page",
            r#"{"observe": {"feedback_page": "feedback.html"}}"#,
        ),
        (
            "observe.layer_stats",
            r#"{"observe": {"layer_stats": "layers.json", "layer_stats_layers": [0]}}"#,
        ),
        ("output.out", r#"{"output": {"out": "o.flac"}}"#),
        ("render.judge", r#"{"render": {"judge": "asr-qwen,model=m"}}"#),
    ] {
        push(key, by_key(render(doc), key));
    }
    push(
        "observe.log_level",
        log_level_seen(|doc| {
            let req = LoadRequest {
                options: Some(doc.to_string()),
                ..Default::default()
            };
            guard_keyed(|| load(&req, &mut |_| {})).is_ok()
        }),
    );
    out.extend(python_engine_probes(&dir));
    let _ = std::fs::remove_dir_all(dir);
    out
}

/// What [`Recorder`] saw: each request's draw, and the steering it carried (its scale and layers, and its per-layer
/// scales when it had them).
#[derive(Default)]
struct Recorded {
    draws: Vec<u32>,
    steer: Vec<(f64, Vec<u32>)>,
    scales: Vec<Option<Vec<f64>>>,
}

/// An engine that steers, for the probes the fake engine cannot answer: the fake engine stating Qwen3-TTS's
/// capabilities, recording each request's draw and steering, and handing the fake engine the request without the
/// steering (which it would refuse). Its first draw of a chunk is the fake engine's speech for a text twenty times
/// as long, which the duration judge rejects as a runaway, so a redraw is asked for when one is allowed.
struct Recorder {
    fake: ggtts_fake::FakeEngine,
    seen: std::sync::Arc<std::sync::Mutex<Recorded>>,
}

impl ggtts_core::engine::Engine for Recorder {
    fn capabilities(&self) -> ggtts_core::capabilities::Capabilities {
        ggtts_core::capabilities::Capabilities::of("qwen3-tts").unwrap()
    }
    fn info(&self) -> &ggtts_core::engine::EngineInfo {
        self.fake.info()
    }
    fn profile(&self) -> &ggtts_core::profile::Profile {
        self.fake.profile()
    }
    fn generate(
        &mut self,
        req: &ggtts_core::engine::ChunkRequest<'_>,
    ) -> Result<ggtts_core::engine::Generated, ggtts_core::engine::EngineError> {
        let mut seen = self.seen.lock().unwrap();
        seen.draws.push(req.draw);
        if let Some(s) = req.steer {
            seen.steer.push((s.scale, s.layer_indices()));
            seen.scales.push(s.scales.clone());
        }
        drop(seen);
        let long = req.text.repeat(20);
        let text = if req.draw == 0 { long.as_str() } else { req.text };
        self.fake.generate(&ggtts_core::engine::ChunkRequest {
            text,
            steer: None,
            ..*req
        })
    }
    fn decode(
        &mut self,
        req: &ggtts_core::engine::DecodeRequest<'_>,
    ) -> Result<ggtts_core::engine::Pcm, ggtts_core::engine::EngineError> {
        self.fake.decode(req)
    }
}

/// Python's `options=` through its load path (`ggtts_py::core::load_over`) over [`Recorder`], loaded as qwen3-tts
/// so the document is checked against an engine that steers: `render.steer_scale` and `render.steer_layers` are
/// seen in the steering the engine is handed, `render.redraw` in the draws it is asked for, and `load.cache_dir` in
/// the offline refusal of an uncached steering URL, which names the cache the load gave.
fn python_engine_probes(dir: &Path) -> Vec<Probe> {
    use ggtts_py::core::{guard_keyed, load_over, LoadRequest};
    let text = "你好。";
    let steer = dir.join("steer.safetensors");
    let v = [0.5f32; 8];
    std::fs::write(
        &steer,
        ggtts_core::steer::write_safetensors(&[("talker.layer.0", &v), ("talker.layer.1", &v)]),
    )
    .unwrap();
    let steer = serde_json::to_string(&steer.to_string_lossy()).unwrap();
    // Render `text` with the render document `doc` on a fresh recorder loaded with `load_doc`: what it saw, and the
    // render's result.
    let run = |load_doc: &str, doc: &str| {
        let seen = std::sync::Arc::new(std::sync::Mutex::new(Recorded::default()));
        let engine = Recorder {
            fake: ggtts_fake::FakeEngine::default(),
            seen: seen.clone(),
        };
        let req = LoadRequest {
            options: Some(load_doc.to_string()),
            ..Default::default()
        };
        let result = guard_keyed(|| {
            load_over(&req, Box::new(engine))?
                .0
                .render_with(text, Some(7), Some(doc))
        });
        let seen = std::sync::Arc::try_unwrap(seen).ok().unwrap().into_inner().unwrap();
        (seen, result)
    };
    let qwen = r#"{"load": {"engine": "qwen3-tts"}}"#;
    let mut out = Vec::new();
    let mut push = |key: &str, seen| out.push(("python", key.to_string(), seen));
    // Steering: the scale and the layers the engine is handed are the document's (the file has layers 0 and 1).
    let (plain, r) = run(qwen, &format!(r#"{{"render": {{"steer": {steer}, "redraw": 0}}}}"#));
    assert!(r.is_ok(), "python: a steered render failed: {r:?}");
    let (scaled, _) = run(
        qwen,
        &format!(r#"{{"render": {{"steer": {steer}, "steer_scale": 0.25, "redraw": 0}}}}"#),
    );
    let (layered, _) = run(
        qwen,
        &format!(r#"{{"render": {{"steer": {steer}, "steer_layers": [1], "redraw": 0}}}}"#),
    );
    let first = |s: &Recorded| s.steer.first().cloned();
    push(
        "render.steer_scale",
        match (first(&plain), first(&scaled)) {
            (Some((1.0, _)), Some((0.25, _))) => Seen::Carried,
            _ => Seen::Dropped,
        },
    );
    push(
        "render.steer_layers",
        match (first(&plain), first(&layered)) {
            (Some((_, all)), Some((_, one))) if all == vec![0, 1] && one == vec![1] => Seen::Carried,
            _ => Seen::Dropped,
        },
    );
    // Per-layer scales: given in the document's layer order (1, then 0), the engine is handed each layer's own,
    // ascending by layer.
    let (per_layer, _) = run(
        qwen,
        &format!(
            r#"{{"render": {{"steer": {steer}, "steer_layers": [1, 0], "steer_scales": [0.5, 0.25], "redraw": 0}}}}"#
        ),
    );
    push(
        "render.steer_scales",
        match per_layer.scales.first() {
            Some(Some(s)) if s == &vec![0.25, 0.5] && first(&per_layer).map(|f| f.1) == Some(vec![0, 1]) => {
                Seen::Carried
            }
            _ => Seen::Dropped,
        },
    );
    // Redraws: with none allowed the runaway first draw is the only one; with one allowed, a second draw is asked for.
    let (none, _) = run(qwen, r#"{"render": {"redraw": 0}}"#);
    let (one, _) = run(qwen, r#"{"render": {"redraw": 1}}"#);
    push(
        "render.redraw",
        if none.draws == vec![0] && one.draws == vec![0, 1] {
            Seen::Carried
        } else {
            Seen::Dropped
        },
    );
    // The load's cache directory: an offline engine refuses an uncached steering URL, naming that cache. The host is
    // `.invalid`, so a resolution that ignored the load would fail on the network instead.
    let cache = dir.join("python-cache");
    let load_doc =
        serde_json::json!({"load": {"engine": "qwen3-tts", "offline": true, "cache_dir": cache}}).to_string();
    let (_, r) = run(
        &load_doc,
        r#"{"render": {"steer": "https://example.invalid/presets/x.safetensors"}}"#,
    );
    push(
        "load.cache_dir",
        match r {
            Err(((_, msg), _))
                if msg.contains("offline mode does not download it") && msg.contains(&cache.display().to_string()) =>
            {
                Seen::Carried
            }
            _ => Seen::Dropped,
        },
    );
    out
}

/// Kotlin's `options` on the fake engine, through the binding's own core under its JNI layer (`ggtts_ffi::kotlin`,
/// what `Native.loadOpts`, `renderOpts` and `renderStreamOpts` call): each option where it is read, or its refusal by
/// its key.
fn kotlin_probes() -> Vec<Probe> {
    use ggtts_ffi::kotlin::{load, render_opts, render_stream_opts, LoadArgs};
    use ggtts_py::core::{guard_keyed, ERR_ARG};
    let text = "你好。";
    let fresh = |doc: &str| load(doc, &LoadArgs::default()).unwrap();
    let fake = r#"{"load": {"engine": "fake"}}"#;
    // A whole read with the render document `doc` on a fresh engine.
    let render = |doc: &str| {
        let h = Freed(fresh(fake));
        guard_keyed(|| render_opts(h.0, text, Some(doc), None))
    };
    let mut out = Vec::new();
    let mut push = |key: &str, seen| out.push(("kotlin", key.to_string(), seen));
    let plain = render("{}").unwrap().0;
    let caps = ggtts_core::capabilities::Capabilities::of("fake").unwrap();
    // The anchor files reach the core, which reads the document and refuses a missing clip or a taken file.
    let dir = unique_dir("kotlin");
    std::fs::create_dir_all(&dir).unwrap();
    for (key, doc, core) in anchor_file_documents(&dir) {
        push(
            key,
            match render(&doc) {
                Err(((ERR_ARG, msg), Some(k))) if k == key && msg.starts_with(&core) => Seen::Carried,
                Err(((ERR_ARG, _), Some(k))) if k == key => Seen::Refused,
                other => panic!("kotlin: {key} gave {:?}", other.map(|(s, _)| s.len())),
            },
        );
    }
    // The sampler settings, frame cap and language in a load document reach the fake engine's capabilities.
    for (key, doc) in sampler_documents() {
        let capability = caps.refusal(&key, None).to_string();
        push(
            &key,
            match guard_keyed(|| load(&doc, &LoadArgs::default())) {
                Err(((ERR_ARG, msg), Some(k))) if k == key && msg == capability => Seen::Carried,
                Err(((ERR_ARG, _), Some(k))) if k == key => Seen::Refused,
                Err(e) => panic!("kotlin: {key} gave {e:?}"),
                Ok(h) => {
                    ggtts_ffi::ggtts_free(h);
                    Seen::Dropped
                }
            },
        );
    }
    for (key, doc) in [
        ("render.steer", r#"{"render": {"steer": "s.safetensors"}}"#),
        ("render.instruction", r#"{"render": {"instruction": "Speak slowly."}}"#),
        ("render.read_language", READ_LANGUAGE_DOCUMENT),
    ] {
        let capability = caps.refusal(key, None).to_string();
        push(
            key,
            match render(doc) {
                Err(((ERR_ARG, msg), Some(k))) if k == key && msg == capability => Seen::Carried,
                Err(((ERR_ARG, _), Some(k))) if k == key => Seen::Refused,
                other => panic!("kotlin: {key} gave {:?}", other.map(|(s, _)| s.len())),
            },
        );
    }
    push(
        "render.scheduler",
        scheduler_seen("kotlin", render(&scheduler_document())),
    );
    push(
        "render.stream_unit",
        stream_unit_seen("kotlin", render(STREAM_UNIT_DOCUMENT)),
    );
    push(
        "render.batch_decode",
        batch_decode_seen("kotlin", render(BATCH_DECODE_DOCUMENT)),
    );
    let edged = render(r#"{"render": {"edge_s": 1.5}}"#).unwrap().0;
    push(
        "render.edge_s",
        if edged.len() != plain.len() {
            Seen::Carried
        } else {
            Seen::Dropped
        },
    );
    // The load document's engine is the engine loaded: "fake" loads, where the document's default ("auto", with no
    // model) would be qwen3-tts, which this build cannot load from no files.
    push(
        "load.engine",
        match guard_keyed(|| load(fake, &LoadArgs::default())) {
            Ok(h) => {
                ggtts_ffi::ggtts_free(h);
                Seen::Carried
            }
            Err(_) => Seen::Dropped,
        },
    );
    // The model path reaches the engine's file check, which names it.
    let dir = unique_dir("kotlin");
    std::fs::create_dir_all(&dir).unwrap();
    let not_gguf = dir.join("not-a-model.gguf");
    std::fs::write(&not_gguf, b"not a model").unwrap();
    let doc = format!(
        r#"{{"load": {{"engine": "qwen3-tts", "model": {0}, "codec": {0}, "offline": true}}}}"#,
        serde_json::to_string(&not_gguf.to_string_lossy()).unwrap()
    );
    push(
        "load.model",
        match guard_keyed(|| load(&doc, &LoadArgs::default())) {
            Err(((_, msg), _)) if msg.contains("not-a-model.gguf") => Seen::Carried,
            _ => Seen::Dropped,
        },
    );
    let _ = std::fs::remove_dir_all(&dir);
    // A speaker reaches the engine's capabilities, which refuse it on the fake engine in their own words.
    let speaker = caps.refusal("load.speaker", None).to_string();
    push(
        "load.speaker",
        match guard_keyed(|| load(r#"{"load": {"engine": "fake", "speaker": "a"}}"#, &LoadArgs::default())) {
            Err(((ERR_ARG, msg), Some(k))) if k == "load.speaker" && msg == speaker => Seen::Carried,
            Err(((ERR_ARG, _), Some(k))) if k == "load.speaker" => Seen::Refused,
            other => panic!("kotlin: load.speaker gave {:?}", other.is_ok()),
        },
    );
    // The stream: pieces reach the callback.
    let h = Freed(fresh(fake));
    let mut pieces = 0usize;
    let streamed = guard_keyed(|| {
        render_stream_opts(
            h.0,
            text,
            Some(r#"{"output": {"stream": "raw"}}"#),
            None,
            &mut |_, _| {
                pieces += 1;
                true
            },
        )
    });
    drop(h);
    assert!(streamed.is_ok(), "kotlin: the stream failed: {streamed:?}");
    push("output.stream", if pieces > 0 { Seen::Carried } else { Seen::Dropped });
    // What the binding refuses, by its key: in a render document, and a device in a load document.
    let by_key = |r: Keyed<(Vec<f32>, u32)>, key: &str| match r {
        Err(((ERR_ARG, msg), Some(k))) if k == key && msg.starts_with(&format!("{key}: ")) => Seen::Refused,
        other => panic!("kotlin: {key} gave {:?}", other.map(|(s, _)| s.len())),
    };
    for (key, doc) in [
        ("observe.trace", r#"{"observe": {"trace": "t.jsonl"}}"#),
        ("observe.trace_level", r#"{"observe": {"trace_level": 2}}"#),
        ("observe.instruments", r#"{"observe": {"instruments": "i"}}"#),
        ("render.measure_timings", r#"{"render": {"measure_timings": true}}"#),
        ("observe.timing_report", r#"{"observe": {"timing_report": "t.json"}}"#),
        ("observe.log_format", r#"{"observe": {"log_format": "json"}}"#),
        ("output.out", r#"{"output": {"out": "o.flac"}}"#),
    ] {
        push(key, by_key(render(doc), key));
    }
    push(
        "observe.log_level",
        log_level_seen(|doc| guard_keyed(|| load(doc, &LoadArgs::default())).map(Freed).is_ok()),
    );
    push(
        "load.device",
        match guard_keyed(|| load(r#"{"load": {"engine": "fake", "device": "cpu"}}"#, &LoadArgs::default())) {
            Err(((ERR_ARG, msg), Some(k))) if k == "load.device" && msg.starts_with("load.device: ") => Seen::Refused,
            other => panic!("kotlin: load.device gave {:?}", other.is_ok()),
        },
    );
    out.extend(kotlin_engine_probes());
    out
}

/// Kotlin's `load(options=…)` through its native load path (`ggtts_ffi::kotlin::load_over`) over [`Recorder`], loaded
/// as qwen3-tts so the document is checked against an engine that steers, and rendered through `render_opts` as the
/// binding renders: `render.steer_scale`, `render.steer_layers` and `render.steer_scales` are seen in the steering
/// the engine is handed,
/// `render.redraw` in the draws it is asked for, and `load.cache_dir` in the offline refusal of an uncached steering
/// URL, which names the cache the load gave. As Python's ([`python_engine_probes`]).
fn kotlin_engine_probes() -> Vec<Probe> {
    use ggtts_ffi::kotlin::{load_over, render_opts, LoadArgs};
    use ggtts_py::core::guard_keyed;
    let dir = unique_dir("kotlin-engine");
    std::fs::create_dir_all(&dir).unwrap();
    let text = "你好。";
    let steer = dir.join("steer.safetensors");
    let v = [0.5f32; 8];
    std::fs::write(
        &steer,
        ggtts_core::steer::write_safetensors(&[("talker.layer.0", &v), ("talker.layer.1", &v)]),
    )
    .unwrap();
    let steer = serde_json::to_string(&steer.to_string_lossy()).unwrap();
    // Render `text` with the render document `doc` on a fresh recorder loaded with `load_doc`: what it saw, and the
    // render's result.
    let run = |load_doc: &str, doc: &str| {
        let seen = std::sync::Arc::new(std::sync::Mutex::new(Recorded::default()));
        let engine = Recorder {
            fake: ggtts_fake::FakeEngine::default(),
            seen: seen.clone(),
        };
        let result = guard_keyed(|| {
            let h = Freed(load_over(load_doc, &LoadArgs::default(), Box::new(engine))?);
            render_opts(h.0, text, Some(doc), Some(7))
        });
        let seen = std::sync::Arc::try_unwrap(seen).ok().unwrap().into_inner().unwrap();
        (seen, result)
    };
    let qwen = r#"{"load": {"engine": "qwen3-tts"}}"#;
    let mut out = Vec::new();
    let mut push = |key: &str, seen| out.push(("kotlin", key.to_string(), seen));
    // Steering: the scale and the layers the engine is handed are the document's (the file has layers 0 and 1).
    let (plain, r) = run(qwen, &format!(r#"{{"render": {{"steer": {steer}, "redraw": 0}}}}"#));
    assert!(r.is_ok(), "kotlin: a steered render failed: {r:?}");
    let (scaled, _) = run(
        qwen,
        &format!(r#"{{"render": {{"steer": {steer}, "steer_scale": 0.25, "redraw": 0}}}}"#),
    );
    let (layered, _) = run(
        qwen,
        &format!(r#"{{"render": {{"steer": {steer}, "steer_layers": [1], "redraw": 0}}}}"#),
    );
    let first = |s: &Recorded| s.steer.first().cloned();
    push(
        "render.steer_scale",
        match (first(&plain), first(&scaled)) {
            (Some((1.0, _)), Some((0.25, _))) => Seen::Carried,
            _ => Seen::Dropped,
        },
    );
    push(
        "render.steer_layers",
        match (first(&plain), first(&layered)) {
            (Some((_, all)), Some((_, one))) if all == vec![0, 1] && one == vec![1] => Seen::Carried,
            _ => Seen::Dropped,
        },
    );
    // Per-layer scales: given in the document's layer order (1, then 0), the engine is handed each layer's own,
    // ascending by layer.
    let (per_layer, _) = run(
        qwen,
        &format!(
            r#"{{"render": {{"steer": {steer}, "steer_layers": [1, 0], "steer_scales": [0.5, 0.25], "redraw": 0}}}}"#
        ),
    );
    push(
        "render.steer_scales",
        match per_layer.scales.first() {
            Some(Some(s)) if s == &vec![0.25, 0.5] && first(&per_layer).map(|f| f.1) == Some(vec![0, 1]) => {
                Seen::Carried
            }
            _ => Seen::Dropped,
        },
    );
    // Redraws: with none allowed the runaway first draw is the only one; with one allowed, a second draw is asked for.
    let (none, _) = run(qwen, r#"{"render": {"redraw": 0}}"#);
    let (one, _) = run(qwen, r#"{"render": {"redraw": 1}}"#);
    push(
        "render.redraw",
        if none.draws == vec![0] && one.draws == vec![0, 1] {
            Seen::Carried
        } else {
            Seen::Dropped
        },
    );
    // The load's cache directory: an offline engine refuses an uncached steering URL, naming that cache. The host is
    // `.invalid`, so a resolution that ignored the load would fail on the network instead.
    let cache = dir.join("kotlin-cache");
    let load_doc =
        serde_json::json!({"load": {"engine": "qwen3-tts", "offline": true, "cache_dir": cache}}).to_string();
    let (_, r) = run(
        &load_doc,
        r#"{"render": {"steer": "https://example.invalid/presets/x.safetensors"}}"#,
    );
    push(
        "load.cache_dir",
        match r {
            Err(((_, msg), _))
                if msg.contains("offline mode does not download it") && msg.contains(&cache.display().to_string()) =>
            {
                Seen::Carried
            }
            _ => Seen::Dropped,
        },
    );
    let _ = std::fs::remove_dir_all(dir);
    out
}

// ── the stream mode through each binding's document ──

/// Two paragraphs, so the fake engine's two chunks come back 6 dB apart and a level step has something to do.
const STREAM_TEXT: &str = "今日天氣好好，我哋去海邊行下。\n行完之後，去食飯。";

/// A binding's stream on a fresh fake engine, from a document (`None`: the call without one), the pieces joined.
type StreamFn = fn(Option<&str>) -> Vec<f32>;

/// The C ABI's stream on a fresh fake engine: `ggtts_render_opts` with `doc` and a callback, or, with `doc` `None`,
/// the old `ggtts_render_stream` at salt 7. The pieces, joined.
fn c_abi_stream(doc: Option<&str>) -> Vec<f32> {
    use ggtts_ffi::{ggtts_load_opts, ggtts_render_opts, ggtts_render_stream, GGTTS_OK};
    extern "C" fn keep(user: *mut std::ffi::c_void, samples: *const f32, len: usize, _: u32) -> i32 {
        let out = unsafe { &mut *(user as *mut Vec<f32>) };
        out.extend_from_slice(unsafe { std::slice::from_raw_parts(samples, len) });
        0
    }
    let load = CString::new(r#"{"load": {"engine": "fake"}}"#).unwrap();
    let mut h = 0u64;
    assert_eq!(
        unsafe { ggtts_load_opts(load.as_ptr(), &mut h) },
        GGTTS_OK,
        "{}",
        last_error()
    );
    let _freed = Freed(h);
    let text = CString::new(STREAM_TEXT).unwrap();
    let mut out: Vec<f32> = Vec::new();
    let user = &mut out as *mut Vec<f32> as *mut std::ffi::c_void;
    let code = match doc {
        None => unsafe { ggtts_render_stream(h, text.as_ptr(), 7, Some(keep), user) },
        Some(doc) => {
            let doc = CString::new(doc).unwrap();
            let null = std::ptr::null_mut();
            unsafe {
                ggtts_render_opts(
                    h,
                    text.as_ptr(),
                    doc.as_ptr(),
                    Some(keep),
                    user,
                    null,
                    null as *mut usize,
                    null as *mut u32,
                )
            }
        }
    };
    assert_eq!(code, GGTTS_OK, "c-abi stream {doc:?}: {}", last_error());
    out
}

/// Python's stream on a fresh fake engine, through its core: `render_stream_with` with `doc`, or the old
/// `render_stream` at salt 7 with `doc` `None`.
fn python_stream(doc: Option<&str>) -> Vec<f32> {
    use ggtts_py::core::{load, LoadRequest};
    let req = LoadRequest {
        engine: Some("fake".into()),
        ..Default::default()
    };
    let (h, _) = load(&req, &mut |_| {}).unwrap();
    let mut out: Vec<f32> = Vec::new();
    let mut keep = |s: &[f32], _: u32| {
        out.extend_from_slice(s);
        true
    };
    match doc {
        None => h.render_stream(STREAM_TEXT, 7, &mut keep),
        Some(doc) => h.render_stream_with(STREAM_TEXT, None, Some(doc), &mut keep),
    }
    .unwrap_or_else(|e| panic!("python stream {doc:?}: {e:?}"));
    out
}

/// Kotlin's stream on a fresh fake engine, through the core under its JNI layer: `render_stream_opts` with `doc`, or,
/// with `doc` `None`, the call `renderStream` makes without options (the C ABI's `ggtts_render_stream`).
fn kotlin_stream(doc: Option<&str>) -> Vec<f32> {
    use ggtts_ffi::kotlin;
    let Some(doc) = doc else {
        return c_abi_stream(None);
    };
    let h = Freed(kotlin::load(r#"{"load": {"engine": "fake"}}"#, &kotlin::LoadArgs::default()).unwrap());
    let mut out: Vec<f32> = Vec::new();
    kotlin::render_stream_opts(h.0, STREAM_TEXT, Some(doc), None, &mut |s, _| {
        out.extend_from_slice(s);
        true
    })
    .unwrap_or_else(|e| panic!("kotlin stream {doc}: {e:?}"));
    out
}

/// What a probe of a binding's stream saw: `old` is the binding's call without a document (the pieces before the
/// level step), `default` its document stream with no mode given, `raw` with `"stream_raw": true`, and `held` with
/// `"stream_level_seconds": 0`. `output.stream_raw` is carried when it gives the old pieces and the default does not
/// (the default is levelled); `output.stream_level_seconds` when the hold changes the levelled stream.
fn stream_seen(old: &[f32], default: &[f32], raw: &[f32], held: &[f32]) -> [(&'static str, Seen); 2] {
    let raw_seen = if raw == old && default != old && default.len() == old.len() {
        Seen::Carried
    } else {
        Seen::Dropped
    };
    let hold_seen = if held != default && held.len() == default.len() {
        Seen::Carried
    } else {
        Seen::Dropped
    };
    [
        ("output.stream_raw", raw_seen),
        ("output.stream_level_seconds", hold_seen),
    ]
}

/// The documents a stream probe renders: no mode (levelled), `stream_raw`, and a hold of 0 s (the first chunk alone).
const STREAM_DOCS: [&str; 3] = [
    r#"{"render": {"seed_salt": "7"}}"#,
    r#"{"render": {"seed_salt": "7"}, "output": {"stream": "levelled", "stream_raw": true}}"#,
    r#"{"render": {"seed_salt": "7"}, "output": {"stream": "levelled", "stream_level_seconds": 0}}"#,
];

fn stream_probes() -> Vec<Probe> {
    let bindings: [(&'static str, StreamFn); 3] = [
        ("c-abi", c_abi_stream),
        ("python", python_stream),
        ("kotlin", kotlin_stream),
    ];
    let mut out = Vec::new();
    for (id, stream) in bindings {
        // The C ABI's document default needs a callback and no output.stream; the stream calls of Python and Kotlin
        // stream whatever document they are given.
        let [default, raw, held] = STREAM_DOCS.map(|d| stream(Some(d)));
        for (key, seen) in stream_seen(&stream(None), &default, &raw, &held) {
            out.push((id, key.to_string(), seen));
        }
    }
    out
}

fn probes() -> Vec<Probe> {
    let mut out = render_probes();
    out.extend(book_probes());
    out.extend(c_abi_probes());
    out.extend(python_probes());
    out.extend(kotlin_probes());
    out.extend(exact_seed_probes());
    out.extend(stream_probes());
    let kotlin: Vec<Probe> = out.iter().filter(|(fe, _, _)| *fe == "kotlin").cloned().collect();
    out.extend(android_probes(&read(ANDROID_SEAM), &kotlin));
    out
}

/// `render.seed` in a binding's render document: one chunk at that exact seed (`ggtts_core::pipeline::exact`), as
/// `ggtts-render --text --seed` renders it. The C ABI and Python are carried when the trace records exactly one draw,
/// at that seed. Kotlin writes no trace on Android, so it is carried when its samples are the C ABI's exact render's
/// and not its story render's (which trims and levels). Each render is on a fresh fake engine.
fn exact_seed_probes() -> Vec<Probe> {
    use ggtts_ffi::{ggtts_free, ggtts_load_opts, ggtts_pcm_free, ggtts_render_opts, GGTTS_OK};
    use ggtts_py::core::{guard_keyed, load, LoadRequest};
    let dir = std::env::temp_dir().join(format!("ggtts-conformance-exact-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let text = "今日天氣好好，我哋去公園行下";
    let fake = r#"{"load": {"engine": "fake"}}"#;
    let traced = |name: &str| {
        let trace = dir.join(format!("{name}.jsonl"));
        let doc = format!(
            r#"{{"render": {{"seed": 3}}, "observe": {{"trace": {}}}}}"#,
            serde_json::to_string(&trace.to_string_lossy()).unwrap()
        );
        (trace, doc)
    };
    let one_draw_at_3 = |trace: &Path| {
        if trace_seeds(trace) == [3] {
            Seen::Carried
        } else {
            Seen::Dropped
        }
    };
    let c_render = |doc: &str| {
        let load_doc = CString::new(fake).unwrap();
        let mut h = 0u64;
        assert_eq!(
            unsafe { ggtts_load_opts(load_doc.as_ptr(), &mut h) },
            GGTTS_OK,
            "{}",
            last_error()
        );
        let (t, d) = (CString::new(text).unwrap(), CString::new(doc).unwrap());
        let (mut p, mut n, mut r) = (std::ptr::null_mut(), 0usize, 0u32);
        let code = unsafe {
            ggtts_render_opts(
                h,
                t.as_ptr(),
                d.as_ptr(),
                None,
                std::ptr::null_mut(),
                &mut p,
                &mut n,
                &mut r,
            )
        };
        assert_eq!(code, GGTTS_OK, "c-abi: {doc}: {}", last_error());
        let samples = unsafe { std::slice::from_raw_parts(p, n) }.to_vec();
        unsafe { ggtts_pcm_free(p, n) };
        ggtts_free(h);
        samples
    };
    let mut out = Vec::new();
    let (trace, doc) = traced("c-abi");
    c_render(&doc);
    out.push(("c-abi", "render.seed".to_string(), one_draw_at_3(&trace)));
    let (trace, doc) = traced("python");
    let req = LoadRequest {
        options: Some(fake.into()),
        ..Default::default()
    };
    let rendered = guard_keyed(|| load(&req, &mut |_| {})?.0.render_with(text, None, Some(&doc)));
    assert!(rendered.is_ok(), "python: {:?}", rendered.err());
    out.push(("python", "render.seed".to_string(), one_draw_at_3(&trace)));
    let kotlin = |doc: &str| {
        use ggtts_ffi::kotlin::{load, render_opts, LoadArgs};
        let h = load(fake, &LoadArgs::default()).unwrap();
        let r = guard_keyed(|| render_opts(h, text, Some(doc), None));
        ggtts_free(h);
        r.unwrap_or_else(|e| panic!("kotlin: {doc}: {e:?}")).0
    };
    let exact = r#"{"render": {"seed": 3}}"#;
    let (ours, c_exact, c_story) = (kotlin(exact), c_render(exact), c_render("{}"));
    out.push((
        "kotlin",
        "render.seed".to_string(),
        if ours == c_exact && ours != c_story {
            Seen::Carried
        } else {
            Seen::Dropped
        },
    ));
    let _ = std::fs::remove_dir_all(dir);
    out
}

// ── the Android app: its document handed to the Kotlin binding ──

/// The Android apps' binding seam, where a request becomes the binding's call: the shared system-engine library's
/// `GgttsBinding`, which every Android host (the demo, and the Flutter app's system engine) uses.
const ANDROID_SEAM: &str = "android/system/src/main/kotlin/ggtts/system/TtsBinding.kt";

/// What `GgttsBinding` must hand the Kotlin binding for the app to carry its document: the load document at load, and
/// the request's render and stream documents on every render.
const ANDROID_HANDOVER: [&str; 3] = [
    "Ggtts.load(allowDownload = false, options = resolved.loadDocument(cacheDir))",
    "tts.render(text, seed, options = whole)",
    "tts.renderStream(text, seed, options = stream)",
];

/// The Android app's probes. The app runs on a phone, not in this test, so it is probed at its seam: when `seam` (the
/// source of `GgttsBinding`) hands every call its document ([`ANDROID_HANDOVER`]), the app sees each option as the
/// Kotlin binding does (`kotlin`, that binding's probes); when any call is made without it, every option is dropped.
/// The app's own JVM tests and `scripts/kotlin_binding_test.sh` (android/demo/src/hostTest) run the seam itself.
fn android_probes(seam: &str, kotlin: &[Probe]) -> Vec<Probe> {
    let code = code_only(seam);
    let handed = ANDROID_HANDOVER.iter().all(|h| code.contains(h));
    kotlin
        .iter()
        .map(|(_, key, seen)| ("android", key.clone(), if handed { *seen } else { Seen::Dropped }))
        .collect()
}

/// The options the app claims to carry that its binding does not: the app hands its document to the Kotlin binding,
/// so where the binding's cell is a gap or a refusal, the app's cannot be Carried.
fn wider_than_its_binding(cells: &BTreeMap<(String, String), Cell>) -> Vec<String> {
    let mut wrong = Vec::new();
    for d in TABLE {
        let key = d.key();
        let kotlin = cells[&("kotlin".to_string(), key.clone())];
        let android = cells[&("android".to_string(), key.clone())];
        if android == Carried && kotlin != Carried {
            wrong.push(format!("{key}: android is Carried, kotlin is {kotlin:?}"));
        }
    }
    wrong
}

/// The app carries no more than its binding, and a planted android cell wider than Kotlin's fails, naming it.
#[test]
fn the_app_carries_no_more_than_its_binding() {
    let mut cells = cells(TABLE, FRONT_ENDS).unwrap();
    let wrong = wider_than_its_binding(&cells);
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    // The plant: the app claims a timing measurement, which the binding refuses (it returns samples, not timings).
    cells.insert(("android".to_string(), "render.measure_timings".to_string()), Carried);
    let planted = wider_than_its_binding(&cells);
    assert_eq!(planted.len(), 1, "{planted:?}");
    assert!(
        planted[0].starts_with("render.measure_timings: android is Carried, kotlin is Refused("),
        "{planted:?}"
    );
}

/// #282 AC6: the app's carried options are exercised through its seam, and an app whose binding call drops the
/// document fails: a planted seam that renders without it sees the instruction dropped.
#[test]
fn an_app_that_renders_without_its_document_fails() {
    let seam = read(ANDROID_SEAM);
    let kotlin = kotlin_probes();
    let seen = android_probes(&seam, &kotlin);
    assert!(!seen.is_empty());
    let cells = cells(TABLE, FRONT_ENDS).unwrap();
    for (fe, key, s) in &seen {
        verdict(fe, key, cells[&(fe.to_string(), key.clone())], *s).unwrap();
    }
    let planted = seam.replace("tts.render(text, seed, options = whole)", "tts.render(text, seed)");
    assert_ne!(
        planted, seam,
        "the seam no longer has the render hand-over this test plants out"
    );
    let dropped = android_probes(&planted, &kotlin);
    let instruction = dropped.iter().find(|(_, k, _)| k == "render.instruction").unwrap();
    let e = verdict("android", "render.instruction", Carried, instruction.2).unwrap_err();
    assert!(
        e.contains("render.instruction is Carried in the table, and the probe saw it Dropped"),
        "{e}"
    );
}

// ── the Flutter app ────────────────────────────────────────────────────────────────────────────────────────────────

/// The options the Flutter app carries on its own screens. The app is not a row of [`FRONT_ENDS`] (it has no cell for
/// every option yet), so each option it does carry is listed here with the source line that sets it in the document
/// the app hands to the C ABI unread (`composeLoadDocument`). Its Dart tests drive the screens; this holds the lines.
const FLUTTER_CELLS: &[(&str, Cell, &str, &str)] = &[
    // #766: the decoder runtime, offered from the loaded engine's capabilities.codec_runtimes.
    (
        "load.codec_runtime",
        Carried,
        "apps/flutter/lib/settings_page.dart",
        "load['codec_runtime'] = _codecRuntime;",
    ),
    (
        "load.codec_litert",
        Carried,
        "apps/flutter/lib/settings_page.dart",
        "load['codec_litert'] = _codecLitert.text.trim();",
    ),
    // #1307: the read's seed, from which every chunk's seed is derived.
    (
        "render.seed_salt",
        Carried,
        "apps/flutter/lib/read_options.dart",
        "render['seed_salt'] = readSeedSalt(readSeed);",
    ),
    // #828: the scheduler, offered from the loaded engine's options schema; unset is the engine's auto.
    (
        "render.scheduler",
        Carried,
        "apps/flutter/lib/read_options.dart",
        "render['scheduler'] = scheduler;",
    ),
];

/// The app offers the runtimes the engine states, never a list of its own: the line that reads them.
const FLUTTER_CODEC_RUNTIMES: &str = "final listed = caps['codec_runtimes'];";

/// The app offers the schedulers the engine's options schema lists, never a list of its own: the line that reads them.
const FLUTTER_SCHEDULERS: &str = "final scheduler = fields is Map ? fields['scheduler'] : null;";

/// #766 AC5: every option the Flutter app is said to carry is an option of the table, and the app's source still sets
/// it; the decoder runtimes it offers are read from the engine's capabilities.
#[test]
fn the_flutter_app_carries_what_its_cells_say() {
    let keys: BTreeSet<String> = TABLE.iter().map(Descriptor::key).collect();
    for (key, cell, file, line) in FLUTTER_CELLS {
        assert!(keys.contains(*key), "flutter: {key} is not an option of the table");
        assert_eq!(*cell, Carried, "flutter: {key} is listed only when carried");
        assert!(
            read(file).contains(line),
            "flutter: {key} is Carried but {file} no longer has {line:?}"
        );
    }
    assert!(
        read("apps/flutter/lib/main.dart").contains(FLUTTER_CODEC_RUNTIMES),
        "the Flutter app no longer reads capabilities.codec_runtimes for its decoder runtime choice"
    );
    assert!(
        read("apps/flutter/lib/read_options.dart").contains(FLUTTER_SCHEDULERS),
        "the Flutter app no longer reads the schema's render.scheduler for its scheduler choice"
    );
    assert!(
        read("apps/flutter/lib/main.dart").contains("schedulers: schedulersOf(_schema),"),
        "the Flutter app no longer hands the schema's schedulers to its settings"
    );
    report(&format!("flutter: {} options carried", FLUTTER_CELLS.len()));
}

fn report(line: &str) {
    let _ = writeln!(std::io::stderr(), "conformance: {line}");
}

/// AC1: every option has a cell on every front end, the baseline is exactly the table's gaps, and every probe sees
/// what its cell says. Prints the gap count and the declared-not-exercised count.
#[test]
fn every_front_end_carries_refuses_or_lists_every_option() {
    let cells = cells(TABLE, FRONT_ENDS).unwrap_or_else(|e| panic!("the conformance table:\n{}", e.join("\n")));
    let baseline = read(GAPS);
    let gap_errors = check_gaps(&cells, &baseline);
    let mut errors = gap_errors.clone();
    let mut exercised = BTreeSet::new();
    for (fe, key, seen) in probes() {
        let cell = cells[&(fe.to_string(), key.clone())];
        if let Err(e) = verdict(fe, &key, cell, seen) {
            errors.push(e);
        }
        exercised.insert((fe.to_string(), key));
    }
    let gaps = cells.values().filter(|c| matches!(c, Gap(_))).count();
    report(&format!(
        "{} front ends x {} options = {} cells: {} carried, {} refused, {} gaps",
        FRONT_ENDS.len(),
        TABLE.len(),
        cells.len(),
        cells.values().filter(|c| **c == Carried).count(),
        cells.values().filter(|c| matches!(c, Refused(_))).count(),
        gaps
    ));
    report(&format!(
        "exercised: {}; declared, not exercised: {}",
        exercised.len(),
        cells.len() - exercised.len()
    ));
    for fe in FRONT_ENDS {
        let of = |f: &dyn Fn(&Cell) -> bool| cells.iter().filter(|((x, _), c)| x == fe.id && f(c)).count();
        let ex = exercised.iter().filter(|(x, _)| x == fe.id).count();
        report(&format!(
            "  {:<13} gaps {:>2}  exercised {:>2}  declared {:>2}",
            fe.id,
            of(&|c| matches!(c, Gap(_))),
            ex,
            TABLE.len() - ex
        ));
    }
    if !gap_errors.is_empty() {
        let mut want: Vec<String> = cells
            .iter()
            .filter_map(|((fe, key), c)| match c {
                Gap(i) => Some(gap_line(fe, key, *i)),
                _ => None,
            })
            .collect();
        want.sort();
        errors.push(format!("the table's gaps, one per line:\n{}", want.join("\n")));
    }
    assert!(errors.is_empty(), "{}", errors.join("\n"));
}

/// The book's refusal reasons in the table are the ones `ggtts-book` gives.
#[test]
fn book_refusals_are_the_books_own() {
    let cells = cells(TABLE, FRONT_ENDS).unwrap();
    for ((fe, key), cell) in &cells {
        if let (true, Refused(why)) = (fe == "book", cell) {
            assert_eq!(*why, ggtts_book::options::refusal(key), "book {key}");
        }
    }
}

// ── the scheduler variant (#609) ───────────────────────────────────────────────────────────────────────────────────

/// A C ABI render of `text` with the render document `doc` on a fresh fake engine: its samples, or the code, the
/// message and the refused key.
fn c_abi_render(doc: &str) -> Keyed<Vec<f32>> {
    use ggtts_ffi::{ggtts_last_error_key, ggtts_load_opts, ggtts_pcm_free, ggtts_render_opts, GGTTS_OK};
    let load = CString::new(r#"{"load": {"engine": "fake"}}"#).unwrap();
    let mut h = 0u64;
    assert_eq!(
        unsafe { ggtts_load_opts(load.as_ptr(), &mut h) },
        GGTTS_OK,
        "{}",
        last_error()
    );
    let _freed = Freed(h);
    let (text, doc) = (CString::new("你好。").unwrap(), CString::new(doc).unwrap());
    let (mut p, mut n, mut r) = (std::ptr::null_mut(), 0usize, 0u32);
    let code = unsafe {
        ggtts_render_opts(
            h,
            text.as_ptr(),
            doc.as_ptr(),
            None,
            std::ptr::null_mut(),
            &mut p,
            &mut n,
            &mut r,
        )
    };
    if code != GGTTS_OK {
        let key = unsafe { ggtts_last_error_key().as_ref() }
            .map(|k| unsafe { CStr::from_ptr(k) }.to_string_lossy().into_owned());
        return Err(((code, last_error()), key));
    }
    let samples = unsafe { std::slice::from_raw_parts(p, n) }.to_vec();
    unsafe { ggtts_pcm_free(p, n) };
    Ok(samples)
}

/// A binding render of [`scheduler_document`], through a front end that may drop `render.scheduler` from the
/// document before rendering: the probe the planted front end below is run through.
fn binding_scheduler_seen(fe: &str, drops_it: bool) -> Seen {
    let doc = if drops_it {
        "{}".to_string()
    } else {
        scheduler_document()
    };
    match fe {
        "c-abi" => scheduler_seen(fe, c_abi_render(&doc)),
        "python" => {
            use ggtts_py::core::{guard_keyed, load, LoadRequest};
            let req = LoadRequest {
                options: Some(r#"{"load": {"engine": "fake"}}"#.into()),
                ..Default::default()
            };
            scheduler_seen(
                fe,
                guard_keyed(|| load(&req, &mut |_| {})?.0.render_with("你好。", None, Some(&doc))),
            )
        }
        "kotlin" => {
            use ggtts_ffi::kotlin::{load, render_opts, LoadArgs};
            use ggtts_py::core::guard_keyed;
            let h = Freed(load(r#"{"load": {"engine": "fake"}}"#, &LoadArgs::default()).unwrap());
            scheduler_seen(fe, guard_keyed(|| render_opts(h.0, "你好。", Some(&doc), None)))
        }
        _ => unreachable!("{fe}"),
    }
}

/// #609 AC3: an unknown scheduler, and one the engine cannot run (the planted qwen3-tts-only variant on the fake
/// engine), are refused under `render.scheduler` on every front end before anything is drawn: no FLAC, no samples and
/// no `chunk_begin` in the trace. `ggtts-book`'s render is its own test
/// (`a_scheduler_the_engine_cannot_run_writes_no_chunk`, no chunk written); its parser is checked here. The Android
/// app hands its document to the Kotlin binding unread, so it refuses as Kotlin does
/// ([`the_app_carries_no_more_than_its_binding`]).
#[test]
fn an_unknown_or_unrunnable_scheduler_is_refused_before_any_draw_on_every_front_end() {
    let unknown = "no-such-scheduler";
    for mode in ["story", "text"] {
        for value in [unknown, PLANTED_SCHEDULER] {
            let r = render(
                &format!("scheduler-{mode}-{value}"),
                mode,
                &["--scheduler", value, "--trace", "t.jsonl"],
            );
            assert!(!r.ok, "render-{mode} {value}: rendered");
            // ggtts-render names a value it cannot read by the flag it came from, and the engine's refusal by its key.
            assert!(
                r.stderr.contains("--scheduler: ") || r.stderr.contains("render.scheduler: "),
                "render-{mode} {value}: {}",
                r.stderr
            );
            assert!(!r.dir.join("o.flac").exists(), "render-{mode} {value}: wrote a FLAC");
            assert!(
                trace_seeds(&r.dir.join("t.jsonl")).is_empty(),
                "render-{mode} {value}: drew a chunk"
            );
            let _ = std::fs::remove_dir_all(&r.dir);
        }
    }
    let args = ["b.epub", "--scheduler", unknown].map(String::from);
    let e = ggtts_book::options::parse("render", &args, &|_| None).unwrap_err();
    assert!(e.contains("render.scheduler"), "book: {e}");

    let dir = unique_dir("scheduler-refusals");
    std::fs::create_dir_all(&dir).unwrap();
    for value in [unknown, PLANTED_SCHEDULER] {
        // The C ABI and Python with a trace, so a draw would show; Kotlin takes no trace (it is refused on Android).
        let traced = |fe: &str| {
            let trace = dir.join(format!("{fe}-{value}.jsonl"));
            let doc = format!(
                r#"{{"render": {{"scheduler": "{value}"}}, "observe": {{"trace": {}}}}}"#,
                serde_json::to_string(&trace.to_string_lossy()).unwrap()
            );
            (trace, doc)
        };
        let refused = |fe: &str, r: Keyed<usize>| match r {
            Err(((_, msg), Some(k))) if k == "render.scheduler" && msg.starts_with("render.scheduler: ") => {}
            other => panic!("{fe} {value}: {other:?}"),
        };
        let (trace, doc) = traced("c-abi");
        refused("c-abi", c_abi_render(&doc).map(|s| s.len()));
        assert!(trace_seeds(&trace).is_empty(), "c-abi {value}: drew a chunk");
        let (trace, doc) = traced("python");
        {
            use ggtts_py::core::{guard_keyed, load, LoadRequest};
            let req = LoadRequest {
                options: Some(r#"{"load": {"engine": "fake"}}"#.into()),
                ..Default::default()
            };
            let r = guard_keyed(|| load(&req, &mut |_| {})?.0.render_with("你好。", None, Some(&doc)));
            refused("python", r.map(|(s, _)| s.len()));
        }
        assert!(trace_seeds(&trace).is_empty(), "python {value}: drew a chunk");
        {
            use ggtts_ffi::kotlin::{load, render_opts, LoadArgs};
            use ggtts_py::core::guard_keyed;
            let h = Freed(load(r#"{"load": {"engine": "fake"}}"#, &LoadArgs::default()).unwrap());
            let doc = format!(r#"{{"render": {{"scheduler": "{value}"}}}}"#);
            refused(
                "kotlin",
                guard_keyed(|| render_opts(h.0, "你好。", Some(&doc), None)).map(|(s, _)| s.len()),
            );
        }
    }
    let _ = std::fs::remove_dir_all(dir);
}

/// #609 AC2: a planted front end that drops `render.scheduler` from its document before rendering turns its carried
/// cell red: the render goes ahead on an engine that cannot run the scheduler. Unplanted, each binding carries it.
#[test]
fn a_front_end_that_drops_the_scheduler_fails() {
    let cells = cells(TABLE, FRONT_ENDS).unwrap();
    for fe in ["c-abi", "python", "kotlin"] {
        let cell = cells[&(fe.to_string(), "render.scheduler".to_string())];
        assert_eq!(cell, Carried, "{fe}");
        verdict(fe, "render.scheduler", cell, binding_scheduler_seen(fe, false)).unwrap();
        let e = verdict(fe, "render.scheduler", cell, binding_scheduler_seen(fe, true)).unwrap_err();
        assert!(
            e.contains("render.scheduler is Carried in the table, and the probe saw it Dropped"),
            "{fe}: {e}"
        );
    }
}

/// A binding load of a document that gives a flow option on the fake engine, which has no flow, through a front end
/// that may drop the option from the document first.
fn binding_flow_seen(fe: &str, key: &str, drops_it: bool) -> Seen {
    let name = key.strip_prefix("load.").unwrap();
    let doc = if drops_it {
        r#"{"load": {"engine": "fake"}}"#.to_string()
    } else {
        format!(r#"{{"load": {{"engine": "fake", "{name}": 1}}}}"#)
    };
    let want = ggtts_core::capabilities::Capabilities::of("fake")
        .unwrap()
        .refusal(key, None)
        .to_string();
    match fe {
        "c-abi" => {
            use ggtts_ffi::{ggtts_free, ggtts_load_opts, GGTTS_ERR_ARG, GGTTS_OK};
            let c = CString::new(doc).unwrap();
            let mut h = 0u64;
            match unsafe { ggtts_load_opts(c.as_ptr(), &mut h) } {
                GGTTS_ERR_ARG if last_error() == want => Seen::Carried,
                GGTTS_ERR_ARG => Seen::Refused,
                GGTTS_OK => {
                    ggtts_free(h);
                    Seen::Dropped
                }
                code => panic!("c-abi: {key} gave {code}: {}", last_error()),
            }
        }
        "python" => {
            use ggtts_py::core::{guard_keyed, load, LoadRequest};
            let req = LoadRequest {
                options: Some(doc),
                ..Default::default()
            };
            match guard_keyed(|| load(&req, &mut |_| {}).map(|_| ())) {
                Err(((_, msg), Some(k))) if k == key && msg == want => Seen::Carried,
                Err(_) => Seen::Refused,
                Ok(()) => Seen::Dropped,
            }
        }
        "kotlin" => {
            use ggtts_ffi::kotlin::{load, LoadArgs};
            use ggtts_py::core::guard_keyed;
            match guard_keyed(|| load(&doc, &LoadArgs::default())) {
                Err(((_, msg), Some(k))) if k == key && msg == want => Seen::Carried,
                Err(_) => Seen::Refused,
                Ok(h) => {
                    ggtts_ffi::ggtts_free(h);
                    Seen::Dropped
                }
            }
        }
        _ => unreachable!("{fe}"),
    }
}

/// A planted front end that drops a flow option from its document before loading turns its carried cell red: the
/// load goes ahead on an engine that has no flow. Unplanted, each binding carries both.
#[test]
fn a_front_end_that_drops_a_flow_option_fails() {
    let cells = cells(TABLE, FRONT_ENDS).unwrap();
    for fe in ["c-abi", "python", "kotlin"] {
        for key in ["load.flow_steps", "load.flow_guidance"] {
            let cell = cells[&(fe.to_string(), key.to_string())];
            assert_eq!(cell, Carried, "{fe} {key}");
            verdict(fe, key, cell, binding_flow_seen(fe, key, false)).unwrap();
            let e = verdict(fe, key, cell, binding_flow_seen(fe, key, true)).unwrap_err();
            assert!(
                e.contains(&format!("{key} is Carried in the table, and the probe saw it Dropped")),
                "{fe}: {e}"
            );
        }
    }
}

/// #609 AC3, #595 AC1, #800, #814: the published table and the schema list the published schedulers, `auto` (the
/// default), `sequential` and `overlapped`, all exact, and `batched`, distribution, though this test build has the planted ones (it selects one above): a plant is data a
/// `plant` build accepts, never a published value.
#[test]
fn the_published_table_and_schema_list_only_the_published_schedulers() {
    let d = ggtts_core::options::descriptor("render.scheduler").unwrap();
    assert_eq!(d.kind, Kind::Choice(&["auto", "sequential", "overlapped", "batched"]));
    assert_eq!(d.default, "\"auto\"");
    let names: Vec<&str> = d.variants.unwrap().iter().map(|v| v.name).collect();
    assert_eq!(names, ["auto", "sequential", "overlapped", "batched"]);
    let committed: serde_json::Value = serde_json::from_str(&read("schemas/ggtts-options-1.schema.json")).unwrap();
    let row = &committed["properties"]["render"]["properties"]["scheduler"];
    assert_eq!(
        row["enum"],
        serde_json::json!(["auto", "sequential", "overlapped", "batched"])
    );
    assert_eq!(row["default"], serde_json::json!("auto"));
    assert_eq!(
        row["x-ggtts-identity"],
        serde_json::json!({"auto": "exact", "sequential": "exact", "overlapped": "exact", "batched": "distribution"})
    );
    assert_eq!(
        ggtts_core::options::schema()["properties"]["render"]["properties"]["scheduler"],
        *row
    );
    let schema = read("schemas/ggtts-options-1.schema.json");
    for plant in ggtts_core::variants::planted::SCHEDULERS {
        assert!(!schema.contains(plant.name), "{}", plant.name);
        // And this build does have it: the absence above is not for want of compiling it.
        assert!(ggtts_core::variants::scheduler(plant.name).is_some());
    }
}

/// #595 AC1, #800 AC3: `overlapped` runs only on an engine whose halves run apart. Kitten-TTS 2 and the fake engine do
/// not split, so each refuses it named, under `render.scheduler`, in the capabilities' words, before anything is
/// drawn, and runs the default `auto` (sequentially there); qwen3-tts runs both.
#[test]
fn an_engine_that_does_not_split_refuses_overlapped() {
    for family in ["kitten-tts-2", "fake"] {
        let caps = ggtts_core::capabilities::Capabilities::of(family).unwrap();
        let e = caps.check_scheduler("overlapped").unwrap_err();
        assert_eq!(e.key, "render.scheduler", "{family}");
        assert_eq!(
            e.to_string(),
            format!(
                "render.scheduler: the {family} engine cannot run the overlapped scheduler; it runs auto or sequential"
            )
        );
        assert!(caps.check_scheduler("auto").is_ok(), "{family}");
    }
    let qwen = ggtts_core::capabilities::Capabilities::of("qwen3-tts").unwrap();
    assert!(qwen.check_scheduler("overlapped").is_ok());
    assert!(qwen.check_scheduler("auto").is_ok());
}

/// #759: the codec runtimes are one list. The table's choice, the committed schema's enum, the Qwen3-TTS capabilities,
/// the options reference and the CLI's usage line all name the same values, `litert-gpu-fp16` among them, and the
/// default stays unset: the fastest runtime that loads (#800).
#[test]
fn every_codec_runtime_is_in_the_table_schema_docs_and_capabilities() {
    use ggtts_core::options::CODEC_RUNTIMES;
    assert!(CODEC_RUNTIMES.contains(&"litert-gpu-fp16"));
    let d = ggtts_core::options::descriptor("load.codec_runtime").unwrap();
    assert_eq!(d.kind, Kind::Choice(CODEC_RUNTIMES));
    assert_eq!(
        d.default, "null",
        "load.codec_runtime is unset by default: the fastest that loads (#800)"
    );
    let committed: serde_json::Value = serde_json::from_str(&read("schemas/ggtts-options-1.schema.json")).unwrap();
    assert_eq!(
        committed["properties"]["load"]["properties"]["codec_runtime"]["enum"],
        serde_json::json!(CODEC_RUNTIMES)
    );
    let caps = ggtts_core::capabilities::Capabilities::of("qwen3-tts").unwrap();
    assert_eq!(caps.codec_runtimes, CODEC_RUNTIMES);
    let docs = read("docs/options.md");
    let row = docs
        .lines()
        .find(|l| l.starts_with("| `load.codec_runtime` |"))
        .expect("docs/options.md has a load.codec_runtime row");
    for runtime in CODEC_RUNTIMES {
        assert!(
            row.contains(&format!("`{runtime}`")),
            "docs/options.md does not name {runtime}"
        );
    }
    let usage = format!("[--codec-runtime {} ", CODEC_RUNTIMES.join("|"));
    assert!(
        read("crates/ggtts-cli/src/bin/ggtts-render.rs").contains(&usage),
        "ggtts-render's usage does not list {usage:?}"
    );
}

/// #1391: the language values are one list. The committed schema, the CLI's usage line and the options reference name
/// every one.
#[test]
fn every_language_is_in_the_schema_docs_and_usage() {
    use ggtts_core::options::LANGUAGES;
    let committed: serde_json::Value = serde_json::from_str(&read("schemas/ggtts-options-1.schema.json")).unwrap();
    assert_eq!(
        committed["properties"]["load"]["properties"]["language"]["enum"],
        serde_json::json!(LANGUAGES)
    );
    assert_eq!(
        committed["properties"]["render"]["properties"]["read_language"]["enum"],
        serde_json::json!(LANGUAGES)
    );
    for flag in ["--language", "--read-language"] {
        let usage = format!("[{flag} {}]", LANGUAGES.join("|"));
        assert!(
            read("crates/ggtts-cli/src/bin/ggtts-render.rs").contains(&usage),
            "ggtts-render's usage does not list {usage:?}"
        );
    }
    let docs = read("docs/options.md");
    let row = docs
        .lines()
        .find(|l| l.starts_with("| `load.language` |"))
        .expect("docs/options.md has a load.language row");
    for l in LANGUAGES {
        assert!(row.contains(&format!("`{l}`")), "docs/options.md does not name {l}");
    }
}

/// #1391 AC4: `docs/options.md` says what each language value means on each released model, and what it says is what the
/// catalogue answers. Its table has one row per value and one column per Qwen3-TTS release, and a last one for a file
/// ggtts does not know, so a release added, or one whose languages change, fails here until the table is written.
#[test]
fn the_docs_say_what_each_language_means_on_each_release() {
    use ggtts_core::languages::{listing, Declared, Identity, Languages};
    let docs = read("docs/options.md");
    let section = docs.split("### What each language value means").nth(1);
    let table: Vec<Vec<&str>> = section
        .expect("docs/options.md has the section")
        .lines()
        .skip_while(|l| !l.starts_with('|'))
        .take_while(|l| l.starts_with('|'))
        .map(|l| l.trim_matches('|').split('|').map(str::trim).collect())
        .collect();
    let releases = ggtts_models::RELEASES.iter().filter(|r| r.languages.is_some());
    let mut columns: Vec<_> = releases.map(|r| (format!("`{}`", r.name), r.listing())).collect();
    // The last column is a file that declares the ten names every one of them has, and no `cmn`.
    let ten_names = ggtts_models::QWEN3_TTS_V005.languages.unwrap();
    let table_of_a_release = Declared::of_release(&ten_names);
    let unknown = listing(&Languages {
        declared: table_of_a_release,
        identity: Identity::Unknown,
    });
    columns.push(("a file ggtts does not know".into(), unknown));
    let heads: Vec<&str> = columns.iter().map(|(name, _)| name.as_str()).collect();
    assert_eq!(table[0][0], "Value");
    assert_eq!(table[0][1..], heads[..], "one column per release");

    let mut rows: Vec<String> = vec!["unset".into()];
    rows.extend(ggtts_core::options::LANGUAGES.iter().map(|l| format!("`{l}`")));
    rows.sort_unstable();
    let mut written: Vec<&str> = table[2..].iter().map(|r| r[0]).collect();
    written.sort_unstable();
    assert_eq!(written, rows, "one row per value, and one for none");
    for row in &table[2..] {
        let value = row[0].trim_matches('`');
        for ((column, listing), cell) in columns.iter().zip(&row[1..]) {
            let spoken = listing.languages.iter().find(|l| match value {
                "unset" => l.default,
                _ => l.asked_as.contains(&value),
            });
            let means = match (value, spoken.map(|l| l.code)) {
                ("auto", None) => "no language named",
                (_, None) => {
                    assert!(listing.missing.iter().any(|m| m.code == value), "{value} on {column}");
                    "refused"
                }
                (_, Some("zh")) => "its Chinese",
                (_, Some("yue")) => "Cantonese",
                (_, Some("cmn")) => "Mandarin",
                (_, Some("en")) => "English",
                (_, Some("ru")) => "Russian",
                (_, Some("ja")) => "Japanese",
                (_, Some("ko")) => "Korean",
                (_, Some("de")) => "German",
                (_, Some("fr")) => "French",
                (_, Some("es")) => "Spanish",
                (_, Some("it")) => "Italian",
                (_, Some("pt")) => "Portuguese",
                (_, Some(other)) => panic!("{other} has no name here"),
            };
            assert_eq!(*cell, means, "docs/options.md: {value} on {column}");
        }
    }
}

/// #1428: two places outside the catalogue repeat the 1.7B releases' files: the Android demo, which checks a file it
/// imports by its name, and the download page. Both hold the catalogue's pins, so a release added or repinned fails here
/// until they do.
#[test]
fn the_android_demo_and_the_download_page_hold_the_catalogues_pins() {
    let demo = read("android/demo/src/main/kotlin/ggtts/demo/ModelImport.kt");
    let demo = demo.split_whitespace().collect::<Vec<_>>().join(" ");
    let page = read("docs/model-downloads.md");
    let commas = |n: u64| {
        let digits = n.to_string();
        let groups: Vec<&str> = digits
            .as_bytes()
            .rchunks(3)
            .rev()
            .map(|g| std::str::from_utf8(g).unwrap())
            .collect();
        groups.join(",")
    };
    let of_the_1_7b = ggtts_models::RELEASES
        .iter()
        .filter(|r| r.name.starts_with("hk-cantonese-1.7b"));
    for release in of_the_1_7b {
        for p in release.files {
            let known = format!("\"{}\" to \"{}\"", p.file_name, p.sha256);
            assert!(demo.contains(&known), "the demo does not know {known}");
        }
        let talker = &release.files[0];
        let named = page.lines().find(|l| l.starts_with(&format!("| `{}` |", release.name)));
        let named = named.unwrap_or_else(|| panic!("docs/model-downloads.md does not list {}", release.name));
        let (row, hash) = if ggtts_models::is_default(release) {
            // The default's files have a table of their own, with the whole hash.
            let row = page
                .lines()
                .find(|l| l.starts_with("| talker |"))
                .expect("the default's talker");
            (row, talker.sha256.to_string())
        } else {
            (named, format!("{}…{}", &talker.sha256[..8], &talker.sha256[56..]))
        };
        for want in [talker.file_name, &format!("{} bytes", commas(talker.size)), &hash] {
            assert!(row.contains(want), "{}: {want} is not in {row}", release.name);
        }
    }
}

// ── plants: each check shown red ───────────────────────────────────────────────────────────────────────────────────

/// AC2: an option the front ends do not list fails, naming it.
#[test]
fn a_new_option_with_no_cell_fails_naming_it() {
    let mut planted: Vec<Descriptor> = TABLE.to_vec();
    planted.push(Descriptor {
        name: "planted_option",
        ..TABLE[0]
    });
    let errors = cells(&planted, FRONT_ENDS).unwrap_err();
    assert_eq!(errors.len(), FRONT_ENDS.len(), "{errors:?}");
    assert!(
        errors.iter().all(|e| e.contains("load.planted_option has no cell")),
        "{errors:?}"
    );
}

/// AC2: an option entered as a gap fails: its line is not in the baseline (and `--base` refuses adding it there).
#[test]
fn a_new_option_entered_as_a_gap_fails_naming_it() {
    let mut cells = cells(TABLE, FRONT_ENDS).unwrap();
    cells.insert(("render-story".into(), "load.planted_option".into()), Gap(283));
    let errors = check_gaps(&cells, &read(GAPS));
    assert_eq!(errors.len(), 1, "{errors:?}");
    assert!(errors[0].contains("load.planted_option is a gap not in"), "{errors:?}");
}

/// AC4: a gap closed in the table while its baseline line stays fails, naming the line.
#[test]
fn a_closed_gap_still_listed_fails() {
    let mut cells = cells(TABLE, FRONT_ENDS).unwrap();
    let key = ("render-story".to_string(), "render.seed".to_string());
    assert_eq!(cells[&key], Gap(215));
    cells.insert(key, Carried);
    let errors = check_gaps(&cells, &read(GAPS));
    assert_eq!(errors.len(), 1, "{errors:?}");
    assert!(errors[0].contains("render-story\\trender.seed\\t#215"), "{errors:?}");
}

/// #284 AC3: a document path that ignores `raw` (it levels anyway) fails: the probe sees `output.stream_raw` dropped,
/// and the carried cell turns red. So does one that ignores the hold.
#[test]
fn a_document_stream_that_ignores_raw_fails() {
    let old = c_abi_stream(None);
    let [default, _, held] = STREAM_DOCS.map(|d| c_abi_stream(Some(d)));
    // Planted: the raw document levelled like the default.
    let [(key, seen), _] = stream_seen(&old, &default, &default, &held);
    let e = verdict("c-abi", key, Carried, seen).unwrap_err();
    assert!(
        e.contains("output.stream_raw is Carried in the table, and the probe saw it Dropped"),
        "{e}"
    );
    // Planted: the hold ignored, so the held stream is the default one.
    let [_, (key, seen)] = stream_seen(&old, &default, &old, &default);
    assert!(verdict("c-abi", key, Carried, seen).is_err());
    // Unplanted, both are carried.
    let [raw, hold] = stream_seen(&old, &default, &c_abi_stream(Some(STREAM_DOCS[1])), &held);
    assert_eq!((raw.1, hold.1), (Seen::Carried, Seen::Carried));
}

/// #284 AC2: a binding's document stream with no mode given is `ggtts-render --stream`'s levelled stream for the same
/// story and seed, sample for sample at the stream's 16 bits; `"raw"` is the old call, and so is a stream call with no
/// document.
#[test]
fn a_document_stream_is_ggtts_renders_levelled_stream() {
    let dir = scratch("stream-levelled");
    // The story ggtts-render renders is the binding's: its title is the binding's story id, and the salt is the
    // binding's seed 7 against ggtts-render's (unset) story salt, so both are given as the empty salt.
    std::fs::write(
        dir.join("b.txt"),
        format!("{}\n{STREAM_TEXT}\n", ggtts_load::binding::STORY),
    )
    .unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_ggtts-render"))
        .args(["--engine", "fake", "--log-level", "error", "--story", "b.txt"])
        .args(["--stream", "s.pcm", "--stream-format", "s16le"])
        .current_dir(&dir)
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let bytes = std::fs::read(dir.join("s.pcm")).unwrap();
    let body = &bytes[bytes.iter().position(|&b| b == b'\n').unwrap() + 1..];
    let cli: Vec<i16> = body.chunks_exact(2).map(|b| i16::from_le_bytes([b[0], b[1]])).collect();
    let doc = r#"{"render": {"seed_salt": ""}}"#;
    let raw = r#"{"render": {"seed_salt": ""}, "output": {"stream": "raw"}}"#;
    let bindings: [(&str, StreamFn); 3] = [
        ("c-abi", c_abi_stream),
        ("python", python_stream),
        ("kotlin", kotlin_stream),
    ];
    for (id, stream) in bindings {
        let levelled: Vec<i16> = stream(Some(doc)).iter().map(|&x| ggtts_core::flac::to_i16(x)).collect();
        assert!(!cli.is_empty(), "ggtts-render streamed nothing");
        assert_eq!(
            levelled, cli,
            "{id}: the document's default stream is not ggtts-render's levelled stream"
        );
        assert_eq!(
            stream(Some(raw)).len(),
            cli.len(),
            "{id}: the raw stream has another length"
        );
        assert_ne!(stream(Some(raw)), stream(Some(doc)), "{id}: the raw stream is levelled");
    }
    // Without a document the stream calls are the old ones: the pieces before the level step.
    assert_eq!(python_stream(None), c_abi_stream(None));
    let _ = std::fs::remove_dir_all(dir);
}

/// AC3: a front end that drops an option its cell says it carries fails, and a gap a probe sees carried is closed.
#[test]
fn a_dropped_carried_option_fails() {
    let e = verdict("render-story", "render.instruction", Carried, Seen::Dropped).unwrap_err();
    assert!(
        e.contains("render.instruction is Carried") && e.contains("Dropped"),
        "{e}"
    );
    let e = verdict("render-text", "observe.trace", Gap(294), Seen::Carried).unwrap_err();
    assert!(e.contains("gap #294 is closed"), "{e}");
    assert!(verdict("book", "observe.report", Gap(295), Seen::Refused).is_ok());
}

// ── binding surface snapshots ──────────────────────────────────────────────────────────────────────────────────────

/// The difference between a snapshot and the surfaces, or nothing: every line added or removed, and each name a line
/// adds that no row of the options table spells.
fn snapshot_diff(snapshot: &str, now: &[Entry]) -> Vec<String> {
    let old: Vec<&str> = entries(snapshot);
    let new: Vec<String> = now.iter().map(Entry::line).collect();
    let mut out = Vec::new();
    for e in now {
        let line = e.line();
        if old.contains(&line.as_str()) {
            continue;
        }
        out.push(format!("+ {line}"));
        let before = old
            .iter()
            .find(|l| l.split(':').next() == line.split(':').next())
            .map(|l| l.split(": ").nth(1).unwrap_or("").split(", ").collect::<Vec<_>>())
            .unwrap_or_default();
        for name in e.names.iter().filter(|n| !before.contains(&n.as_str())) {
            if !known(TABLE, e.surface, name) && !surfaces::operation_parameter(e.surface, &e.item, name) {
                out.push(format!(
                    "  {name}: no row of the options table spells it, so no front end's cell covers it"
                ));
            }
        }
    }
    for line in &old {
        if !new.iter().any(|n| n == line) {
            out.push(format!("- {line}"));
        }
    }
    out
}

#[test]
fn the_binding_surfaces_match_their_snapshot() {
    let now = surfaces::binding_entries();
    assert!(now.len() >= 15, "the readers found the surfaces: {now:?}");
    let diff = snapshot_diff(&read(SNAPSHOT), &now);
    let lines: Vec<String> = now.iter().map(Entry::line).collect();
    assert!(
        diff.is_empty(),
        "a binding surface changed: give each new name a row in the options table and a cell per front end, then \
         update {SNAPSHOT}\n{}\nthe surfaces now:\n{}",
        diff.join("\n"),
        lines.join("\n")
    );
}

/// AC5: a Python keyword `foo=None` added to `load` fails the snapshot, naming it as no table row's.
#[test]
fn a_new_python_keyword_fails_the_snapshot() {
    let src = read("crates/ggtts-py/src/python.rs");
    let planted = src.replacen(
        "#[pyo3(signature = (engine=None,",
        "#[pyo3(signature = (engine=None, foo=None,",
        1,
    );
    assert_ne!(planted, src, "the plant applies");
    let mut now = surfaces::pyo3_entries(&planted);
    now.extend(surfaces::header_entries(&read("crates/ggtts-ffi/include/ggtts.h")));
    now.extend(surfaces::kotlin_entries(&read(
        "android/ggtts/src/main/kotlin/ggtts/Ggtts.kt",
    )));
    now.extend(surfaces::dart_entries(&read("apps/flutter/lib/ggtts.dart")));
    let diff = snapshot_diff(&read(SNAPSHOT), &now);
    assert!(
        diff.iter().any(|l| l.starts_with("+ python load: engine, foo,")),
        "{diff:?}"
    );
    assert!(
        diff.iter().any(|l| l.contains("foo: no row of the options table")),
        "{diff:?}"
    );
    assert!(known(TABLE, Surface::Python, "model"));
}

/// A new Dart render parameter must still be detected after recording cancellation.
#[test]
fn a_new_dart_render_parameter_fails_the_snapshot() {
    let src = read("apps/flutter/lib/ggtts.dart");
    let planted = src.replacen(
        "    int? cancellationToken,",
        "    int? cancellationToken, int? mysteryControl,",
        1,
    );
    assert_ne!(planted, src, "the plant applies");
    let mut now = surfaces::binding_entries();
    now.retain(|entry| entry.surface != Surface::Dart);
    now.extend(surfaces::dart_entries(&planted));
    let diff = snapshot_diff(&read(SNAPSHOT), &now);
    assert!(
        diff.iter()
            .any(|line| line.contains("mysteryControl: no row of the options table")),
        "{diff:?}"
    );
}

/// A newly exposed Dart binding call must make the snapshot fail.
#[test]
fn a_new_dart_call_fails_the_snapshot() {
    let src = read("apps/flutter/lib/ggtts.dart");
    let planted = src.replacen(
        "class Ggtts {",
        "class Ggtts {\n  int added(int handle, String text) => 0;",
        1,
    );
    assert_ne!(planted, src, "the plant applies");
    let mut now = surfaces::binding_entries();
    now.retain(|entry| entry.surface != Surface::Dart);
    now.extend(surfaces::dart_entries(&planted));
    let diff = snapshot_diff(&read(SNAPSHOT), &now);
    assert!(diff.iter().any(|line| line == "+ dart added: handle, text"), "{diff:?}");
}

// ── the render path ────────────────────────────────────────────────────────────────────────────────────────────────

/// The `Engine` trait's render methods and how many arguments each takes.
const ENGINE_METHODS: [(&str, usize); 4] = [
    ("generate", 1),
    ("generate_traced", 2),
    ("generate_hooked", 3),
    ("decode", 1),
];

/// `src` with comments, string literals and character literals blanked (newlines kept), so a call in a comment or a
/// string is not a call.
fn code_only(src: &str) -> String {
    let b = src.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let blank = |out: &mut Vec<u8>, c: u8| out.push(if c == b'\n' { b'\n' } else { b' ' });
    let mut i = 0;
    while i < b.len() {
        let rest = &b[i..];
        if rest.starts_with(b"//") {
            while i < b.len() && b[i] != b'\n' {
                blank(&mut out, b[i]);
                i += 1;
            }
        } else if rest.starts_with(b"/*") {
            let mut depth = 0;
            while i < b.len() {
                if b[i..].starts_with(b"/*") {
                    depth += 1;
                    out.extend(b"  ");
                    i += 2;
                } else if b[i..].starts_with(b"*/") {
                    depth -= 1;
                    out.extend(b"  ");
                    i += 2;
                    if depth == 0 {
                        break;
                    }
                } else {
                    blank(&mut out, b[i]);
                    i += 1;
                }
            }
        } else if (rest.starts_with(b"r\"")
            || rest.starts_with(b"r#")
            || rest.starts_with(b"br\"")
            || rest.starts_with(b"br#"))
            && (i == 0 || !(b[i - 1].is_ascii_alphanumeric() || b[i - 1] == b'_'))
        {
            let start = i + if b[i] == b'b' { 2 } else { 1 };
            let hashes = b[start..].iter().take_while(|&&c| c == b'#').count();
            if b.get(start + hashes) != Some(&b'"') {
                out.push(b[i]);
                i += 1;
                continue;
            }
            let mut close = vec![b'"'];
            close.extend(std::iter::repeat_n(b'#', hashes));
            let body = start + hashes + 1;
            let end = b[body..]
                .windows(close.len())
                .position(|w| w == close.as_slice())
                .map_or(b.len(), |p| body + p + close.len());
            for &c in &b[i..end] {
                blank(&mut out, c);
            }
            i = end;
        } else if b[i] == b'"' {
            blank(&mut out, b[i]);
            i += 1;
            while i < b.len() && b[i] != b'"' {
                if b[i] == b'\\' && i + 1 < b.len() {
                    blank(&mut out, b[i]);
                    i += 1;
                }
                blank(&mut out, b[i]);
                i += 1;
            }
            if i < b.len() {
                blank(&mut out, b[i]);
                i += 1;
            }
        } else if b[i] == b'\'' {
            // A character literal ('x', '\n', '\u{..}') is blanked; a lifetime ('a) is kept.
            let len = if b.get(i + 1) == Some(&b'\\') {
                b[i + 3..].iter().position(|&c| c == b'\'').map(|p| p + 4)
            } else {
                let ch = std::str::from_utf8(&b[i + 1..]).ok().and_then(|s| s.chars().next());
                ch.and_then(|c| (b.get(i + 1 + c.len_utf8()) == Some(&b'\'')).then_some(c.len_utf8() + 2))
            };
            let n = len.unwrap_or(1);
            for &c in &b[i..i + n] {
                blank(&mut out, c);
            }
            i += n;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    String::from_utf8(out).expect("blanking keeps UTF-8")
}

/// The index just past the brace block that opens at or after `from` (the item's body), or past the `;` that ends it
/// first (an item with no body).
fn item_end(code: &str, from: usize) -> usize {
    let b = code.as_bytes();
    let mut i = from;
    while i < b.len() && b[i] != b'{' && b[i] != b';' {
        i += 1;
    }
    if i >= b.len() || b[i] == b';' {
        return (i + 1).min(b.len());
    }
    let mut depth = 0;
    while i < b.len() {
        match b[i] {
            b'{' => depth += 1,
            b'}' => {
                depth -= 1;
                if depth == 0 {
                    return i + 1;
                }
            }
            _ => {}
        }
        i += 1;
    }
    b.len()
}

/// The engine traits: `Engine` and its two halves, which a scheduler drives (`ggtts_core::engine::Halves`).
const ENGINE_TRAITS: [&str; 3] = ["Engine", "ChunkGenerator", "ChunkDecoder"];

/// The byte ranges of `code` that are not a render by rule: `#[cfg(test)]` items, `impl ... Engine for ...` blocks (an
/// engine delegating to the one it wraps) and the `Engine` trait's own definition (its default methods), and the same
/// for the engine's halves ([`ENGINE_TRAITS`]).
fn excluded(code: &str) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    for (i, _) in code.match_indices("#[cfg(test)]") {
        out.push((i, item_end(code, i + "#[cfg(test)]".len())));
    }
    for (keyword, is_engine) in [
        (
            "impl",
            (|w: &[&str]| {
                w.windows(2).any(|p| {
                    ENGINE_TRAITS
                        .iter()
                        .any(|t| p[0] == *t || p[0].ends_with(&format!("::{t}")))
                        && p[1] == "for"
                })
            }) as fn(&[&str]) -> bool,
        ),
        ("trait", |w: &[&str]| {
            w.get(1).is_some_and(|n| {
                ENGINE_TRAITS
                    .iter()
                    .any(|t| *n == *t || n.starts_with(&format!("{t}<")) || n.starts_with(&format!("{t}:")))
            })
        }),
    ] {
        for (i, _) in code.match_indices(keyword) {
            let bounded = (i == 0 || !code.as_bytes()[i - 1].is_ascii_alphanumeric() && code.as_bytes()[i - 1] != b'_')
                && code[i + keyword.len()..].starts_with(|c: char| c.is_whitespace() || c == '<');
            if !bounded {
                continue;
            }
            let head_end = code[i..].find(['{', ';']).map_or(code.len(), |j| i + j);
            let words: Vec<&str> = code[i..head_end].split_whitespace().collect();
            if is_engine(&words) {
                out.push((i, item_end(code, i)));
            }
        }
    }
    out
}

/// The calls of an `Engine` render method in `src`: `.generate(` with one argument, `.generate_traced(` with two,
/// `.generate_hooked(` with three, `.decode(` with one, outside comments, strings, `#[cfg(test)]` items, delegating
/// `impl Engine for` blocks and the trait's definition. The receiver's type is not read: the argument count tells an
/// engine's `decode(&codes)` from a vocoder's three-argument `decode`, and bindgen's `.generate()` has none. Each:
/// (line number, the line).
fn engine_calls(src: &str) -> Vec<(usize, String)> {
    let code = code_only(src);
    let skip = excluded(&code);
    let lines: Vec<&str> = src.lines().collect();
    let mut out = Vec::new();
    for (name, arity) in ENGINE_METHODS {
        let pattern = format!(".{name}(");
        for (i, _) in code.match_indices(&pattern) {
            if skip.iter().any(|(a, b)| (*a..*b).contains(&i)) {
                continue;
            }
            let open = i + pattern.len();
            let mut depth = 1;
            let mut j = open;
            let b = code.as_bytes();
            while j < b.len() && depth > 0 {
                match b[j] {
                    b'(' | b'[' | b'{' => depth += 1,
                    b')' | b']' | b'}' => depth -= 1,
                    _ => {}
                }
                j += 1;
            }
            let args = surfaces::split_params(&code[open..j.saturating_sub(1)]).len();
            if args == arity {
                let line = code[..i].matches('\n').count();
                out.push((line + 1, lines.get(line).unwrap_or(&"").trim().to_string()));
            }
        }
    }
    out.sort();
    out
}

/// Whether `path` (relative to the root, `/`-separated) is out of the scan by rule: build scripts, examples, tests,
/// the shared pipeline itself, and the engine crates' library code (their binaries are in).
fn out_of_scope(path: &str) -> bool {
    let parts: Vec<&str> = path.split('/').collect();
    path.ends_with("/build.rs")
        || parts
            .iter()
            .any(|p| ["examples", "tests", "target", "spike"].contains(p))
        || path == "crates/ggtts-core/src/pipeline.rs"
        || path.starts_with("crates/ggtts-core/src/pipeline/")
        || [
            "crates/ggtts-qwen3-tts/src/",
            "crates/ggtts-kitten/src/",
            "crates/ggtts-fake/src/",
        ]
        .iter()
        .any(|c| path.starts_with(c) && !path[c.len()..].starts_with("bin/"))
}

/// The crate directory a source file belongs to (the nearest with a `Cargo.toml`), and whether that crate uses the
/// engine interface (it is `ggtts-core`, or depends on it).
fn uses_engine(path: &Path) -> bool {
    let mut dir = path.parent();
    while let Some(d) = dir {
        if let Ok(manifest) = std::fs::read_to_string(d.join("Cargo.toml")) {
            return manifest.contains("name = \"ggtts-core\"") || manifest.contains("ggtts-core");
        }
        dir = d.parent();
    }
    false
}

fn rust_files(dir: &Path, found: &mut Vec<PathBuf>) {
    for e in std::fs::read_dir(dir).unwrap().flatten() {
        let p = e.path();
        let name = e.file_name();
        if p.is_dir() {
            if name != "target" && name != ".git" && name != "ggml" && name != "node_modules" {
                rust_files(&p, found);
            }
        } else if p.extension().is_some_and(|x| x == "rs") {
            found.push(p);
        }
    }
}

/// Every source file in the scan, relative to the root, with its engine calls.
fn scan() -> (usize, BTreeMap<String, Vec<(usize, String)>>) {
    let root = root().canonicalize().unwrap();
    let mut files = Vec::new();
    for top in ["crates", "instruments"] {
        rust_files(&root.join(top), &mut files);
    }
    let mut scanned = 0;
    let mut calls = BTreeMap::new();
    for f in files {
        let rel = f.strip_prefix(&root).unwrap().to_string_lossy().replace('\\', "/");
        if out_of_scope(&rel) || !uses_engine(&f) {
            continue;
        }
        scanned += 1;
        let found = engine_calls(&std::fs::read_to_string(&f).unwrap().replace("\r\n", "\n"));
        if !found.is_empty() {
            calls.insert(rel, found);
        }
    }
    (scanned, calls)
}

/// The render-path check: a file with engine calls must be listed; a listed file must still have one.
fn check_render_path(calls: &BTreeMap<String, Vec<(usize, String)>>, exceptions: &str) -> Vec<String> {
    let listed: BTreeMap<&str, &str> = entries(exceptions)
        .into_iter()
        .map(|l| l.split_once('\t').unwrap_or((l, "")))
        .collect();
    let mut errors = Vec::new();
    for (file, found) in calls {
        if !listed.contains_key(file.as_str()) {
            let lines: Vec<String> = found.iter().map(|(n, l)| format!("  {file}:{n}: {l}")).collect();
            errors.push(format!(
                "{file} calls an engine directly: render through ggtts_core::pipeline::render_plan or render_chunk\n{}",
                lines.join("\n")
            ));
        }
    }
    for (file, why) in &listed {
        if why.trim().is_empty() {
            errors.push(format!("{EXCEPTIONS}: {file} names no issue or reason"));
        }
        if !calls.contains_key(*file) {
            errors.push(format!(
                "{EXCEPTIONS} lists {file}, which no longer calls an engine directly: remove the line"
            ));
        }
    }
    errors
}

/// AC8: the render path on this tree, with exactly the listed exceptions; prints what it scanned and matched.
#[test]
fn only_the_listed_files_call_an_engine_directly() {
    let (scanned, calls) = scan();
    assert!(scanned > 20, "the scan found the sources: {scanned}");
    report(&format!(
        "render path: scanned {scanned} source files; engine calls in {}:",
        calls.len()
    ));
    for (file, found) in &calls {
        for (n, l) in found {
            report(&format!("  {file}:{n}: {l}"));
        }
    }
    let errors = check_render_path(&calls, &read(EXCEPTIONS));
    assert!(errors.is_empty(), "{}", errors.join("\n"));
}

/// AC6: a direct engine call in a new front-end file fails; the delegating and out-of-scope shapes do not count.
#[test]
fn a_planted_engine_call_fails_the_render_path() {
    // The pipeline namespace is trusted; a similarly named sibling is not.
    assert!(out_of_scope("crates/ggtts-core/src/pipeline/scheduling/batch.rs"));
    assert!(!out_of_scope("crates/ggtts-core/src/pipeline_other.rs"));
    let planted =
        "fn speak(engine: &mut dyn Engine, req: &ChunkRequest) {\n    let g = engine.generate(&req).unwrap();\n    \
                   let pcm = engine\n        .decode(&g.codes)\n        .unwrap();\n}\n";
    assert_eq!(
        engine_calls(planted).iter().map(|(n, _)| *n).collect::<Vec<_>>(),
        vec![2, 4]
    );
    let (_, mut calls) = scan();
    calls.insert("crates/ggtts-cli/src/bin/planted.rs".into(), engine_calls(planted));
    let errors = check_render_path(&calls, &read(EXCEPTIONS));
    assert_eq!(errors.len(), 1, "{errors:?}");
    assert!(
        errors[0].starts_with("crates/ggtts-cli/src/bin/planted.rs calls an engine directly"),
        "{errors:?}"
    );

    let not_renders = "// engine.generate(&req) in a comment\nconst S: &str = \"engine.generate(&req)\";\n\
                       impl ggtts_core::engine::Engine for Wrap {\n    fn generate(&mut self, r: &ChunkRequest<'_>) -> R {\n        \
                       self.inner.generate(r)\n    }\n}\n#[cfg(test)]\nmod tests {\n    fn t() { e.generate(&r); }\n}\n\
                       fn vocode() { hift.decode(&mel, frames, &spec); bindings.generate(); }\n\
                       pub trait Engine {\n    fn generate_traced(&mut self, r: &R, e: &mut E) -> G {\n        self.generate(r)\n    }\n}\n";
    assert_eq!(engine_calls(not_renders), vec![]);
    assert!(out_of_scope("crates/ggtts-ggml-sys/build.rs"));
    assert!(out_of_scope("crates/ggtts-qwen3-tts/examples/generate.rs"));
    assert!(out_of_scope("crates/ggtts-qwen3-tts/src/talker.rs"));
    assert!(!out_of_scope("crates/ggtts-kitten/src/bin/ggtts-kitten.rs"));
}

/// A front end that drives an engine's halves itself is a direct engine call too; the halves' own trait definitions
/// and delegating impls are not.
#[test]
fn a_planted_call_through_the_halves_fails_the_render_path() {
    let planted = "fn speak(engine: &mut dyn Engine, req: &ChunkRequest) {\n    let mut h = Halves::of(engine);\n    \
                   let g = h.generator().generate(&req).unwrap();\n    let pcm = h.decoder().decode(&g.codes).unwrap();\n}\n";
    assert_eq!(
        engine_calls(planted).iter().map(|(n, _)| *n).collect::<Vec<_>>(),
        vec![3, 4]
    );
    let (_, mut calls) = scan();
    calls.insert("crates/ggtts-cli/src/bin/planted.rs".into(), engine_calls(planted));
    let errors = check_render_path(&calls, &read(EXCEPTIONS));
    assert_eq!(errors.len(), 1, "{errors:?}");
    assert!(
        errors[0].starts_with("crates/ggtts-cli/src/bin/planted.rs calls an engine directly"),
        "{errors:?}"
    );

    let not_renders = "impl ChunkGenerator for Joined<'_> {\n    fn generate(&mut self, r: &R) -> G {\n        \
                       self.0.generate(r)\n    }\n}\nimpl ggtts_core::engine::ChunkDecoder for Joined<'_> {\n    \
                       fn decode(&mut self, c: &C) -> P {\n        self.0.decode(c)\n    }\n}\n\
                       pub trait ChunkGenerator {\n    fn generate_traced(&mut self, r: &R, e: &mut E) -> G {\n        \
                       self.generate(r)\n    }\n}\n";
    assert_eq!(engine_calls(not_renders), vec![]);
}

/// An exception whose file no longer calls an engine fails: the list shrinks with the code.
#[test]
fn a_stale_exception_fails() {
    let (_, calls) = scan();
    let planted = format!("{}crates/ggtts-cli/src/bin/ggtts-render.rs\t#278\n", read(EXCEPTIONS));
    let errors = check_render_path(&calls, &planted);
    assert_eq!(errors.len(), 1, "{errors:?}");
    assert!(
        errors[0].contains("lists crates/ggtts-cli/src/bin/ggtts-render.rs, which no longer"),
        "{errors:?}"
    );
}

/// A new C cancellation parameter remains visible even after the API is snapshotted.
#[test]
fn a_new_c_cancellation_parameter_fails_the_snapshot() {
    let src = read("crates/ggtts-ffi/include/ggtts.h");
    let planted = src.replacen(
        "int32_t ggtts_cancel_signal(uint64_t token);",
        "int32_t ggtts_cancel_signal(uint64_t token, uint32_t mystery);",
        1,
    );
    assert_ne!(planted, src, "the plant applies");
    let mut now = surfaces::binding_entries();
    now.retain(|e| !e.line().starts_with("c ggtts_cancel_signal:"));
    now.extend(
        surfaces::header_entries(&planted)
            .into_iter()
            .filter(|e| e.line().starts_with("c ggtts_cancel_signal:")),
    );
    let diff = snapshot_diff(&read(SNAPSHOT), &now);
    assert!(
        diff.iter().any(|l| l == "+ c ggtts_cancel_signal: token, mystery"),
        "{diff:?}"
    );
    assert!(
        diff.iter().any(|l| l.contains("mystery: no row of the options table")),
        "{diff:?}"
    );
}

// ── the device profile (#830) ──────────────────────────────────────────────────────────────────────────────────────

/// What a probe saw resolved, on a planted desktop with 6 performance cores: unset (`auto`) and named `android-cpu`.
/// Carried when `auto` picked `desktop-cpu` with 6 threads and the named profile was used, with 4.
fn profile_carried(auto: &[(String, Option<i32>)], named: &[(String, Option<i32>)]) -> bool {
    auto == [("desktop-cpu".to_string(), Some(6))] && named == [("android-cpu".to_string(), Some(4))]
}

/// Run `load` once with no profile and once with `android-cpu` named, on a planted 6-core desktop: what each resolved.
fn profile_resolved(load: &dyn Fn(Option<&str>)) -> bool {
    ggtts_load::profile::plant::plant(ggtts_load::profile::plant::platform("desktop:6"));
    let _ = ggtts_load::profile::plant::taken();
    load(None);
    let auto = ggtts_load::profile::plant::taken();
    load(Some("android-cpu"));
    let named = ggtts_load::profile::plant::taken();
    ggtts_load::profile::plant::plant(None);
    profile_carried(&auto, &named)
}

/// The probes: each front end loading the fake engine with the profile unset and named.
fn profile_probes() -> Vec<(&'static str, bool)> {
    let mut out = Vec::new();
    // ggtts-render, in both modes: a child process on a planted platform; the timing report records the resolution.
    for (id, mode) in [("render-story", "--story"), ("render-text", "--text")] {
        let run = |profile: Option<&str>| {
            let dir = scratch(&format!("profile-{id}"));
            let input = if mode == "--story" { "s.txt" } else { "你好。" };
            let mut cmd = Command::new(env!("CARGO_BIN_EXE_ggtts-render"));
            cmd.args([
                "--engine",
                "fake",
                mode,
                input,
                "--out",
                "o.flac",
                "--timing-report",
                "t.json",
            ])
            .args(["--log-level", "error"])
            .current_dir(&dir)
            .env(ggtts_load::profile::plant::ENV, "desktop:6")
            .env_remove("GGTTS_LOG_LEVEL")
            .env_remove("GGTTS_LOG_FORMAT");
            if let Some(p) = profile {
                cmd.args(["--profile", p]);
            }
            let status = cmd.output().unwrap();
            let report: serde_json::Value = std::fs::read_to_string(dir.join("t.json"))
                .ok()
                .and_then(|t| serde_json::from_str(&t).ok())
                .unwrap_or_default();
            let _ = std::fs::remove_dir_all(&dir);
            assert!(
                status.status.success(),
                "{id}: {}",
                String::from_utf8_lossy(&status.stderr)
            );
            let p = &report["profile"];
            let threads = p["filled"]["load.threads"].as_str().and_then(|n| n.parse().ok());
            vec![(p["name"].as_str().unwrap_or_default().to_string(), threads)]
        };
        out.push((id, profile_carried(&run(None), &run(Some("android-cpu")))));
    }
    // ggtts-book: its parsed options through the loader it renders with (`ggtts_load::resolve`).
    out.push((
        "book",
        profile_resolved(&|profile| {
            let mut args: Vec<String> = ["b.epub", "--engine", "fake"].map(String::from).to_vec();
            if let Some(p) = profile {
                args.extend(["--profile".to_string(), p.to_string()]);
            }
            let (_, mut o) = ggtts_book::options::parse("render", &args, &|_| None).unwrap();
            ggtts_load::resolve(
                &mut o.load,
                &|| Err("no cache".into()),
                &ggtts_models::Http::default(),
                &mut |_| {},
            )
            .unwrap();
        }),
    ));
    // The C ABI's load document; the Android app hands its document to it as well.
    let c_abi = |profile: Option<&str>| {
        use ggtts_ffi::ggtts_load_opts;
        let mut load = serde_json::json!({"engine": "fake"});
        if let Some(p) = profile {
            load["profile"] = p.into();
        }
        let doc = CString::new(serde_json::json!({ "load": load }).to_string()).unwrap();
        let mut h = 0u64;
        let code = unsafe { ggtts_load_opts(doc.as_ptr(), &mut h) };
        assert_eq!(code, 0, "c-abi: {}", last_error());
        let _freed = Freed(h);
    };
    out.push(("c-abi", profile_resolved(&c_abi)));
    // Python, through its core.
    out.push((
        "python",
        profile_resolved(&|profile| {
            use ggtts_py::core::{load, LoadRequest};
            let doc = match profile {
                Some(p) => serde_json::json!({"load": {"profile": p}}),
                None => serde_json::json!({"load": {}}),
            };
            let req = LoadRequest {
                engine: Some("fake".into()),
                options: Some(doc.to_string()),
                ..Default::default()
            };
            load(&req, &mut |_| {}).map_err(|(_, m)| m).unwrap();
        }),
    ));
    // Kotlin, through the core under its JNI layer; the Android app loads through the same binding.
    let kotlin = |profile: Option<&str>| {
        use ggtts_ffi::kotlin;
        let doc = match profile {
            Some(p) => serde_json::json!({"load": {"profile": p}}),
            None => serde_json::json!({"load": {}}),
        };
        let args = kotlin::LoadArgs {
            engine: Some("fake".into()),
            ..Default::default()
        };
        let h = kotlin::load(&doc.to_string(), &args).map_err(|(_, m)| m).unwrap();
        let _freed = Freed(h);
    };
    out.push(("kotlin", profile_resolved(&kotlin)));
    out.push(("android", profile_resolved(&kotlin)));
    out
}

/// #830 AC5: every front end resolves `load.profile` in the one step, or refuses it with a reason: unset, `auto` picks
/// from the platform; named, the profile is used. Every Carried cell is probed on a planted platform.
#[test]
fn every_front_end_resolves_or_refuses_the_device_profile() {
    let table = cells(TABLE, FRONT_ENDS).unwrap();
    let probes = profile_probes();
    for fe in FRONT_ENDS {
        match table[&(fe.id.to_string(), "load.profile".to_string())] {
            Carried => {
                let seen = probes.iter().find(|(f, _)| *f == fe.id);
                assert!(
                    matches!(seen, Some((_, true))),
                    "{}: load.profile is Carried and the probe saw {seen:?}",
                    fe.id
                );
            }
            Refused(why) => assert!(!why.is_empty()),
            Gap(i) => panic!("{}: load.profile is a gap (#{i}): it is carried or refused", fe.id),
        }
    }
}

/// The probe sees a front end that drops the profile: a load that never runs the step resolves nothing.
#[test]
fn a_front_end_that_skips_the_profile_step_fails() {
    assert!(!profile_resolved(&|_| {
        let _ = ggtts_load::load(&ggtts_load::Request {
            engine: "fake".into(),
            ..Default::default()
        });
    }));
}

// ── configure: a person sets their install up for the device (#830 AC8) ──────────────────────────────────────────

/// Where each front end runs `configure` ([`ggtts_load::profile::configure`], the one step): Carried, or Refused with
/// a reason, or a Gap naming the issue that closes it. Every front end in [`FRONT_ENDS`] has a row.
const CONFIGURE: &[(&str, Cell)] = &[
    ("render-story", Carried),
    ("render-text", Carried),
    (
        "book",
        Refused("ggtts-book renders with the install ggtts-render --configure sets up; it has no setup of its own"),
    ),
    ("c-abi", Carried),
    ("python", Carried),
    ("kotlin", Carried),
    // The app's "Optimize for this device" action and its first install, over the C ABI (#830 AC4).
    ("android", Carried),
    ("kitten", Refused(PARITY_TOOL)),
];

/// What a probe sees: after configuring `android-cpu` by name in a fresh cache on a planted 6-core desktop, a load in
/// that cache with `load.profile` unset uses `android-cpu` (4 threads), where `auto` would pick `desktop-cpu` (6).
fn configure_carried(after: &[(String, Option<i32>)]) -> bool {
    after == [("android-cpu".to_string(), Some(4))]
}

/// Run `configure` (given the configure document) then `load` (given the cache), in-process, on a planted 6-core
/// desktop that reads the real saved file.
fn configure_resolved(configure: &dyn Fn(&str), load: &dyn Fn(&Path)) -> bool {
    use ggtts_load::profile::plant;
    let dir = scratch("configure-probe");
    plant::plant(plant::platform("desktop:6"));
    plant::plant_saved(plant::Saved::File);
    let doc = serde_json::json!({"load": {
        "engine": "fake", "profile": "android-cpu", "offline": true, "cache_dir": dir.join("cache"),
    }});
    configure(&doc.to_string());
    let _ = plant::taken();
    load(&dir.join("cache"));
    let after = plant::taken();
    plant::plant(None);
    let _ = std::fs::remove_dir_all(&dir);
    configure_carried(&after)
}

fn fake_load_doc(cache: &Path) -> String {
    serde_json::json!({"load": {"engine": "fake", "cache_dir": cache}}).to_string()
}

fn configure_probes() -> Vec<(&'static str, bool)> {
    let mut out = Vec::new();
    // ggtts-render: `--configure`, then a render in the same cache; the timing report records the resolution.
    for (id, mode) in [("render-story", "--story"), ("render-text", "--text")] {
        let dir = scratch(&format!("configure-{id}"));
        let cache = dir.join("cache");
        let run = |args: &[&str]| {
            let out = Command::new(env!("CARGO_BIN_EXE_ggtts-render"))
                .args(args)
                .current_dir(&dir)
                .env(ggtts_load::profile::plant::ENV, "desktop:6")
                .env(ggtts_models::CACHE_ENV, &cache)
                .env_remove("GGTTS_LOG_LEVEL")
                .env_remove("GGTTS_LOG_FORMAT")
                .output()
                .unwrap();
            assert!(
                out.status.success(),
                "{id} {args:?}: {}",
                String::from_utf8_lossy(&out.stderr)
            );
            String::from_utf8_lossy(&out.stdout).into_owned()
        };
        let said = run(&[
            "--configure",
            "--engine",
            "fake",
            "--profile",
            "android-cpu",
            "--offline",
        ]);
        assert!(said.starts_with("profile android-cpu (named)"), "{id}: {said}");
        let input = if mode == "--story" { "s.txt" } else { "你好。" };
        run(&[
            "--engine",
            "fake",
            mode,
            input,
            "--out",
            "o.flac",
            "--timing-report",
            "t.json",
            "--log-level",
            "error",
        ]);
        let report: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(dir.join("t.json")).unwrap()).unwrap();
        let p = &report["profile"];
        let threads = p["filled"]["load.threads"].as_str().and_then(|n| n.parse().ok());
        let seen = vec![(p["name"].as_str().unwrap_or_default().to_string(), threads)];
        out.push((id, configure_carried(&seen) && p["picked_by"] == "configured"));
        let _ = std::fs::remove_dir_all(&dir);
    }
    // The C ABI: `ggtts_configure`, then `ggtts_load_opts`. The Android app calls the same two through dart:ffi, so it
    // is carried when this is and its binding looks `ggtts_configure` up.
    let c_abi = configure_resolved(
        &|doc| {
            use ggtts_ffi::{ggtts_configure, ggtts_string_free};
            let doc = CString::new(doc).unwrap();
            let mut report = std::ptr::null_mut();
            let code = unsafe { ggtts_configure(doc.as_ptr(), &mut report) };
            assert_eq!(code, 0, "c-abi configure: {}", last_error());
            let text = unsafe { CStr::from_ptr(report) }.to_string_lossy().into_owned();
            unsafe { ggtts_string_free(report) };
            assert!(text.contains("\"ggtts-profile/1\""), "{text}");
        },
        &|cache| {
            let doc = CString::new(fake_load_doc(cache)).unwrap();
            let mut h = 0u64;
            let code = unsafe { ggtts_ffi::ggtts_load_opts(doc.as_ptr(), &mut h) };
            assert_eq!(code, 0, "c-abi load: {}", last_error());
            let _freed = Freed(h);
        },
    );
    out.push(("c-abi", c_abi));
    out.push((
        "android",
        c_abi && read("apps/flutter/lib/ggtts.dart").contains("'ggtts_configure'"),
    ));
    // Python, through its core.
    out.push((
        "python",
        configure_resolved(
            &|doc| {
                ggtts_py::core::configure(Some(doc)).map_err(|(_, m)| m).unwrap();
            },
            &|cache| {
                let req = ggtts_py::core::LoadRequest {
                    options: Some(fake_load_doc(cache)),
                    ..Default::default()
                };
                ggtts_py::core::load(&req, &mut |_| {}).map_err(|(_, m)| m).unwrap();
            },
        ),
    ));
    // Kotlin, through the core under its JNI layer.
    out.push((
        "kotlin",
        configure_resolved(
            &|doc| {
                ggtts_ffi::kotlin::configure(doc).map_err(|(_, m)| m).unwrap();
            },
            &|cache| {
                let h = ggtts_ffi::kotlin::load(&fake_load_doc(cache), &ggtts_ffi::kotlin::LoadArgs::default())
                    .map_err(|(_, m)| m)
                    .unwrap();
                let _freed = Freed(h);
            },
        ),
    ));
    out
}

/// #830 AC8: every front end runs `configure` through the one step, refuses it with a reason, or names the issue that
/// closes its gap; and a Carried one is probed: a load after it, with `load.profile` unset, uses the saved profile.
#[test]
fn every_front_end_configures_through_the_one_step_or_refuses() {
    let ids: BTreeSet<&str> = FRONT_ENDS.iter().map(|f| f.id).collect();
    let rows: BTreeSet<&str> = CONFIGURE.iter().map(|(id, _)| *id).collect();
    assert_eq!(ids, rows, "every front end has a configure row, and only they do");
    let probes = configure_probes();
    for (id, cell) in CONFIGURE {
        match cell {
            Carried => {
                let seen = probes.iter().find(|(f, _)| f == id);
                assert!(
                    matches!(seen, Some((_, true))),
                    "{id}: configure is Carried and the probe saw {seen:?}"
                );
            }
            Refused(why) => assert!(!why.is_empty()),
            Gap(i) => assert_eq!(*i, 830, "{id}: a configure gap closes with #830"),
        }
    }
}

/// The probe sees a front end whose configure saves nothing: the later load is `auto`'s, not the configured one.
#[test]
fn a_front_end_whose_configure_saves_nothing_fails() {
    assert!(!configure_resolved(&|_| {}, &|cache| {
        let doc = CString::new(fake_load_doc(cache)).unwrap();
        let mut h = 0u64;
        assert_eq!(
            unsafe { ggtts_ffi::ggtts_load_opts(doc.as_ptr(), &mut h) },
            0,
            "{}",
            last_error()
        );
        let _freed = Freed(h);
    },));
}

/// A configure document that gives an option configure does not take is refused, naming it, on every in-process
/// front end; and nothing is saved.
#[test]
fn configure_refuses_an_option_it_does_not_take() {
    let dir = scratch("configure-refuse");
    let doc = serde_json::json!({"load": {"engine": "fake", "threads": 2, "cache_dir": dir.join("cache")}}).to_string();
    let c = CString::new(doc.clone()).unwrap();
    let mut report = std::ptr::null_mut();
    assert_eq!(
        unsafe { ggtts_ffi::ggtts_configure(c.as_ptr(), &mut report) },
        ggtts_ffi::GGTTS_ERR_ARG
    );
    assert!(report.is_null());
    assert!(last_error().contains("load.threads"), "{}", last_error());
    let e = ggtts_py::core::configure(Some(&doc)).unwrap_err();
    assert!(e.1.contains("load.threads"), "{e:?}");
    let e = ggtts_ffi::kotlin::configure(&doc).unwrap_err();
    assert!(e.1.contains("load.threads"), "{e:?}");
    assert!(!dir.join("cache").join(ggtts_load::profile::SAVED_FILE).exists());
    let _ = std::fs::remove_dir_all(&dir);
}

/// #853: with an Android LiteRT build forced and no OpenCL driver injected, an unset or `auto` runtime does not take
/// the export and the load says why; a named GPU runtime still takes it, with a warning; with OpenCL nothing is said.
/// Run through the shared step and through a front end (Python's core), which passes the step's notices on.
#[test]
fn without_opencl_an_unnamed_runtime_decodes_with_ggml_and_says_why() {
    use ggtts_qwen3_tts::opencl::{OPENGL_WARNING, SKIPPED_NOTICE};
    let cache = unique_dir("opencl-missing-cache");
    let defaults = ggtts_models::defaults_for("qwen3-tts").unwrap();
    let step = |runtime: Option<&str>| {
        let mut said = Vec::new();
        let root = cache.clone();
        let _ = ggtts_load::plant::taken();
        let _ = ggtts_load::default_codec_litert(
            defaults,
            None,
            false,
            runtime,
            false,
            &|| Ok(ggtts_models::Cache::new(root.clone())),
            true,
            &ggtts_models::Http::default(),
            &mut |s: &str| said.push(s.to_string()),
        );
        (said, ggtts_load::plant::taken())
    };
    ggtts_load::plant::force_android_litert(true);
    ggtts_load::plant::force_opencl_missing(true);
    for unnamed in [None, Some("auto")] {
        let (said, taken) = step(unnamed);
        assert_eq!(said, [SKIPPED_NOTICE], "{unnamed:?}: the notice");
        assert!(taken.is_empty(), "{unnamed:?}: took the export without OpenCL");
    }
    for named in ["litert-gpu-fp16", "litert-gpu"] {
        let (said, taken) = step(Some(named));
        assert_eq!(
            said.first().map(String::as_str),
            Some(OPENGL_WARNING),
            "{named}: the warning"
        );
        assert_eq!(taken, ["qwen3-tts"], "{named}: a named runtime is used as named");
    }
    let (said, taken) = step(Some("ggml"));
    assert!(said.is_empty() && taken.is_empty(), "ggml named: nothing to say");
    // A front end passes the notice on: Python's core, offline on an empty cache.
    let python = || {
        use ggtts_py::core::{load, LoadRequest};
        let req = LoadRequest {
            offline: Some(true),
            options: Some(serde_json::json!({"load": {"cache_dir": cache}}).to_string()),
            ..Default::default()
        };
        let mut said = Vec::new();
        let _ = load(&req, &mut |s: &str| said.push(s.to_string()));
        said
    };
    assert!(python().iter().any(|s| s == SKIPPED_NOTICE), "python: the notice");
    // With OpenCL the step is as before: the export is taken and nothing about OpenCL is said.
    ggtts_load::plant::force_opencl_missing(false);
    let (said, taken) = step(None);
    assert!(!said.iter().any(|s| s == SKIPPED_NOTICE || s == OPENGL_WARNING));
    assert_eq!(taken, ["qwen3-tts"]);
    assert!(!python().iter().any(|s| s == SKIPPED_NOTICE));
    ggtts_load::plant::force_android_litert(false);
    let _ = std::fs::remove_dir_all(&cache);
}

// ── an engine whose units are not codec tokens ───────────────────────────

/// Every front end loads the latent fake engine by name and renders it: an engine whose generator hands its decoder
/// latent frames, at a sample rate that is not the codec engines'. The samples are the pipeline's own, so a front end
/// that assumed codec tokens, or 24 kHz, fails here by name.
#[test]
fn every_front_end_renders_an_engine_of_latent_frames() {
    use ggtts_core::engine::{Engine, UnitKind};
    use ggtts_fake::latent::{LatentFake, FAMILY, SAMPLE_RATE};
    assert_ne!(SAMPLE_RATE, ggtts_fake::SAMPLE_RATE);
    assert_eq!(LatentFake::default().unit_format().unwrap().kind, UnitKind::Latents);
    let doc = format!(r#"{{"load": {{"engine": "{FAMILY}"}}}}"#);
    let text = "你好。";
    let mut rows: Vec<(&str, usize, u32)> = Vec::new();

    // The C ABI.
    {
        let (doc_c, text_c) = (CString::new(doc.as_str()).unwrap(), CString::new(text).unwrap());
        let mut h = 0u64;
        assert_eq!(
            unsafe { ggtts_ffi::ggtts_load_opts(doc_c.as_ptr(), &mut h) },
            0,
            "c-abi load"
        );
        let _freed = Freed(h);
        let (mut p, mut n, mut r) = (std::ptr::null_mut(), 0usize, 0u32);
        let code = unsafe {
            ggtts_ffi::ggtts_render_opts(
                h,
                text_c.as_ptr(),
                std::ptr::null(),
                None,
                std::ptr::null_mut(),
                &mut p,
                &mut n,
                &mut r,
            )
        };
        assert_eq!(code, 0, "c-abi render");
        unsafe { ggtts_ffi::ggtts_pcm_free(p, n) };
        rows.push(("c-abi", n, r));
    }
    // Python, through its core.
    {
        use ggtts_py::core::{load, LoadRequest};
        let req = LoadRequest {
            options: Some(doc.clone()),
            ..Default::default()
        };
        let (handle, loaded) = load(&req, &mut |_| {}).map_err(|e| e.1).unwrap();
        assert_eq!(loaded.family, FAMILY, "python loads the engine the document names");
        let (samples, rate) = handle.render_with(text, None, None).map_err(|e| e.1).unwrap();
        rows.push(("python", samples.len(), rate));
    }
    // Kotlin, through the core under its JNI layer.
    {
        use ggtts_ffi::kotlin;
        let h = kotlin::load(&doc, &kotlin::LoadArgs::default())
            .map_err(|e| e.1)
            .unwrap();
        let _freed = Freed(h);
        let (samples, rate) = kotlin::render_opts(h, text, None, None).map_err(|e| e.1).unwrap();
        rows.push(("kotlin", samples.len(), rate));
    }
    // ggtts-render, by its flag, to a file.
    {
        let dir = scratch("latent-engine");
        let out = Command::new(env!("CARGO_BIN_EXE_ggtts-render"))
            .args([
                "--engine",
                FAMILY,
                "--log-level",
                "error",
                "--text",
                text,
                "--out",
                "o.flac",
            ])
            .current_dir(&dir)
            .env_remove("GGTTS_LOG_LEVEL")
            .env_remove("GGTTS_LOG_FORMAT")
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "ggtts-render: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        // The FLAC stream's own header: the sample rate is 20 bits and the sample count 36, from byte 18.
        let f = std::fs::read(dir.join("o.flac")).unwrap();
        assert_eq!(&f[..4], b"fLaC");
        let rate = (u32::from(f[18]) << 12) | (u32::from(f[19]) << 4) | (u32::from(f[20]) >> 4);
        let samples = f[21..26].iter().fold(0u64, |n, b| (n << 8) | u64::from(*b)) & 0xf_ffff_ffff;
        rows.push(("render", samples as usize, rate));
    }
    for (front, samples, rate) in &rows {
        assert_eq!(*rate, SAMPLE_RATE, "{front}: the engine's own sample rate");
        assert!(*samples > 0, "{front}: no samples");
    }
    // The bindings return the pipeline's read: the same samples on each.
    let (_, n, _) = rows[0];
    for (front, samples, _) in &rows[..3] {
        assert_eq!(*samples, n, "{front} and c-abi rendered different lengths");
    }
    eprintln!("conformance: the latent engine renders on {} front ends", rows.len());
}

// ── every language value ──

/// One front end's audio of [`STREAM_TEXT`] on the latent engine, loaded with a language (`None`: the option unset), as
/// 16-bit samples.
type Speaks<'a> = &'a dyn Fn(Option<&str>) -> Vec<i16>;

fn at_16_bits(samples: &[f32]) -> Vec<i16> {
    samples.iter().map(|&x| ggtts_core::flac::to_i16(x)).collect()
}

/// The latent engine loaded by the core alone, with no front end between.
fn latent_speaking(language: Option<&str>) -> Box<dyn ggtts_core::engine::Engine> {
    let settings = ggtts_fake::Settings {
        language: ggtts_fake::listed_language(language),
        ..Default::default()
    };
    ggtts_fake::scripted_with("fake-latent", &settings).unwrap()
}

/// What the core says in a language: the bindings' story `id` at an empty salt.
fn core_speaks(id: &str, language: Option<&str>) -> Vec<i16> {
    let mut engine = latent_speaking(language);
    let profile = *engine.profile();
    let paragraphs: Vec<String> = STREAM_TEXT.lines().map(String::from).collect();
    let chunks = ggtts_core::pipeline::plan_story(&profile, &paragraphs).unwrap();
    let opts = ggtts_core::pipeline::RenderOptions::for_profile(&profile);
    at_16_bits(
        &ggtts_core::pipeline::render_story(engine.as_mut(), id, &chunks, &opts)
            .unwrap()
            .samples,
    )
}

/// Whether a front end delivers every language: each value sounds as the core's own render in that language does. The
/// first that does not is named. No two languages of the latent engine sound alike, so a value that is dropped, or
/// changed for another, is one of these.
fn delivers_every_language(front: &str, speaks: Speaks<'_>, core: Speaks<'_>) -> Result<(), String> {
    for language in std::iter::once(None).chain(LANGUAGES.iter().copied().map(Some)) {
        if speaks(language) != core(language) {
            return Err(format!("{front}: load.language {language:?} did not reach the engine"));
        }
    }
    Ok(())
}

/// A load document for the latent engine in a language.
fn latent_document(language: Option<&str>) -> String {
    let mut doc = serde_json::json!({"load": {"engine": "fake-latent"}});
    if let Some(l) = language {
        doc["load"]["language"] = l.into();
    }
    doc.to_string()
}

/// A render document of the core's own story (an empty salt), in a language for this read alone.
fn read_document(language: Option<&str>) -> String {
    let mut doc = serde_json::json!({"render": {"seed_salt": ""}});
    if let Some(l) = language {
        doc["render"]["read_language"] = l.into();
    }
    doc.to_string()
}

/// One front end's reads of [`STREAM_TEXT`] on one latent engine, loaded once in the first language: each read in the
/// language it gives, or in none, as 16-bit samples.
type Reads<'a> = &'a dyn Fn(Option<&str>, &[Option<&str>]) -> Vec<Vec<i16>>;

fn c_abi_reads(load: Option<&str>, reads: &[Option<&str>]) -> Vec<Vec<i16>> {
    let (doc, text) = (
        CString::new(latent_document(load)).unwrap(),
        CString::new(STREAM_TEXT).unwrap(),
    );
    let mut h = 0u64;
    let code = unsafe { ggtts_ffi::ggtts_load_opts(doc.as_ptr(), &mut h) };
    assert_eq!(code, 0, "c-abi {load:?}: {}", last_error());
    let _freed = Freed(h);
    let read = |language: &Option<&str>| {
        let doc = CString::new(read_document(*language)).unwrap();
        let (mut p, mut n, mut r) = (std::ptr::null_mut(), 0usize, 0u32);
        let null = std::ptr::null_mut();
        let code =
            unsafe { ggtts_ffi::ggtts_render_opts(h, text.as_ptr(), doc.as_ptr(), None, null, &mut p, &mut n, &mut r) };
        assert_eq!(code, 0, "c-abi {language:?}: {}", last_error());
        let samples = at_16_bits(unsafe { std::slice::from_raw_parts(p, n) });
        unsafe { ggtts_ffi::ggtts_pcm_free(p, n) };
        samples
    };
    reads.iter().map(read).collect()
}

fn python_reads(load: Option<&str>, reads: &[Option<&str>]) -> Vec<Vec<i16>> {
    use ggtts_py::core::LoadRequest;
    let req = LoadRequest {
        options: Some(latent_document(load)),
        ..Default::default()
    };
    let (handle, _) = ggtts_py::core::load(&req, &mut |_| {}).map_err(|e| e.1).unwrap();
    let read = |language: &Option<&str>| {
        let read = handle.render_with(STREAM_TEXT, None, Some(&read_document(*language)));
        at_16_bits(&read.map_err(|e| e.1).unwrap().0)
    };
    reads.iter().map(read).collect()
}

fn kotlin_reads(load: Option<&str>, reads: &[Option<&str>]) -> Vec<Vec<i16>> {
    use ggtts_ffi::kotlin;
    let h = Freed(kotlin::load(&latent_document(load), &kotlin::LoadArgs::default()).unwrap());
    let read = |language: &Option<&str>| {
        let read = kotlin::render_opts(h.0, STREAM_TEXT, Some(&read_document(*language)), None);
        at_16_bits(&read.unwrap().0)
    };
    reads.iter().map(read).collect()
}

/// `ggtts-render` reads once a process, so each read is a process of its own. One that gives the same flags again says
/// the same, and is not run again.
fn render_reads(story: bool, load: Option<&str>, reads: &[Option<&str>]) -> Vec<Vec<i16>> {
    let mut said: BTreeMap<Option<String>, Vec<i16>> = BTreeMap::new();
    let read = |language: &Option<&str>| {
        let said = said.entry(language.map(String::from));
        said.or_insert_with(|| render_speaks_in(story, load, *language)).clone()
    };
    reads.iter().map(read).collect()
}

/// A front end's one read on an engine loaded in a language.
fn speaks(reads: Reads<'_>, language: Option<&str>) -> Vec<i16> {
    reads(language, &[None]).remove(0)
}

/// `ggtts-render` in story mode, or its one-chunk mode at a seed, loaded in a language and reading in
/// another.
fn render_speaks_in(story: bool, load: Option<&str>, read: Option<&str>) -> Vec<i16> {
    let dir = scratch("language");
    let story_text = format!("{}\n{STREAM_TEXT}\n", ggtts_load::binding::STORY);
    std::fs::write(dir.join("b.txt"), story_text).unwrap();
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_ggtts-render"));
    cmd.args(["--engine", "fake-latent", "--log-level", "error", "--out", "o.flac"]);
    match story {
        true => cmd.args(["--story", "b.txt"]),
        false => cmd.args(["--text", STREAM_TEXT, "--seed", "3"]),
    };
    for (flag, language) in [("--language", load), ("--read-language", read)] {
        if let Some(l) = language {
            cmd.args([flag, l]);
        }
    }
    let out = cmd
        .current_dir(&dir)
        .env_remove("GGTTS_LOG_LEVEL")
        .env_remove("GGTTS_LOG_FORMAT")
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let mut flac = claxon::FlacReader::open(dir.join("o.flac")).unwrap();
    let samples = flac.samples().map(|s| s.unwrap() as i16).collect();
    let _ = std::fs::remove_dir_all(dir);
    samples
}

/// The core's one chunk at that seed.
fn core_speaks_one_chunk(language: Option<&str>) -> Vec<i16> {
    use ggtts_core::pipeline::{exact, render_plan, DurationJudge, Observers, Output, RenderOptions};
    let mut engine = latent_speaking(language);
    let mut opts = RenderOptions::for_profile(engine.profile());
    exact::options(&mut opts);
    let chunks = exact::chunks(STREAM_TEXT).unwrap();
    let (mut events, mut hooks) = (ggtts_core::trace::NullEvents, ggtts_core::hooks::Hooks::new());
    let obs = &mut Observers::new(&mut events, &mut hooks);
    let judge = &mut DurationJudge;
    let read = render_plan(
        engine.as_mut(),
        &chunks,
        &exact::seeds(3),
        judge,
        &opts,
        obs,
        Output::Whole,
    );
    at_16_bits(&read.unwrap().samples)
}

/// A book rendered by `ggtts-book render`'s parser and command, on the engine `loaded` gives for the parsed options.
fn book_speaks(
    args: &[&str],
    loaded: impl FnOnce(&ggtts_core::options::Load) -> Box<dyn ggtts_core::engine::Engine>,
) -> Vec<i16> {
    use ggtts_book::render::{render_command_options, LoadedEngine};
    let dir = scratch("book-language");
    let (book, out) = (dir.join("b.epub"), dir.join("out"));
    std::fs::write(&book, book_fixtures::nested().bytes()).unwrap();
    let mut all = vec![book.to_string_lossy().into_owned()];
    all.extend(["--out", out.to_str().unwrap(), "--engine", "fake-latent"].map(String::from));
    all.extend(args.iter().map(|a| a.to_string()));
    let (path, options) = ggtts_book::options::parse("render", &all, &|_| None).unwrap();
    render_command_options(&path, &options, || {
        Ok(LoadedEngine {
            engine: loaded(&options.load),
            files: Vec::new(),
            speaker: None,
        })
    })
    .unwrap();
    let mut chapters: Vec<PathBuf> = std::fs::read_dir(&out)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|x| x == "flac"))
        .collect();
    chapters.sort();
    assert!(!chapters.is_empty());
    let mut samples = Vec::new();
    for c in chapters {
        let mut flac = claxon::FlacReader::open(c).unwrap();
        samples.extend(flac.samples().map(|s| s.unwrap() as i16));
    }
    let _ = std::fs::remove_dir_all(dir);
    samples
}

/// #1391 AC1: every front end that carries `load.language` delivers each of its values, `yue` and `cmn` among them, and
/// the one that does not refuses it with its reason. The front ends are the table's, so a new one fails here until it is
/// one or the other. The option's own probe gives one value to an engine that refuses it; this one is heard.
#[test]
fn every_front_end_carries_every_language() {
    let cells = cells(TABLE, FRONT_ENDS).unwrap();
    let mut checked = Vec::new();
    for front in FRONT_ENDS.iter().map(|f| f.id) {
        let cell = cells[&(front.to_string(), "load.language".to_string())];
        if let Refused(why) = cell {
            assert!(!why.is_empty(), "{front}: load.language is refused with no reason");
            continue;
        }
        assert_eq!(cell, Carried, "{front}");
        let story = |l: Option<&str>| core_speaks(ggtts_load::binding::STORY, l);
        let heard = match front {
            "render-story" => delivers_every_language(front, &|l| render_speaks_in(true, l, None), &story),
            "render-text" => {
                delivers_every_language(front, &|l| render_speaks_in(false, l, None), &core_speaks_one_chunk)
            }
            "c-abi" => delivers_every_language(front, &|l| speaks(&c_abi_reads, l), &story),
            "python" => delivers_every_language(front, &|l| speaks(&python_reads, l), &story),
            "kotlin" => delivers_every_language(front, &|l| speaks(&kotlin_reads, l), &story),
            // The app runs on a phone: it hands its load document to the Kotlin binding whole, or it carries nothing.
            "android" => {
                let hands_over = code_only(&read(ANDROID_SEAM)).contains(ANDROID_HANDOVER[0]);
                delivers_every_language(front, &|l| speaks(&kotlin_reads, l.filter(|_| hands_over)), &story)
            }
            "book" => delivers_every_language(
                front,
                &|l| {
                    let args = l.map_or(vec![], |l| vec!["--language", l]);
                    book_speaks(&args, |load| {
                        ggtts_fake::scripted_with("fake-latent", &ggtts_fake::Settings::of(load)).unwrap()
                    })
                },
                &|l| book_speaks(&[], |_| latent_speaking(l)),
            ),
            new => panic!("{new}: load.language is Carried and no front end here renders with it"),
        };
        heard.unwrap();
        checked.push(front);
    }
    report(&format!(
        "languages: {} values heard on {}",
        LANGUAGES.len(),
        checked.join(", ")
    ));
}

/// Planted front ends: one that drops one value, one that takes `cmn` for `zh`, and one that swaps two. Each is caught
/// at the value it loses.
#[test]
fn a_front_end_that_loses_a_language_fails() {
    let core = |l: Option<&str>| core_speaks(ggtts_load::binding::STORY, l);
    type Loses = fn(&str) -> Option<&str>;
    let drops: Loses = |l| (l != "yue").then_some(l);
    let takes_for_zh: Loses = |l| Some(if l == "cmn" { "zh" } else { l });
    let swaps: Loses = |l| match l {
        "yue" => Some("cmn"),
        "cmn" => Some("yue"),
        _ => Some(l),
    };
    for (loses, value) in [(drops, "yue"), (takes_for_zh, "cmn"), (swaps, "yue")] {
        let e = delivers_every_language("planted", &|l| speaks(&c_abi_reads, l.and_then(loses)), &core).unwrap_err();
        assert_eq!(
            e,
            format!("planted: load.language Some({value:?}) did not reach the engine")
        );
    }
}

/// Whether a front end gives each read the language it asks for, on one loaded engine: every value, each followed by a
/// read that gives none and is in the load's language again. What each should sound like is the core's own render on an
/// engine loaded in that language. The first read that differs is named.
fn delivers_every_read_language(front: &str, reads: Reads<'_>, core: Speaks<'_>) -> Result<(), String> {
    let every: Vec<Option<&str>> = LANGUAGES.iter().flat_map(|l| [Some(*l), None]).collect();
    let few = vec![None, Some("zh"), None, Some("yue"), Some("auto"), None];
    for (load, asked) in [(None, every), (Some("cmn"), few)] {
        let heard = reads(load, &asked);
        assert_eq!(heard.len(), asked.len(), "{front}");
        for (i, (language, samples)) in asked.iter().zip(&heard).enumerate() {
            if *samples != core(language.or(load)) {
                return Err(format!(
                    "{front}: read {} of an engine loaded in {load:?} asked for render.read_language {language:?} and \
                     was not in {:?}",
                    i + 1,
                    language.or(load).unwrap_or("zh")
                ));
            }
        }
    }
    Ok(())
}

/// #1391 AC6: every front end that carries `render.read_language` delivers each of its values to a loaded engine, and a
/// read that gives none is in the load's language. The one that does not carry it refuses it with its reason. The
/// front ends are the table's, as in [`every_front_end_carries_every_language`].
#[test]
fn every_front_end_carries_every_language_of_a_read() {
    let cells = cells(TABLE, FRONT_ENDS).unwrap();
    let mut checked = Vec::new();
    for front in FRONT_ENDS.iter().map(|f| f.id) {
        let cell = cells[&(front.to_string(), "render.read_language".to_string())];
        if let Refused(why) = cell {
            assert!(
                !why.is_empty(),
                "{front}: render.read_language is refused with no reason"
            );
            continue;
        }
        assert_eq!(cell, Carried, "{front}");
        let story = |l: Option<&str>| core_speaks(ggtts_load::binding::STORY, l);
        let heard = match front {
            "render-story" => delivers_every_read_language(front, &|l, r| render_reads(true, l, r), &story),
            "render-text" => {
                delivers_every_read_language(front, &|l, r| render_reads(false, l, r), &core_speaks_one_chunk)
            }
            "c-abi" => delivers_every_read_language(front, &c_abi_reads, &story),
            "python" => delivers_every_read_language(front, &python_reads, &story),
            "kotlin" => delivers_every_read_language(front, &kotlin_reads, &story),
            // The app runs on a phone: it hands its render document to the Kotlin binding whole, or it carries nothing.
            "android" => {
                let hands_over = code_only(&read(ANDROID_SEAM)).contains(ANDROID_HANDOVER[1]);
                let reads = |l: Option<&str>, r: &[Option<&str>]| {
                    let handed: Vec<_> = r.iter().map(|r| r.filter(|_| hands_over)).collect();
                    kotlin_reads(l, &handed)
                };
                delivers_every_read_language(front, &reads, &story)
            }
            new => panic!("{new}: render.read_language is Carried and no front end here renders with it"),
        };
        heard.unwrap();
        checked.push(front);
    }
    report(&format!(
        "languages of a read: {} values heard on {}",
        LANGUAGES.len(),
        checked.join(", ")
    ));
}

/// Planted front ends: one that drops one value, one that takes `cmn` for `zh`, one that swaps two, and one that leaves a
/// read that gives none in the language of the read before it. Each is caught at the read it gets wrong.
#[test]
fn a_front_end_that_loses_the_language_of_a_read_fails() {
    let core = |l: Option<&str>| core_speaks(ggtts_load::binding::STORY, l);
    type Loses = fn(&mut Option<String>, Option<&str>) -> Option<String>;
    let drops: Loses = |_, l| l.filter(|l| *l != "yue").map(String::from);
    let takes_for_zh: Loses = |_, l| l.map(|l| if l == "cmn" { "zh" } else { l }.into());
    let swaps: Loses = |_, l| {
        l.map(|l| {
            match l {
                "yue" => "cmn",
                "cmn" => "yue",
                l => l,
            }
            .into()
        })
    };
    let keeps_the_last: Loses = |last, l| {
        *last = l.map(String::from).or(last.take());
        last.clone()
    };
    let at = |l: &str| 2 * LANGUAGES.iter().position(|x| *x == l).unwrap() + 1;
    for (loses, read, asked, want) in [
        (drops, at("yue"), Some("yue"), "yue"),
        (takes_for_zh, at("cmn"), Some("cmn"), "cmn"),
        (swaps, at("yue"), Some("yue"), "yue"),
        (keeps_the_last, 2, None, "zh"),
    ] {
        let reads = |load: Option<&str>, reads: &[Option<&str>]| {
            let mut last = None;
            let given: Vec<Option<String>> = reads.iter().map(|r| loses(&mut last, *r)).collect();
            c_abi_reads(load, &given.iter().map(Option::as_deref).collect::<Vec<_>>())
        };
        assert_eq!(
            delivers_every_read_language("planted", &reads, &core).unwrap_err(),
            format!(
                "planted: read {read} of an engine loaded in None asked for render.read_language {asked:?} and was not \
                 in {want:?}"
            )
        );
    }
}

/// The engine registry (`ggtts_core::engines`) is the one list every front end loads from: a registered scripted
/// engine loads on each, a registered model engine is never refused as unknown, and a name that is not registered
/// is refused on each with a message that lists every registered engine. An engine added to the registry alone is
/// therefore known to the C ABI, Python, Kotlin and `ggtts-render` with no other list to edit.
#[test]
fn every_front_end_knows_every_registered_engine() {
    use ggtts_core::engines::{names, REGISTRY};
    // What a front end said when asked for `engine`: `Ok` when it loaded.
    fn c_abi(doc: &str) -> Result<(), String> {
        let doc = CString::new(doc).unwrap();
        let mut h = 0u64;
        match unsafe { ggtts_ffi::ggtts_load_opts(doc.as_ptr(), &mut h) } {
            0 => {
                let _freed = Freed(h);
                Ok(())
            }
            _ => Err(last_error()),
        }
    }
    fn python(doc: &str) -> Result<(), String> {
        use ggtts_py::core::{load, LoadRequest};
        let req = LoadRequest {
            options: Some(doc.to_string()),
            ..Default::default()
        };
        load(&req, &mut |_| {}).map(|_| ()).map_err(|e| e.1)
    }
    fn kotlin(doc: &str) -> Result<(), String> {
        use ggtts_ffi::kotlin;
        kotlin::load(doc, &kotlin::LoadArgs::default())
            .map(|h| {
                let _freed = Freed(h);
            })
            .map_err(|e| e.1)
    }
    fn render(engine: &str, model: Option<&str>) -> Result<(), String> {
        let dir = scratch("registry");
        let mut args = vec![
            "--engine",
            engine,
            "--log-level",
            "error",
            "--text",
            "你好。",
            "--out",
            "o.flac",
        ];
        if let Some(model) = model {
            args.extend(["--model", model, "--offline"]);
        }
        let out = Command::new(env!("CARGO_BIN_EXE_ggtts-render"))
            .args(args)
            .current_dir(&dir)
            .env_remove("GGTTS_LOG_LEVEL")
            .env_remove("GGTTS_LOG_FORMAT")
            .output()
            .unwrap();
        if out.status.success() {
            Ok(())
        } else {
            Err(String::from_utf8_lossy(&out.stderr).into_owned())
        }
    }
    type Front = (&'static str, fn(&str) -> Result<(), String>);
    let bindings: [Front; 3] = [("c-abi", c_abi), ("python", python), ("kotlin", kotlin)];

    for row in REGISTRY {
        let name = row.name;
        if row.scripted {
            let doc = format!(r#"{{"load": {{"engine": "{name}"}}}}"#);
            for (front, load) in bindings {
                load(&doc).unwrap_or_else(|e| panic!("{front}: {name} did not load: {e}"));
            }
            render(name, None).unwrap_or_else(|e| panic!("ggtts-render: {name} did not render: {e}"));
        } else {
            // A model file that is not there: the engine is known, and what is refused is the file or the build.
            let doc = format!(r#"{{"load": {{"engine": "{name}", "model": "no-such-model.gguf", "offline": true}}}}"#);
            for (front, load) in bindings {
                let err = load(&doc).expect_err("a model engine with no model file");
                assert!(!err.contains("unknown engine"), "{front}: {name}: {err}");
                assert!(!err.contains("must be one of"), "{front}: {name}: {err}");
            }
            let err = render(name, Some("no-such-model.gguf")).expect_err("a model engine with no model file");
            assert!(!err.contains("unknown engine"), "ggtts-render: {name}: {err}");
            assert!(!err.contains("must be one of"), "ggtts-render: {name}: {err}");
        }
    }

    // A name that is no engine: every front end refuses it, and the refusal lists the registry.
    let doc = r#"{"load": {"engine": "no-such-engine"}}"#;
    let mut refusals: Vec<(&str, String)> = bindings
        .iter()
        .map(|(front, load)| (*front, load(doc).expect_err("an unregistered engine")))
        .collect();
    refusals.push((
        "ggtts-render",
        render("no-such-engine", None).expect_err("an unregistered engine"),
    ));
    for (front, err) in &refusals {
        for name in names() {
            assert!(err.contains(name), "{front}: the refusal does not list {name}: {err}");
        }
    }
    // What each front end offers is the registry, no more and no less. The bindings offer `load.engine`'s values
    // in the schema the library states (the Kotlin demo and the Flutter app read their lists from it).
    let schema: serde_json::Value = serde_json::from_str(
        unsafe { CStr::from_ptr(ggtts_ffi::ggtts_options_schema()) }
            .to_str()
            .unwrap(),
    )
    .unwrap();
    let engine = &schema["properties"]["load"]["properties"]["engine"];
    let listed = |v: &serde_json::Value| -> Vec<String> {
        v.as_array()
            .unwrap()
            .iter()
            .map(|n| n.as_str().unwrap().to_string())
            .collect()
    };
    let mut offered = vec!["auto".to_string()];
    offered.extend(names().iter().map(|n| n.to_string()));
    assert_eq!(listed(&engine["enum"]), offered, "the schema's load.engine values");
    assert_eq!(
        listed(&engine["x-ggtts-engines"]["model"]),
        ggtts_core::engines::model_engines(),
        "the schema's model engines"
    );
    let scripted: Vec<&str> = REGISTRY.iter().filter(|r| r.scripted).map(|r| r.name).collect();
    assert_eq!(
        listed(&engine["x-ggtts-engines"]["scripted"]),
        scripted,
        "the schema's scripted engines"
    );
    // ggtts-render --version lists the model engines a build with engines carries, and no others.
    let version = Command::new(env!("CARGO_BIN_EXE_ggtts-render"))
        .arg("--version")
        .output()
        .unwrap();
    let version = String::from_utf8_lossy(&version.stdout).into_owned();
    let versioned: Vec<&str> = version
        .lines()
        .filter_map(|l| l.strip_prefix("engine "))
        .filter_map(|l| l.split_whitespace().next())
        .collect();
    if cfg!(feature = "ggml") {
        assert_eq!(versioned, ggtts_core::engines::model_engines(), "{version}");
    } else {
        assert!(versioned.is_empty(), "{version}");
    }

    // The positional load, where the name is not checked against the options table first: the registry's own
    // refusal, word for word.
    let name = CString::new("no-such-engine").unwrap();
    let mut h = 0u64;
    let code = unsafe {
        ggtts_ffi::ggtts_load(
            name.as_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            std::ptr::null(),
            0,
            &mut h,
        )
    };
    assert_ne!(code, 0);
    assert!(
        last_error().contains(&ggtts_core::engines::unknown("no-such-engine")),
        "{}",
        last_error()
    );
    eprintln!(
        "conformance: {} registered engines known to {} front ends",
        REGISTRY.len(),
        refusals.len()
    );
}
