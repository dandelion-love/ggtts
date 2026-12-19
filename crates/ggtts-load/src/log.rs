//! The engine's log level, one setting for every front end (#865).
//!
//! `observe.log_level` in a binding's load document sets it ([`crate::binding::check_document`]); `ggtts-render`'s
//! `--log-level` sets it for the CLI. It is a property of the process, not of an engine: `tracing`'s subscriber is
//! global, so the last load that names a level sets it for every engine in the process. Unset is `info`.
//!
//! Each front end installs one subscriber and filters it with [`filter`], which reads the level on every event, so
//! a change takes effect at once:
//!
//! * Android (the C ABI and Kotlin): `tracing-android`'s logcat layer, tag `ggtts` (`ggtts-ffi`).
//! * Python: a layer that hands each event to the `log` crate, and `pyo3-log` on to Python's `logging`, logger
//!   `ggtts` (`ggtts-py`).
//! * `ggtts-render`: its stderr log, in its `--log-format` ([`ggtts_core::logging`]).
//!
//! A host that installs its own global subscriber first keeps it; none of these replaces one.

use std::sync::atomic::{AtomicU8, Ordering};

use ggtts_core::logging::Level;

/// The level, as [`Level`]'s order (error 0 .. trace 4).
static LEVEL: AtomicU8 = AtomicU8::new(2);

fn code(level: Level) -> u8 {
    match level {
        Level::Error => 0,
        Level::Warn => 1,
        Level::Info => 2,
        Level::Debug => 3,
        Level::Trace => 4,
    }
}

/// Set the process's engine log level.
pub fn set_level(level: Level) {
    LEVEL.store(code(level), Ordering::Relaxed);
}

/// The process's engine log level; `info` until something sets it.
pub fn level() -> Level {
    match LEVEL.load(Ordering::Relaxed) {
        0 => Level::Error,
        1 => Level::Warn,
        2 => Level::Info,
        3 => Level::Debug,
        _ => Level::Trace,
    }
}

/// Whether an event at `level` with `target` passes the process's level. Only the engine's targets pass: `ggtts`
/// and the crates' module paths (`ggtts_core::...`, `ggtts_qwen3_tts::...`), so a host's own events and its
/// dependencies' are left to the host.
pub fn enabled(target: &str, level: &tracing::Level) -> bool {
    if !target.starts_with("ggtts") {
        return false;
    }
    let wanted = match *level {
        tracing::Level::ERROR => 0,
        tracing::Level::WARN => 1,
        tracing::Level::INFO => 2,
        tracing::Level::DEBUG => 3,
        tracing::Level::TRACE => 4,
    };
    wanted <= LEVEL.load(Ordering::Relaxed)
}

/// The filter every front end's subscriber uses: [`enabled`], read on each event rather than cached per call site,
/// so [`set_level`] takes effect at once.
pub fn filter<S>() -> impl tracing_subscriber::layer::Filter<S> {
    Filter
}

/// [`enabled`] as a per-layer filter. An engine call site's interest is `sometimes`, never `always` or `never`:
/// `tracing` caches a call site's interest the first time it is seen, so a cached answer would keep the level that
/// was set then (`filter_fn` caches it, and a read logged at `info` kept logging after a load set `error`).
struct Filter;

impl<S> tracing_subscriber::layer::Filter<S> for Filter {
    fn enabled(&self, meta: &tracing::Metadata<'_>, _: &tracing_subscriber::layer::Context<'_, S>) -> bool {
        enabled(meta.target(), meta.level())
    }

    fn callsite_enabled(&self, meta: &'static tracing::Metadata<'static>) -> tracing::subscriber::Interest {
        if meta.target().starts_with("ggtts") {
            tracing::subscriber::Interest::sometimes()
        } else {
            tracing::subscriber::Interest::never()
        }
    }
}

/// The `message` and `fields_json` of an event, for a front end whose log takes one line of text (Python's
/// `logging`): the message, then the fields as JSON when the event has them.
#[derive(Default)]
pub struct Line {
    message: String,
    fields: String,
}

impl tracing::field::Visit for Line {
    fn record_str(&mut self, field: &tracing::field::Field, value: &str) {
        match field.name() {
            "message" => self.message = value.into(),
            "fields_json" => self.fields = value.into(),
            _ => {}
        }
    }
    fn record_debug(&mut self, field: &tracing::field::Field, value: &dyn std::fmt::Debug) {
        match field.name() {
            "message" => self.message = format!("{value:?}"),
            "fields_json" => self.fields = format!("{value:?}"),
            _ => {}
        }
    }
}

