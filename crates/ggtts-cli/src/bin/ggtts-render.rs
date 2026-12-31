//! ggtts-render: text in, FLAC out.
//!
//! ```text
//! ggtts-render [--model M.gguf] [--codec C.gguf] [--offline] --out x.flac [--engine auto|qwen3-tts|kitten-tts-2|voxcpm|fake]
//!              [--threads N] [--device cpu|cuda] [--trace trace.jsonl [--trace-level 1|2]] [--timing-report FILE] [--voice REF.json] [--speaker NAME]
//!              [--instruction TEXT] [--steer FILE [--steer-scale X] [--steer-layers LIST [--steer-scales LIST]]]
//!              [--stream FILE|- [--stream-raw | --stream-level-seconds S] [--stream-format wav|s16le]] (--text "..." [--seed S] | --story story.txt)
//!              [--instrument NAME[,KEY=VALUE]...]... [--instruments FILE.yaml] [--require NAME]...
//!              [--instrument-device cpu|cuda|auto] [--on-instrument-error continue|abort] [--instrument-timeout S] [--report DIR] [--run ID]
//! ```
//!
//! **Model files.** A path given with `--model` or `--codec` is used as it is. A file not given is the engine's
//! default (`ggtts_models`): Qwen3-TTS's talker and codec, pinned by sha256, downloaded into the per-user cache
//! (`GGTTS_CACHE_DIR` overrides where) the first time and verified before use. With no `--model` the engine is
//! qwen3-tts. `--offline` never downloads: a default file not already in the cache is an error naming its URL.
//!
//! `--voice` is a reference voice for an engine that clones one; an engine that does not ignores it.
//! `--speaker` selects a named Qwen3-TTS speaker (for example `hk_voice_343`); it is refused for other engines.
//! Without it the speaker is the model's default: `hk_cantonese_speaker` for a model that has it, otherwise the first
//! of its speakers in alphabetical order (`hk_voice_343` for the released models). An unknown speaker is an error.
//! `--instruction` is a natural-language style instruction (for example "Speak slowly and softly"), placed before the
//! prompt as the reference runtime places it. A Qwen3-TTS custom_voice checkpoint of 1.7B or a voice_design
//! checkpoint takes one; any other checkpoint, and any other engine, refuses it before rendering. An empty
//! instruction is no instruction: the output is the same as without the flag.
//! `--threads` is the CPU threads asked for; unset, the device profile's (`--profile`, `auto` by default: 4 on
//! Android and CUDA, a desktop CPU's performance cores up to 8). Before each graph the count is capped at the CPUs this process
//! may use now, re-read at most every 100 ms, and the first time the cap lowers it ggtts says so once on stderr.
//! On Windows the cap sees only the processor count, not affinity or job objects.
//! `--steer FILE` adds vectors to the Qwen3-TTS talker's hidden state at the output of chosen layers
//! (`docs/steering.md`). The file is safetensors with one F32 vector per layer, named `talker.layer.<i>`.
//! `--steer-scale X` multiplies every vector (default 1.0); `--steer-layers 23,24,25` applies only those layers of the
//! file (default: every layer in it). Any other engine refuses `--steer`, and every report and trace header records
//! the file's sha256, the layers and the scale.
//! `--engine auto` (the default) picks the engine from the model's `general.architecture`. `--text` renders one
//! request at one seed (default 20260905). `--story` reads a story file (title line, then one paragraph per line)
//! and renders it on the core's story path. On both, `--trace` writes a complete ggtts-trace/3 event stream;
//! tracing is read-only, so the FLAC is the same with or without it. Engines need the `ggml` feature (and
//! `--device cuda` the `cuda` feature); without it only `--version` and the fake engine work.
//!
//! `--stream` writes the audio as it is produced, to a file or `-` for stdout, as a WAV of unknown length (the
//! default) or raw s16le after a one-line header. A story streams chunk by chunk, each piece as soon as its chunk
//! is kept. Which stream:
//!
//! * **To listen: `--stream`.** Levelled with the level step's own rule: one gain, set from at least the first
//!   `--stream-level-seconds` of audio (default `stream::DEFAULT_HOLD_S`, 5 s; 0 takes the first chunk alone), and
//!   kept for the rest of the read (`stream::StreamLevel`). Audio is held back until that much is in hand, so a hold
//!   longer than the first chunk delays first audio; one no longer than the first chunk costs nothing. Its loudness
//!   is close to the FLAC's but not equal: the FLAC's gain is computed over the whole read, known only after the last
//!   chunk.
//! * **To check parity: `--stream --stream-raw`.** The pieces before the level step, bit-exact to the batch read
//!   before its level step; applying the FLAC's gain (printed on stderr at the end) gives the FLAC's samples.
//!
//! `--out` is optional with `--stream` and still writes the levelled FLAC. A `--text` render's FLAC has no level step,
//! and its stream is levelled as a story's is, so `--text --stream --stream-raw` holds the FLAC's samples.
//!
//! `--engine fake` renders with the fake engine (a tone per chunk, no model), so the pipeline and the stream can be
//! run end to end without one. `--model` is not needed for it.
//!
//! The instrument flags (see `ggtts_instruments::config`) run instruments on the finished render, which needs
//! `--out`. Each runs in its own process, with its own log, a timeout and a crash boundary, and is passed the run's
//! identity (`--run`, default the output's name and the time) and the render's (the output's name). The report goes
//! to `--report` (default: the output's name with `.report`): one envelope per instrument, merged into `report.json`,
//! `.md` and `.html`, plus `run.log`. An unknown instrument is refused before rendering. The exit is 0 when the FLAC
//! is written and every `--require`d instrument is ok, 3 when the FLAC is written but the measurement is INCOMPLETE,
//! and 2 when the render failed. `--on-instrument-error abort` skips the instruments after a failure; it never
//! changes the FLAC or the exit code.

use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Instant;

use ggtts_core::capabilities::Capabilities;
use ggtts_core::engine::Codes;
use ggtts_core::engine::Engine;
use ggtts_core::flac::write_flac;
use ggtts_core::hooks::Hooks;
use ggtts_core::logging::{Format as LogFormat, Level as LogLevel, Settings as LogSettings};
use ggtts_core::options::{self, Descriptor, Options, Refusal, Section};
use ggtts_core::pipeline::DrawRecord;
use ggtts_core::pipeline::{
    plan_story, render_plan, DurationJudge, Judge, Observers, Output, RenderError, SeedSource, StorySeeds, StreamMode,
    StreamPiece,
};
use ggtts_core::stream::{Container, StreamWriter};
use ggtts_core::text::read_text;
use ggtts_core::trace::{emit_header, Event, Events, Header, JsonlEvents, NullEvents};

/// Publish complete bytes without replacing an existing artifact or exposing a partial file.
fn publish_layer_stats(path: &Path, bytes: &[u8]) -> Result<(), String> {
    use std::io::Write;
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    for nonce in 0..1000u32 {
        let tmp = parent.join(format!(".ggtts-layer-stats-{}-{nonce}.tmp", std::process::id()));
        let mut file = match std::fs::OpenOptions::new().write(true).create_new(true).open(&tmp) {
            Ok(f) => f,
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(format!("--layer-stats: {e}")),
        };
        let written = file.write_all(bytes).and_then(|_| file.sync_all());
        drop(file);
        let result = written.and_then(|_| std::fs::hard_link(&tmp, path));
        let _ = std::fs::remove_file(&tmp);
        return result.map_err(|e| format!("--layer-stats {}: {e}", path.display()));
    }
    Err("--layer-stats: could not allocate a temporary file".into())
}

/// A page is published last: an orphan companion is not a completed page.
fn feedback_companion(path: &Path) -> std::path::PathBuf {
    let mut name = path.as_os_str().to_os_string();
    name.push(".provenance.json");
    name.into()
}

fn publish_feedback(page: &Path, html: &[u8], companion: &[u8]) -> Result<(), String> {
    let sidecar = feedback_companion(page);
    publish_layer_stats(&sidecar, companion).map_err(|e| format!("--feedback-page: {e}"))?;
    if let Err(e) = publish_layer_stats(page, html) {
        // Only the sidecar created by this call is removed on ordinary failure.
        let _ = std::fs::remove_file(&sidecar);
        return Err(format!("--feedback-page: {e}"));
    }
    Ok(())
}

/// One `ggtts-codes/1` line: a chunk's kept draw and its codec tokens, frame-major (`codes[f * codebooks + c]`), with
/// the `frames`, `codebooks` and `codes` keys the decode example reads (`examples/decode.rs`). `docs/codes.md`.
fn write_codes_line(
    w: &mut dyn std::io::Write,
    engine: &str,
    chunk: usize,
    draw: &DrawRecord,
    codes: &Codes,
) -> std::io::Result<()> {
    let line = serde_json::json!({
        "format": "ggtts-codes/1",
        "engine": engine,
        "chunk": chunk,
        "draw": draw.draw,
        "seed": draw.seed,
        "frames": codes.n_frames(),
        "codebooks": codes.codebooks,
        "codes": codes.frames,
    });
    writeln!(w, "{line}")
}

// The pipeline ends before a held stream is flushed. Delay the trace end marker until the CLI has recorded
// the actual first write; readers stop at that marker.
struct DeferredEnd<'a> {
    inner: &'a mut dyn Events,
    end: Option<(u64, f64)>,
}

impl Events for DeferredEnd<'_> {
    fn level(&self) -> u8 {
        self.inner.level()
    }
    fn emit(&mut self, event: Event<'_>) {
        if let Event::End { frames, seconds } = event {
            self.end = Some((frames, seconds));
        } else {
            self.inner.emit(event);
        }
    }
}

#[path = "../benchmark.rs"]
mod benchmark;
#[path = "../gguf_arch.rs"]
mod gguf_arch;

const BINARY: &str = "ggtts-render";

#[derive(Default)]
struct StreamTiming {
    first_audio_ms: Option<u128>,
    writes: u64,
    write_ns: u128,
}

impl StreamTiming {
    /// An empty PCM piece is not audio, even if a container could write a header for it.
    fn write<W: std::io::Write>(
        &mut self,
        writer: &mut StreamWriter<W>,
        samples: &[f32],
        rate: u32,
        render_start: Instant,
    ) -> std::io::Result<()> {
        let first = (!samples.is_empty() && self.first_audio_ms.is_none()).then(|| render_start.elapsed().as_millis());
        let start = Instant::now();
        writer.write(samples, rate)?;
        self.write_ns += start.elapsed().as_nanos();
        self.writes += 1;
        if self.first_audio_ms.is_none() && first.is_some() {
            self.first_audio_ms = first;
        }
        Ok(())
    }
}
const USAGE: &str = "usage: ggtts-render [--model M.gguf] [--codec C.gguf] [--offline] --out x.flac \
[--engine auto|qwen3-tts|kitten-tts-2|voxcpm|fake] [--threads N (capped at the CPUs allowed)] [--profile auto|android-gpu|android-cpu|desktop-cuda|desktop-cpu] [--device cpu|cuda] [--trace FILE [--trace-level 1|2]] [--codes FILE] [--feedback-page FILE] [--voice REF] [--kitten-full-head] [--speaker NAME] [--instruction TEXT] \
[--temperature X] [--top-k N] [--top-p X] [--repetition-penalty X] [--subtalker-temperature X] [--subtalker-top-k N] \
[--subtalker-top-p X] [--subtalker-speculate 1|2|4|8] [--subtalker-draft-offsets FILE] [--subtalker-draft-tree FILE] [--subtalker-threads N] [--decoder-threads N] [--cpu-threadpool per_compute|persistent] [--max-frames N | --max-audio-s S] [--flow-steps N] [--flow-guidance X] [--language auto|en|ru|zh|ja|ko|de|fr|es|it|pt|yue|cmn] [--codec-runtime ggml|litert-cpu|litert-gpu|litert-gpu-fp16 [--codec-litert FILE]] [--file ROLE=PATH]... \
[--steer FILE [--steer-scale X] [--steer-layers LIST [--steer-scales LIST]]] [--layer-stats FILE [--layer-stats-layers LIST]] \
[--stream FILE|- [--stream-raw | --stream-level-seconds S] [--stream-format wav|s16le]] [--read-language auto|en|ru|zh|ja|ko|de|fr|es|it|pt|yue|cmn] (--text TEXT [--seed S] | --story FILE [--seed-salt S] [--edge-s X] [--chunk-ceiling N] [--first-chunk-ceiling N] [--split-at-sentence-end | --no-split-at-sentence-end] [--live-plan | --no-live-plan] [--pause-holds | --no-pause-holds] [--anchor | --no-anchor] [--anchor-clip FILE] [--anchor-out FILE] [--max-read-s S] [--max-gap-s S] [--max-first-audio-s S] [--rtf-tie F] [--redraw N [--judge asr-qwen,model=DIR]]) [--scheduler auto|sequential|overlapped|batched] [--batch-decode auto|whole|carried] [--stream-unit chunk|frame] \
[--instrument NAME[,KEY=VALUE]...]... [--instruments FILE] [--require NAME]... \
[--instrument-device cpu|cuda|auto] [--on-instrument-error continue|abort] [--instrument-timeout S] [--report DIR] [--run ID] \
[--log-level error|warn|info|debug|trace] [--log-format text|json] [--timing-report FILE [--timing-version 2|3]] [--duration-report FILE]\n       ggtts-render --models\n       ggtts-render --configure [--profile P] [--device cpu|cuda] [--offline] [--log-format text|json]\n       ggtts-render --benchmark [--model NAME] [--device cpu|cuda] [--threads N] [--offline]\n       ggtts-render --version";

/// Which stream to ask for, printed by `--help`.
const STREAMS: &str = concat!(
    "streams:\n",
    "  --stream FILE|-             to listen: levelled as it is produced, with one gain set from the first\n",
    "                              5 s of audio (held back until then)\n",
    "  --stream-level-seconds S    how much audio sets that gain: more is closer to the FLAC's loudness,\n",
    "                              less is earlier first audio; 0 = the first chunk alone (default 5)\n",
    "  --stream FILE --stream-raw  for parity checks: before the level step, bit-exact to the batch read;\n",
    "                              the FLAC is it times the gain printed at the end\n",
    "  --stream-format wav|s16le   wav (default: plays as it arrives) or raw s16le after a one-line header",
);

/// What `--help` says about the default model files.
const MODELS_HELP: &str =
    "\nmodel files: a path given with --model or --codec is used as it is. A file not given is the engine's \
default, pinned by sha256 and downloaded once into the per-user cache (GGTTS_CACHE_DIR overrides where). With no \
--model the engine is qwen3-tts and the speaker hk_voice_343. --model NAME names a released model instead of a path, \
downloaded and verified the same way; --models lists the names, with size, licence and whether each is cached. A \
file whose name is a model's name is given as ./NAME. --offline never downloads.";

const CONFIGURE_HELP: &str = "\nconfigure: --configure sets this install up for this device once. It picks the device profile (auto from the \
platform, or the one --profile names), downloads the files that profile renders with that the cache lacks (never with \
--offline), and saves the choice in the cache root (GGTTS_CACHE_DIR overrides where), so every later render with no --profile \
uses it. --profile auto \
on a render picks from the platform again; an option given explicitly still wins. --log-format json prints the \
report as JSON.";

/// `--configure` (#830): [`ggtts_load::profile::configure`], the step every front end runs, on this command line's
/// options. The lines to print: the report as text, or as one line of JSON with `--log-format json`.
fn configure(args: &[String], env: &dyn Fn(&str) -> Option<String>) -> Result<Vec<String>, String> {
    let rest: Vec<String> = args.iter().filter(|a| *a != "--configure").cloned().collect();
    let o = options_from(&rest, env).map_err(|r| refusal_message(&r, &rest))?;
    let req = ggtts_load::profile::Configure::from_options(&o).map_err(|(_, m)| m)?;
    let report = ggtts_load::profile::configure(&req, &ggtts_models::Http::default(), &mut |m: &str| eprintln!("{m}"))?;
    Ok(if o.observe.log_format.as_deref() == Some("json") {
        vec![report.to_string()]
    } else {
        ggtts_load::profile::configure_lines(&report)
    })
}

/// `--benchmark` (#1477): [`benchmark::run`] on this command line's options.
fn run_benchmark(args: &[String], env: &dyn Fn(&str) -> Option<String>) -> Result<(), String> {
    let rest = benchmark::arguments(args)?;
    let o = options_from(&rest, env).map_err(|r| refusal_message(&r, &rest))?;
    benchmark::run(&rest, &o, &cache_for(&o)?)
}

/// The engine a render with no `--model` uses: the one whose default files `ggtts_models` pins.
const DEFAULT_ENGINE: &str = "qwen3-tts";

/// Where `--help` says the script instruments are found.
const INSTRUMENTS_HELP: &str = "\ninstruments: --instrument NAME runs a shipped instrument on the finished render \
(instruments/instruments.yaml lists them).\nScript (Python) instruments are found in the instruments/ directory next to \
ggtts-render (a release archive), or the nearest one above it (a source checkout); GGTTS_INSTRUMENTS_DIR overrides \
that.\nThey need Python 3.8 or later: GGTTS_PYTHON, else python3 (python on Windows) on PATH.";

/// Whether `ggtts-render` takes a row's flags: every row but the book section's, which are `ggtts-book`'s.
fn accepts(d: &Descriptor) -> bool {
    d.section != Section::Book
}

/// The options a command line gives, over the environment's: [`Options::from_args`] laid on [`Options::from_env`]
/// (`env` reads one variable), so a flag wins over its variable, and a variable whose flag is given is not read at all
/// (an unusable `GGTTS_LOG_LEVEL` does not stop `--log-level info`). Every flag is the table's (`options::TABLE`): a
/// spelling it does not have, or a `ggtts-book` flag, is refused as not an option.
fn options_from(args: &[String], env: &dyn Fn(&str) -> Option<String>) -> Result<Options, Refusal> {
    let first_refused = options::walk_args(args)
        .into_iter()
        .find(|a| !a.row.is_some_and(accepts));
    if let Some(a) = first_refused {
        return Err(Refusal {
            key: a.flag.to_string(),
            message: NOT_AN_OPTION.into(),
        });
    }
    let flags = Options::from_args(args)?;
    let given = |name: &str| {
        options::TABLE
            .iter()
            .any(|d| d.env == Some(name) && flags.marks.sources.contains_key(&d.key()))
    };
    let environment = Options::from_env(&|name| if given(name) { None } else { env(name) })?;
    environment.layer(flags)
}

/// The value given for the option `key` on the command line: the last of its flags' values, unchecked.
fn given_text<'a>(args: &'a [String], key: &str) -> Option<&'a str> {
    options::walk_args(args)
        .into_iter()
        .rev()
        .filter(|a| a.row.is_some_and(|d| d.key() == key))
        .find_map(|a| a.value)
}

/// What [`Options::from_args`] says of a spelling the table does not have.
const NOT_AN_OPTION: &str = "is not an option";

/// Whether the usage follows a refusal on stderr: only after those `ggtts-render`'s own parser made before #289 (an
/// unknown flag, a missing value, and the values it checked itself). The rest were refused after the command line
/// was read, with no usage, and still are.
fn shows_usage(r: &Refusal) -> bool {
    let Some(d) = options::descriptor(&r.key).filter(|_| r.message != NOT_AN_OPTION) else {
        return true;
    };
    if r.message.ends_with(" needs a value") {
        return true;
    }
    if r.message.starts_with("needs ") {
        return false;
    }
    matches!(
        d.name,
        "seed" | "trace_level" | "speaker" | "steer_scale" | "steer_layers" | "stream_level_seconds" | "threads"
    )
}

/// Whether a refusal is about the logging options, which `ggtts-render` reports as a logging configuration error.
fn is_logging(r: &Refusal) -> bool {
    r.key == "observe.log_level" || r.key == "observe.log_format"
}