impl Line {
    /// The line an event gives.
    pub fn of(event: &tracing::Event<'_>) -> String {
        let mut line = Line::default();
        event.record(&mut line);
        if line.fields.is_empty() {
            line.message
        } else {
            format!("{} {}", line.message, line.fields)
        }
    }
}

/// What a read logs through `tracing` (#865), as target `ggtts`: at the start, the resolved settings (the options
/// record, with the scheduler `auto` ran), the backend and the chunk plan; then each piece as it is handed over, with
/// its audio length and the engine time since the start; then the totals. Nothing is built or written unless the front
/// end has installed a subscriber that takes `ggtts` at `info` (logcat on Android, Python's `logging`, ggtts-render's
/// stderr), at the process's [`level`]. Every front end's read makes one, so all of them log the same events. The
/// fields follow `ggtts-render`'s log records: `component`, `event`, `message`, and the details as `fields_json`.
///
/// Times are engine time: wall time since the start less the time spent inside the caller's callbacks, which is
/// playback backpressure rather than rendering. So the RTF is the app panel's RTF; the wall time is logged beside it.
pub struct ReadLog {
    on: bool,
    start: std::time::Instant,
    held: std::time::Duration,
    pieces: u32,
    audio_s: f64,
    first_s: Option<f64>,
    /// The start event's settings, backend and chunk sizes, until [`started`](Self::started) logs them.
    pending: Option<(serde_json::Value, String, Vec<usize>)>,
    /// The read's per-frame step times for the end event ([`steps`](Self::steps)), when it measured them.
    steps: serde_json::Value,
}

/// Milliseconds per item, to 0.01 ms; `None` when either side was not measured or there were no items.
fn per_ms(ns: Option<u128>, n: Option<u64>) -> Option<f64> {
    match (ns, n) {
        (Some(ns), Some(n)) if n > 0 => Some((ns as f64 / n as f64 / 1e6 * 100.0).round() / 100.0),
        _ => None,
    }
}

impl ReadLog {
    /// The clock the later events are timed by. The start event waits for [`started`](Self::started), which names the
    /// scheduler that runs the read: `auto`'s pick, which only the pipeline knows (#899). Hand `started` to the read's
    /// [`Observers::with_on_start`](ggtts_core::pipeline::Observers::with_on_start).
    pub fn begin(
        record: impl FnOnce() -> serde_json::Value,
        backend: &str,
        chunks: &[ggtts_core::text::PlannedChunk],
    ) -> Self {
        // The process's level first: `enabled!` asks the subscriber, and a per-layer filter's no does not reach it.
        let on = enabled("ggtts", &tracing::Level::INFO) && tracing::enabled!(target: "ggtts", tracing::Level::INFO);
        let pending = on.then(|| {
            let chars: Vec<usize> = chunks.iter().map(|c| c.text.chars().count()).collect();
            (record(), backend.to_string(), chars)
        });
        Self {
            on,
            start: std::time::Instant::now(),
            held: std::time::Duration::ZERO,
            pieces: 0,
            audio_s: 0.0,
            first_s: None,
            pending,
            steps: serde_json::Value::Null,
        }
    }

    /// Whether this read logs at all: a front end without a subscriber taking `ggtts` at `info` logs nothing, and needs
    /// no timings measured for it.
    pub fn is_on(&self) -> bool {
        self.on
    }

    /// The read's step times per spoken frame, for the end event (#991): the talker's step, the code predictor (its
    /// prefill and steps) and the codec's decode, in ms a frame, with the frame count and the talker prefill in ms.
    /// A gain in these holds for any text; a gain in RTF alone may be the plan's, and depend on the text. A time the
    /// engine did not measure is `null`. Logged only when the read measured timings
    /// ([`RenderOptions::measure_timings`](ggtts_core::pipeline::RenderOptions)).
    pub fn steps(&mut self, timings: Option<&ggtts_core::pipeline::StageTimings>) {
        let Some(t) = timings else {
            return;
        };
        let c = t.components.unwrap_or_default();
        let (talker_steps, predictor_calls) = c.live_row_calls();
        let frames = predictor_calls.or(talker_steps);
        self.steps = serde_json::json!({
            "frames": frames,
            "talker_step_ms": per_ms(c.talker_step_ns, talker_steps),
            "code_predictor_ms": per_ms(c.code_predictor_ns, predictor_calls),
            "decode_ms": per_ms(Some(t.decode_ns), frames),
            "generate_ms": per_ms(Some(t.generate_ns), frames),
            "talker_prefill_ms": per_ms(c.talker_prefill_ns, Some(1)),
        });
    }

    /// The start event: the resolved settings, with `ran` as the scheduler ([`options::record_scheduler`]), the backend
    /// and the chunk plan. Logged once; later calls do nothing.
    ///
    /// [`options::record_scheduler`]: ggtts_core::options::record_scheduler
    pub fn started(&mut self, ran: &str) {
        let Some((mut record, backend, chars)) = self.pending.take() else {
            return;
        };
        ggtts_core::options::record_scheduler(&mut record, ran);
        Self::log_start(&record, &backend, &chars);
    }

    fn log_start(record: &serde_json::Value, backend: &str, chars: &[usize]) {
        let scheduler = record["scheduler"]["name"].as_str().unwrap_or("?").to_string();
        let unit = record["stream_unit"]["name"].as_str().unwrap_or("?").to_string();
        let fields = serde_json::json!({"backend": backend, "chunk_chars": chars, "settings": record});
        tracing::info!(
            target: "ggtts",
            component = "render",
            event = "start",
            fields_json = %fields,
            "read start: scheduler {scheduler}, stream unit {unit}, backend {backend}, {} chunks of {:?} characters",
            chars.len(),
            chars
        );
    }

    /// Wall time since the start, less the time spent in the caller's callbacks.
    pub fn engine_s(&self) -> f64 {
        self.start.elapsed().saturating_sub(self.held).as_secs_f64()
    }

    /// Runs the caller's callback, keeping its time (playback backpressure) out of the engine time.
    pub fn hand<T>(&mut self, f: impl FnOnce() -> T) -> T {
        let t = std::time::Instant::now();
        let r = f();
        self.held += t.elapsed();
        r
    }

    /// A piece of `samples` at `sample_rate` handed over.
    pub fn piece(&mut self, samples: usize, sample_rate: u32) {
        if !self.on {
            return;
        }
        self.pieces += 1;
        let at = self.engine_s();
        let audio = samples as f64 / f64::from(sample_rate.max(1));
        self.audio_s += audio;
        self.first_s.get_or_insert(at);
        let fields =
            serde_json::json!({"index": self.pieces, "audio_s": audio, "at_s": at, "audio_total_s": self.audio_s});
        tracing::info!(
            target: "ggtts",
            component = "render",
            event = "piece",
            fields_json = %fields,
            "piece {}: {audio:.2} s of audio, handed over after {at:.2} s of engine time ({:.2} s of audio so far)",
            self.pieces,
            self.audio_s
        );
    }