/// A refusal in the words `ggtts-render` has always used for it, so a script matching an error still matches.
/// Anything it had no words for reads as the flag and the table's reason.
fn refusal_message(r: &Refusal, args: &[String]) -> String {
    let d = match options::descriptor(&r.key) {
        Some(d) if r.message != NOT_AN_OPTION => d,
        _ => return format!("invalid argument: {}", r.key),
    };
    let flag = d.flags.first().copied().unwrap_or(d.name);
    if r.message.ends_with(" needs a value") {
        return r.message.clone();
    }
    if let Some(needed) = r.message.strip_prefix("needs ") {
        return match d.name {
            "steer_scale" | "steer_layers" => "--steer-scale and --steer-layers need --steer".into(),
            "trace_level" => "--trace-level requires --trace".into(),
            _ => {
                let spelled = options::descriptor(needed).and_then(|n| n.flags.first().copied());
                format!("{flag} needs {}", spelled.unwrap_or(needed))
            }
        };
    }
    let text = given_text(args, &r.key).unwrap_or_default();
    let number = text.parse::<f64>().is_ok();
    match d.name {
        "text" => "text is empty".into(),
        "instrument_timeout" => "--instrument-timeout: must be a positive number of seconds".into(),
        "seed" => "--seed needs an integer".into(),
        "trace_level" => "--trace-level must be 1 or 2".into(),
        "speaker" => "--speaker must not be empty".into(),
        "threads" if text.parse::<i64>().is_err() => "--threads needs an integer".into(),
        "steer_scale" if number => "--steer-scale must be a finite number".into(),
        "steer_scale" => "--steer-scale needs a number".into(),
        "steer_layers" => format!("--steer-layers: {}", r.message),
        "stream_level_seconds" if number => "--stream-level-seconds must be 0 or more".into(),
        "stream_level_seconds" => "--stream-level-seconds needs a number of seconds".into(),
        "device" => format!("--device must be cpu or cuda, not {text}"),
        "stream_format" => format!("--stream-format must be wav or s16le, not {text}"),
        "log_level" => "log level must be error, warn, info, debug or trace".into(),
        "log_format" => "log format must be text or json".into(),
        "on_instrument_error" => format!("--on-instrument-error: {text:?} is not continue or abort"),
        "instrument_device" => format!("instrument device must be cpu, cuda or auto, not {text:?}"),
        _ => format!("{flag}: {}", r.message),
    }
}

/// The log settings the options ask for: `observe.log_level` (unset is info) and `observe.log_format` (unset is
/// text). Both are values the table has already checked.
fn log_settings(o: &Options) -> LogSettings {
    LogSettings {
        level: o
            .observe
            .log_level
            .as_deref()
            .and_then(LogLevel::parse)
            .unwrap_or(LogLevel::Info),
        format: match o.observe.log_format.as_deref() {
            Some("json") => LogFormat::Json,
            _ => LogFormat::Text,
        },
    }
}

/// The engine's log events (target `ggtts`, #865) on stderr at `--log-level`, in `--log-format`, beside this command's
/// own records: a read's start, pieces and end (the events a binding's read logs, `ggtts_load::log::ReadLog`) and the
/// engine's notices. The level is the same one setting every front end takes (`ggtts_load::log::set_level`).
fn install_engine_log(log: LogSettings) {
    use tracing_subscriber::layer::SubscriberExt;
    use tracing_subscriber::Layer;
    ggtts_load::log::set_level(log.level);
    let layer = ggtts_core::logging::stderr_layer(log.format).with_filter(ggtts_load::log::filter());
    let _ = tracing::subscriber::set_global_default(tracing_subscriber::registry().with(layer));
}

/// The settings to report a refused command line in: the log format it asked for (its last `--log-format`, else
/// `GGTTS_LOG_FORMAT`) when that is json, else text.
fn refusal_settings(args: &[String], env: &dyn Fn(&str) -> Option<String>) -> LogSettings {
    let variable = options::descriptor("observe.log_format").and_then(|d| d.env);
    let format = given_text(args, "observe.log_format")
        .map(str::to_string)
        .or_else(|| variable.and_then(env));
    LogSettings {
        level: LogLevel::Error,
        format: if format.as_deref() == Some("json") {
            LogFormat::Json
        } else {
            LogFormat::Text
        },
    }
}

/// Why `--text` refuses `--stream-level-seconds`.
const TEXT_HOLD: &str = "--stream-level-seconds (output.stream_level_seconds): --text renders one chunk, and the \
stream levels it by its own gain whatever the hold; give it with --story";

#[cfg(feature = "ggml")]
fn qwen_voice(a: &Options) -> Result<ggtts_qwen3_tts::engine::Voice, String> {
    let device = a.load.device.as_deref().unwrap_or("cpu");
    let mut voice = ggtts_qwen3_tts::engine::Voice {
        device: ggtts_qwen3_tts::cpu::Device::parse(device)
            .ok_or(format!("--device must be cpu or cuda, not {device}"))?,
        // --trace is the pipeline event stream on --text and --story alike, never the engine's step-only file.
        trace: None,
        ..Default::default()
    };
    if let Some(speaker) = &a.load.speaker {
        voice.speaker.clone_from(speaker);
    }
    ggtts_load::Tuning::of(&a.load).apply(&mut voice);
    Ok(voice)
}

/// The engine for a model, by architecture name. One arm per engine; an engine left out of the build is reported,
/// not hidden.
fn load_engine(name: &str, a: &Options, model: &Path) -> Result<Box<dyn Engine>, String> {
    let threads = a.load.threads.unwrap_or(4);
    // The files the engine's registry row requires, refused by role before anything is opened.
    #[cfg(feature = "ggml")]
    {
        let missing = ggtts_core::engines::row(name).and_then(|row| {
            let given = a.load.files_given(row).unwrap_or_default();
            // The model's own path is this function's argument: a release resolved it.
            row.first_missing(|role| {
                given.iter().any(|(r, _)| r == role) || row.role(role).is_some_and(|r| r.option == "model")
            })
        });
        if let Some(missing) = missing {
            return Err(missing);
        }
    }
    match name {
        #[cfg(feature = "ggml")]
        "qwen3-tts" => {
            let codec = a.load.codec.as_ref().ok_or("no codec file")?;
            let voice = qwen_voice(a)?;
            // A checkpoint that takes no instruction refuses one while loading, before anything is rendered.
            let e = ggtts_qwen3_tts::engine::Qwen3Tts::load_with_reference(
                model,
                codec,
                threads,
                voice,
                a.render.instruction.as_deref(),
                a.load.voice.as_deref(),
            )
            .map_err(|e| e.to_string())?;
            // Steering the talker cannot take (a layer out of range, a vector of the wrong length) is refused here,
            // before anything is rendered.
            if let Some(s) = &a.render.steering {
                e.check_steer(s).map_err(|e| format!("--steer: {e}"))?;
            }
            Ok(Box::new(e))
        }
        // Kitten-TTS 2: --model is the LM GGUF, --codec the S3Gen GGUF, --voice the reference (`ggtts-kitten prepare`).
        #[cfg(feature = "ggml")]
        "kitten-tts-2" => {
            let codec = a.load.codec.as_ref().ok_or("no codec file")?;
            let voice = a.load.voice.as_ref().ok_or("no voice file")?;
            let device = match a.load.device.as_deref().unwrap_or("cpu") {
                "cuda" => ggtts_kitten::backend::Device::Cuda,
                _ => ggtts_kitten::backend::Device::Cpu,
            };
            ggtts_kitten::engine::KittenEngine::open(model, codec, voice, threads as usize, device).map(|mut e| {
                e.full_head = a.load.kitten_full_head;
                Box::new(e) as Box<dyn Engine>
            })
        }
        // VoxCPM 1.5 and VoxCPM2: --model is the one GGUF, which holds the language models, the flow head and the VAE.
        // --codec, when given, is a second VoxCPM GGUF whose audio decoder is used in place of that file's.
        #[cfg(feature = "ggml")]
        "voxcpm" => ggtts_load::load_voxcpm(&a.load, model),
        #[cfg(not(feature = "ggml"))]
        name if ggtts_core::engines::row(name).is_some_and(|r| !r.scripted) => {
            let _ = (threads, model, &a.load.voice);
            Err("this build has no engines: rebuild with --features ggml".into())
        }
        other => match ggtts_fake::scripted_with(other, &ggtts_fake::Settings::of(&a.load)) {
            Some(e) => Ok(e),
            None => Err(ggtts_core::engines::unknown(other)),
        },
    }
}

/// The model files a render of engine `name` uses, in the order of its command-line paths (`--model`, `--codec`,
/// `--voice`). A given path is used as it is. A path not given is the engine's pinned default, from the cache,
/// downloaded first when missing (never with `--offline`). Fills the paths in `a`, and the default speaker when the
/// talker is the default one and no `--speaker` was given.
fn resolve_models(a: &mut Options, name: &str, log: LogSettings) -> Result<Vec<ggtts_models::ModelFile>, String> {
    let options = a.clone();
    resolve_models_with(
        a,
        name,
        log,
        cfg!(feature = "ggml"),
        &|| cache_for(&options),
        &ggtts_models::Http::default(),
        &mut std::io::stderr(),
    )
}

/// The model cache: `load.cache_dir` (`GGTTS_CACHE_DIR`, read through the table) when set, else the platform's
/// per-user cache.
fn cache_for(a: &Options) -> Result<ggtts_models::Cache, String> {
    match &a.load.cache_dir {
        Some(root) => Ok(ggtts_models::Cache::new(root.clone())),
        None => ggtts_models::Cache::default_root().map(ggtts_models::Cache::new),
    }
}

/// The download notice and progress, on `out`: at every log level, because a download of gigabytes is never silent.
fn model_notice(log: LogSettings, out: &mut dyn std::io::Write, message: &str) {
    let always = if log.enabled(LogLevel::Info) {
        log
    } else {
        LogSettings {
            level: LogLevel::Info,
            format: log.format,
        }
    };
    let _ = always.write(out, LogLevel::Info, BINARY, "models", format_args!("{message}"));
}

/// [`resolve_models`] with its environment passed in: whether this build has engines, the cache, the fetcher, and
/// where the download notice goes.
fn resolve_models_with(
    a: &mut Options,
    name: &str,
    log: LogSettings,
    engines_built: bool,
    cache: &dyn Fn() -> Result<ggtts_models::Cache, String>,
    fetch: &dyn ggtts_models::Fetch,
    notice: &mut dyn std::io::Write,
) -> Result<Vec<ggtts_models::ModelFile>, String> {
    let (a, read_language) = (&mut a.load, a.render.read_language.as_deref());
    // A model named by release is that release's files, resolved like a default ([`ggtts_models::select`]).
    let named = ggtts_models::select(name, a.model.as_deref()).map_err(|m| format!("--model: {m}"))?;
    if named.is_some() {
        a.model = None;
    }
    // The paths given, each under its role in the engine's registry row.
    let row = ggtts_core::engines::row(name).ok_or_else(|| ggtts_core::engines::unknown(name))?;
    let by_role = a.files_given(row).map_err(|r| format!("--file: {}", r.message))?;
    let Some(defaults) = named.or_else(|| ggtts_models::defaults_for(name)) else {
        if a.model.is_none() && !row.scripted {
            return Err(format!(
                "--model is required: the {name} engine has no default model files"
            ));
        }
        return Ok(by_role
            .into_iter()
            .map(|(role, path)| ggtts_models::ModelFile::given(&role, path))
            .collect());
    };
    let given = ggtts_load::given_for(defaults, &by_role);
    // A language the release does not have is refused here, for the load and for the one read, before a download.
    ggtts_load::check_language(defaults, &given, a.language.as_deref())?;
    ggtts_load::check_read_language(defaults, &given, read_language).map_err(|r| r.to_string())?;
    // The default codec's LiteRT export, on Android builds with LiteRT (#818), before the default files, so a
    // codec given as a path that is the release's takes it too.
    let litert = ggtts_load::default_codec_litert(
        defaults,
        a.codec.as_deref(),
        a.codec_litert.is_some(),
        a.codec_runtime.as_deref(),
        a.device.as_deref() == Some("cuda"),
        cache,
        a.offline,
        fetch,
        &mut |m| model_notice(log, notice, m),
    );
    if let Some(f) = &litert {
        a.codec_litert = Some(f.path.clone());
    }
    if given.iter().all(Option::is_some) {
        return Ok(defaults
            .files
            .iter()
            .zip(given)
            .filter_map(|(p, path)| path.map(|path| ggtts_models::ModelFile::given(p.role, path)))
            .chain(litert)
            .collect());
    }
    // Nothing is fetched for a build that cannot render it.
    if !engines_built {
        return Err("this build has no engines: rebuild with --features ggml".into());
    }
    let mut files = ggtts_models::resolve(defaults, &given, &cache()?, a.offline, fetch, &mut |m| {
        model_notice(log, notice, m)
    })?;
    if a.model.is_none() && a.speaker.is_none() && a.voice.is_none() {
        a.speaker = defaults.default_speaker.map(str::to_string);
    }
    ggtts_load::take_paths(row, a, &files);
    files.extend(litert);
    Ok(files)
}

/// Reads the steering `--steer`, `--steer-scale` and `--steer-layers` name into the options
/// ([`Options::read_steering`]); nothing without `--steer` (the table refuses the other two without it). Refuses
/// every defect of the file or the selection ([`ggtts_core::steer`]); an engine that cannot steer has already refused
/// it ([`options::check`]). Needs no model: the talker's own check follows when it is loaded.
fn load_steering(a: &mut Options, log: LogSettings) -> Result<(), String> {
    // A URL is downloaded into the cache first, its notice on stderr at every log level, as a model download's is.
    ggtts_load::resolve_steer(a, &mut |m| model_notice(log, &mut std::io::stderr(), m))
        .map_err(|r| format!("--steer: {}", r.message))?;
    a.read_steering().map_err(|r| format!("--steer: {}", r.message))
}

/// The container `--stream` writes, or why its options contradict each other. The table refuses them without it.
fn stream_container(a: &Options) -> Result<Container, String> {
    let a = &a.output;
    if a.stream_raw && a.stream_level_seconds.is_some() {
        return Err("--stream-level-seconds levels the stream, and --stream-raw does not: give one".into());
    }
    let fmt = a.stream_format.as_deref().unwrap_or("wav");
    Container::parse(fmt).ok_or(format!("--stream-format must be wav or s16le, not {fmt}"))
}

/// Where `--stream` writes: a file, or stdout for `-`.
fn open_stream(a: &Options) -> Result<Option<StreamWriter<Box<dyn std::io::Write>>>, String> {
    let Some(dest) = a.output.stream.as_deref() else {
        return Ok(None);
    };
    let container = stream_container(a)?;
    let w: Box<dyn std::io::Write> = if dest == "-" {
        Box::new(std::io::stdout().lock())
    } else {
        Box::new(std::fs::File::create(dest).map_err(|e| format!("{dest}: {e}"))?)
    };
    Ok(Some(StreamWriter::new(w, container)))
}

/// Render, then run the instruments. The exit code: 0, or 3 when a required instrument is not ok (the measurement is
/// INCOMPLETE; the FLAC is written).
fn render(a: Options, log: LogSettings) -> Result<u8, String> {
    #[cfg(feature = "ggml")]
    ggtts_qwen3_tts::native_logging::install(log).map_err(str::to_string)?;
    render_with_loader(a, log, load_engine)
}

fn render_with_loader(
    a: Options,
    log: LogSettings,
    loader: impl FnOnce(&str, &Options, &Path) -> Result<Box<dyn Engine>, String>,
) -> Result<u8, String> {
    render_with_story_reader(a, log, loader, |path| {
        std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))
    })
}

/// `path` made absolute against the current directory with `.` and `..` resolved by name only, so two spellings of
/// a directory that does not exist yet compare equal, then the part of it that does exist with its symlinks followed
/// (macOS's temporary directory is under `/var`, a symlink to `/private/var`).
fn resolved_absolute(path: &Path) -> PathBuf {
    let mut out = if path.is_absolute() {
        PathBuf::new()
    } else {
        std::env::current_dir().unwrap_or_default()
    };
    for part in path.components() {
        match part {
            std::path::Component::CurDir => {}
            std::path::Component::ParentDir => {
                out.pop();
            }
            other => out.push(other),
        }
    }
    for existing in out.ancestors() {
        if let (Ok(real), Ok(rest)) = (std::fs::canonicalize(existing), out.strip_prefix(existing)) {
            return real.join(rest);
        }
    }
    out
}

fn render_with_story_reader(
    a: Options,
    log: LogSettings,
    loader: impl FnOnce(&str, &Options, &Path) -> Result<Box<dyn Engine>, String>,
    read_story: impl FnOnce(&Path) -> Result<String, String>,
) -> Result<u8, String> {
    render_with_stream_opener(a, log, loader, read_story, open_stream)
}

fn render_with_stream_opener(
    a: Options,
    log: LogSettings,
    loader: impl FnOnce(&str, &Options, &Path) -> Result<Box<dyn Engine>, String>,
    read_story: impl FnOnce(&Path) -> Result<String, String>,
    stream_opener: impl FnOnce(&Options) -> Result<Option<StreamWriter<Box<dyn std::io::Write>>>, String>,
) -> Result<u8, String> {
    render_with_models(a, log, loader, read_story, stream_opener, resolve_models)
}