    /// The totals. `read` is the whole read's sample count and rate when it completed, so a whole or boundary read,
    /// which hands over no pieces, still logs its audio and RTF; without it the pieces' sum stands.
    pub fn end(&mut self, outcome: &str, read: Option<(usize, u32)>) {
        if !self.on {
            return;
        }
        // A read refused before its scheduler was resolved still logs its settings, as they were asked.
        if let Some((record, backend, chars)) = self.pending.take() {
            Self::log_start(&record, &backend, &chars);
        }
        let wall = self.start.elapsed().as_secs_f64();
        let engine = self.engine_s();
        let audio = match read {
            Some((samples, rate)) => samples as f64 / f64::from(rate.max(1)),
            None => self.audio_s,
        };
        let rtf = (audio > 0.0).then(|| engine / audio);
        let fields = serde_json::json!({"outcome": outcome, "pieces": self.pieces, "audio_s": audio,
            "total_s": engine, "wall_s": wall, "rtf": rtf, "first_piece_s": self.first_s, "steps": self.steps});
        let rtf = rtf.map_or("n/a".to_string(), |r| format!("{r:.3}"));
        let first = self
            .first_s
            .map_or(String::new(), |s| format!(", first piece at {s:.2} s"));
        let ms = |k: &str| self.steps[k].as_f64().map_or("n/a".to_string(), |v| format!("{v:.1}"));
        let steps = if self.steps.is_null() {
            String::new()
        } else {
            format!(
                "; ms a frame: talker step {}, code predictor {}, decode {}",
                ms("talker_step_ms"),
                ms("code_predictor_ms"),
                ms("decode_ms")
            )
        };
        tracing::info!(
            target: "ggtts",
            component = "render",
            event = "end",
            fields_json = %fields,
            "read {outcome}: {} pieces, {audio:.2} s of audio in {engine:.2} s of engine time (RTF {rtf}; {wall:.2} s \
             wall){first}{steps}",
            self.pieces
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The level is the process's, so tests that set it take turns.
    static TURN: std::sync::Mutex<()> = std::sync::Mutex::new(());

    #[test]
    fn the_end_event_carries_the_step_times_per_spoken_frame() {
        let mut log = ReadLog::begin(|| serde_json::Value::Null, "ggml-cpu", &[]);
        log.steps(None);
        assert!(log.steps.is_null(), "a read that measured nothing logs no step times");
        let c = ggtts_core::components::ComponentTimings {
            talker_prefill_ns: Some(400_000_000),
            talker_step_ns: Some(6_120_000_000),
            talker_steps: Some(100),
            code_predictor_ns: Some(3_850_000_000),
            code_predictor_calls: Some(100),
            code_predictor_prefill_ns: None,
            batch_by_live_rows: None,
            named: ggtts_core::components::NO_NAMED,
        };
        let t = ggtts_core::pipeline::StageTimings {
            generate_ns: 10_500_000_000,
            decode_ns: 710_000_000,
            judge_ns: 0,
            trim_ns: 0,
            components: Some(c),
        };
        log.steps(Some(&t));
        assert_eq!(log.steps["frames"], 100);
        assert_eq!(log.steps["talker_step_ms"], 61.2);
        assert_eq!(log.steps["code_predictor_ms"], 38.5);
        assert_eq!(log.steps["decode_ms"], 7.1);
        assert_eq!(log.steps["generate_ms"], 105.0);
        assert_eq!(log.steps["talker_prefill_ms"], 400.0);
        // An engine without component timers: the stage times stand, the component times are null, never 0.
        let mut log = ReadLog::begin(|| serde_json::Value::Null, "ggml-cpu", &[]);
        log.steps(Some(&ggtts_core::pipeline::StageTimings { components: None, ..t }));
        assert!(log.steps["talker_step_ms"].is_null());
        assert!(
            log.steps["decode_ms"].is_null(),
            "no frame count: decode per frame is unknown"
        );
    }

    #[test]
    fn the_level_gates_engine_targets_only() {
        let _turn = TURN.lock().unwrap_or_else(|e| e.into_inner());
        set_level(Level::Info);
        assert!(enabled("ggtts", &tracing::Level::INFO));
        assert!(enabled("ggtts_qwen3_tts::gguf", &tracing::Level::WARN));
        assert!(!enabled("ggtts", &tracing::Level::DEBUG));
        assert!(
            !enabled("hyper::client", &tracing::Level::ERROR),
            "a host's dependency is the host's"
        );
        set_level(Level::Debug);
        assert!(enabled("ggtts", &tracing::Level::DEBUG));
        assert_eq!(level(), Level::Debug);
        set_level(Level::Error);
        assert!(!enabled("ggtts", &tracing::Level::WARN));
        assert!(enabled("ggtts", &tracing::Level::ERROR));
        set_level(Level::Info);
    }

    /// A call site seen at one level obeys a later one: the filter's interest is never cached as always or never.
    #[test]
    fn a_level_change_reaches_a_call_site_already_seen() {
        let _turn = TURN.lock().unwrap_or_else(|e| e.into_inner());
        use std::sync::atomic::AtomicUsize;
        use std::sync::Arc;
        use tracing_subscriber::layer::SubscriberExt;
        use tracing_subscriber::Layer;

        struct Count(Arc<AtomicUsize>);
        impl<S: tracing::Subscriber> Layer<S> for Count {
            fn on_event(&self, _: &tracing::Event<'_>, _: tracing_subscriber::layer::Context<'_, S>) {
                self.0.fetch_add(1, Ordering::Relaxed);
            }
        }
        let n = Arc::new(AtomicUsize::new(0));
        let sub = tracing_subscriber::registry().with(Count(n.clone()).with_filter(filter()));
        let emit = || tracing::info!(target: "ggtts", "one");
        tracing::subscriber::with_default(sub, || {
            set_level(Level::Info);
            emit();
            set_level(Level::Error);
            emit();
            set_level(Level::Info);
            emit();
        });
        assert_eq!(
            n.load(Ordering::Relaxed),
            2,
            "the event at error was dropped, the two at info kept"
        );
    }
}