/// [`render_with_stream_opener`] with the model resolution passed in, so a test can resolve the default files from a
/// prepared cache without the network.
fn render_with_models(
    mut a: Options,
    log: LogSettings,
    loader: impl FnOnce(&str, &Options, &Path) -> Result<Box<dyn Engine>, String>,
    read_story: impl FnOnce(&Path) -> Result<String, String>,
    stream_opener: impl FnOnce(&Options) -> Result<Option<StreamWriter<Box<dyn std::io::Write>>>, String>,
    resolve: impl FnOnce(&mut Options, &str, LogSettings) -> Result<Vec<ggtts_models::ModelFile>, String>,
) -> Result<u8, String> {
    if a.output.adaptive_buffer_ms.is_some() {
        return Err(
            "output.adaptive_buffer_ms: a playback sink owns buffering; this surface does not play audio".into(),
        );
    }
    if a.output.playback_prebuffer_ms.is_some() {
        return Err(
            "output.playback_prebuffer_ms: a playback sink owns buffering; this surface does not play audio".into(),
        );
    }
    if let Some(path) = &a.observe.layer_stats {
        if a.output.out.is_none() || a.observe.trace.is_none() || a.observe.codes.is_none() {
            return Err(
                "--layer-stats requires --out, --trace and --codes for a verifiable same-render artifact".into(),
            );
        }
        // Refuse every existing target (including symlinks and hard links) before opening
        // anything. This avoids platform-specific inode identity and preserves prior files.
        let flac = a.output.out.as_ref().unwrap().with_extension("flac");
        let paths = [
            Some(path.as_path()),
            Some(flac.as_path()),
            a.observe.trace.as_deref(),
            a.observe.codes.as_deref(),
            a.observe.timing_report.as_deref(),
            a.observe.duration_report.as_deref(),
            a.output.stream.as_deref().filter(|s| *s != "-").map(Path::new),
        ];
        // Instruments may create or replace files anywhere in their report directory.
        // Keep all render artifacts outside that tree, including a symlinked report path.
        let report_root = if ggtts_instruments::options::flags(&a).any() {
            let report = a
                .observe
                .report
                .clone()
                .unwrap_or_else(|| flac.with_extension("report"));
            let resolved = match std::fs::canonicalize(&report) {
                Ok(p) => p,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                    let parent = report
                        .parent()
                        .filter(|p| !p.as_os_str().is_empty())
                        .unwrap_or(Path::new("."));
                    std::fs::canonicalize(parent)
                        .map_err(|e| format!("report directory: {e}"))?
                        .join(report.file_name().ok_or("invalid report directory")?)
                }
                Err(e) => return Err(format!("report directory: {e}")),
            };
            Some(resolved)
        } else {
            None
        };
        let mut names = Vec::new();
        for output in paths.into_iter().flatten() {
            if std::fs::symlink_metadata(output).is_ok() {
                return Err(format!(
                    "--layer-stats requires new output files: {} already exists",
                    output.display()
                ));
            }
            let parent = output
                .parent()
                .filter(|p| !p.as_os_str().is_empty())
                .unwrap_or(Path::new("."));
            let name = output.file_name().ok_or("invalid output path")?;
            let absolute = std::fs::canonicalize(parent)
                .map_err(|e| format!("output directory: {e}"))?
                .join(name);
            if report_root.as_ref().is_some_and(|root| absolute.starts_with(root)) {
                return Err("--layer-stats output paths must be outside the instrument report directory".into());
            }
            if names.contains(&absolute) {
                return Err("--layer-stats requires distinct output paths".into());
            }
            names.push(absolute);
        }
    }
    if let Some(page) = &a.observe.feedback_page {
        let out = a.output.out.as_ref().ok_or("--feedback-page requires --out")?;
        if a.output.stream.is_some() {
            return Err("--feedback-page does not support --stream: the stream can differ from the saved read".into());
        }
        if ggtts_instruments::options::flags(&a).any() {
            return Err("--feedback-page does not yet support instrument reports".into());
        }
        let flac = out.with_extension("flac");
        let sidecar = feedback_companion(page);
        let paths = [
            Some(page.as_path()),
            Some(sidecar.as_path()),
            Some(flac.as_path()),
            a.observe.trace.as_deref(),
            a.observe.codes.as_deref(),
            a.observe.layer_stats.as_deref(),
            a.observe.timing_report.as_deref(),
            a.observe.duration_report.as_deref(),
            a.output.stream.as_deref().filter(|s| *s != "-").map(Path::new),
        ];
        let mut seen = Vec::new();
        for path in paths.into_iter().flatten() {
            if std::fs::symlink_metadata(path).is_ok() {
                return Err(format!(
                    "--feedback-page requires new output files: {} exists",
                    path.display()
                ));
            }
            let parent = path
                .parent()
                .filter(|p| !p.as_os_str().is_empty())
                .unwrap_or(Path::new("."));
            let name = path.file_name().ok_or("--feedback-page: invalid output path")?;
            let absolute = std::fs::canonicalize(parent)
                .map_err(|e| format!("output directory: {e}"))?
                .join(name);
            if seen.contains(&absolute) {
                return Err("--feedback-page requires distinct output paths".into());
            }
            seen.push(absolute);
        }
    }
    // The table refuses --trace-level without --trace.
    if a.observe.trace_level.is_some() && a.observe.trace.is_none() {
        return Err("--trace-level requires --trace".into());
    }
    // One chunk is levelled by its own gain whatever the hold, so a hold length would change nothing on --text.
    if a.output.stream_level_seconds.is_some() && a.render.text.is_some() {
        return Err(TEXT_HOLD.into());
    }
    if a.observe.timing_report.as_ref().is_some_and(|p| p.exists()) {
        return Err("--timing-report must be a new file".into());
    }
    if a.observe
        .duration_report
        .as_ref()
        .is_some_and(|p| std::fs::symlink_metadata(p).is_ok())
    {
        return Err("--duration-report must be a new file".into());
    }
    if a.output.out.is_none() && a.output.stream.is_none() {
        return Err("--out is required (or --stream)".into());
    }
    // Reject universally invalid input before probing the model's architecture.
    // Ceiling-dependent validation follows once the engine profile is known.
    let story_input = match (&a.render.text, &a.render.story) {
        (Some(text), None) => {
            if text.chars().all(ggtts_core::text::is_strip_space) {
                return Err("text is empty".into());
            }
            ggtts_core::text::validate_speech(text).map_err(|e| e.to_string())?;
            None
        }
        (None, Some(story)) => {
            let contents = read_story(story)?;
            let (title, paragraphs) = read_text(&contents);
            if paragraphs.is_empty() {
                return Err("the story has no chunk to render".into());
            }
            for paragraph in &paragraphs {
                ggtts_core::text::validate_speech(paragraph).map_err(|e| e.to_string())?;
            }
            Some((title, paragraphs))
        }
        _ => return Err("give exactly one of --text or --story".into()),
    };
    // Refuse a bad instrument config before spending the render on it.
    let instruments = if ggtts_instruments::options::flags(&a).any() {
        if a.output.out.is_none() {
            return Err("instruments measure the --out FLAC: give --out".into());
        }
        ggtts_instruments::options::config(&a)?
    } else {
        None
    };
    // The judge, built (its ASR started) before the engine loads, so a judge that cannot run costs no model load. A
    // one-chunk plan keeps its one draw, so there is nothing for a judge to redraw.
    if a.render.judge.is_some() && a.render.text.is_some() {
        return Err(
            "--judge (render.judge): --text renders one draw and keeps it; the judge redraws a story's \
                    chunks (--story)"
                .into(),
        );
    }
    // A story's seeds are salted and its chunks trimmed; the one-chunk --text plan renders at --seed and keeps its
    // draw whole (#180), so either option there would do nothing.
    if a.render.seed_salt.is_some() && a.render.text.is_some() {
        return Err("--seed-salt (render.seed_salt): --text renders at --seed; there is no story seed to salt".into());
    }
    if a.render.edge_s.is_some() && a.render.text.is_some() {
        return Err("--edge-s (render.edge_s): --text keeps its draw whole, with no edge trimmed".into());
    }
    // Chunking is a story's: --text renders its text as one chunk, unplanned.
    if a.render.chunk_ceiling.is_some() && a.render.text.is_some() {
        return Err("--chunk-ceiling (render.chunk_ceiling): --text renders its text as one chunk, unplanned".into());
    }
    if a.render.split_at_sentence_end.is_some() && a.render.text.is_some() {
        return Err(
            "--split-at-sentence-end (render.split_at_sentence_end): --text renders its text as one chunk, unplanned"
                .into(),
        );
    }
    if a.render.first_chunk_ceiling.is_some() && a.render.text.is_some() {
        return Err(
            "--first-chunk-ceiling (render.first_chunk_ceiling): --text renders its text as one chunk, unplanned"
                .into(),
        );
    }
    // Redraws are a story's: the one-chunk --text plan keeps its one draw, so a --redraw there would do nothing.
    if a.render.redraw.is_some() && a.render.text.is_some() {
        return Err(
            "--redraw (render.redraw): --text renders one draw and keeps it; redraws are a story's (--story)".into(),
        );
    }
    let mut judge = ggtts_instruments::judge::judge(&a)?;
    // Refuse a duration report that cannot be written before spending the render on it. The instrument report
    // directory is the one parent that may not exist yet: the runner creates it.
    if let Some(parent) = a
        .observe
        .duration_report
        .as_ref()
        .and_then(|p| p.parent())
        .filter(|d| !d.as_os_str().is_empty() && !d.is_dir())
    {
        let report_dir = instruments.as_ref().and(a.output.out.as_ref()).map(|out| {
            a.observe
                .report
                .clone()
                .unwrap_or_else(|| out.with_extension("flac").with_extension("report"))
        });
        if report_dir.as_deref().map(resolved_absolute) != Some(resolved_absolute(parent)) {
            return Err(format!("--duration-report: {} is not a directory", parent.display()));
        }
    }
    let named = ggtts_models::select(&a.load.engine, a.load.model.as_deref()).map_err(|m| format!("--model: {m}"))?;
    let name = match (a.load.engine.as_str(), &a.load.model) {
        // A release name: that release's engine.
        ("auto", Some(_)) if named.is_some() => named.map(|r| r.engine.to_string()).unwrap_or_default(),
        ("auto", Some(model)) => gguf_arch::architecture(model).map_err(|e| format!("{}: {e}", model.display()))?,
        // No model: the default engine, on its default files.
        ("auto", None) => DEFAULT_ENGINE.to_string(),
        (e, _) => e.to_string(),
    };
    // What the engine does not support is refused here, before anything is read or loaded, in the words every front
    // end shows (`options::check`); an environment value it has no use for is ignored with one warning.
    if let Some(caps) = Capabilities::of(&name) {
        let checked = options::check(&a, &caps).map_err(|r| r.to_string())?;
        for w in &checked.warnings {
            log.stderr(LogLevel::Warn, BINARY, "ignored", format_args!("{w}"));
        }
        a = checked.options;
    }
    // The device profile (#830): `auto` picked from the platform, its settings filling only what is unset, in the one
    // step every front end runs (`ggtts_load::profile`), before anything is planned or loaded.
    let profile = ggtts_load::profile::apply_for(&name, &mut a.load)?;
    if let Some(why) = profile
        .as_ref()
        .and_then(|r| r.saved_ignored.as_deref().map(|w| (r.profile, w)))
    {
        eprintln!("{}", ggtts_load::binding::saved_ignored_notice(why.0, why.1));
    }
    load_steering(&mut a, log)?;
    // Validate and plan before opening output files or loading model weights.
    let preplanned = if let Some((title, paragraphs)) = story_input {
        // A Qwen3-TTS model given as a file plans with the chunking its header declares; one not yet downloaded
        // plans with the default and is planned again once loaded, below.
        let base = match name.as_str() {
            "qwen3-tts" => match a.load.model.as_deref().filter(|m| m.is_file()) {
                Some(m) => ggtts_qwen3_tts::profile_of_file(m).map_err(|e| format!("{}: {e}", m.display()))?,
                None => ggtts_qwen3_tts::PROFILE,
            },
            // Every other engine plans with its registry row's profile.
            other => match ggtts_core::engines::row(other) {
                Some(row) => *row.profile,
                None => return Err(ggtts_core::engines::unknown(other)),
            },
        };
        // A read streamed to a listener (`--stream`) is planned so it plays without gaps; one written to a file only
        // keeps the full-speed plan (#672).
        let profile = a.chunk_profile_for(&base, a.planning_mode(false));
        let chunks = plan_story(&profile, &paragraphs).map_err(|e| e.to_string())?;
        if chunks.is_empty() {
            return Err("the story has no chunk to render".into());
        }
        Some((title, chunks, paragraphs, profile))
    } else {
        None
    };
    // Every check that needs no model has passed: only now is anything downloaded.
    let mut models = resolve(&mut a, &name, log)?;
    let model = a.load.model.clone().unwrap_or_default();
    stream_container(&a)?;
    let t0 = Instant::now();
    let mut engine = loader(&name, &a, &model)?;
    let load_ms = t0.elapsed().as_millis();
    // Only the loaded model knows the languages of a file given by path. The load has asked it for its own, and the
    // read's is asked for here: opening an output file empties it, and a refused read leaves an earlier one's files as
    // they were.
    ggtts_core::pipeline::begin_read(engine.as_mut(), a.render.read_language.as_deref()).map_err(|e| e.to_string())?;
    let mut stream = stream_opener(&a)?;
    // Every model file the render uses goes in every report it writes, by sha256: a cached file's is the pinned hash
    // it was verified against, a given file is hashed here, once (after loading, which has shown it exists).
    for m in &mut models {
        let hashed = m.ensure_sha256()?;
        log.stderr(
            LogLevel::Info,
            BINARY,
            "model_file",
            format_args!(
                "{} {} sha256 {} ({}{})",
                m.role,
                m.path.display(),
                m.sha256.as_deref().unwrap_or("unknown"),
                m.source.as_str(),
                hashed.map_or(String::new(), |d| format!(", hashed in {:.1} s", d.as_secs_f64()))
            ),
        );
    }
    let model_files = models
        .iter()
        .map(ggtts_models::ModelFile::report)
        .collect::<Result<Vec<_>, _>>()?;
    // Beside the model files, every report and the trace header carry what the render was asked to do differently,
    // as the provenance record writes it (`options::REPORTED`): the instruction when not empty, and the steering's
    // record (the file's sha256, the layers applied and the scale). One record, so they cannot disagree.
    let mut record = options::record(&a, engine.info());
    let sha_of = |roles: &[&str]| {
        models
            .iter()
            .find(|m| roles.contains(&m.role.as_str()))
            .and_then(|m| m.sha256.clone())
    };
    let t1 = Instant::now();
    let measured_render_ms;
    let frames_generated;
    let stage_times;
    let mut trace_stats = None;
    let mut stream_stats = None;
    let mut duration_chunks = None;
    let mut layer_stats_records = None;
    // `--text` is a one-chunk plan at its seed and `--story` the chunks planned before loading; both render through
    // the same entry point, write the same trace (`chunk_begin`, the engine's `step`s, `chunk_end`, `end`) and stream
    // under the same levelling options. `--text` keeps its one draw, untrimmed and unlevelled, so its FLAC is the
    // decoded draw as it always was (#180's question, not this one's).
    let text_mode = a.render.text.is_some();
    let (title, chunks) = match &a.render.text {
        Some(text) => (
            String::new(),
            ggtts_core::pipeline::exact::chunks(text).map_err(|r| r.to_string())?,
        ),
        None => {
            let (title, chunks, paragraphs, planned_with) = preplanned.expect("a story was planned before loading");
            // The loaded model's own chunking wins over the one guessed before loading (a model downloaded by name).
            let profile = a.chunk_profile_for(engine.profile(), a.planning_mode(false));
            if profile == planned_with {
                (title, chunks)
            } else {
                (title, plan_story(&profile, &paragraphs).map_err(|e| e.to_string())?)
            }
        }
    };
    let read = {
        let profile = *engine.profile();
        let mut timing = StreamTiming::default();
        let hold_s = a
            .output
            .stream_level_seconds
            .unwrap_or(ggtts_core::stream::DEFAULT_HOLD_S);
        let raw = a.output.stream_raw;
        let stream_mode = if raw {
            StreamMode::Raw
        } else {
            StreamMode::Levelled { hold_s }
        };
        let trace_level = a.observe.trace_level.unwrap_or(1);
        let mut trace = a
            .observe
            .trace
            .as_ref()
            .map(|path| {
                std::fs::File::create(path)
                    .map(|file| JsonlEvents::new(file, trace_level))
                    .map_err(|e| format!("--trace {}: {e}", path.display()))
            })
            .transpose()?;
        let mut null = NullEvents;
        let events: &mut dyn Events = match trace.as_mut() {
            Some(writer) => writer,
            None => &mut null,
        };
        let mut events = DeferredEnd {
            inner: events,
            end: None,
        };
        let mut header = Header::for_engine(engine.as_ref(), trace_level);
        header.model_sha256 = sha_of(&["talker", "model"]);
        header.codec_sha256 = sha_of(&["codec"]);
        header.models = model_files.clone();
        header.set_reported(&record);
        emit_header(&mut events, &header);
        let mut options = a.render_options(&profile).map_err(|r| r.to_string())?;
        if text_mode {
            // One draw, kept: no redraw, no trim, no level. The timings feed the draw's log line.
            ggtts_core::pipeline::exact::options(&mut options);
            options.measure_timings = true;
        }
        let given = ggtts_core::pipeline::exact::seeds(a.render.seed.unwrap_or(options::DEFAULT_SEED));
        let story_seeds = StorySeeds {
            story_id: &title,
            salt: &options.seed_salt,
        };
        let seeds: &dyn SeedSource = if text_mode { &given } else { &story_seeds };
        let mut kept = DurationJudge;
        let judge: &mut dyn Judge = if text_mode { &mut kept } else { judge.as_mut() };
        let mut hooks = Hooks::new();
        let stats = a
            .observe
            .layer_stats_layers
            .as_ref()
            .map(|layers| ggtts_core::layer_stats::LayerStats::new(layers.iter().map(|&n| n as usize).collect()))
            .transpose()?;
        if let Some(stats) = &stats {
            hooks.add(Box::new(stats.clone()));
        }
        // `ggtts-timing/2` names the parts of a talker with a code predictor. An engine with other parts cannot be
        // written in it, and is refused before it renders.
        if a.observe.timing_version == Some(2) && !ggtts_core::components::fits_timing_2(engine.component_names()) {
            return Err(format!(
                "observe.timing_version: ggtts-timing/2 has no field for the {} engine's components ({}); version 3 \
                 lists them",
                engine.info().family,
                engine.component_names().join(", ")
            ));
        }
        let mut codes_out = a
            .observe
            .codes
            .as_ref()
            .map(|path| {
                std::fs::File::create(path)
                    .map(std::io::BufWriter::new)
                    .map_err(|e| format!("--codes {}: {e}", path.display()))
            })
            .transpose()?;
        let mut codes_error: Option<String> = None;
        let family = engine.info().family.clone();
        // The codes file holds codec tokens, so its observer is attached only when one is asked for: an engine of
        // latent frames then renders, and is refused only where --codes names a file it cannot fill.
        let wants_codes = codes_out.is_some();
        // An engine of latent frames fills the file with `ggtts-units/1` lines: its kept draws, as its decoder read
        // them (`docs/codes.md`).
        let latent_units = engine
            .unit_format()
            .is_some_and(|f| f.kind == ggtts_core::engine::UnitKind::Latents);
        let codes_cell = std::cell::RefCell::new((&mut codes_out, &mut codes_error));
        let mut write_codes = |chunk: usize, draw: &DrawRecord, codes: &Codes| {
            let mut cell = codes_cell.borrow_mut();
            let (out, error) = &mut *cell;
            let Some(w) = out.as_mut() else { return };
            if error.is_some() {
                return;
            }
            if let Err(e) = write_codes_line(w, &family, chunk, draw, codes) {
                **error = Some(e.to_string());
            }
        };
        let mut write_units = |chunk: usize, draw: &DrawRecord, units: &ggtts_core::engine::Units| {
            let mut cell = codes_cell.borrow_mut();
            let (out, error) = &mut *cell;
            let Some(w) = out.as_mut() else { return };
            if error.is_some() {
                return;
            }
            if let Err(e) = ggtts_core::units_file::write_line(w, &family, chunk, draw.draw, draw.seed, units) {
                **error = Some(e.to_string());
            }
        };
        // The read's log events (#865), the ones a binding's read logs: its settings and chunk plan, each streamed
        // piece, and the totals, on stderr at --log-level. The start event names the scheduler the pipeline resolves
        // (`auto`'s pick, #899).
        let read_log = std::cell::RefCell::new(ggtts_load::log::ReadLog::begin(
            || record.clone(),
            &engine.info().backend,
            &chunks,
        ));
        let mut on_start = |ran: &'static str| read_log.borrow_mut().started(ran);
        let mut observers = Observers::new(&mut events, &mut hooks).with_on_start(&mut on_start);
        if wants_codes && latent_units {
            observers = observers.with_units(&mut write_units);
        } else if wants_codes {
            observers = observers.with_codes(&mut write_codes);
        }
        if let Some(stats) = &stats {
            observers = observers.with_layer_stats(stats.clone());
        }
        let obs = &mut observers;
        let streaming = stream.is_some();
        // The pipeline levels the stream (`StreamMode::Levelled`); this sink only writes what it is handed.
        let mut sink = |p: StreamPiece<'_>| match stream.as_mut() {
            Some(w) => {
                read_log.borrow_mut().piece(p.samples.len(), p.sample_rate);
                read_log
                    .borrow_mut()
                    .hand(|| timing.write(w, p.samples, p.sample_rate, t1).map_err(|e| e.to_string()))
            }
            None => Ok(()),
        };
        let output = if streaming {
            Output::Stream {
                sink: &mut sink,
                level: stream_mode,
            }
        } else {
            Output::Whole
        };
        let read = render_plan(engine.as_mut(), &chunks, seeds, judge, &options, obs, output);
        match &read {
            Ok(r) => {
                read_log.borrow_mut().steps(r.timings.as_ref());
                read_log
                    .borrow_mut()
                    .end("done", Some((r.samples.len(), r.sample_rate)))
            }
            Err(_) => read_log.borrow_mut().end("failed", None),
        }
        let read = read.map_err(|e| match e {
            RenderError::Sink(m) if text_mode => format!("--stream: {m}"),
            other => other.to_string(),
        })?;
        drop(observers);
        hooks.finish();
        if !hooks.failures().is_empty() {
            return Err(format!("--layer-stats: hook failure: {:?}", hooks.failures()));
        }
        if let Some(stats) = &stats {
            layer_stats_records = Some(stats.records().map_err(|e| format!("--layer-stats: {e}"))?);
        }
        if let Some(e) = codes_error {
            return Err(format!("--codes: {e}"));
        }
        if let Some(mut w) = codes_out {
            use std::io::Write as _;
            w.flush().map_err(|e| format!("--codes: {e}"))?;
        }
        let level_ns = read.stream.map_or(0, |s| s.level_ns);
        let render_ms = t1.elapsed().as_millis();
        measured_render_ms = render_ms;
        frames_generated = read.frames_generated;
        // `--text` measures its timings for its log line; they reach a report only when one is asked for.
        stage_times = if text_mode && a.observe.timing_report.is_none() {
            None
        } else {
            read.timings
        };
        let first_audio_ms = timing.first_audio_ms;
        let stream_writes = timing.writes;
        let stream_write_ns = timing.write_ns;
        if stream.is_some() {
            stream_stats = Some((first_audio_ms, stream_writes, Some(level_ns), stream_write_ns));
        }
        if events.level() > 0 {
            if let Some(ms) = first_audio_ms {
                events.emit(Event::Timing {
                    stage: "first_audio",
                    chunk: None,
                    draw: None,
                    ms: ms as u64,
                });
            }
            events.emit(Event::Timing {
                stage: "render",
                chunk: None,
                draw: None,
                ms: render_ms as u64,
            });
            if let Some((frames, seconds)) = events.end.take() {
                events.inner.emit(Event::End { frames, seconds });
            }
        }
        if let Some(writer) = trace {
            let (_, stats) = writer.finish_with_stats().map_err(|e| format!("--trace: {e}"))?;
            trace_stats = Some((trace_level, stats));
            if log.enabled(LogLevel::Info) {
                log.stderr_fields(LogLevel::Info, BINARY, "trace_sink", format_args!("trace sink {} events, {} ns serialization/write, {} ns flush; generation includes trace emission",
                    stats.events_written, stats.sink_ns, stats.flush_ns), serde_json::json!({"events":stats.events_written,
                    "sink_ns":stats.sink_ns as u64, "flush_ns":stats.flush_ns as u64, "trace_level":trace_level}));
            }
        }
        if let Some(w) = &stream {
            let db = |g: Option<f64>| g.map_or("none".to_string(), |g| format!("{:+.4} dB", 20.0 * g.log10()));
            let what = match read.stream {
                Some(s) if !raw => format!(
                    "levelled by the gain of its first {:.1} s (--stream-level-seconds {hold_s}) {}",
                    s.held_s,
                    db(s.gain)
                ),
                _ => "before the level step".to_string(),
            };
            let flac = if text_mode {
                "the --out FLAC is the decoded draw, not levelled".to_string()
            } else {
                format!("the read's level gain {} (the --out FLAC applies it)", db(read.gain))
            };
            log.stderr(
                LogLevel::Info,
                BINARY,
                "stream",
                format_args!(
                    "streamed {} samples {what}, first audio {}; {flac}",
                    w.samples(),
                    first_audio_ms.map_or_else(|| "not written".to_string(), |ms| format!("at {ms} ms")),
                ),
            );
            if log.enabled(LogLevel::Info) {
                log.stderr_fields(LogLevel::Info, BINARY, "stream_handoff", format_args!("stream handoffs {stream_writes} writes, {level_ns} ns preparing/levelling, {stream_write_ns} ns writing"),
                    serde_json::json!({"writes":stream_writes, "preparation_ns":level_ns as u64,
                                       "write_ns":stream_write_ns as u64, "first_audio_ms":first_audio_ms}));
            }
        }
        if text_mode {
            let t = read.timings.unwrap_or_default();
            log.stderr(
                LogLevel::Info,
                BINARY,
                "draw",
                format_args!(
                    "{} frames, stop {:?}, generate {} ms, decode {} ms",
                    read.frames_generated,
                    read.chunks[0].stop,
                    t.generate_ns / 1_000_000,
                    t.decode_ns / 1_000_000
                ),
            );
        } else {
            log.stderr(
                LogLevel::Info,
                BINARY,
                "story",
                format_args!(
                    "{} chunks, {} first-draw defects, {:.2} s of audio",
                    read.chunks.len(),
                    read.first_draw_defects(),
                    read.seconds()
                ),
            );
            for c in read.not_spoken() {
                log.stderr(
                    LogLevel::Warn,
                    BINARY,
                    "story",
                    format_args!(
                        "chunk {} was not spoken: its kept draw is silent (--duration-report marks it not_spoken)",
                        c.i
                    ),
                );
            }
            if a.observe.duration_report.is_some() || instruments.is_some() {
                duration_chunks = Some(
                    read.chunks
                        .iter()
                        .map(|c| {
                            let trimmed = c.span.1 - c.span.0;
                            let sr = c.decoded_sample_rate;
                            serde_json::json!({"chunk": c.i, "kept_draw": c.redraws,
                        "sample_rate": (sr > 0).then_some(sr),
                        "decoded_samples": c.decoded_samples,
                        "decoded_seconds": (sr > 0).then(|| c.decoded_samples as f64 / f64::from(sr)),
                        "trimmed_samples": trimmed,
                        "trimmed_seconds": (sr > 0).then(|| trimmed as f64 / f64::from(sr)),
                        "not_spoken": c.final_defect == Some(ggtts_core::audio::Verdict::Silent)})
                        })
                        .collect::<Vec<_>>(),
                );
            }
        }
        read
    };
    // What the render did joins the record before any report is written (#814).
    options::record_ran(&mut record, &read.batches, read.batch_decode);
    let reported = options::reported(&record);
    let with_reported = |mut doc: serde_json::Value| {
        if let Some(fields) = doc.as_object_mut() {
            fields.extend(reported.clone());
        }
        doc
    };
    let samples = &read.samples;
    let rate = read.sample_rate;
    let render_ms = measured_render_ms;
    let duration_data = if a.observe.duration_report.is_some() || instruments.is_some() {
        let story = a.render.story.is_some();
        let chunk_samples = duration_chunks
            .as_ref()
            .map(|chunks| chunks.iter().filter_map(|c| c["trimmed_samples"].as_u64()).sum::<u64>());
        let joins = chunk_samples.and_then(|n| (samples.len() as u64).checked_sub(n));
        Some(with_reported(serde_json::json!({
            "format": "ggtts-duration/1", "path": if story { "story" } else { "text" },
            "models": model_files,
            "chunks": duration_chunks,
            "discarded_draws_included": false,
            "output_sample_rate": (rate > 0).then_some(rate), "output_samples": samples.len(),
            "output_seconds": (rate > 0).then(|| samples.len() as f64 / f64::from(rate)),
            "join_samples": joins,
            "join_seconds": joins.and_then(|n| (rate > 0).then(|| n as f64 / f64::from(rate))),
            "text_decoded_samples": (!story).then_some(samples.len()),
            "text_decoded_seconds": (!story && rate > 0).then(|| samples.len() as f64 / f64::from(rate)),
            "rate_note": "Chunk seconds use each decoder rate. The pipeline concatenates without resampling and outputs at the first chunk rate; differing rates change playback duration. Output and join seconds use the output rate."
        })))
    } else {
        None
    };
    // Instruments run after rendering. Release model-owned resources before loading
    // any GPU-backed instrument, while retaining provenance for logs and timing.
    let engine_info = engine.info().clone();
    let component_names = engine.component_names();
    let unit_format = engine.unit_format();
    let protocol = engine.profile().protocol.to_string();
    drop(engine);
    let mut written = None;
    let mut artifact_write_ns = None;
    if let Some(out) = &a.output.out {
        let started = Instant::now();
        let path = if a.observe.feedback_page.is_some() {
            let path = out.with_extension("flac");
            let pcm: Vec<i16> = samples.iter().map(|&x| ggtts_core::flac::to_i16(x)).collect();
            let bytes = ggtts_core::flac::encode_flac(&pcm, rate).map_err(|e| e.to_string())?;
            publish_layer_stats(&path, &bytes).map_err(|e| format!("--feedback-page audio: {e}"))?;
            path
        } else {
            write_flac(out, samples, rate).map_err(|e| format!("{}: {e}", out.display()))?
        };
        artifact_write_ns = Some(started.elapsed().as_nanos());
        if log.enabled(LogLevel::Info) {
            log.stderr_fields(
                LogLevel::Info,
                BINARY,
                "render_complete",
                format_args!(
            "wrote {} ({} samples at {rate} Hz) with {} on {}, parity {}; load {load_ms} ms, render {render_ms} ms",
            path.display(),
            samples.len(),
            engine_info.family,
            engine_info.backend,
            engine_info.parity
        ),
                serde_json::json!({"samples":samples.len(), "sample_rate":rate, "load_ms":load_ms as u64,
                            "render_ms":render_ms as u64, "engine":engine_info.family,
                            "backend":engine_info.backend, "parity":engine_info.parity}),
            );
        }
        written = Some(path);
    }
    let publish_page = || -> Result<(), String> {
        if let Some(path) = &a.observe.feedback_page {
            let audio = written.as_deref().ok_or("--feedback-page: audio was not written")?;
            let audio_hash = ggtts_models::sha256_file(audio)?;
            if !ggtts_fake::is_scripted(&engine_info.family) && model_files.is_empty() {
                return Err("--feedback-page: model provenance is unavailable".into());
            }
            let id = format!("read-{}", &audio_hash[..24]);
            let provenance = serde_json::json!({
                "audio": { "path": audio, "sha256": audio_hash },
                "engine": { "family": engine_info.family, "backend": engine_info.backend, "parity": engine_info.parity },
                "models": model_files, "settings": a,
                "ggtts": ggtts_core::VERSION, "ggml": ggtts_core::ggml::short(), "protocol": protocol,
            });
            let bundle = ggtts_core::feedback::from_read(&read, &id, provenance)?;
            if bundle
                .provenance
                .get("output_sha256")
                .and_then(serde_json::Value::as_str)
                != Some(audio_hash.as_str())
            {
                return Err("--feedback-page: final audio does not match the captured read".into());
            }
            let html = ggtts_core::feedback::render_html(&bundle.input)?;
            let companion = serde_json::to_vec_pretty(&bundle.provenance).map_err(|e| e.to_string())?;
            publish_feedback(path, html.as_bytes(), &companion)?;
        }
        Ok(())
    };
    let publish_stats = || -> Result<(), String> {
        if let (Some(path), Some(records)) = (&a.observe.layer_stats, &layer_stats_records) {
            let artifact = |path: &Path| -> Result<serde_json::Value, String> {
                let sha256 = ggtts_models::sha256_file(path)?;
                Ok(serde_json::json!({"path": path, "sha256": sha256}))
            };
            let audio = artifact(written.as_deref().ok_or("--layer-stats: audio was not written")?)?;
            let trace = artifact(a.observe.trace.as_deref().ok_or("--layer-stats: trace missing")?)?;
            let codes = artifact(a.observe.codes.as_deref().ok_or("--layer-stats: codes missing")?)?;
            let doc = serde_json::json!({
                "format": "ggtts-layer-stats/1", "complete": true,
                "render": { "title": title, "audio": audio, "trace": trace, "codes": codes },
                "models": model_files, "engine": engine_info.family, "backend": engine_info.backend,
                "settings": a, "dtype": "f32", "accumulation_dtype": "f64",
                "boundary": "post-residual and steering, before final normalization",
                "steps": "last prefill row at step 0; subsequent sampled steps including thinking and EOS",
                "norm": "mean per-step L2 norm", "records": records
            });
            let mut bytes = serde_json::to_vec(&doc).map_err(|e| format!("--layer-stats: {e}"))?;
            bytes.push(b'\n');
            publish_layer_stats(path, &bytes)?;
        }
        Ok(())
    };
    let write_duration = |path: &Path, data: &serde_json::Value| -> Result<(), String> {
        use std::io::Write;
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(path)
            .map_err(|e| format!("duration report {}: {e}", path.display()))?;
        writeln!(file, "{data}").map_err(|e| format!("duration report {}: {e}", path.display()))
    };
    let write_timing = |instrument_ms: Option<u128>| -> Result<(), String> {
        let Some(path) = &a.observe.timing_report else {
            return Ok(());
        };
        use std::io::Write;
        let (log_records, log_sink_ns, log_lock_wait_ns) = ggtts_core::logging::stats();
        let stage = stage_times.map(|t| serde_json::json!({
            "generate_ns": t.generate_ns as u64, "decode_ns": t.decode_ns as u64,
            "judge_ns": a.render.story.as_ref().map(|_| t.judge_ns as u64),
            "generated_frames_per_second": (t.generate_ns > 0).then(|| frames_generated as f64 * 1e9 / t.generate_ns as f64)
        }));
        // `ggtts-timing/2` holds the components of a talker with a code predictor as fields; `/3` lists the
        // components the engine declares. Unset writes `/2` where it can hold them (`docs/timing-and-logging.md`).
        let fits_2 = ggtts_core::components::fits_timing_2(component_names);
        let version = a.observe.timing_version.unwrap_or(if fits_2 { 2 } else { 3 });
        let measured = stage_times.as_ref().and_then(|t| t.components.as_ref());
        let (components, component_batches) = if version == 2 {
            (ggtts_core::components::ComponentTimings::report(measured), None)
        } else {
            let (list, batches) = ggtts_core::components::ComponentTimings::report_named(measured, component_names);
            (list, Some(batches))
        };
        let trace = trace_stats.map(|(level, s): (u8, ggtts_core::trace::TraceSinkStats)| {
            serde_json::json!({
                "level": level, "events": s.events_written, "sink_ns": s.sink_ns as u64, "flush_ns": s.flush_ns as u64
            })
        });
        let stream = stream_stats.map(
            |(first, writes, level_ns, write_ns): (Option<u128>, u64, Option<u128>, u128)| {
                serde_json::json!({
                    "first_audio_ms": first.map(|v| v as u64), "writes": writes,
                    "preparation_ns": level_ns.map(|v| v as u64), "write_ns": write_ns as u64
                })
            },
        );
        let audio_seconds = (rate > 0).then(|| samples.len() as f64 / f64::from(rate));
        let mut report = with_reported(serde_json::json!({
            "models": model_files,
            "profile": profile.as_ref().map(ggtts_load::profile::Resolution::to_json),
            "format": format!("ggtts-timing/{version}"), "components": components, "scheduler": record["scheduler"].clone(), "engine": engine_info.family, "backend": engine_info.backend,
            "parity": engine_info.parity, "load_ms": load_ms as u64, "render_ms": render_ms as u64,
            "audio_seconds": audio_seconds, "frames_generated": frames_generated, "stages": stage,
            "render_rtf": audio_seconds.filter(|s| *s > 0.0).map(|s| render_ms as f64 / 1000.0 / s),
            "stream": stream, "trace_sink": trace, "artifact_write_ns": artifact_write_ns.map(|v| v as u64),
            "instrument_phase_ms": instrument_ms.map(|v| v as u64),
            "logging": {"level": log.level.name(), "format": log.format.name(), "records": log_records,
                        "sink_ns": log_sink_ns, "lock_wait_ns": log_lock_wait_ns},
            "limits": "generation is host wall time including observer callbacks; no exclusive GPU or asynchronous synchronization claim; timings overlap; logger counters omit caller preparation and external child logs"
        }));
        // The unit of `frames_generated`, and what the engine's generator hands its decoder.
        if let Some(format) = unit_format {
            report["units"] = format.record();
        }
        if let Some(batches) = component_batches {
            report["component_batches"] = batches;
        }
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(path)
            .map_err(|e| format!("--timing-report {}: {e}", path.display()))?;
        writeln!(file, "{report}").map_err(|e| format!("--timing-report {}: {e}", path.display()))
    };
    let (Some(config), Some(path)) = (instruments, written.clone()) else {
        if let (Some(path), Some(data)) = (&a.observe.duration_report, &duration_data) {
            write_duration(path, data)?;
        }
        write_timing(None)?;
        publish_stats()?;
        publish_page()?;
        return Ok(ggtts_instruments::runner::EXIT_OK);
    };
    let render_id = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("render")
        .to_string();
    let finished = ggtts_instruments::options::Finished {
        run: ggtts_instruments::options::run_id(&a, &render_id),
        render: render_id,
        audio: path.clone(),
        audio_state: if a.render.story.is_some() {
            ggtts_core::report::AudioState::Trimmed
        } else {
            ggtts_core::report::AudioState::Raw
        },
        audio_seconds: (rate > 0).then(|| samples.len() as f64 / f64::from(rate)),
        events: a.observe.trace.clone(),
        models: Some(model_files.clone()),
        reported: reported.clone(),
        default_report_dir: path.with_extension("report"),
    };
    let (inputs, summary) = ggtts_instruments::options::run(&config, &finished, a.observe.report.as_deref(), log)?;
    if let Some(data) = &duration_data {
        // The report directory's own files are replaced on a rerun, as the runner replaces its run log and
        // instrument reports there. Only an explicit --duration-report must be a new file.
        let file = inputs.report_dir.join("duration.json");
        std::fs::write(&file, format!("{data}\n")).map_err(|e| format!("duration report {}: {e}", file.display()))?;
        // Resolve after the runner creates its directory, including path aliases.
        if let Some(explicit) = &a.observe.duration_report {
            let same_file = std::fs::canonicalize(explicit)
                .ok()
                .zip(std::fs::canonicalize(&file).ok())
                .is_some_and(|(a, b)| a == b);
            if !same_file {
                write_duration(explicit, data)?;
            }
        }
        let md = inputs.report_dir.join("duration.md");
        std::fs::write(&md, format!("# Audio durations\n\nKept decoded and trimmed chunk durations, join contribution, and emitted duration are recorded below and in [duration.json](duration.json). Rejected redraws are excluded.\n\n```json\n{data}\n```\n"))
            .map_err(|e| format!("{}: {e}", md.display()))?;
        log.stderr(
            LogLevel::Info,
            BINARY,
            "duration_report",
            format_args!(
                "kept decoded, trimmed, join and emitted durations: {} and {}",
                file.display(),
                md.display()
            ),
        );
    }
    for e in &summary.envelopes {
        let why = e.error.as_ref().map_or(String::new(), |w| format!(": {w}"));
        let level = match e.status {
            ggtts_core::report::Status::Ok => LogLevel::Info,
            ggtts_core::report::Status::Failed
            | ggtts_core::report::Status::Timeout
            | ggtts_core::report::Status::Invalid => LogLevel::Error,
            ggtts_core::report::Status::Skipped | ggtts_core::report::Status::Truncated => LogLevel::Warn,
        };
        log.stderr(
            level,
            BINARY,
            "instrument",
            format_args!("instrument {} {}: {}{why}", e.name, e.version, e.status.as_str()),
        );
    }
    log.stderr(
        LogLevel::Info,
        BINARY,
        "instrument_report",
        format_args!(
            "instrument report in {}; runner {} ms (budget {} ms)",
            inputs.report_dir.display(),
            summary.overhead.own_ms,
            summary.overhead.budget_ms
        ),
    );
    if !summary.complete() {
        log.stderr(
            LogLevel::Error,
            BINARY,
            "measurement_incomplete",
            format_args!("measurement INCOMPLETE: {}", summary.incomplete.join("; ")),
        );
    }
    write_timing(Some(summary.overhead.total_ms))?;
    if summary.complete() {
        publish_stats()?;
        publish_page()?;
    }
    Ok(summary.exit_code())
}

/// The model engines compiled into this binary, one line each, with the backends each can run on. Read from the
/// build's features, not written by hand, so a build that dropped an engine says so (`scripts/buildinfo_engines.sh`
/// turns these lines into the release's BUILDINFO list and refuses an empty or short one). The fake engine is a test
/// instrument, always present, and not listed.
fn engine_lines() -> Vec<String> {
    engine_lines_for(cfg!(feature = "ggml"), cfg!(feature = "cuda"))
}

/// [`engine_lines`] for a build with and without the ggml and cuda features. An engine's backends are the build's
/// that the engine itself runs on (its capabilities' `devices`), so a cuda build does not list cuda for an engine
/// that refuses it.
fn engine_lines_for(ggml: bool, cuda: bool) -> Vec<String> {
    if !ggml {
        return vec!["engines: none (built without the ggml feature)".into()];
    }
    let engines = ggtts_core::engines::model_engines();
    if engines.is_empty() {
        return vec!["engines: none (built without the ggml feature)".into()];
    }
    engines
        .iter()
        .map(|e| {
            let runs_on = ggtts_core::engines::row(e).map_or_else(|| vec!["cpu"], |row| (row.capabilities)().devices);
            let backends: Vec<&str> = ["cpu", "cuda"]
                .into_iter()
                .filter(|b| (*b == "cpu" || cuda) && runs_on.contains(b))
                .collect();
            format!("engine {e} backends {}", backends.join(","))
        })
        .collect()
}

/// `--models`: a header and one line per release this build can download ([`ggtts_models::listing`]), checked against
/// the per-user cache (`GGTTS_CACHE_DIR` overrides where), tab-separated.
fn list_models(env: &dyn Fn(&str) -> Option<String>) -> Result<Vec<String>, String> {
    let root = match env(ggtts_models::CACHE_ENV).filter(|v| !v.is_empty()) {
        Some(dir) => PathBuf::from(dir),
        None => ggtts_models::Cache::default_root()?,
    };
    let mut lines = vec!["name\tengine\tsize\tlicence\tcache\tdefault".to_string()];
    lines.extend(ggtts_models::listing(&ggtts_models::Cache::new(root))?);
    Ok(lines)
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let env = |name: &str| std::env::var(name).ok();
    // One parser, the table's: every flag and the environment variables it spells (GGTTS_LOG_LEVEL and
    // GGTTS_LOG_FORMAT among them), flags winning.
    let parsed = options_from(&args, &env);
    if let Some(r) = parsed.as_ref().err().filter(|r| is_logging(r)) {
        refusal_settings(&args, &env).stderr(
            LogLevel::Error,
            "error",
            "logging_config",
            format_args!("{}", refusal_message(r, &args)),
        );
        return ExitCode::from(ggtts_instruments::runner::EXIT_RENDER_FAILED);
    }
    // `--version` and `--help` stand alone, after any logging flags.
    let first = options::walk_args(&args)
        .into_iter()
        .find(|a| {
            !a.row
                .is_some_and(|d| d.key() == "observe.log_level" || d.key() == "observe.log_format")
        })
        .map(|a| a.flag);
    match first {
        None | Some("--version") | Some("-V") => {
            for line in ggtts_core::version_lines(BINARY) {
                println!("{line}");
            }
            for line in engine_lines() {
                println!("{line}");
            }
            ExitCode::SUCCESS
        }
        Some("--models") => match list_models(&env) {
            Ok(lines) => {
                for line in lines {
                    println!("{line}");
                }
                ExitCode::SUCCESS
            }
            Err(e) => {
                eprintln!("error: {e}");
                ExitCode::from(ggtts_instruments::runner::EXIT_RENDER_FAILED)
            }
        },
        Some("--configure") => match configure(&args, &env) {
            Ok(lines) => {
                for line in lines {
                    println!("{line}");
                }
                ExitCode::SUCCESS
            }
            Err(e) => {
                eprintln!("error: {e}");
                ExitCode::from(ggtts_instruments::runner::EXIT_RENDER_FAILED)
            }
        },
        Some("--benchmark") => match run_benchmark(&args, &env) {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("error: {e}");
                ExitCode::from(ggtts_instruments::runner::EXIT_RENDER_FAILED)
            }
        },
        Some("-h") | Some("--help") => {
            println!("{USAGE}\n\n{STREAMS}");
            println!("{MODELS_HELP}");
            println!("{CONFIGURE_HELP}");
            println!("{}", benchmark::HELP);
            println!("{INSTRUMENTS_HELP}");
            ExitCode::SUCCESS
        }
        Some(_) => {
            // The usage helps after a command line that did not parse; after a refused model, voice or render it
            // only buries the reason.
            let (log, result, bad_arguments) = match parsed {
                Ok(a) => {
                    let log = log_settings(&a);
                    install_engine_log(log);
                    (log, render(a, log), false)
                }
                Err(r) => (
                    refusal_settings(&args, &env),
                    Err(refusal_message(&r, &args)),
                    shows_usage(&r),
                ),
            };
            match result {
                Ok(code) => ExitCode::from(code),
                Err(e) => {
                    log.stderr(LogLevel::Error, "error", "command_failed", format_args!("{e}"));
                    if bad_arguments && log.format == LogFormat::Text {
                        eprintln!("{USAGE}");
                    }
                    ExitCode::from(ggtts_instruments::runner::EXIT_RENDER_FAILED)
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_cuda_build_lists_cuda_only_for_engines_that_run_on_it() {
        let lines = super::engine_lines_for(true, true);
        for line in &lines {
            let mut words = line.split(' ');
            let engine = words.nth(1).unwrap();
            let caps = (ggtts_core::engines::row(engine).unwrap().capabilities)();
            let listed = line.rsplit(' ').next().unwrap();
            assert_eq!(listed.contains("cuda"), caps.devices.contains(&"cuda"), "{line}");
        }
        assert!(
            lines.contains(&"engine qwen3-tts backends cpu,cuda".to_string()),
            "{lines:?}"
        );
        assert!(
            lines.contains(&"engine voxcpm backends cpu,cuda".to_string()),
            "{lines:?}"
        );
        assert!(super::engine_lines_for(true, false)
            .iter()
            .all(|l| l.ends_with(" backends cpu")));
        assert_eq!(
            super::engine_lines_for(false, true),
            ["engines: none (built without the ggml feature)"]
        );
    }

    use super::*;
    use ggtts_core::engine::{ChunkRequest, EngineError, EngineInfo, Generated, Pcm};
    use ggtts_core::profile::Profile;

    /// A command line as `ggtts-render` reads it, with no environment, refused in its own words.
    #[test]
    fn layer_stats_publication_never_replaces_or_leaves_partial_destination() {
        let dir = std::env::temp_dir().join(format!("ggtts-stats-publish-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let dest = dir.join("stats.json");
        std::fs::write(&dest, b"existing").unwrap();
        assert!(publish_layer_stats(&dest, b"new").is_err());
        assert_eq!(std::fs::read(&dest).unwrap(), b"existing");
        std::fs::remove_file(&dest).unwrap();
        publish_layer_stats(&dest, b"complete").unwrap();
        assert_eq!(std::fs::read(&dest).unwrap(), b"complete");
        assert!(publish_layer_stats(&dir.join("missing").join("stats"), b"x").is_err());
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn feedback_publication_refuses_existing_and_rolls_back_companion() {
        let dir = std::env::temp_dir().join(format!("ggtts-feedback-publish-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let page = dir.join("page.html");
        let sidecar = feedback_companion(&page);
        std::fs::write(&page, b"existing").unwrap();
        assert!(publish_feedback(&page, b"new", b"metadata").is_err());
        assert_eq!(std::fs::read(&page).unwrap(), b"existing");
        assert!(!sidecar.exists());
        std::fs::remove_file(&page).unwrap();
        std::fs::write(&sidecar, b"old metadata").unwrap();
        assert!(publish_feedback(&page, b"new", b"metadata").is_err());
        assert!(!page.exists());
        assert_eq!(std::fs::read(&sidecar).unwrap(), b"old metadata");
        std::fs::remove_dir_all(dir).unwrap();
    }

    fn parse<S: AsRef<str>>(args: &[S]) -> Result<Options, String> {
        let args: Vec<String> = args.iter().map(|s| s.as_ref().to_string()).collect();
        options_from(&args, &|_| None).map_err(|r| refusal_message(&r, &args))
    }

    /// The options of a command line `ggtts-render` takes.
    fn opts<S: AsRef<str>>(args: &[S]) -> Options {
        parse(args).unwrap()
    }

    /// A path as a command-line argument.
    fn arg(p: &Path) -> String {
        p.to_string_lossy().into_owned()
    }

    #[test]
    fn instrument_device_inherits_render_and_respects_override() {
        let device = |args: &[&str]| ggtts_instruments::options::resolve(&opts(args)).unwrap().device;
        assert_eq!(device(&["--device", "cuda"]).as_deref(), Some("cuda"));
        assert_eq!(
            device(&["--device", "cuda", "--instrument-device", "cpu"]).as_deref(),
            Some("cpu")
        );
        assert_eq!(device(&[]).as_deref(), Some("cpu"));
    }

    /// AC1 of #289: the flags `USAGE` names are the table's flags of every section `ggtts-render` takes (each row by
    /// its first spelling, and a three-state boolean by its `--no-` spelling too), and every spelling of those rows is
    /// accepted. A `ggtts-book` flag is refused.
    #[test]
    fn usage_names_every_table_flag_ggtts_render_takes_and_no_other() {
        use std::collections::BTreeSet;
        let usage: BTreeSet<&str> = USAGE
            .split(|c: char| !(c.is_ascii_alphanumeric() || c == '-'))
            .filter(|w| {
                w.starts_with("--")
                    && *w != "--version"
                    && *w != "--models"
                    && *w != "--configure"
                    && *w != "--benchmark"
            })
            .collect();
        // Each row by its first spelling, and a three-state boolean by its negative spelling too (`--no-<flag>`).
        let table: BTreeSet<&str> = options::TABLE
            .iter()
            .filter(|d| accepts(d))
            .flat_map(|d| {
                let first = d.flags.first().copied();
                let negative = d.flags.iter().copied().find(|f| f.starts_with("--no-"));
                first.into_iter().chain(negative)
            })
            .collect();
        assert_eq!(usage, table, "USAGE and the table's ggtts-render flags differ");
        let sample = |d: &options::Descriptor| match d.kind {
            options::Kind::Bool => None,
            options::Kind::Int { min, .. } => Some(min.max(1).to_string()),
            options::Kind::Seed | options::Kind::Number { .. } => Some("1".into()),
            options::Kind::Choice(list) => Some(list[0].into()),
            options::Kind::Layers => Some("3".into()),
            options::Kind::Numbers => Some("1.5".into()),
            _ => Some("x".into()),
        };
        for d in options::TABLE.iter().filter(|d| !d.flags.is_empty()) {
            let value = sample(d);
            // What it requires, and what that requires in turn (`steer_scales` needs `steer_layers`, which needs
            // `steer`), each with a value of its own kind.
            let mut needed = Vec::new();
            let mut seen = BTreeSet::from([d.name]);
            let mut at = d.requires;
            while let Some(r) = at {
                if !seen.insert(r) {
                    break;
                }
                let n = options::TABLE
                    .iter()
                    .find(|n| n.section == d.section && n.name == r)
                    .expect("a required option is a row");
                needed.push(n.flags[0].to_string());
                needed.extend(sample(n));
                at = n.requires;
            }
            for f in d.flags {
                let mut line = vec![f.to_string()];
                line.extend(value.clone());
                line.extend(needed.clone());
                let got = parse(&line);
                if accepts(d) {
                    assert!(got.is_ok(), "{line:?}: {got:?}");
                } else {
                    assert_eq!(got.err(), Some(format!("invalid argument: {f}")), "{line:?}");
                }
            }
        }
    }

    /// AC4 of #289: each is refused while the command line is read, before any model file is touched, with the
    /// message `ggtts-render` has always given, and the usage follows it only where it always did.
    #[test]
    fn bad_command_lines_are_refused_with_the_messages_they_always_had() {
        // Refused after the command line was read before #289: no usage after the message.
        let late = [
            "--trace-level requires --trace",
            "--stream-raw needs --stream",
            "--stream-format needs --stream",
            "--stream-level-seconds needs --stream",
            "--steer-scale and --steer-layers need --steer",
            "--device must be cpu or cuda, not tpu",
            "--stream-format must be wav or s16le, not mp3",
            "text is empty",
            "--instrument-timeout: must be a positive number of seconds",
            // A logging refusal is reported as a logging configuration error, never with the usage.
            "log level must be error, warn, info, debug or trace",
        ];
        for (line, want) in [
            (&["--text", ""][..], "text is empty"),
            (&["--text", "   "][..], "text is empty"),
            (
                &["--instrument-timeout", "-1"][..],
                "--instrument-timeout: must be a positive number of seconds",
            ),
            (
                &["--instrument-timeout", "x"][..],
                "--instrument-timeout: must be a positive number of seconds",
            ),
            (&["render.seed"][..], "invalid argument: render.seed"),
            (
                &["--text", "hi", "render.seed", "7"][..],
                "invalid argument: render.seed",
            ),
            (&["--bogus"][..], "invalid argument: --bogus"),
            (&["--steer-scale", "nan"][..], "--steer-scale must be a finite number"),
            (&["--steer-scale", "x"][..], "--steer-scale needs a number"),
            (&["--trace-level", "3"][..], "--trace-level must be 1 or 2"),
            (&["--trace-level", "2"][..], "--trace-level requires --trace"),
            (&["--stream-raw"][..], "--stream-raw needs --stream"),
            (&["--stream-format", "s16le"][..], "--stream-format needs --stream"),
            (
                &["--stream-level-seconds", "2"][..],
                "--stream-level-seconds needs --stream",
            ),
            (
                &["--stream", "-", "--stream-level-seconds", "-1"][..],
                "--stream-level-seconds must be 0 or more",
            ),
            (
                &["--steer-scale", "0.5"][..],
                "--steer-scale and --steer-layers need --steer",
            ),
            (
                &["--steer-layers", "3"][..],
                "--steer-scale and --steer-layers need --steer",
            ),
            (&["--seed", "-1"][..], "--seed needs an integer"),
            (&["--threads", "four"][..], "--threads needs an integer"),
            (&["--speaker", " "][..], "--speaker must not be empty"),
            (&["--device", "tpu"][..], "--device must be cpu or cuda, not tpu"),
            (
                &["--stream", "-", "--stream-format", "mp3"][..],
                "--stream-format must be wav or s16le, not mp3",
            ),
            (
                &["--log-level", "loud"][..],
                "log level must be error, warn, info, debug or trace",
            ),
            (&["--out"][..], "--out needs a value"),
        ] {
            // A model that does not exist, so any attempt to read it would fail differently.
            let mut full: Vec<String> = vec!["--model".into(), "/no/such/model.gguf".into()];
            full.extend(line.iter().map(|s| s.to_string()));
            let r = options_from(&full, &|_| None).unwrap_err();
            assert_eq!(refusal_message(&r, &full), want, "{line:?}");
            assert_eq!(
                shows_usage(&r),
                !late.contains(&want),
                "{line:?}: the usage after {want:?}"
            );
        }
        // raw is s16le, as it always was.
        let o = opts(&["--stream", "-", "--stream-format", "raw"]);
        assert_eq!(o.output.stream_format.as_deref(), Some("raw"));
        assert!(Container::parse("raw").is_some());
    }

    /// AC6 of #289: `GGTTS_LOG_LEVEL` and `GGTTS_LOG_FORMAT` are read through the table, and a flag wins over its
    /// variable, which is then not read at all.
    #[test]
    fn the_logging_variables_are_read_through_the_table_and_a_flag_wins() {
        fn env(pairs: &'static [(&'static str, &'static str)]) -> impl Fn(&str) -> Option<String> {
            move |name| pairs.iter().find(|(k, _)| *k == name).map(|(_, v)| v.to_string())
        }
        let settings = |args: &[&str], vars: &'static [(&'static str, &'static str)]| {
            let args: Vec<String> = args.iter().map(|s| s.to_string()).collect();
            options_from(&args, &env(vars)).map(|o| log_settings(&o))
        };
        let both = &[("GGTTS_LOG_LEVEL", "debug"), ("GGTTS_LOG_FORMAT", "json")];
        assert_eq!(
            settings(&[], both).unwrap(),
            LogSettings {
                level: LogLevel::Debug,
                format: LogFormat::Json
            }
        );
        assert_eq!(
            settings(&["--log-level", "error", "--log-format", "text"], both).unwrap(),
            LogSettings {
                level: LogLevel::Error,
                format: LogFormat::Text
            }
        );
        assert_eq!(settings(&[], &[]).unwrap(), LogSettings::default());
        // The model cache's variable is read through the table too, and is where the cache is.
        let o = options_from(&[], &env(&[("GGTTS_CACHE_DIR", "/tmp/ggtts-cache-from-env")])).unwrap();
        assert_eq!(cache_for(&o).unwrap().root(), Path::new("/tmp/ggtts-cache-from-env"));
        // An unusable variable is never read under its flag, and is refused, in the logging words, without it.
        let unusable = &[("GGTTS_LOG_FORMAT", "yaml")];
        assert_eq!(
            settings(&["--log-format", "json"], unusable).unwrap().format,
            LogFormat::Json
        );
        let r = options_from(&[], &env(unusable)).unwrap_err();
        assert!(is_logging(&r));
        assert_eq!(refusal_message(&r, &[]), "log format must be text or json");
        // A refusal is reported in the format asked for, by the flag over the variable.
        let line = |a: &[&str]| a.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let format = |a: &[&str], vars| refusal_settings(&line(a), &env(vars)).format;
        assert_eq!(
            format(&["--log-level", "loud", "--log-format", "json"], &[]),
            LogFormat::Json
        );
        assert_eq!(format(&["--bogus"], &[("GGTTS_LOG_FORMAT", "json")]), LogFormat::Json);
        assert_eq!(
            format(&["--log-format", "text", "--bogus"], &[("GGTTS_LOG_FORMAT", "json")]),
            LogFormat::Text
        );
    }

    #[test]
    fn engine_is_dropped_before_instrument_child_and_timing_keeps_metadata() {
        struct MarkedEngine {
            inner: ggtts_fake::FakeEngine,
            marker: PathBuf,
        }
        impl Drop for MarkedEngine {
            fn drop(&mut self) {
                std::fs::write(&self.marker, b"dropped").unwrap();
            }
        }
        impl Engine for MarkedEngine {
            fn info(&self) -> &EngineInfo {
                self.inner.info()
            }
            fn profile(&self) -> &Profile {
                self.inner.profile()
            }
            fn generate(&mut self, req: &ChunkRequest<'_>) -> Result<Generated, EngineError> {
                self.inner.generate(req)
            }
            fn decode(&mut self, req: &ggtts_core::engine::DecodeRequest<'_>) -> Result<Pcm, EngineError> {
                self.inner.decode(req)
            }
        }
        let root = std::env::temp_dir().join(format!("ggtts-engine-drop-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        let script = root.join("instrument.py");
        let marker = root.join("dropped");
        let sdk = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../instruments/python");
        std::fs::write(
            &script,
            format!(
                "import sys,pathlib\nsys.path.insert(0,{:?})\nfrom ggtts_instrument import run\ndef measure(c,e):\n assert pathlib.Path(c.config['marker']).read_text()=='dropped'\n e.metric('checked',1,'1','neutral',render=c.render)\nsys.exit(run(measure,'lifecycle','1',hooks=[]))\n",
                sdk.to_string_lossy()
            ),
        )
        .unwrap();
        let python = std::env::var("GGTTS_PYTHON").unwrap_or_else(|_| {
            if cfg!(windows) {
                "python".into()
            } else {
                "python3".into()
            }
        });
        let timing = root.join("timing.json");
        let spec = format!(
            "lifecycle,command={},interpreter={python},version=1,arg.marker={}",
            script.display(),
            marker.display()
        );
        let args = opts(&[
            "--engine",
            "fake",
            "--text",
            "hello",
            "--out",
            &arg(&root.join("out.flac")),
            "--report",
            &arg(&root.join("report")),
            "--timing-report",
            &arg(&timing),
            "--instrument",
            &spec,
            "--require",
            "lifecycle",
        ]);
        let log = LogSettings {
            level: LogLevel::Error,
            format: LogFormat::Text,
        };
        let code = render_with_loader(args, log, move |_, _, _| {
            Ok(Box::new(MarkedEngine {
                inner: ggtts_fake::FakeEngine::default(),
                marker,
            }))
        })
        .unwrap();
        assert_eq!(code, 0);
        let report: serde_json::Value = serde_json::from_slice(&std::fs::read(timing).unwrap()).unwrap();
        assert_eq!(report["engine"], "fake");
        let _ = std::fs::remove_dir_all(root);
    }

    #[cfg(feature = "ggml")]
    #[test]
    fn qwen_voice_uses_explicit_speaker_or_leaves_it_to_the_model() {
        // Empty: the engine resolves the model's default speaker at load.
        assert_eq!(qwen_voice(&Options::default()).unwrap().speaker, "");
        let args = opts(&["--speaker", "hk_voice_343"]);
        assert_eq!(qwen_voice(&args).unwrap().speaker, "hk_voice_343");
        let args = opts(&["--speaker", "hk_voice_777", "--story", "story"]);
        assert_eq!(qwen_voice(&args).unwrap().speaker, "hk_voice_777");
    }

    #[test]
    fn speaker_selection_is_qwen_only_and_reaches_the_loader() {
        let a = opts(&["--speaker", "hk_voice_343"]);
        assert_eq!(a.load.speaker.as_deref(), Some("hk_voice_343"));
        assert!(parse(&["--speaker", "  "]).is_err());
        assert!(parse(&["--speaker"]).is_err());
        let log = LogSettings {
            level: LogLevel::Error,
            format: LogFormat::Text,
        };
        // Both paths given, so nothing is resolved from the cache.
        let args = opts(&[
            "--engine",
            "qwen3-tts",
            "--model",
            "unused.gguf",
            "--codec",
            "unused-codec",
            "--text",
            "hello",
            "--out",
            "unused.flac",
            "--speaker",
            "hk_voice_343",
        ]);
        let err = render_with_loader(args, log, |name, a, _| {
            assert_eq!(name, "qwen3-tts");
            assert_eq!(a.load.speaker.as_deref(), Some("hk_voice_343"));
            Err("loader reached".into())
        })
        .unwrap_err();
        assert_eq!(err, "loader reached");
        let args = opts(&[
            "--engine",
            "fake",
            "--text",
            "hello",
            "--out",
            "unused.flac",
            "--speaker",
            "hk_voice_343",
        ]);
        let err = render_with_loader(args, log, |_, _, _| panic!("must reject before loading")).unwrap_err();
        assert!(err.contains("only supported by the qwen3-tts engine"));
    }

    /// The fake engine, recording each request's instruction.
    struct Instructed {
        inner: ggtts_fake::FakeEngine,
        seen: std::rc::Rc<std::cell::RefCell<Vec<Option<String>>>>,
    }

    impl Engine for Instructed {
        fn capabilities(&self) -> Capabilities {
            Capabilities::of("qwen3-tts").unwrap()
        }
        fn info(&self) -> &EngineInfo {
            self.inner.info()
        }
        fn profile(&self) -> &Profile {
            self.inner.profile()
        }
        fn generate(&mut self, req: &ChunkRequest<'_>) -> Result<Generated, EngineError> {
            self.seen.borrow_mut().push(req.instruction.map(str::to_string));
            self.inner.generate(&ChunkRequest {
                instruction: None,
                ..*req
            })
        }
        fn decode(&mut self, req: &ggtts_core::engine::DecodeRequest<'_>) -> Result<Pcm, EngineError> {
            self.inner.decode(req)
        }
    }

    #[test]
    fn instruction_is_one_flag_that_reaches_every_request_and_only_qwen() {
        let a = opts(&["--instruction", "Speak slowly."]);
        assert_eq!(a.render.instruction.as_deref(), Some("Speak slowly."));
        assert_eq!(opts(&["--instruction", ""]).render.instruction.as_deref(), Some(""));
        assert!(parse(&["--instruction"]).is_err());
        let log = LogSettings {
            level: LogLevel::Error,
            format: LogFormat::Text,
        };
        // The model files come from a prepared cache, so nothing is downloaded or hashed.
        let (dir, cache) = prepared_cache("instruction-flag");
        // The text path and the story path both hand the instruction to every request, as given.
        for story in [false, true] {
            let seen = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
            let input = if story {
                ["--story", "story.txt"]
            } else {
                ["--text", "今日天氣好好。"]
            };
            let out = arg(&dir.join(format!("{story}.flac")));
            let args = opts(&[
                "--engine",
                "qwen3-tts",
                "--offline",
                input[0],
                input[1],
                "--out",
                &out,
                "--instruction",
                "Speak slowly.",
            ]);
            let s = seen.clone();
            render_with_models(
                args,
                log,
                move |name, a, _| {
                    assert_eq!(name, "qwen3-tts");
                    assert_eq!(a.render.instruction.as_deref(), Some("Speak slowly."));
                    Ok(Box::new(Instructed {
                        inner: ggtts_fake::FakeEngine::default(),
                        seen: s,
                    }) as Box<dyn Engine>)
                },
                |_| Ok("Title\n今日天氣好好，我哋去公園行下。佢話聽日會早啲返嚟食飯。\n".into()),
                open_stream,
                |a, name, log| {
                    resolve_models_with(a, name, log, true, &|| Ok(cache.clone()), &NoNetwork, &mut Vec::new())
                },
            )
            .unwrap();
            let seen = seen.borrow();
            assert!(!seen.is_empty(), "story {story}: no request");
            assert!(
                seen.iter().all(|i| i.as_deref() == Some("Speak slowly.")),
                "story {story}: {seen:?}"
            );
        }
        // Another engine refuses a non-empty instruction before loading; an empty one is no instruction.
        let fake = |instruction: &str| {
            opts(&[
                "--engine",
                "fake",
                "--text",
                "今日天氣好好。",
                "--out",
                &arg(&dir.join("fake.flac")),
                "--instruction",
                instruction,
            ])
        };
        let err = render_with_loader(fake("Speak slowly."), log, |_, _, _| {
            panic!("must reject before loading")
        })
        .unwrap_err();
        assert!(
            err.contains(
                "render.instruction: the fake engine takes no style instruction, which is only supported by the \
                 qwen3-tts engine's custom_voice (1.7B) and voice_design checkpoints and the voxcpm engine's VoxCPM2 \
                 checkpoints"
            ),
            "{err}"
        );
        assert_eq!(render_with_loader(fake(""), log, load_engine).unwrap(), 0);
        std::fs::remove_dir_all(&dir).ok();
    }

    struct EmptyThenAudio {
        inner: ggtts_fake::FakeEngine,
        profile: Profile,
        calls: usize,
        all_empty: bool,
    }

    impl EmptyThenAudio {
        fn new(all_empty: bool) -> Self {
            let inner = ggtts_fake::FakeEngine::default();
            let profile = Profile {
                min_chunk_chars: 0,
                redraw: 0,
                pauses: &[],
                default_pause_s: 0.0,
                para_extra_s: 0.0,
                hold_clause_s: 0.0,
                hold_sentence_s: 0.0,
                objectives: ggtts_core::planning::Objectives::DEFAULT,
                ..*inner.profile()
            };
            Self {
                inner,
                profile,
                calls: 0,
                all_empty,
            }
        }
    }

    impl Engine for EmptyThenAudio {
        fn info(&self) -> &EngineInfo {
            self.inner.info()
        }
        fn profile(&self) -> &Profile {
            &self.profile
        }
        fn generate(&mut self, req: &ChunkRequest<'_>) -> Result<Generated, EngineError> {
            self.inner.generate(req)
        }
        fn decode(&mut self, req: &ggtts_core::engine::DecodeRequest<'_>) -> Result<Pcm, EngineError> {
            self.calls += 1;
            if self.all_empty || self.calls == 1 {
                Ok(Pcm {
                    samples: Vec::new(),
                    sample_rate: 24_000,
                })
            } else {
                self.inner.decode(req)
            }
        }
    }

    #[test]
    fn story_read_delay_is_outside_render_timing() {
        let root = std::env::temp_dir().join(format!("ggtts-story-clock-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        let story = root.join("story.txt");
        std::fs::write(&story, "Title\nA short sentence.\n").unwrap();
        let report = root.join("timing.json");
        let args = opts(&[
            "--engine",
            "fake",
            "--story",
            &arg(&story),
            "--stream",
            &arg(&root.join("stream.wav")),
            "--stream-raw",
            "--timing-report",
            &arg(&report),
        ]);
        let log = LogSettings {
            level: LogLevel::Error,
            format: LogFormat::Text,
        };
        let wall = Instant::now();
        let code = render_with_story_reader(
            args,
            log,
            |_, _, _| Ok(Box::new(ggtts_fake::FakeEngine::default())),
            |path| {
                std::thread::sleep(std::time::Duration::from_millis(1200));
                std::fs::read_to_string(path).map_err(|e| e.to_string())
            },
        )
        .unwrap();
        let elapsed = wall.elapsed().as_millis();
        assert_eq!(code, 0);
        let timing: serde_json::Value = serde_json::from_slice(&std::fs::read(report).unwrap()).unwrap();
        let render_ms = u128::from(timing["render_ms"].as_u64().unwrap());
        assert!(timing["stream"]["first_audio_ms"].is_number());
        assert!(
            elapsed.saturating_sub(render_ms) >= 900,
            "story read delay was included in render timing"
        );
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn slow_stream_handoff_is_in_the_cli_timing_report_without_changing_output() {
        use std::io::Write;
        use std::sync::{Arc, Mutex};
        use std::time::Duration;

        struct Capture {
            bytes: Arc<Mutex<Vec<u8>>>,
            delay: Option<Duration>,
        }
        impl Write for Capture {
            fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
                if let Some(delay) = self.delay.take() {
                    std::thread::sleep(delay);
                }
                self.bytes.lock().unwrap().extend_from_slice(bytes);
                Ok(bytes.len())
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }
        let root = std::env::temp_dir().join(format!("ggtts-handoff-control-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        let run = |name: &str, delay: Option<Duration>| {
            let timing_path = root.join(format!("{name}-timing.json"));
            let trace_path = root.join(format!("{name}-trace.jsonl"));
            let args = opts(&[
                "--engine",
                "fake",
                "--story",
                &arg(&root.join("story.txt")),
                "--stream",
                "in-memory",
                "--stream-raw",
                "--timing-report",
                &arg(&timing_path),
                "--trace",
                &arg(&trace_path),
                "--trace-level",
                "2",
            ]);
            let log = LogSettings {
                level: LogLevel::Error,
                format: LogFormat::Text,
            };
            let bytes = Arc::new(Mutex::new(Vec::new()));
            let capture = bytes.clone();
            let code = render_with_stream_opener(
                args,
                log,
                |_, _, _| Ok(Box::new(ggtts_fake::FakeEngine::default())),
                |_| Ok("Title\nA short sentence.\nAnother sentence.\n".into()),
                move |_| {
                    Ok(Some(StreamWriter::new(
                        Box::new(Capture { bytes: capture, delay }),
                        Container::RawS16,
                    )))
                },
            )
            .unwrap();
            assert_eq!(code, 0);
            let timing: serde_json::Value = serde_json::from_slice(&std::fs::read(timing_path).unwrap()).unwrap();
            let tokens: Vec<_> = std::fs::read_to_string(trace_path)
                .unwrap()
                .lines()
                .map(|line| serde_json::from_str::<serde_json::Value>(line).unwrap())
                .filter(|event| event["ev"] == "step")
                .map(|event| (event["token"].clone(), event["cb"].clone()))
                .collect();
            let audio = bytes.lock().unwrap().clone();
            (timing, tokens, audio)
        };
        let (baseline, baseline_tokens, baseline_audio) = run("baseline", None);
        let (slow, slow_tokens, slow_audio) = run("slow", Some(Duration::from_millis(150)));
        assert!(!baseline_audio.is_empty());
        assert!(!baseline_tokens.is_empty());
        assert_eq!(baseline_audio, slow_audio);
        assert_eq!(baseline_tokens, slow_tokens);
        assert!(baseline["stream"]["write_ns"].is_number());
        assert!(slow["stream"]["write_ns"].as_u64().unwrap() >= 150_000_000);
        assert!(slow["render_ms"].as_u64().unwrap() >= 150);
        assert!(slow["stream"]["writes"].as_u64().unwrap() > 0);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn first_audio_requires_a_successful_nonempty_pcm_write() {
        for container in [Container::Wav, Container::RawS16] {
            let mut writer = StreamWriter::new(Vec::new(), container);
            let mut timing = StreamTiming::default();
            let start = Instant::now();
            timing.write(&mut writer, &[], 24_000, start).unwrap();
            assert_eq!(timing.first_audio_ms, None);
            assert_eq!(timing.writes, 1);
            assert_eq!(writer.samples(), 0);
            timing.write(&mut writer, &[0.25], 24_000, start).unwrap();
            let first = timing.first_audio_ms;
            assert!(first.is_some());
            assert_eq!(timing.writes, 2);
            timing.write(&mut writer, &[], 24_000, start).unwrap();
            assert_eq!(timing.first_audio_ms, first);
            assert_eq!(timing.writes, 3);
            assert_eq!(writer.samples(), 1);
            assert!(!writer.into_inner().is_empty());
        }
        struct Broken;
        impl std::io::Write for Broken {
            fn write(&mut self, _: &[u8]) -> std::io::Result<usize> {
                Err(std::io::Error::other("broken"))
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }
        let mut writer = StreamWriter::new(Broken, Container::Wav);
        let mut timing = StreamTiming::default();
        assert!(timing.write(&mut writer, &[0.25], 24_000, Instant::now()).is_err());
        assert_eq!(timing.first_audio_ms, None);
        assert_eq!(timing.writes, 0);
    }

    #[test]
    fn empty_decode_has_no_first_audio_in_text_or_story_reports() {
        let root = std::env::temp_dir().join(format!("ggtts-empty-first-audio-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        let log = LogSettings {
            level: LogLevel::Error,
            format: LogFormat::Text,
        };
        for mode in ["text", "raw-story", "held-story", "mixed-story"] {
            let stream = root.join(format!("{mode}.wav"));
            let report = root.join(format!("{mode}.json"));
            let trace = root.join(format!("{mode}.jsonl"));
            let story = root.join(format!("{mode}.txt"));
            let mut line = vec![
                "--engine".to_string(),
                "fake".into(),
                "--stream".into(),
                arg(&stream),
                "--timing-report".into(),
                arg(&report),
            ];
            if mode == "text" {
                line.extend(["--text".into(), "A test.".into()]);
            } else {
                std::fs::write(&story, "Title\nFirst sentence.\nSecond sentence.\n").unwrap();
                line.extend(["--story".into(), arg(&story), "--trace".into(), arg(&trace)]);
                if mode == "raw-story" || mode == "mixed-story" {
                    line.push("--stream-raw".into());
                } else {
                    line.extend(["--stream-level-seconds".into(), "60".into()]);
                }
            }
            let args = opts(&line);
            let all_empty = mode != "mixed-story";
            let code =
                render_with_loader(args, log, move |_, _, _| Ok(Box::new(EmptyThenAudio::new(all_empty)))).unwrap();
            assert_eq!(code, 0);
            let timing: serde_json::Value = serde_json::from_slice(&std::fs::read(&report).unwrap()).unwrap();
            if all_empty {
                assert!(timing["stream"]["first_audio_ms"].is_null(), "{mode}");
                assert!(timing["stream"]["writes"].as_u64().unwrap() >= 1, "{mode}");
                assert_eq!(std::fs::read(&stream).unwrap().len(), 44, "{mode}");
            } else {
                assert!(timing["stream"]["first_audio_ms"].is_number(), "{mode}");
                assert!(timing["stream"]["writes"].as_u64().unwrap() >= 2, "{mode}");
            }
            if mode != "text" {
                let events: Vec<serde_json::Value> = std::fs::read_to_string(&trace)
                    .unwrap()
                    .lines()
                    .map(|line| serde_json::from_str(line).unwrap())
                    .collect();
                let firsts = events
                    .iter()
                    .filter(|v| v["ev"] == "timing" && v["stage"] == "first_audio")
                    .count();
                assert_eq!(firsts, usize::from(!all_empty), "{mode}");
            }
        }
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn empty_stream_makes_required_timing_incomplete() {
        let root = std::env::temp_dir().join(format!("ggtts-empty-required-timing-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        let story = root.join("story.txt");
        std::fs::write(&story, "Title\nA short sentence.\n").unwrap();
        let trace = root.join("trace.jsonl");
        let report = root.join("report");
        let args = opts(&[
            "--engine",
            "fake",
            "--story",
            &arg(&story),
            "--out",
            &arg(&root.join("out.flac")),
            "--stream",
            &arg(&root.join("stream.wav")),
            "--trace",
            &arg(&trace),
            "--report",
            &arg(&report),
            "--instrument",
            "render-timing",
            "--require",
            "render-timing",
        ]);
        let log = LogSettings {
            level: LogLevel::Error,
            format: LogFormat::Text,
        };
        let code = render_with_loader(args, log, |_, _, _| Ok(Box::new(EmptyThenAudio::new(true)))).unwrap();
        assert_eq!(
            code, 3,
            "missing first audio must make the required instrument incomplete"
        );
        let events: Vec<serde_json::Value> = std::fs::read_to_string(trace)
            .unwrap()
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect();
        assert!(events.iter().any(|v| v["ev"] == "end"));
        assert!(!events
            .iter()
            .any(|v| v["ev"] == "timing" && v["stage"] == "first_audio"));
        let envelope: serde_json::Value =
            serde_json::from_slice(&std::fs::read(report.join("instruments/render-timing/envelope.json")).unwrap())
                .unwrap();
        assert_eq!(envelope["status"], "skipped");
        assert_eq!(
            envelope["error"],
            "missing or invalid first_audio timing; a streaming v2 trace is required"
        );

        // The same instrument configuration must complete when a normal decoder supplies audio.
        let control = opts(&[
            "--engine",
            "fake",
            "--story",
            &arg(&root.join("story.txt")),
            "--out",
            &arg(&root.join("control.flac")),
            "--stream",
            &arg(&root.join("control.wav")),
            "--trace",
            &arg(&root.join("control.jsonl")),
            "--report",
            &arg(&root.join("control-report")),
            "--instrument",
            "render-timing",
            "--require",
            "render-timing",
        ]);
        let log = LogSettings {
            level: LogLevel::Error,
            format: LogFormat::Text,
        };
        let code = render_with_loader(control, log, |_, _, _| Ok(Box::new(ggtts_fake::FakeEngine::default()))).unwrap();
        assert_eq!(code, 0, "a normal stream must complete the required measurement");
        let envelope: serde_json::Value = serde_json::from_slice(
            &std::fs::read(root.join("control-report/instruments/render-timing/envelope.json")).unwrap(),
        )
        .unwrap();
        assert_eq!(envelope["status"], "ok");
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn model_resolution_uses_given_paths_and_never_fetches_for_them() {
        let log = LogSettings {
            level: LogLevel::Error,
            format: LogFormat::Text,
        };
        // The fake engine needs no model; a given one is still recorded.
        let mut a = Options::default();
        assert!(resolve_models(&mut a, "fake", log).unwrap().is_empty());
        let mut a = opts(&["--model", "m.gguf"]);
        let files = resolve_models(&mut a, "fake", log).unwrap();
        assert_eq!(
            (files[0].role.as_str(), files[0].source),
            ("model", ggtts_models::Source::Path)
        );
        // An engine with no default files needs its paths.
        let mut a = Options::default();
        let err = resolve_models(&mut a, "kitten-tts-2", log).unwrap_err();
        assert!(err.contains("--model is required"), "{err}");
        // Both Qwen paths given: used as they are, in the table's roles, with nothing downloaded or hashed.
        let mut a = opts(&["--model", "talker.gguf", "--codec", "codec.gguf", "--offline"]);
        let files = resolve_models(&mut a, "qwen3-tts", log).unwrap();
        let got: Vec<_> = files
            .iter()
            .map(|f| (f.role.as_str(), f.path.clone(), f.sha256.clone()))
            .collect();
        assert_eq!(
            got,
            [
                ("talker", PathBuf::from("talker.gguf"), None),
                ("codec", PathBuf::from("codec.gguf"), None)
            ]
        );
        assert_eq!(a.load.speaker, None, "a given talker keeps its own default speaker");
        // A build without engines downloads nothing for a render it cannot run.
        if !cfg!(feature = "ggml") {
            let mut a = Options::default();
            let err = resolve_models(&mut a, "qwen3-tts", log).unwrap_err();
            assert!(err.contains("no engines"), "{err}");
        }
    }

    #[test]
    fn the_download_notice_prints_at_every_log_level() {
        for format in [LogFormat::Text, LogFormat::Json] {
            for level in [LogLevel::Error, LogLevel::Warn, LogLevel::Info] {
                let mut out = Vec::new();
                model_notice(
                    LogSettings { level, format },
                    &mut out,
                    "downloading 2 file(s) of a release",
                );
                let text = String::from_utf8(out).unwrap();
                assert!(text.contains("downloading 2 file(s)"), "{level:?} {format:?}: {text:?}");
            }
        }
    }

    /// A fetcher that must not be reached.
    struct NoNetwork;
    impl ggtts_models::Fetch for NoNetwork {
        fn open(&self, url: &str) -> Result<Box<dyn std::io::Read>, String> {
            panic!("fetched {url}")
        }
    }

    /// A cache already holding the default files: each a sparse file of the pinned size, with the record of an
    /// earlier check, so nothing is downloaded or hashed.
    fn prepared_cache(name: &str) -> (PathBuf, ggtts_models::Cache) {
        let root = std::env::temp_dir().join(format!("ggtts-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let cache = ggtts_models::Cache::new(root.clone());
        for p in ggtts_models::QWEN3_TTS.files {
            let path = cache.path_for(p);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::File::create(&path).unwrap().set_len(p.size).unwrap();
            let mtime = std::fs::metadata(&path)
                .unwrap()
                .modified()
                .unwrap()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos();
            let record = serde_json::json!({"sha256": p.sha256, "size": p.size, "mtime_ns": mtime.to_string()});
            std::fs::write(
                path.with_file_name(format!("{}.verified", p.file_name)),
                record.to_string(),
            )
            .unwrap();
        }
        (root, cache)
    }

    /// `--instruction` with no `--model`: the default talker (a custom_voice export at 1.7B, which takes an
    /// instruction) is resolved from the cache, and the instruction reaches the loader and the request, and is
    /// recorded beside the model files in the timing and duration reports. Nothing is downloaded.
    #[test]
    fn an_instruction_works_with_the_default_model() {
        let (root, cache) = prepared_cache("default-instruction");
        let log = LogSettings {
            level: LogLevel::Error,
            format: LogFormat::Text,
        };
        let seen = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let s = seen.clone();
        let talker = cache.path_for(&ggtts_models::QWEN3_TTS.files[0]);
        let args = opts(&[
            "--text",
            "今日天氣好好。",
            "--out",
            &arg(&root.join("out.flac")),
            "--timing-report",
            &arg(&root.join("timing.json")),
            "--duration-report",
            &arg(&root.join("duration.json")),
            "--offline",
            "--instruction",
            "Speak slowly and softly.",
        ]);
        let code = render_with_models(
            args,
            log,
            move |name, a, model| {
                assert_eq!(name, "qwen3-tts");
                assert_eq!(model, talker.as_path());
                assert_eq!(a.load.speaker.as_deref(), Some("hk_voice_343"));
                assert_eq!(a.render.instruction.as_deref(), Some("Speak slowly and softly."));
                Ok(Box::new(Instructed {
                    inner: ggtts_fake::FakeEngine::default(),
                    seen: s,
                }) as Box<dyn Engine>)
            },
            |_| unreachable!("no story"),
            open_stream,
            |a, name, log| resolve_models_with(a, name, log, true, &|| Ok(cache.clone()), &NoNetwork, &mut Vec::new()),
        )
        .unwrap();
        assert_eq!(code, 0);
        assert_eq!(*seen.borrow(), [Some("Speak slowly and softly.".to_string())]);
        for report in ["timing.json", "duration.json"] {
            let doc: serde_json::Value = serde_json::from_slice(&std::fs::read(root.join(report)).unwrap()).unwrap();
            assert_eq!(doc["instruction"], "Speak slowly and softly.", "{report}");
            assert_eq!(doc["models"][0]["source"], "cache", "{report}");
        }
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn the_default_talker_gets_the_default_speaker() {
        let (root, cache) = prepared_cache("default-speaker");
        let log = LogSettings {
            level: LogLevel::Error,
            format: LogFormat::Text,
        };
        let resolve = |a: &mut Options| {
            let mut notice = Vec::new();
            resolve_models_with(
                a,
                "qwen3-tts",
                log,
                true,
                &|| Ok(cache.clone()),
                &NoNetwork,
                &mut notice,
            )
        };
        let mut a = opts(&["--offline"]);
        let files = resolve(&mut a).unwrap();
        assert_eq!(a.load.speaker.as_deref(), Some("hk_voice_343"));
        assert_eq!(a.load.model.as_deref(), Some(files[0].path.as_path()));
        assert_eq!(a.load.codec.as_deref(), Some(files[1].path.as_path()));
        // A speaker asked for is kept.
        let mut a = opts(&["--offline", "--speaker", "hk_voice_777"]);
        resolve(&mut a).unwrap();
        assert_eq!(a.load.speaker.as_deref(), Some("hk_voice_777"));
        // A given talker with the default codec keeps the talker's own default.
        let mut a = opts(&["--offline", "--model", "my-talker.gguf"]);
        let files = resolve(&mut a).unwrap();
        assert_eq!(a.load.speaker, None);
        assert_eq!(files[0].source, ggtts_models::Source::Path);
        assert_eq!(files[1].source, ggtts_models::Source::Cache);
        let _ = std::fs::remove_dir_all(root);
    }

    /// #1391 AC3, AC6: with a release that has no Mandarin, `cmn` is refused with its reason before the cache is opened or
    /// anything is fetched, for the load and for the one read, each under its own option. The default release takes every
    /// language of the option, and goes on to the files (#1428).
    #[test]
    fn a_release_refuses_mandarin_before_a_download() {
        let log = LogSettings {
            level: LogLevel::Error,
            format: LogFormat::Text,
        };
        let resolve = |args: &[&str], cache: &dyn Fn() -> Result<ggtts_models::Cache, String>| {
            let mut a = opts(args);
            resolve_models_with(&mut a, "qwen3-tts", log, true, cache, &NoNetwork, &mut Vec::new())
        };
        for name in ["hk-cantonese-1.7b-v0.0.5", "hk-cantonese-0.6b"] {
            for (flag, key) in [
                ("--language", "load.language"),
                ("--read-language", "render.read_language"),
            ] {
                let refused = resolve(&[flag, "cmn", "--model", name], &|| panic!("the cache was opened"));
                assert_eq!(
                    refused.unwrap_err(),
                    format!(
                        "{key}: cmn (Mandarin) refused: this model ({name}) reads Chinese text in Cantonese and has no \
                         Mandarin. Use yue or zh for Cantonese, or load a model whose file declares cmn."
                    )
                );
            }
        }
        let (root, cache) = prepared_cache("language");
        for flag in ["--language", "--read-language"] {
            for language in options::LANGUAGES {
                let files = resolve(&[flag, language], &|| Ok(cache.clone())).unwrap();
                assert_eq!(files.len(), ggtts_models::QWEN3_TTS.files.len(), "{flag} {language}");
            }
            // A talker given by path may speak Mandarin, whatever the release its codec comes from speaks: its own file
            // is asked when it opens.
            let files = resolve(&["--model", "my-talker.gguf", flag, "cmn"], &|| Ok(cache.clone())).unwrap();
            assert_eq!(files[0].path, Path::new("my-talker.gguf"));
            assert_eq!(files.len(), ggtts_models::QWEN3_TTS.files.len());
        }
        let _ = std::fs::remove_dir_all(root);
    }

    /// The latent engine as a model that has no Mandarin.
    struct NoMandarin(ggtts_fake::latent::LatentFake);

    const NO_MANDARIN: &str = "cmn (Mandarin) refused: this model has none.";

    impl Engine for NoMandarin {
        fn info(&self) -> &EngineInfo {
            self.0.info()
        }
        fn profile(&self) -> &Profile {
            self.0.profile()
        }
        fn unit_format(&self) -> Option<ggtts_core::engine::UnitFormat> {
            self.0.unit_format()
        }
        fn read_in(&mut self, language: Option<&str>) -> Result<(), String> {
            match language {
                Some("cmn") => Err(NO_MANDARIN.into()),
                other => self.0.read_in(other),
            }
        }
        fn generate(&mut self, req: &ChunkRequest<'_>) -> Result<Generated, EngineError> {
            self.0.generate(req)
        }
        fn decode(&mut self, req: &ggtts_core::engine::DecodeRequest<'_>) -> Result<Pcm, EngineError> {
            self.0.decode(req)
        }
    }

    /// #1391 AC6: a language the loaded model refuses, for the load or for the read, leaves every file of an earlier run
    /// as it was, and makes none that was not there. A read that is not refused writes them all.
    #[test]
    fn a_refused_language_leaves_the_files_of_an_earlier_run() {
        let log = LogSettings {
            level: LogLevel::Error,
            format: LogFormat::Text,
        };
        let root = std::env::temp_dir().join(format!("ggtts-refused-language-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        let outputs = [
            ("--out", "out.flac"),
            ("--stream", "stream.wav"),
            ("--trace", "trace.jsonl"),
            ("--codes", "codes.jsonl"),
        ]
        .map(|(flag, name)| (flag, root.join(name)));
        const EARLIER: &[u8] = b"an earlier run";
        let earlier = || {
            for (_, path) in &outputs {
                std::fs::write(path, EARLIER).unwrap();
            }
        };
        let render = |flag: &str, language: &str| {
            let mut line: Vec<String> = ["--engine", "fake-latent", "--text", "hello", flag, language]
                .map(String::from)
                .into();
            for (flag, path) in &outputs {
                line.extend([flag.to_string(), arg(path)]);
            }
            render_with_loader(opts(&line), log, |_, a, _| match a.load.language.as_deref() {
                Some("cmn") => Err(format!("load.language: {NO_MANDARIN}")),
                _ => Ok(Box::new(NoMandarin(Default::default())) as Box<dyn Engine>),
            })
        };
        for (flag, key) in [
            ("--language", "load.language"),
            ("--read-language", "render.read_language"),
        ] {
            earlier();
            assert_eq!(render(flag, "cmn"), Err(format!("{key}: {NO_MANDARIN}")));
            for (output, path) in &outputs {
                assert!(
                    std::fs::read(path).unwrap() == EARLIER,
                    "{flag} cmn changed the {output} file"
                );
                std::fs::remove_file(path).unwrap();
            }
            assert_eq!(render(flag, "cmn"), Err(format!("{key}: {NO_MANDARIN}")));
            for (output, path) in &outputs {
                assert!(!path.exists(), "{flag} cmn made the {output} file");
            }
            earlier();
            assert_eq!(render(flag, "en"), Ok(0));
            for (output, path) in &outputs {
                let now = std::fs::read(path).unwrap();
                assert!(now != EARLIER && !now.is_empty(), "{flag} en left the {output} file");
            }
        }
        std::fs::remove_dir_all(root).unwrap();
    }

    /// `--stream` options that contradict each other are refused before the model is loaded, and leave the file.
    #[test]
    fn contradicting_stream_options_are_refused_before_the_model_loads() {
        let log = LogSettings {
            level: LogLevel::Error,
            format: LogFormat::Text,
        };
        let root = std::env::temp_dir().join(format!("ggtts-stream-options-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        let (story, stream) = (root.join("story.txt"), root.join("stream.wav"));
        std::fs::write(&story, "Title\nA short sentence.\n").unwrap();
        std::fs::write(&stream, b"an earlier run").unwrap();
        let line = [
            "--engine",
            "fake",
            "--story",
            &arg(&story),
            "--stream",
            &arg(&stream),
            "--stream-raw",
            "--stream-level-seconds",
            "2",
        ]
        .map(String::from);
        let refused = render_with_loader(opts(&line), log, |_, _, _| panic!("the model was loaded"));
        assert_eq!(
            refused.unwrap_err(),
            "--stream-level-seconds levels the stream, and --stream-raw does not: give one"
        );
        assert_eq!(std::fs::read(&stream).unwrap(), b"an earlier run");
        std::fs::remove_dir_all(root).unwrap();
    }

    /// Every engine `--version` can list reaches its own arm in `load_engine`, never the unknown-architecture refusal.
    #[test]
    fn every_engine_has_a_load_arm() {
        let a = Options::default();
        let refused = |name: &str| {
            load_engine(name, &a, Path::new("no-such-model.gguf"))
                .err()
                .unwrap_or_default()
        };
        for name in ggtts_core::engines::model_engines() {
            let err = refused(name);
            assert!(!err.is_empty(), "{name}: loaded with no model");
            assert!(!err.starts_with("unknown engine"), "{name}: {err}");
        }
        assert_eq!(refused("not-an-engine"), ggtts_core::engines::unknown("not-an-engine"));
    }

    /// The fake engine, recording each request's steering record and rendering as if unsteered. A stand-in for the
    /// Qwen3-TTS engine, which steers, so the reports can be checked with no model.
    struct Steered {
        inner: ggtts_fake::FakeEngine,
        seen: std::rc::Rc<std::cell::RefCell<Vec<Option<serde_json::Value>>>>,
    }

    impl Engine for Steered {
        fn capabilities(&self) -> Capabilities {
            Capabilities::of("qwen3-tts").unwrap()
        }
        fn info(&self) -> &EngineInfo {
            self.inner.info()
        }
        fn profile(&self) -> &Profile {
            self.inner.profile()
        }
        fn generate(&mut self, req: &ChunkRequest<'_>) -> Result<Generated, EngineError> {
            self.seen
                .borrow_mut()
                .push(req.steer.map(ggtts_core::steer::Steering::record));
            self.inner.generate(&ChunkRequest {
                steer: None,
                instruction: None,
                ..*req
            })
        }
        fn decode(&mut self, req: &ggtts_core::engine::DecodeRequest<'_>) -> Result<Pcm, EngineError> {
            self.inner.decode(req)
        }
    }

    /// A steering file of `tensors`, written as `name` in `dir`.
    fn steer_file(dir: &Path, name: &str, tensors: &[(&str, &[f32])]) -> PathBuf {
        std::fs::create_dir_all(dir).unwrap();
        let path = dir.join(name);
        std::fs::write(&path, ggtts_core::steer::write_safetensors(tensors)).unwrap();
        path
    }

    fn schema(name: &str) -> jsonschema::Validator {
        let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../schemas")
            .join(name);
        let s: serde_json::Value = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
        jsonschema::validator_for(&s).expect("the schema compiles")
    }

    #[test]
    fn the_steering_flags_parse_and_refuse_bad_values() {
        let p = |args: &[&str]| parse(args);
        let a = p(&[
            "--steer",
            "s.safetensors",
            "--steer-scale",
            "0.25",
            "--steer-layers",
            "23,24,25",
        ])
        .unwrap();
        assert_eq!(a.render.steer.as_deref(), Some(Path::new("s.safetensors")));
        assert_eq!(a.render.steer_scale, Some(0.25));
        assert_eq!(a.render.steer_layers.as_deref(), Some(&[23, 24, 25][..]));
        for (args, want) in [
            (&["--steer-scale", "x"][..], "--steer-scale needs a number"),
            (&["--steer-scale", "inf"][..], "finite"),
            (&["--steer-scale", "NaN"][..], "finite"),
            (&["--steer-layers", "1,1"][..], "named twice"),
            (&["--steer-layers", "a"][..], "not a layer index"),
            (&["--steer"][..], "needs a value"),
        ] {
            let e = p(args).err().unwrap_or_default();
            assert!(e.contains(want), "{args:?}: {e}");
        }
    }

    /// Every refusal that needs no model happens before anything is loaded or rendered: the loader is never called
    /// and no output is written.
    #[test]
    fn steering_is_refused_before_loading_with_a_message_naming_the_problem() {
        let log = LogSettings {
            level: LogLevel::Error,
            format: LogFormat::Text,
        };
        let dir = std::env::temp_dir().join(format!("ggtts-steer-refusals-{}", std::process::id()));
        let good = steer_file(&dir, "good.safetensors", &[("talker.layer.3", &[1.0, 2.0])]);
        let nan = steer_file(&dir, "nan.safetensors", &[("talker.layer.3", &[1.0, f32::NAN])]);
        let named = steer_file(&dir, "named.safetensors", &[("model.layers.3", &[1.0, 2.0])]);
        let big = steer_file(&dir, "big.safetensors", &[("talker.layer.3", &[1.0, 1e10])]);
        let out = dir.join("out.flac");
        let args = |engine: &str, steer: Option<&Path>, scale: Option<&str>, layers: Option<&str>| {
            let mut line = vec![
                "--engine".to_string(),
                engine.into(),
                "--model".into(),
                arg(&dir.join("model.gguf")),
                "--text".into(),
                "今日天氣好好。".into(),
                "--out".into(),
                arg(&out),
            ];
            if let Some(s) = steer {
                line.extend(["--steer".into(), arg(s)]);
            }
            if let Some(s) = scale {
                line.extend(["--steer-scale".into(), s.into()]);
            }
            if let Some(l) = layers {
                line.extend(["--steer-layers".into(), l.into()]);
            }
            line
        };
        let cases = [
            (
                args("qwen3-tts", None, Some("0.5"), None),
                "--steer-scale and --steer-layers need --steer",
            ),
            (
                args("qwen3-tts", None, None, Some("3")),
                "--steer-scale and --steer-layers need --steer",
            ),
            (
                args("kitten-tts-2", Some(&good), None, None),
                "only supported by the qwen3-tts engine",
            ),
            (
                args("fake", Some(&good), None, None),
                "only supported by the qwen3-tts engine",
            ),
            (
                args("qwen3-tts", Some(&dir.join("missing.safetensors")), None, None),
                "missing.safetensors",
            ),
            (args("qwen3-tts", Some(&nan), None, None), "not finite"),
            (
                args("qwen3-tts", Some(&named), None, None),
                "is not named talker.layer.<i>",
            ),
            (
                args("qwen3-tts", Some(&good), None, Some("4")),
                "layer 4 is not in the steering file",
            ),
            // 1e39 parses as a finite f64 and is infinite in f32, the precision the vectors are added in.
            (
                args("qwen3-tts", Some(&good), Some("1e39"), None),
                "not a finite number in f32",
            ),
            (
                args("qwen3-tts", Some(&big), Some("1e30"), None),
                "times element 1 of layer 3",
            ),
        ];
        for (line, want) in cases {
            // Refused while the command line is read, or by the render before it loads or resolves anything.
            let err = parse(&line).and_then(|a| {
                render_with_models(
                    a,
                    log,
                    |_, _, _| panic!("must refuse before loading"),
                    |_| unreachable!("no story"),
                    open_stream,
                    |_, _, _| panic!("must refuse before resolving the model files"),
                )
            });
            let err = err.unwrap_err();
            assert!(err.contains(want), "want {want:?}: {err}");
            assert!(!out.exists(), "a refused render wrote {}", out.display());
        }
        std::fs::remove_dir_all(&dir).ok();
    }

    /// A steered render records the file's sha256, the layers applied and the scale in the timing and duration
    /// reports, the trace header, and on every request; an unsteered render records none of them. Every document
    /// validates against its schema.
    ///
    /// AC7 of #289: the timing report, the duration report and the trace header carry exactly the provenance
    /// record's reported fields (`options::REPORTED`) for the same options, field for field, and the record has the
    /// steering and the instruction it was given.
    #[test]
    fn a_steered_render_is_recorded_in_every_report_and_the_trace_header() {
        let log = LogSettings {
            level: LogLevel::Error,
            format: LogFormat::Text,
        };
        let (root, cache) = prepared_cache("steer-records");
        let file = steer_file(
            &root,
            "steer.safetensors",
            &[("talker.layer.3", &[1.0, 2.0]), ("talker.layer.5", &[0.5, 0.5])],
        );
        let bytes = std::fs::read(&file).unwrap();
        let sha = ggtts_core::seed::hex(&ggtts_core::seed::sha256(&bytes));
        let want = serde_json::json!({"sha256": sha, "layers": [5], "scale": 0.25});
        let expect_of = |steered: bool| steered.then(|| want.clone());
        for (tag, steered) in [("steered", true), ("plain", false)] {
            let dir = root.join(tag);
            std::fs::create_dir_all(&dir).unwrap();
            let seen = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
            let s = seen.clone();
            let mut line = vec![
                "--story".to_string(),
                arg(&dir.join("story.txt")),
                "--out".into(),
                arg(&dir.join("out.flac")),
                "--trace".into(),
                arg(&dir.join("trace.jsonl")),
                "--timing-report".into(),
                arg(&dir.join("timing.json")),
                "--duration-report".into(),
                arg(&dir.join("duration.json")),
                "--offline".into(),
            ];
            if steered {
                line.extend([
                    "--steer".into(),
                    arg(&file),
                    "--steer-scale".into(),
                    "0.25".into(),
                    "--steer-layers".into(),
                    "5".into(),
                    "--instruction".into(),
                    "Speak slowly.".into(),
                ]);
            }
            let args = opts(&line);
            // The provenance record of the same options, on the engine the loader hands back.
            let mut same = args.clone();
            same.read_steering().unwrap();
            let record = options::record(&same, ggtts_fake::FakeEngine::default().info());
            assert_eq!(
                record.get("steer"),
                expect_of(steered).as_ref(),
                "{tag}: the record's steer"
            );
            assert_eq!(
                record.get("instruction").and_then(serde_json::Value::as_str),
                steered.then_some("Speak slowly."),
                "{tag}: the record's instruction"
            );
            let code = render_with_models(
                args,
                log,
                move |name, _, _| {
                    assert_eq!(name, "qwen3-tts");
                    Ok(Box::new(Steered {
                        inner: ggtts_fake::FakeEngine::default(),
                        seen: s,
                    }) as Box<dyn Engine>)
                },
                |_| Ok("Title\n今日天氣好好，我哋去公園行下。佢話聽日會早啲返嚟食飯。\n".into()),
                open_stream,
                |a, name, log| {
                    resolve_models_with(a, name, log, true, &|| Ok(cache.clone()), &NoNetwork, &mut Vec::new())
                },
            )
            .unwrap();
            assert_eq!(code, 0, "{tag}");
            let expect = steered.then(|| want.clone());
            let seen = seen.borrow();
            assert!(!seen.is_empty(), "{tag}: no request");
            assert!(seen.iter().all(|r| *r == expect), "{tag}: {seen:?}");
            for (report, schema_name) in [
                ("timing.json", "ggtts-timing-2.schema.json"),
                ("duration.json", "ggtts-duration-1.schema.json"),
            ] {
                let doc: serde_json::Value = serde_json::from_slice(&std::fs::read(dir.join(report)).unwrap()).unwrap();
                assert_eq!(doc.get("steer"), expect.as_ref(), "{tag} {report}");
                for k in options::REPORTED {
                    assert_eq!(doc.get(k), record.get(k), "{tag} {report}: {k} is not the record's");
                }
                let errors: Vec<String> = schema(schema_name).iter_errors(&doc).map(|e| e.to_string()).collect();
                assert!(errors.is_empty(), "{tag} {report}: {errors:?}");
            }
            let trace = std::fs::read_to_string(dir.join("trace.jsonl")).unwrap();
            let v = schema("ggtts-trace-3.schema.json");
            for (i, line) in trace.lines().enumerate() {
                let doc: serde_json::Value = serde_json::from_str(line).unwrap();
                if i == 0 {
                    assert_eq!(doc.get("steer"), expect.as_ref(), "{tag} trace header");
                    for k in options::REPORTED {
                        assert_eq!(doc.get(k), record.get(k), "{tag} trace header: {k} is not the record's");
                    }
                } else {
                    assert!(doc.get("steer").is_none(), "{tag}: steer outside the header: {line}");
                }
                let errors: Vec<String> = v.iter_errors(&doc).map(|e| e.to_string()).collect();
                assert!(errors.is_empty(), "{tag} trace line {i}: {errors:?}");
            }
        }
        let _ = std::fs::remove_dir_all(root);
    }
}

/// `--text` through `render_plan` (#278): one request, at the given seed (any `u64`), chunk 0, draw 0, and the output
/// is the decoded draw itself, neither trimmed nor levelled.
#[cfg(test)]
mod text_path {
    use super::*;
    use ggtts_core::capabilities::Capabilities;
    use ggtts_core::engine::{ChunkRequest, EngineError, EngineInfo, Generated, Pcm};
    use ggtts_core::flac::to_i16;
    use ggtts_core::profile::Profile;
    use std::cell::RefCell;
    use std::rc::Rc;

    /// Each request's (text, seed, chunk, draw).
    type Requests = Rc<RefCell<Vec<(String, u64, u32, u32)>>>;

    /// The fake engine at a quarter of its amplitude, recording each request and keeping each decoded draw.
    struct Recording {
        inner: ggtts_fake::FakeEngine,
        requests: Requests,
        decoded: Rc<RefCell<Vec<Vec<f32>>>>,
    }

    impl Engine for Recording {
        fn info(&self) -> &EngineInfo {
            self.inner.info()
        }
        fn profile(&self) -> &Profile {
            self.inner.profile()
        }
        fn generate(&mut self, req: &ChunkRequest<'_>) -> Result<Generated, EngineError> {
            self.requests
                .borrow_mut()
                .push((req.text.to_string(), req.seed, req.chunk, req.draw));
            self.inner.generate(req)
        }
        fn decode(&mut self, req: &ggtts_core::engine::DecodeRequest<'_>) -> Result<Pcm, EngineError> {
            // A quarter of the fake's amplitude, so a level step would change every sample.
            let mut pcm = self.inner.decode(req)?;
            pcm.samples.iter_mut().for_each(|x| *x *= 0.25);
            self.decoded.borrow_mut().push(pcm.samples.clone());
            Ok(pcm)
        }
    }

    #[test]
    fn text_is_one_request_at_its_seed_and_writes_the_decoded_draw_whole() {
        let dir = std::env::temp_dir().join(format!("ggtts-render-text-path-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let log = LogSettings {
            level: LogLevel::Error,
            format: LogFormat::Text,
        };
        let text = "今日天氣好好，我哋去公園行下。";
        for seed in [None, Some(7u64), Some(5_000_000_000)] {
            let requests = Rc::new(RefCell::new(Vec::new()));
            let decoded = Rc::new(RefCell::new(Vec::new()));
            let stream = dir.join(format!("{seed:?}.s16"));
            let out = dir.join(format!("{seed:?}.flac"));
            let mut line = vec![
                "--engine".to_string(),
                "fake".into(),
                "--text".into(),
                text.into(),
                "--out".into(),
                out.to_string_lossy().into_owned(),
                "--stream".into(),
                stream.to_string_lossy().into_owned(),
                "--stream-format".into(),
                "s16le".into(),
                "--stream-raw".into(),
            ];
            if let Some(s) = seed {
                line.extend(["--seed".into(), s.to_string()]);
            }
            let args = options_from(&line, &|_| None).unwrap();
            let (r, d) = (requests.clone(), decoded.clone());
            let code = render_with_loader(args, log, move |_, _, _| {
                Ok(Box::new(Recording {
                    inner: ggtts_fake::FakeEngine::default(),
                    requests: r,
                    decoded: d,
                }) as Box<dyn Engine>)
            })
            .unwrap();
            assert_eq!(code, 0);
            assert_eq!(
                *requests.borrow(),
                vec![(text.to_string(), seed.unwrap_or(20260905), 0, 0)],
                "one request, at the given seed"
            );
            let decoded = decoded.borrow();
            assert_eq!(decoded.len(), 1);
            let bytes = std::fs::read(&stream).unwrap();
            let header = ggtts_core::stream::raw_header(24_000);
            assert!(bytes.starts_with(header.as_bytes()), "an s16le stream at 24 kHz");
            let written: Vec<i16> = bytes[header.len()..]
                .chunks_exact(2)
                .map(|b| i16::from_le_bytes([b[0], b[1]]))
                .collect();
            let want: Vec<i16> = decoded[0].iter().map(|&x| to_i16(x)).collect();
            assert_eq!(written.len(), want.len(), "no sample trimmed");
            assert_eq!(written, want, "the stream is the decoded draw");
            // The FLAC is the decoded draw too: no level step on --text.
            let reference = write_flac(&dir.join(format!("{seed:?}-want.flac")), &decoded[0], 24_000).unwrap();
            assert_eq!(
                std::fs::read(&out).unwrap(),
                std::fs::read(reference).unwrap(),
                "the FLAC is the decoded draw, not levelled"
            );
        }
    }

    /// The fake engine under another engine's name and capabilities, for the CLI's paths: steps are emitted only where
    /// the named engine emits them.
    struct Named {
        inner: ggtts_fake::FakeEngine,
        info: EngineInfo,
        caps: Capabilities,
    }

    impl Named {
        fn new(name: &str) -> Self {
            let inner = ggtts_fake::FakeEngine::default();
            let info = EngineInfo {
                family: name.to_string(),
                ..inner.info().clone()
            };
            Self {
                inner,
                info,
                caps: Capabilities::of(name).unwrap(),
            }
        }
    }

    impl Engine for Named {
        fn info(&self) -> &EngineInfo {
            &self.info
        }
        fn profile(&self) -> &Profile {
            self.inner.profile()
        }
        fn capabilities(&self) -> Capabilities {
            self.caps.clone()
        }
        fn generate(&mut self, req: &ChunkRequest<'_>) -> Result<Generated, EngineError> {
            self.inner.generate(req)
        }
        fn generate_traced(
            &mut self,
            req: &ChunkRequest<'_>,
            events: &mut dyn Events,
        ) -> Result<Generated, EngineError> {
            if self.caps.step_events {
                self.inner.generate_traced(req, events)
            } else {
                self.inner.generate(req)
            }
        }
        fn decode(&mut self, req: &ggtts_core::engine::DecodeRequest<'_>) -> Result<Pcm, EngineError> {
            self.inner.decode(req)
        }
    }

    fn quiet() -> LogSettings {
        LogSettings {
            level: LogLevel::Error,
            format: LogFormat::Text,
        }
    }

    /// `--text` on `engine`, with the given extra arguments, through the CLI with no model files to resolve.
    fn text_render(engine: &str, extra: &[String]) -> u8 {
        let mut line = vec![
            "--engine".to_string(),
            engine.into(),
            "--text".into(),
            "今日天氣好好，我哋去公園行下。".into(),
        ];
        line.extend(extra.iter().cloned());
        let args = options_from(&line, &|_| None).unwrap();
        let name = engine.to_string();
        render_with_models(
            args,
            quiet(),
            move |n, _, _| {
                assert_eq!(n, name);
                Ok(Box::new(Named::new(&name)) as Box<dyn Engine>)
            },
            |_| unreachable!("no story"),
            open_stream,
            |_, _, _| Ok(Vec::new()),
        )
        .unwrap()
    }

    /// #294 AC1: `--text --trace F` writes the pipeline event stream on every engine: the header, `chunk_begin`, the
    /// engine's `step`s where it emits them, `chunk_end` and `end`, each line valid against ggtts-trace/3.
    #[test]
    fn text_writes_the_pipeline_trace_on_every_engine() {
        let dir = std::env::temp_dir().join(format!("ggtts-render-text-trace-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let schema: serde_json::Value = serde_json::from_str(
            &std::fs::read_to_string(
                Path::new(env!("CARGO_MANIFEST_DIR")).join("../../schemas/ggtts-trace-3.schema.json"),
            )
            .unwrap(),
        )
        .unwrap();
        let validator = jsonschema::validator_for(&schema).unwrap();
        for engine in ["qwen3-tts", "kitten-tts-2", "fake"] {
            let trace = dir.join(format!("{engine}.jsonl"));
            let out = dir.join(format!("{engine}.flac"));
            let code = text_render(
                engine,
                &[
                    "--out".into(),
                    out.to_string_lossy().into_owned(),
                    "--trace".into(),
                    trace.to_string_lossy().into_owned(),
                ],
            );
            assert_eq!(code, 0, "{engine}");
            // Traced, the chunk is generated through `generate_traced`; the FLAC is the untraced render's.
            let plain = dir.join(format!("{engine}-untraced.flac"));
            assert_eq!(
                text_render(engine, &["--out".into(), plain.to_string_lossy().into_owned()]),
                0
            );
            assert_eq!(
                std::fs::read(&out).unwrap(),
                std::fs::read(&plain).unwrap(),
                "{engine}: the FLAC is the same with or without --trace"
            );
            let lines: Vec<serde_json::Value> = std::fs::read_to_string(&trace)
                .unwrap()
                .lines()
                .map(|l| serde_json::from_str(l).unwrap())
                .collect();
            for line in &lines {
                let errors: Vec<String> = validator.iter_errors(line).map(|e| e.to_string()).collect();
                assert!(errors.is_empty(), "{engine}: {line}: {errors:?}");
            }
            let evs: Vec<&str> = lines.iter().map(|l| l["ev"].as_str().unwrap()).collect();
            assert_eq!(evs[0], "trace", "{engine}: {evs:?}");
            assert_eq!(lines[0]["engine"], engine);
            let begin = evs.iter().position(|e| *e == "chunk_begin").expect("chunk_begin");
            let end_chunk = evs.iter().position(|e| *e == "chunk_end").expect("chunk_end");
            assert!(begin < end_chunk, "{engine}: {evs:?}");
            let steps = evs[begin..end_chunk].iter().filter(|e| **e == "step").count();
            let emits = Capabilities::of(engine).unwrap().step_events;
            assert_eq!(steps > 0, emits, "{engine}: steps {steps}, emits {emits}: {evs:?}");
            assert_eq!(evs.last(), Some(&"end"), "{engine}: {evs:?}");
            assert_eq!(lines[begin]["seed"], 20260905u64, "{engine}: the text's seed");
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    /// #294 AC2: `--text --stream` is levelled by default, as a story's is; `--stream-raw` is the decoded draw
    /// exactly, as `--text --stream` wrote it before. AC4: the FLAC is the decoded draw either way.
    #[test]
    fn text_streams_levelled_by_default_and_raw_is_the_draw() {
        let dir = std::env::temp_dir().join(format!("ggtts-render-text-stream-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let text = "今日天氣好好，我哋去公園行下。";
        for (tag, extra) in [("levelled", None), ("raw", Some("--stream-raw"))] {
            let requests = Rc::new(RefCell::new(Vec::new()));
            let decoded = Rc::new(RefCell::new(Vec::new()));
            let stream = dir.join(format!("{tag}.s16"));
            let out = dir.join(format!("{tag}.flac"));
            let mut line = vec![
                "--engine".to_string(),
                "fake".into(),
                "--text".into(),
                text.into(),
                "--out".into(),
                out.to_string_lossy().into_owned(),
                "--stream".into(),
                stream.to_string_lossy().into_owned(),
                "--stream-format".into(),
                "s16le".into(),
            ];
            line.extend(extra.map(String::from));
            let args = options_from(&line, &|_| None).unwrap();
            let (r, d) = (requests.clone(), decoded.clone());
            let code = render_with_loader(args, quiet(), move |_, _, _| {
                Ok(Box::new(Recording {
                    inner: ggtts_fake::FakeEngine::default(),
                    requests: r,
                    decoded: d,
                }) as Box<dyn Engine>)
            })
            .unwrap();
            assert_eq!(code, 0, "{tag}");
            let decoded = decoded.borrow();
            let bytes = std::fs::read(&stream).unwrap();
            let header = ggtts_core::stream::raw_header(24_000);
            let written: Vec<i16> = bytes[header.len()..]
                .chunks_exact(2)
                .map(|b| i16::from_le_bytes([b[0], b[1]]))
                .collect();
            let draw: Vec<i16> = decoded[0].iter().map(|&x| to_i16(x)).collect();
            assert_eq!(written.len(), draw.len(), "{tag}: no sample trimmed");
            if tag == "raw" {
                assert_eq!(written, draw, "--stream-raw is the decoded draw");
            } else {
                assert_ne!(written, draw, "{tag}: the stream is levelled");
            }
            let reference = write_flac(&dir.join(format!("{tag}-want.flac")), &decoded[0], 24_000).unwrap();
            assert_eq!(
                std::fs::read(&out).unwrap(),
                std::fs::read(reference).unwrap(),
                "{tag}: the FLAC is the decoded draw, not levelled"
            );
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    /// `--text --stream-level-seconds` is refused by name: one chunk is levelled by its own gain whatever the hold.
    #[test]
    fn text_refuses_a_stream_hold() {
        let line = [
            "--engine",
            "fake",
            "--text",
            "你好。",
            "--stream",
            "-",
            "--stream-level-seconds",
            "0",
        ];
        let args = options_from(&line.map(String::from), &|_| None).unwrap();
        let e = render_with_loader(args, quiet(), |_, _, _| {
            Ok(Box::new(ggtts_fake::FakeEngine::default()) as Box<dyn Engine>)
        })
        .unwrap_err();
        assert_eq!(e, TEXT_HOLD);
    }

    /// #352 AC1 and AC2: `--codes` writes one `ggtts-codes/1` line per kept chunk, frames x codebooks tokens, on
    /// `--text` and `--story` alike, and the FLAC is the same with or without it.
    #[test]
    fn codes_are_written_per_chunk_and_change_no_sample() {
        let dir = std::env::temp_dir().join(format!("ggtts-render-codes-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let story = dir.join("story.txt");
        std::fs::write(
            &story,
            "Title\n今日天氣好好，我哋去公園行下。佢話聽日會早啲返嚟食飯。\n",
        )
        .unwrap();
        for mode in ["text", "story"] {
            let run = |tag: &str, codes: bool| {
                let out = dir.join(format!("{mode}-{tag}.flac"));
                let mut line = vec!["--engine".to_string(), "fake".into()];
                if mode == "text" {
                    line.extend(["--text".into(), "今日天氣好好，我哋去公園行下。".into()]);
                } else {
                    line.extend(["--story".into(), story.to_string_lossy().into_owned()]);
                }
                line.extend(["--out".into(), out.to_string_lossy().into_owned()]);
                let path = dir.join(format!("{mode}-{tag}.codes.jsonl"));
                if codes {
                    line.extend(["--codes".into(), path.to_string_lossy().into_owned()]);
                }
                let args = options_from(&line, &|_| None).unwrap();
                let code = render_with_loader(args, quiet(), |_, _, _| {
                    Ok(Box::new(ggtts_fake::FakeEngine::default()) as Box<dyn Engine>)
                })
                .unwrap();
                assert_eq!(code, 0, "{mode} {tag}");
                (std::fs::read(out).unwrap(), path)
            };
            let (plain, _) = run("plain", false);
            let (with_codes, path) = run("codes", true);
            assert_eq!(
                plain, with_codes,
                "{mode}: the FLAC is the same with or without --codes"
            );
            let lines: Vec<serde_json::Value> = std::fs::read_to_string(path)
                .unwrap()
                .lines()
                .map(|l| serde_json::from_str(l).unwrap())
                .collect();
            assert!(!lines.is_empty(), "{mode}");
            if mode == "text" {
                assert_eq!(lines.len(), 1, "--text is one chunk");
            }
            for (i, l) in lines.iter().enumerate() {
                assert_eq!(l["format"], "ggtts-codes/1");
                assert_eq!(l["engine"], "fake");
                assert_eq!(l["chunk"], i, "{mode}: in chunk order");
                let (frames, codebooks) = (l["frames"].as_u64().unwrap(), l["codebooks"].as_u64().unwrap());
                assert!(frames > 0 && codebooks > 0, "{mode}: {l}");
                assert_eq!(
                    l["codes"].as_array().unwrap().len() as u64,
                    frames * codebooks,
                    "{mode}: frames x codebooks"
                );
            }
        }
        let _ = std::fs::remove_dir_all(dir);
    }
    #[test]
    fn refuses_adaptive_playback_before_model_or_output() {
        let mut options = Options::default();
        options.output.adaptive_buffer_ms = Some(5000);
        let result = render_with_loader(options, LogSettings::default(), |_, _, _| panic!("loader must not run"));
        let error = result.unwrap_err();
        assert!(error.contains("output.adaptive_buffer_ms"), "{error}");
    }
}
