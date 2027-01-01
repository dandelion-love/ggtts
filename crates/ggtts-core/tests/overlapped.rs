//! #595: the `overlapped` scheduler on an engine whose decoder may run on another thread.
//!
//! The engine here is a small fake that splits: its generator writes a draw's speech length and amplitude into the
//! codes, and its decoder makes the tone from the codes alone, so a decode can run anywhere. A third of the seeds
//! draw a runaway, so the duration judge redraws. It checks:
//!
//! * the read, the kept codes and the trace grouped by (chunk, draw) are `sequential`'s, at redraw 0 and 2;
//! * the decode runs on another thread, and chunk k+1's first draw is generated while chunk k decodes;
//! * the restated contracts (`docs/render-pipeline.md`): C1, a failing sink stops the render before chunk k+2
//!   generates and chunk k+1's draw is never heard; C2, piece k reaches the sink before chunk k+2 begins; C3, a
//!   cancelled render stops with nothing further kept or streamed; C6, a judge that faults stops the render;
//! * an engine that does not split, or whose decoder may not leave its thread, refuses `overlapped` before any draw;
//! * (with `plant`) an overlap that judges and keeps chunk k on chunk k+1's samples differs from `sequential`.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use std::thread::ThreadId;
use std::time::Duration;

use ggtts_core::cancel::{CancelOutcome, CancelSignal};
use ggtts_core::engine::{
    ChunkDecoder, ChunkGenerator, ChunkRequest, Codes, Engine, EngineError, EngineInfo, Generated, Pcm, Split, Stop,
    Units, UnitsRef,
};
use ggtts_core::hooks::Hooks;
use ggtts_core::pipeline::{
    plan_story, render_plan, DrawRecord, DurationJudge, Judge, Observers, Output, Read, RenderError, RenderOptions,
    StorySeeds, StreamMode,
};
use ggtts_core::profile::Profile;
use ggtts_core::trace::Recorder;
use serde_json::{Map, Value};

const RATE: u32 = 24_000;

/// What the fake did, in order, across both threads.
#[derive(Default)]
struct Log {
    lines: Vec<String>,
    decode_threads: Vec<ThreadId>,
}

type Shared = Arc<Mutex<Log>>;

struct Gen {
    log: Shared,
    delay: Duration,
    /// Chunk 1's first draw waits for chunk 0's decode to start (see [`wait_for`]).
    rendezvous: bool,
    /// How many chunks [`ChunkGenerator::generate_batch`] takes; 1 does not batch.
    rows: usize,
    /// Reports frame-level component times, each field 1 per call, as an engine with timers does.
    components: bool,
    batch_occupancy: Option<usize>,
    /// What [`ChunkGenerator::auto_batches`] answers: the device profile asking `auto` to batch (#885).
    auto_batches: bool,
    /// Whether [`ChunkGenerator::generate_batch`] reports each row's end as it stops; `false` is an engine that
    /// returns every row only with the batch (#818).
    row_ends: bool,
    /// What [`ChunkGenerator::batch_refills`] answers: a batch takes every chunk left (#811).
    refills: bool,
    reverse_ends: bool,
    /// After the batch's first step, wait for a carried block to be decoded (#977, see [`wait_for`]).
    await_block: bool,
}

struct Dec {
    log: Shared,
    delay: Duration,
    vary_delay: bool,
    sendable: bool,
    /// Chunk 0's decode waits for chunk 1's first draw to start (see [`wait_for`]).
    rendezvous: bool,
    /// Carried-state blocks of this many values (#977): each block's values are held in the caller's state, and the
    /// draw's samples come out whole with its last block, as [`ChunkDecoder::decode`] gives them.
    carried: Option<usize>,
}

/// Wait up to 5 s for a line starting `prefix`; a wait that runs out is logged as `timeout <prefix>`. Each half of
/// the rendezvous waits for the other to have started, so both are met only when the two run at once, and on one
/// thread the first wait can only run out.
fn wait_for(log: &Shared, prefix: &str) {
    let start = std::time::Instant::now();
    while start.elapsed() < Duration::from_secs(5) {
        if log.lock().unwrap().lines.iter().any(|l| l.starts_with(prefix)) {
            return;
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    log.lock().unwrap().lines.push(format!("timeout {prefix}"));
}

struct SplitFake {
    info: EngineInfo,
    gen: Gen,
    dec: Dec,
    split: bool,
}

impl SplitFake {
    fn new(delay_ms: u64) -> Self {
        let log = Shared::default();
        let delay = Duration::from_millis(delay_ms);
        SplitFake {
            info: EngineInfo {
                family: "qwen3-tts".into(),
                backend: "fake-split".into(),
                parity: "none".into(),
            },
            gen: Gen {
                log: log.clone(),
                delay,
                rendezvous: false,
                rows: 1,
                components: false,
                batch_occupancy: None,
                auto_batches: false,
                row_ends: true,
                refills: false,
                reverse_ends: false,
                await_block: false,
            },
            dec: Dec {
                log,
                delay,
                vary_delay: false,
                sendable: true,
                rendezvous: false,
                carried: None,
            },
            split: true,
        }
    }
    fn lines(&self) -> Vec<String> {
        self.gen.log.lock().unwrap().lines.clone()
    }
}

impl ChunkGenerator for Gen {
    fn family(&self) -> &str {
        "qwen3-tts"
    }
    fn generate(&mut self, req: &ChunkRequest<'_>) -> Result<Generated, EngineError> {
        self.log
            .lock()
            .unwrap()
            .lines
            .push(format!("gen {} {}", req.chunk, req.draw));
        if self.rendezvous && (req.chunk, req.draw) == (1, 0) {
            wait_for(&self.log, "decode start");
        }
        std::thread::sleep(self.delay);
        Ok(draw_of(req))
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
        self.generate(req).map(CancelOutcome::Completed)
    }
    fn batch_rows(&self) -> usize {
        self.rows
    }
    fn auto_batches(&self) -> bool {
        self.auto_batches
    }
    fn batch_refills(&self) -> bool {
        self.refills
    }
    fn take_component_times(&mut self) -> Option<ggtts_core::components::ComponentTimings> {
        use ggtts_core::components::{BatchComponentTimings, MAX_TIMED_BATCH_ROWS};
        let batch_by_live_rows = self.batch_occupancy.take().map(|live| {
            let mut bins = [BatchComponentTimings::default(); MAX_TIMED_BATCH_ROWS];
            bins[live - 1] = BatchComponentTimings {
                talker_steps: 1,
                talker_step_ns: 1,
                code_predictor_calls: 1,
                code_predictor_ns: 1,
            };
            bins
        });
        self.components.then_some(ggtts_core::components::ComponentTimings {
            talker_prefill_ns: Some(1),
            talker_step_ns: Some(1),
            talker_steps: Some(1),
            code_predictor_ns: Some(1),
            code_predictor_calls: Some(1),
            code_predictor_prefill_ns: Some(1),
            batch_by_live_rows,
            named: ggtts_core::components::NO_NAMED,
        })
    }
    /// Exact, unlike the engine's: each row is the draw [`generate`](ChunkGenerator::generate) gives, so a batched
    /// render of this fake can be held to `sequential`'s samples. Three steps, each handing every live row a frame;
    /// row `i` stops at step `i % 3`, ending there.
    fn generate_batch(
        &mut self,
        reqs: &[ChunkRequest<'_>],
        cancel: Option<&CancelSignal>,
        on_frame: &mut dyn FnMut(usize, UnitsRef<'_>),
        on_row_end: &mut dyn FnMut(usize, &Generated),
    ) -> Result<CancelOutcome<Vec<Generated>>, EngineError> {
        let names: Vec<String> = reqs.iter().map(|r| format!("{}/{}", r.chunk, r.draw)).collect();
        self.log
            .lock()
            .unwrap()
            .lines
            .push(format!("batch {}", names.join(" ")));
        let out: Vec<Generated> = reqs.iter().map(draw_of).collect();
        for step in 0..3 {
            if cancel.is_some_and(CancelSignal::is_cancelled) {
                return Ok(CancelOutcome::Stopped);
            }
            std::thread::sleep(self.delay);
            for (i, g) in out.iter().enumerate() {
                let last = if self.reverse_ends { 2 - i % 3 } else { i % 3 };
                if last < step {
                    continue;
                }
                on_frame(i, UnitsRef::code_frame(&g.expect_codes().frames[step..step + 1]));
                if last == step && self.row_ends {
                    self.log
                        .lock()
                        .unwrap()
                        .lines
                        .push(format!("row end {}", reqs[i].chunk));
                    on_row_end(i, g);
                }
            }
            if self.await_block && step == 0 {
                wait_for(&self.log, "carried block");
            }
        }
        self.batch_occupancy = Some(reqs.len().min(self.rows));
        self.log.lock().unwrap().lines.push("end of batch".into());
        Ok(CancelOutcome::Completed(out))
    }
}

/// The fake's draw for `req`: its speech length and amplitude, from the seed alone.
fn draw_of(req: &ChunkRequest<'_>) -> Generated {
    let chars = req.text.chars().count() as u64;
    // A third of the seeds run away (2 s a character); the rest speak at 0.15 s a character.
    let ms = if req.seed % 3 == 0 { chars * 2000 } else { chars * 150 };
    let amp = 200 + (req.seed % 500) as u16;
    Generated {
        units: Units::Codes(Codes {
            codebooks: 3,
            frames: vec![(ms >> 16) as u16, ms as u16, amp],
        }),
        stop: Stop::Eos,
    }
}

impl ChunkDecoder for Dec {
    fn decode(&mut self, req: &ggtts_core::engine::DecodeRequest<'_>) -> Result<Pcm, EngineError> {
        let codes = req.units;
        let codes = codes.codes_for("this decoder")?;
        let f = &codes.frames;
        let ms = (u64::from(f[0]) << 16) | u64::from(f[1]);
        {
            let mut log = self.log.lock().unwrap();
            log.lines.push(format!("decode start {ms}"));
            log.decode_threads.push(std::thread::current().id());
        }
        if self.rendezvous
            && self
                .log
                .lock()
                .unwrap()
                .lines
                .iter()
                .filter(|l| l.starts_with("decode start"))
                .count()
                == 1
        {
            wait_for(&self.log, "gen 1 0");
        }
        std::thread::sleep(self.delay + Duration::from_millis(if self.vary_delay { ms % 17 } else { 0 }));
        let amp = f32::from(f[2]) / 1000.0;
        let pad = (RATE as usize) * 3 / 10;
        let n = (ms as usize) * (RATE as usize) / 1000;
        let mut samples = vec![0.0f32; pad];
        samples.extend((0..n).map(|i| amp * (i as f32 * 0.05).sin()));
        samples.extend(std::iter::repeat_n(0.0, pad));
        self.log.lock().unwrap().lines.push(format!("decode end {ms}"));
        Ok(Pcm {
            samples,
            sample_rate: RATE,
        })
    }
    fn sendable(&mut self) -> Option<&mut (dyn ChunkDecoder + Send)> {
        if self.sendable {
            Some(self)
        } else {
            None
        }
    }
    fn contract(&mut self) -> ggtts_core::engine::DecodeContract {
        let mut contract = match self.carried {
            Some(n) => ggtts_core::engine::DecodeContract::carried(n, RATE),
            None => ggtts_core::engine::DecodeContract::each_frame(RATE),
        };
        contract.sendable = self.sendable;
        contract
    }
    fn carried_block(
        &mut self,
        state: &mut ggtts_core::engine::CarriedState,
        codes: &Units,
        pos: usize,
    ) -> Result<Vec<f32>, EngineError> {
        let codes = codes.codes_for("this decoder")?;
        self.log
            .lock()
            .unwrap()
            .lines
            .push(format!("carried block at {pos} of {}", codes.frames.len()));
        if state.is_empty() {
            state.push(Vec::new());
        }
        state[0].extend(codes.frames.iter().map(|&c| f32::from(c)));
        // The fake's draw is one 3-value frame: its samples come with the block that completes it.
        if state[0].len() < 3 {
            return Ok(Vec::new());
        }
        let whole = Codes {
            codebooks: 3,
            frames: state[0].iter().map(|&c| c as u16).collect(),
        };
        // The completing block decodes through `decode`, which logs a `decode start` of its own: say so first, so a
        // test can tell a block's decode from a whole one.
        self.log.lock().unwrap().lines.push("carried decode".into());
        Ok(self
            .decode(&ggtts_core::engine::DecodeRequest::new(&Units::Codes(whole), 0))?
            .samples)
    }
}

impl Engine for SplitFake {
    fn info(&self) -> &EngineInfo {
        &self.info
    }
    fn profile(&self) -> &Profile {
        &ggtts_qwen3_tts::PROFILE
    }
    fn capabilities(&self) -> ggtts_core::capabilities::Capabilities {
        ggtts_core::capabilities::Capabilities::of("qwen3-tts").unwrap()
    }
    fn generate(&mut self, req: &ChunkRequest<'_>) -> Result<Generated, EngineError> {
        self.gen.generate(req)
    }
    fn supports_cancellation(&self) -> bool {
        true
    }
    fn generate_cancellable(
        &mut self,
        req: &ChunkRequest<'_>,
        signal: &CancelSignal,
    ) -> Result<CancelOutcome<Generated>, EngineError> {
        self.gen.generate_cancellable(req, signal)
    }
    fn decode(&mut self, req: &ggtts_core::engine::DecodeRequest<'_>) -> Result<Pcm, EngineError> {
        self.dec.decode(req)
    }
    // Claimed so a render with layer statistics reaches the scheduler, whose refusal is what is tested.
    fn supports_layer_hooks(&self) -> bool {
        true
    }
    fn split(&mut self) -> Option<Split<'_>> {
        if self.split {
            Some(Split {
                generator: &mut self.gen,
                decoder: &mut self.dec,
            })
        } else {
            None
        }
    }
}

fn stories() -> Vec<Vec<String>> {
    vec![
        vec!["好。".into()],
        vec![
            "今日天氣好好，我哋一齊去公園散步啦。".into(),
            "公園入面有好多人，有啲喺度跑步，有啲喺度打太極。".into(),
            "行咗一陣，我哋坐低飲杯茶，傾吓偈。".into(),
        ],
        vec![
            "一。".into(),
            "二。".into(),
            "三。".into(),
            "四。".into(),
            "五。".into(),
            "六。".into(),
        ],
    ]
}

struct Run {
    read: Result<Read, RenderError>,
    codes: Vec<(usize, u32, Codes)>,
    trace: Vec<Map<String, Value>>,
    pieces: Vec<usize>,
    /// The scheduler the pipeline handed `Observers::on_start` (#899), if it got that far.
    started: Option<&'static str>,
}

fn opts_for(scheduler: &str, redraw: u32) -> RenderOptions {
    let mut opts = RenderOptions::for_profile(&ggtts_qwen3_tts::PROFILE);
    opts.redraw = redraw;
    opts.scheduler = scheduler.into();
    opts
}

/// Render `paragraphs`, streaming raw when `sink_fails_at` is given (the sink refuses that piece) and whole otherwise.
fn run(
    engine: &mut SplitFake,
    paragraphs: &[String],
    opts: &RenderOptions,
    judge: &mut dyn Judge,
    cancel: Option<&CancelSignal>,
    stream: Option<&mut dyn FnMut(usize) -> Result<(), String>>,
) -> Run {
    let chunks = plan_story(engine.profile(), paragraphs).unwrap();
    let seeds = StorySeeds {
        story_id: "overlapped",
        salt: "",
    };
    let mut codes = Vec::new();
    let mut keep = |i: usize, d: &DrawRecord, c: &Codes| codes.push((i, d.draw, c.clone()));
    // A cancellable render is not traced: the pipeline refuses cancellation beside a trace.
    let mut trace = Recorder::new(
        if cancel.is_some() || (opts.scheduler == "batched" && opts.measure_timings) {
            0
        } else {
            1
        },
    );
    let mut hooks = Hooks::new();
    let mut pieces = Vec::new();
    let mut started = None;
    let read = {
        let mut on_start = |ran: &'static str| started = Some(ran);
        let mut obs = Observers::new(&mut trace, &mut hooks)
            .with_codes(&mut keep)
            .with_on_start(&mut on_start);
        obs.cancel = cancel;
        match stream {
            Some(on_piece) => {
                let mut sink = |p: ggtts_core::pipeline::StreamPiece<'_>| {
                    pieces.push(p.chunk);
                    on_piece(p.chunk)
                };
                let output = Output::Stream {
                    sink: &mut sink,
                    level: StreamMode::Raw,
                };
                render_plan(engine, &chunks, &seeds, judge, opts, &mut obs, output)
            }
            None => render_plan(engine, &chunks, &seeds, judge, opts, &mut obs, Output::Whole),
        }
    };
    Run {
        read,
        codes,
        trace: trace.lines,
        pieces,
        started,
    }
}

fn grouped(trace: &[Map<String, Value>]) -> BTreeMap<(i64, i64), Vec<Value>> {
    let mut out: BTreeMap<(i64, i64), Vec<Value>> = BTreeMap::new();
    for line in trace {
        let mut m = line.clone();
        for k in ["t_ms", "ms"] {
            if m.contains_key(k) {
                m.insert(k.into(), Value::Null);
            }
        }
        let chunk = m.get("chunk").and_then(Value::as_i64).unwrap_or(-1);
        let draw = m.get("draw").and_then(Value::as_i64).unwrap_or(-1);
        out.entry((chunk, draw)).or_default().push(Value::Object(m));
    }
    out
}

fn bits(s: &[f32]) -> Vec<u32> {
    s.iter().map(|x| x.to_bits()).collect()
}

#[test]
fn overlapped_renders_what_sequential_renders() {
    let mut redraws_seen = 0;
    for paragraphs in stories() {
        for redraw in [0, 2] {
            let mut a = SplitFake::new(0);
            let seq = run(
                &mut a,
                &paragraphs,
                &opts_for("sequential", redraw),
                &mut DurationJudge,
                None,
                None,
            );
            let mut b = SplitFake::new(0);
            let ovl = run(
                &mut b,
                &paragraphs,
                &opts_for("overlapped", redraw),
                &mut DurationJudge,
                None,
                None,
            );
            let (s, o) = (seq.read.unwrap(), ovl.read.unwrap());
            assert_eq!(
                bits(&s.samples),
                bits(&o.samples),
                "{paragraphs:?} redraw {redraw}: samples"
            );
            assert_eq!(s.chunks, o.chunks, "{paragraphs:?} redraw {redraw}: chunk records");
            assert_eq!(s.gain, o.gain);
            assert_eq!(seq.codes, ovl.codes, "{paragraphs:?} redraw {redraw}: kept codes");
            assert_eq!(
                grouped(&seq.trace),
                grouped(&ovl.trace),
                "{paragraphs:?} redraw {redraw}: trace"
            );
            redraws_seen += s.chunks.iter().map(|c| c.redraws).sum::<u32>();
        }
    }
    assert!(redraws_seen > 0, "no story redrew, so the redraw path went unchecked");
}

#[test]
fn chunk_k_decodes_on_another_thread_while_chunk_k_plus_1_generates() {
    let paragraphs = &stories()[2];
    let mut e = SplitFake::new(20);
    e.gen.rendezvous = true;
    e.dec.rendezvous = true;
    let r = run(
        &mut e,
        paragraphs,
        &opts_for("overlapped", 0),
        &mut DurationJudge,
        None,
        None,
    );
    r.read.unwrap();
    let log = e.gen.log.lock().unwrap();
    let me = std::thread::current().id();
    assert!(!log.decode_threads.is_empty());
    assert!(
        log.decode_threads.iter().all(|t| *t != me),
        "a decode ran on the calling thread"
    );
    // Chunk 0's decode and chunk 1's first draw each waited for the other to start, and neither wait ran out: the two
    // were in progress at once. Which of the two logged its start first is the threads' race and is not asserted.
    let lines = &log.lines;
    assert!(
        !lines.iter().any(|l| l.starts_with("timeout")),
        "chunk 1 did not generate during chunk 0's decode: {lines:?}"
    );
    let end = lines.iter().position(|l| l.starts_with("decode end")).unwrap();
    let gen1 = lines.iter().position(|l| l == "gen 1 0").unwrap();
    assert!(gen1 < end, "{lines:?}");
    // And sequential never does.
    let mut s = SplitFake::new(20);
    run(
        &mut s,
        paragraphs,
        &opts_for("sequential", 0),
        &mut DurationJudge,
        None,
        None,
    )
    .read
    .unwrap();
    let lines = s.lines();
    let end = lines.iter().position(|l| l.starts_with("decode end")).unwrap();
    let gen1 = lines.iter().position(|l| l == "gen 1 0").unwrap();
    assert!(end < gen1);
}

/// C1, restated for overlapped: a sink that refuses piece k stops the render before chunk k+2 generates. Chunk k+1's
/// first draw, generated while chunk k decoded, is discarded unheard.
#[test]
fn c1_a_failing_sink_stops_the_render_before_chunk_k_plus_2() {
    let paragraphs = &stories()[2];
    let mut e = SplitFake::new(0);
    let opts = opts_for("overlapped", 0);
    let mut refuse = |_: usize| Err::<(), String>("the reader went away".into());
    let r = run(&mut e, paragraphs, &opts, &mut DurationJudge, None, Some(&mut refuse));
    assert!(
        matches!(r.read, Err(RenderError::Sink(_))),
        "a refused piece is an error"
    );
    assert_eq!(r.pieces, [0], "no piece after the refused one");
    let generated: Vec<String> = e.lines().into_iter().filter(|l| l.starts_with("gen ")).collect();
    assert!(
        generated
            .iter()
            .all(|l| l.starts_with("gen 0 ") || l.starts_with("gen 1 ")),
        "{generated:?}"
    );
    assert!(
        !generated.iter().any(|l| l.starts_with("gen 2 ")),
        "chunk 2 generated: {generated:?}"
    );
}

/// C2, restated for overlapped: a raw stream's piece for chunk k reaches the sink before chunk k+2 begins.
#[test]
fn c2_each_piece_arrives_before_chunk_k_plus_2_begins() {
    for paragraphs in stories() {
        for redraw in [0, 2] {
            let mut e = SplitFake::new(0);
            let opts = opts_for("overlapped", redraw);
            let mut accept = |_: usize| Ok(());
            let r = run(&mut e, &paragraphs, &opts, &mut DurationJudge, None, Some(&mut accept));
            r.read.unwrap();
            let mut emitted = 0usize;
            for l in &r.trace {
                match l["ev"].as_str() {
                    Some("emit") => emitted = emitted.max(l["chunk"].as_u64().unwrap() as usize + 1),
                    Some("chunk_begin") => {
                        let k = l["chunk"].as_u64().unwrap() as usize;
                        assert!(k < emitted + 2, "chunk {k} began with only {emitted} pieces out");
                    }
                    _ => {}
                }
            }
        }
    }
}

/// C3 under overlapped: cancelled once the first piece is out, the render returns `Stopped` and nothing further is
/// streamed; cancelled before it starts, nothing is generated or decoded.
#[test]
fn c3_a_cancelled_render_stops_with_nothing_further_kept() {
    let paragraphs = &stories()[2];
    for observe in [false, true] {
        let mut e = SplitFake::new(0);
        let mut opts = opts_for("overlapped", 0);
        opts.measure_timings = observe;
        let signal = CancelSignal::new();
        let mut cancel_after_first = |_: usize| {
            signal.cancel();
            Ok(())
        };
        let r = run(
            &mut e,
            paragraphs,
            &opts,
            &mut DurationJudge,
            Some(&signal),
            Some(&mut cancel_after_first),
        );
        assert!(matches!(r.read, Err(RenderError::Stopped)), "{:?}", r.read.err());
        assert_eq!(r.pieces, [0]);
        assert!(!e.lines().iter().any(|l| l.starts_with("gen 2 ")));

        let mut e = SplitFake::new(0);
        let signal = CancelSignal::new();
        signal.cancel();
        let r = run(&mut e, paragraphs, &opts, &mut DurationJudge, Some(&signal), None);
        assert!(matches!(r.read, Err(RenderError::Stopped)));
        assert!(e.lines().is_empty(), "{:?}", e.lines());
    }
}

/// A judge that faults after its first draw.
struct Faulty {
    judged: usize,
}

impl Judge for Faulty {
    fn judge(&mut self, profile: &Profile, samples: &[f32], rate: u32, text: &str) -> ggtts_core::audio::Judgement {
        self.judged += 1;
        DurationJudge.judge(profile, samples, rate, text)
    }
    fn fault(&mut self) -> Option<String> {
        (self.judged > 1).then(|| "the recogniser died".into())
    }
}

/// C6 under overlapped: a judge that faults stops the render; the draw it could not judge is never kept or streamed.
#[test]
fn c6_a_judge_that_faults_stops_the_render() {
    let paragraphs = &stories()[2];
    let mut e = SplitFake::new(0);
    let opts = opts_for("overlapped", 0);
    let mut accept = |_: usize| Ok(());
    let r = run(
        &mut e,
        paragraphs,
        &opts,
        &mut Faulty { judged: 0 },
        None,
        Some(&mut accept),
    );
    assert!(matches!(r.read, Err(RenderError::Judge(_))), "{:?}", r.read.err());
    assert_eq!(r.pieces, [0], "only the draw judged before the fault is streamed");
}

#[test]
fn an_engine_that_cannot_overlap_refuses_before_any_draw() {
    let paragraphs = &stories()[1];
    for (split, sendable, why) in [
        (false, true, "does not split"),
        (true, false, "needs a decoder that may run on another thread"),
    ] {
        let mut e = SplitFake::new(0);
        e.split = split;
        e.dec.sendable = sendable;
        let opts = opts_for("overlapped", 0);
        let r = run(&mut e, paragraphs, &opts, &mut DurationJudge, None, None);
        match r.read {
            Err(RenderError::Refused(refusal)) => {
                assert_eq!(refusal.key, "render.scheduler");
                assert!(refusal.to_string().contains(why), "{refusal}");
            }
            other => panic!("not refused: {:?}", other.err()),
        }
        assert!(e.lines().is_empty(), "drew before refusing: {:?}", e.lines());
    }
}

/// #800: the default scheduler, `auto`, is the default, overlaps where `overlapped` runs, and renders sequentially
/// where a named `overlapped` refuses (an engine that does not split, a decoder that may not move threads), with the
/// same samples and codes as `sequential` either way.
#[test]
fn the_default_scheduler_overlaps_where_it_can_and_runs_in_order_where_it_cannot() {
    assert_eq!(RenderOptions::for_profile(&ggtts_qwen3_tts::PROFILE).scheduler, "auto");
    let paragraphs = &stories()[2];
    let mut s = SplitFake::new(0);
    let seq = run(
        &mut s,
        paragraphs,
        &opts_for("sequential", 2),
        &mut DurationJudge,
        None,
        None,
    );
    let seq_read = seq.read.unwrap();
    for (split, sendable, overlaps) in [(true, true, true), (false, true, false), (true, false, false)] {
        let mut e = SplitFake::new(20);
        e.split = split;
        e.dec.sendable = sendable;
        let r = run(&mut e, paragraphs, &opts_for("auto", 2), &mut DurationJudge, None, None);
        let read = r
            .read
            .unwrap_or_else(|err| panic!("split {split} sendable {sendable}: {err:?}"));
        assert_eq!(
            bits(&seq_read.samples),
            bits(&read.samples),
            "split {split} sendable {sendable}: samples"
        );
        assert_eq!(seq.codes, r.codes, "split {split} sendable {sendable}: codes");
        let log = e.gen.log.lock().unwrap();
        let me = std::thread::current().id();
        let elsewhere = log.decode_threads.iter().any(|t| *t != me);
        assert_eq!(
            elsewhere, overlaps,
            "split {split} sendable {sendable}: decoded on another thread"
        );
    }
}

/// An overlapped render's trace interleaves two chunks' events, and replay reads it as it reads a sequential one: the
/// chunk-order sort gives back exactly the sequential trace's order, which it leaves unchanged.
#[test]
fn an_overlapped_trace_replays_and_sorts_to_the_sequential_order() {
    let paragraphs = &stories()[2];
    for redraw in [0, 2] {
        let seq = run(
            &mut SplitFake::new(0),
            paragraphs,
            &opts_for("sequential", redraw),
            &mut DurationJudge,
            None,
            None,
        );
        let ovl = run(
            &mut SplitFake::new(0),
            paragraphs,
            &opts_for("overlapped", redraw),
            &mut DurationJudge,
            None,
            None,
        );
        seq.read.unwrap();
        ovl.read.unwrap();
        let untimed = |lines: Vec<Map<String, Value>>| -> Vec<Map<String, Value>> {
            lines
                .into_iter()
                .map(|mut m| {
                    for k in ["t_ms", "ms", "scheduler"] {
                        m.remove(k);
                    }
                    m
                })
                .collect()
        };
        assert_eq!(
            ggtts_core::trace::in_chunk_order(&seq.trace),
            seq.trace,
            "redraw {redraw}"
        );
        assert_ne!(
            untimed(ovl.trace.clone()),
            untimed(seq.trace.clone()),
            "redraw {redraw}: no interleaving"
        );
        let sorted = untimed(ggtts_core::trace::in_chunk_order(&ovl.trace));
        assert_eq!(sorted, untimed(seq.trace.clone()), "redraw {redraw}");
        // Replay needs the header a file carries; it goes first, as a render writes it.
        let mut header = Recorder::new(1);
        ggtts_core::trace::emit_header(
            &mut header,
            &ggtts_core::trace::Header::for_engine(&SplitFake::new(0), 1),
        );
        let mut lines = header.lines.clone();
        lines.extend(ovl.trace.iter().cloned());
        let report = ggtts_core::trace::replay(&mut SplitFake::new(0), &lines).unwrap();
        assert_eq!(report.mismatch, None, "redraw {redraw}");
        assert!(report.draws >= 3, "redraw {redraw}: {report:?}");
    }
}

/// Layer statistics close each draw in the order it is generated, so overlapped refuses them under
/// `render.scheduler`, before any draw.
#[test]
fn overlapped_refuses_layer_statistics_before_any_draw() {
    let paragraphs = &stories()[1];
    let mut e = SplitFake::new(0);
    let chunks = plan_story(e.profile(), paragraphs).unwrap();
    let seeds = StorySeeds {
        story_id: "overlapped",
        salt: "",
    };
    let stats = ggtts_core::layer_stats::LayerStats::new(vec![0]).unwrap();
    let mut trace = Recorder::new(1);
    let mut hooks = Hooks::new();
    hooks.add(Box::new(stats.clone()));
    let mut obs = Observers::new(&mut trace, &mut hooks).with_layer_stats(stats);
    let r = render_plan(
        &mut e,
        &chunks,
        &seeds,
        &mut DurationJudge,
        &opts_for("overlapped", 0),
        &mut obs,
        Output::Whole,
    );
    match r {
        Err(RenderError::Refused(refusal)) => {
            assert_eq!(refusal.key, "render.scheduler");
            assert!(refusal.to_string().contains("layer statistics"), "{refusal}");
        }
        other => panic!("not refused: {:?}", other.err()),
    }
    assert!(e.lines().is_empty(), "drew before refusing: {:?}", e.lines());
}

/// A decoder that may not move threads is refused before a frame-streamed first chunk is drawn, not after it is kept.
#[test]
fn a_decoder_that_cannot_move_is_refused_before_a_streamed_first_chunk() {
    let paragraphs = &stories()[2];
    let mut e = SplitFake::new(0);
    e.dec.sendable = false;
    let mut opts = opts_for("overlapped", 0);
    opts.stream_unit = "frame".into();
    let mut accept = |_: usize| Ok::<(), String>(());
    let r = run(&mut e, paragraphs, &opts, &mut DurationJudge, None, Some(&mut accept));
    match r.read {
        Err(RenderError::Refused(refusal)) => {
            assert_eq!(refusal.key, "render.scheduler");
            assert!(
                refusal
                    .to_string()
                    .contains("needs a decoder that may run on another thread"),
                "{refusal}"
            );
        }
        other => panic!("not refused: {:?}", other.err()),
    }
    assert!(e.lines().is_empty(), "drew before refusing: {:?}", e.lines());
    assert!(r.pieces.is_empty());
}

/// The planted overlap judges and keeps chunk k on chunk k+1's samples: the exactness check sees it.
#[cfg(feature = "plant")]
#[test]
fn a_planted_overlap_that_mixes_up_chunks_is_red() {
    let paragraphs = &stories()[1];
    let mut a = SplitFake::new(0);
    let seq = run(
        &mut a,
        paragraphs,
        &opts_for("sequential", 0),
        &mut DurationJudge,
        None,
        None,
    );
    let mut b = SplitFake::new(0);
    let plant = run(
        &mut b,
        paragraphs,
        &opts_for("plant-overlap-next-pcm", 0),
        &mut DurationJudge,
        None,
        None,
    );
    assert_ne!(bits(&seq.read.unwrap().samples), bits(&plant.read.unwrap().samples));
}

/// #814: an exact batching fake (rows 4), untraced, since `batched` refuses a trace.
fn batching(rows: usize) -> SplitFake {
    let mut e = SplitFake::new(0);
    e.gen.rows = rows;
    e
}

/// [`run`] with no trace: a signal that is never cancelled turns tracing off.
fn run_untraced(engine: &mut SplitFake, paragraphs: &[String], opts: &RenderOptions) -> Run {
    let signal = CancelSignal::new();
    run(engine, paragraphs, opts, &mut DurationJudge, Some(&signal), None)
}

/// On a fake whose batch is exact, `batched` keeps what `sequential` keeps, redraws included; the first chunk is
/// drawn alone, the next in batches of up to 4, a redraw alone, and a lone last chunk alone.
#[test]
fn batched_keeps_what_sequential_keeps_on_an_exact_batch() {
    let mut redraws_seen = 0;
    for paragraphs in stories() {
        for redraw in [0, 2] {
            let seq = run_untraced(&mut batching(4), &paragraphs, &opts_for("sequential", redraw));
            let mut b = batching(4);
            let bat = run_untraced(&mut b, &paragraphs, &opts_for("batched", redraw));
            let (s, o) = (seq.read.unwrap(), bat.read.unwrap());
            assert_eq!(
                bits(&s.samples),
                bits(&o.samples),
                "{paragraphs:?} redraw {redraw}: samples"
            );
            assert_eq!(s.chunks, o.chunks, "{paragraphs:?} redraw {redraw}: chunk records");
            assert_eq!(seq.codes, bat.codes, "{paragraphs:?} redraw {redraw}: kept codes");
            let gens: Vec<String> = b
                .lines()
                .into_iter()
                .filter(|l| l.starts_with("gen ") || l.starts_with("batch "))
                .collect();
            assert_eq!(gens[0], "gen 0 0", "the first chunk is drawn alone: {gens:?}");
            let batches: Vec<&String> = gens.iter().filter(|l| l.starts_with("batch ")).collect();
            let n = paragraphs.len();
            if n >= 3 {
                let want: Vec<String> = (1..n.min(5)).map(|c| format!("{c}/0")).collect();
                assert_eq!(batches[0], &format!("batch {}", want.join(" ")), "{gens:?}");
            }
            for b in &batches {
                assert!(
                    b.split(' ').skip(1).all(|r| r.ends_with("/0")),
                    "a redraw was batched: {b}"
                );
            }
            if n == 6 {
                assert!(
                    gens.contains(&"gen 5 0".to_string()),
                    "a lone last chunk is drawn alone: {gens:?}"
                );
            }
            if n == 2 {
                assert!(batches.is_empty(), "two chunks: each is drawn alone: {gens:?}");
            }
            redraws_seen += s.chunks.iter().map(|c| c.redraws).sum::<u32>();
        }
    }
    assert!(redraws_seen > 0, "no story redrew, so the redraw path went unchecked");
}

/// Decodes started before the first batch returned, and decodes in all: the first chunk is drawn alone and decoded
/// during the batch, so any further start before `end of batch` is a batch row decoded while longer rows were drawn.
fn decodes_before_batch_end(lines: &[String]) -> (usize, usize) {
    let end = lines
        .iter()
        .position(|l| l == "end of batch")
        .expect("no batch was drawn");
    let starts = |ls: &[String]| ls.iter().filter(|l| l.starts_with("decode start")).count();
    (starts(&lines[..end]), starts(lines))
}

/// #818 AC1: under `batched`, a row that stops early reaches the decoder while the batch's longer rows are still
/// drawn. Steps of 40 ms against a 1 ms decode: rows 0 and 3 stop at the first of three steps, so their decodes
/// start before the batch ends. The kept output is still `sequential`'s.
#[test]
fn a_batch_row_decodes_before_the_batch_ends() {
    let paragraphs = &stories()[2];
    let mut e = batching(4);
    e.gen.delay = Duration::from_millis(40);
    e.dec.delay = Duration::from_millis(1);
    let bat = run_untraced(&mut e, paragraphs, &opts_for("batched", 0));
    let (early, all) = decodes_before_batch_end(&e.lines());
    assert!(
        early >= 3,
        "chunk 0 and two early rows should decode before the batch ends: {:?}",
        e.lines()
    );
    assert_eq!(all, paragraphs.len(), "{:?}", e.lines());
    let seq = run_untraced(&mut batching(4), paragraphs, &opts_for("sequential", 0));
    assert_eq!(bits(&seq.read.unwrap().samples), bits(&bat.read.unwrap().samples));
    assert_eq!(seq.codes, bat.codes);
}

/// #818 AC3: a batch row decoded early and then rejected by the judge has that decode discarded, and its redraw
/// decoded alone; what is kept is `sequential`'s. Every draw is decoded exactly once.
#[test]
fn a_rejected_batch_row_drops_its_early_decode_and_keeps_the_redraw() {
    let mut rows_redrawn = 0;
    for paragraphs in stories() {
        let mut e = batching(4);
        let bat = run_untraced(&mut e, &paragraphs, &opts_for("batched", 2));
        let seq = run_untraced(&mut batching(4), &paragraphs, &opts_for("sequential", 2));
        let (s, b) = (seq.read.unwrap(), bat.read.unwrap());
        assert_eq!(bits(&s.samples), bits(&b.samples), "{paragraphs:?}");
        assert_eq!(s.chunks, b.chunks, "{paragraphs:?}");
        assert_eq!(seq.codes, bat.codes, "{paragraphs:?}");
        let draws: u32 = b.chunks.iter().map(|c| 1 + c.redraws).sum();
        let decodes = e.lines().iter().filter(|l| l.starts_with("decode start")).count();
        assert_eq!(decodes, draws as usize, "{paragraphs:?}: {:?}", e.lines());
        if b.batches.iter().flatten().any(|&i| b.chunks[i].redraws > 0) {
            rows_redrawn += 1;
        }
    }
    assert!(
        rows_redrawn > 0,
        "no batch row was redrawn, so the early-decode discard went unchecked"
    );
}

/// #818 AC5: an engine that hands back its rows only with the whole batch (it never reports a row's end) renders
/// as before: no row decodes before its batch returns, and what is kept is `sequential`'s, redraws included.
#[test]
fn an_engine_without_row_ends_decodes_each_row_after_its_batch() {
    let paragraphs = &stories()[2];
    for redraw in [0, 2] {
        let mut e = batching(4);
        e.gen.row_ends = false;
        e.gen.delay = Duration::from_millis(40);
        e.dec.delay = Duration::from_millis(1);
        let bat = run_untraced(&mut e, paragraphs, &opts_for("batched", redraw));
        let (early, _) = decodes_before_batch_end(&e.lines());
        assert_eq!(
            early,
            1,
            "only chunk 0, drawn alone, decodes before the batch returns: {:?}",
            e.lines()
        );
        let seq = run_untraced(&mut batching(4), paragraphs, &opts_for("sequential", redraw));
        let (s, b) = (seq.read.unwrap(), bat.read.unwrap());
        assert_eq!(bits(&s.samples), bits(&b.samples), "redraw {redraw}");
        assert_eq!(s.chunks, b.chunks, "redraw {redraw}");
        assert_eq!(seq.codes, bat.codes, "redraw {redraw}");
    }
}

/// #811: an engine that refills a stopped chunk's row gets every chunk after the first in one call, so a story of
/// any length is one batch; on an exact fake `batched` still keeps what `sequential` keeps, redraws included, and a
/// redraw is still drawn alone.
#[test]
fn a_refilling_engine_gets_every_chunk_left_in_one_batch() {
    let mut redraws_seen = 0;
    for paragraphs in stories() {
        for redraw in [0, 2] {
            let seq = run_untraced(&mut batching(4), &paragraphs, &opts_for("sequential", redraw));
            let mut b = batching(4);
            b.gen.refills = true;
            let bat = run_untraced(&mut b, &paragraphs, &opts_for("batched", redraw));
            let (s, o) = (seq.read.unwrap(), bat.read.unwrap());
            assert_eq!(
                bits(&s.samples),
                bits(&o.samples),
                "{paragraphs:?} redraw {redraw}: samples"
            );
            assert_eq!(s.chunks, o.chunks, "{paragraphs:?} redraw {redraw}: chunk records");
            assert_eq!(seq.codes, bat.codes, "{paragraphs:?} redraw {redraw}: kept codes");
            let gens: Vec<String> = b
                .lines()
                .into_iter()
                .filter(|l| l.starts_with("gen ") || l.starts_with("batch "))
                .collect();
            assert_eq!(gens[0], "gen 0 0", "the first chunk is drawn alone: {gens:?}");
            let batches: Vec<&String> = gens.iter().filter(|l| l.starts_with("batch ")).collect();
            let n = paragraphs.len();
            if n >= 3 {
                let want: Vec<String> = (1..n).map(|c| format!("{c}/0")).collect();
                assert_eq!(batches, [&format!("batch {}", want.join(" "))], "one batch: {gens:?}");
                assert_eq!(
                    o.batches,
                    vec![(1..n).collect::<Vec<_>>()],
                    "the record names the one batch"
                );
            } else {
                assert!(batches.is_empty(), "{n} chunks: each is drawn alone: {gens:?}");
            }
            redraws_seen += s.chunks.iter().map(|c| c.redraws).sum::<u32>();
        }
    }
    assert!(redraws_seen > 0, "no story redrew, so the redraw path went unchecked");
}

/// A cancelled batched render stops: cancelled before it starts nothing is drawn; cancelled once the first piece is
/// out, it returns `Stopped` with nothing streamed after.
#[test]
fn a_cancelled_batched_render_stops() {
    let paragraphs = &stories()[2];
    let opts = opts_for("batched", 0);
    let mut e = batching(4);
    let signal = CancelSignal::new();
    signal.cancel();
    let r = run(&mut e, paragraphs, &opts, &mut DurationJudge, Some(&signal), None);
    assert!(matches!(r.read, Err(RenderError::Stopped)), "{:?}", r.read.err());
    assert!(e.lines().is_empty(), "{:?}", e.lines());

    // Steps of 30 ms against a 5 ms decode: chunk 0 is back and streamed within the batch, which polls the signal
    // at its next step and stops before chunk 5 is drawn.
    let mut e = batching(4);
    e.gen.delay = Duration::from_millis(30);
    e.dec.delay = Duration::from_millis(5);
    let signal = CancelSignal::new();
    let mut cancel_after_first = |_: usize| {
        signal.cancel();
        Ok(())
    };
    let r = run(
        &mut e,
        paragraphs,
        &opts,
        &mut DurationJudge,
        Some(&signal),
        Some(&mut cancel_after_first),
    );
    assert!(matches!(r.read, Err(RenderError::Stopped)), "{:?}", r.read.err());
    assert_eq!(r.pieces, [0]);
    assert!(!e.lines().iter().any(|l| l.starts_with("gen 5 ")), "{:?}", e.lines());
}

/// `batched` refuses, under `render.scheduler` and before any draw: a trace, an engine that draws one chunk a pass,
/// one that does not split, a decoder that may not move threads, hooks and layer statistics.
#[test]
fn batched_refuses_what_it_cannot_run_before_any_draw() {
    let paragraphs = &stories()[1];
    let opts = opts_for("batched", 0);
    let refused = |r: Result<Read, RenderError>, why: &str, e: &SplitFake| {
        match r {
            Err(RenderError::Refused(refusal)) => {
                assert_eq!(refusal.key, "render.scheduler");
                assert!(refusal.to_string().contains(why), "{refusal}");
            }
            other => panic!("not refused for {why}: {:?}", other.err()),
        }
        assert!(e.lines().is_empty(), "drew before refusing: {:?}", e.lines());
    };
    let mut e = batching(4);
    let r = run(&mut e, paragraphs, &opts, &mut DurationJudge, None, None);
    refused(r.read, "cannot trace", &e);

    let mut e = batching(1);
    let r = run_untraced(&mut e, paragraphs, &opts);
    refused(r.read, "draws one", &e);

    let mut e = batching(4);
    e.split = false;
    let r = run_untraced(&mut e, paragraphs, &opts);
    refused(r.read, "does not split", &e);

    let mut e = batching(4);
    e.dec.sendable = false;
    let r = run_untraced(&mut e, paragraphs, &opts);
    refused(r.read, "may not", &e);

    for with_stats in [false, true] {
        let mut e = batching(4);
        let chunks = plan_story(e.profile(), paragraphs).unwrap();
        let seeds = StorySeeds {
            story_id: "overlapped",
            salt: "",
        };
        let stats = ggtts_core::layer_stats::LayerStats::new(vec![0]).unwrap();
        let mut trace = Recorder::new(0);
        let mut hooks = Hooks::new();
        hooks.add(Box::new(stats.clone()));
        let mut obs = Observers::new(&mut trace, &mut hooks);
        if with_stats {
            obs = obs.with_layer_stats(stats);
        }
        let r = render_plan(
            &mut e,
            &chunks,
            &seeds,
            &mut DurationJudge,
            &opts,
            &mut obs,
            Output::Whole,
        );
        refused(r, if with_stats { "layer statistics" } else { "hooks" }, &e);
    }
}

/// The read names the batches `batched` drew, and its component times stay measured: a batched row after the first
/// adds zeros, not unknowns (#814). `sequential` names none.
#[test]
fn batched_records_its_batches_and_every_component() {
    let paragraphs = &stories()[2];
    for scheduler in ["sequential", "batched"] {
        let mut e = batching(4);
        e.gen.components = true;
        let mut opts = opts_for(scheduler, 0);
        opts.measure_timings = true;
        let read = run_untraced(&mut e, paragraphs, &opts).read.unwrap();
        let want: Vec<Vec<usize>> = if scheduler == "batched" {
            vec![vec![1, 2, 3, 4]]
        } else {
            Vec::new()
        };
        assert_eq!(read.batches, want, "{scheduler}: batches");
        // The record every report writes carries them, and only when batching ran.
        let mut record = serde_json::json!({});
        ggtts_core::options::record_ran(&mut record, &read.batches, read.batch_decode);
        let reported = ggtts_core::options::reported(&record);
        assert_eq!(
            reported.get("batches").cloned(),
            (!want.is_empty()).then(|| serde_json::json!(want)),
            "{scheduler}"
        );
        let c = read.timings.and_then(|t| t.components).expect("components measured");
        for (name, v) in [
            ("talker_prefill_ns", c.talker_prefill_ns.map(|v| v as u64)),
            ("talker_step_ns", c.talker_step_ns.map(|v| v as u64)),
            ("talker_steps", c.talker_steps),
            ("code_predictor_ns", c.code_predictor_ns.map(|v| v as u64)),
            ("code_predictor_calls", c.code_predictor_calls),
            (
                "code_predictor_prefill_ns",
                c.code_predictor_prefill_ns.map(|v| v as u64),
            ),
        ] {
            assert!(v.is_some_and(|v| v > 0), "{scheduler}: {name} is {v:?}");
        }
    }
}

#[test]
fn no_component_timers_stay_null_across_schedulers() {
    for scheduler in ["sequential", "overlapped", "batched"] {
        let mut e = batching(4);
        let mut opts = opts_for(scheduler, 0);
        opts.measure_timings = true;
        let read = run_untraced(&mut e, &stories()[2], &opts).read.unwrap();
        let timings = read.timings.unwrap();
        assert!(timings.components.is_none(), "{scheduler}");
        let report = ggtts_core::components::ComponentTimings::report(timings.components.as_ref());
        assert!(
            report.as_object().unwrap().values().all(serde_json::Value::is_null),
            "{scheduler}: {report}"
        );
    }
}

/// #885: `auto` runs `batched` only for an engine whose device profile asks for it, on a read of at least two chunks (#971)
/// that `batched` can run; anything else runs as before (overlapped), never refused. The record then names `batched`,
/// picked by `auto`. On this exact fake the samples are `sequential`'s either way.
#[test]
fn auto_batches_only_where_the_profile_asks_and_the_read_allows() {
    let six = &stories()[2];
    let seq = run_untraced(&mut batching(4), six, &opts_for("sequential", 0))
        .read
        .unwrap();
    let auto = |rows: usize, asks: bool, paragraphs: &[String], traced: bool| {
        let mut e = batching(rows);
        e.gen.auto_batches = asks;
        let r = if traced {
            run(&mut e, paragraphs, &opts_for("auto", 0), &mut DurationJudge, None, None)
        } else {
            run_untraced(&mut e, paragraphs, &opts_for("auto", 0))
        };
        r.read.expect("auto never refuses")
    };
    let asked = auto(4, true, six, false);
    assert_eq!(asked.batches, vec![vec![1, 2, 3, 4]], "asked: batched");
    assert_eq!(bits(&asked.samples), bits(&seq.samples), "asked: sequential's samples");
    // The record names what ran.
    let mut record = serde_json::json!({"scheduler": {"name": "overlapped", "identity": "exact"}});
    ggtts_core::options::record_ran(&mut record, &asked.batches, asked.batch_decode);
    assert_eq!(record["scheduler"]["name"], "batched");
    assert_eq!(record["scheduler"]["identity"], "distribution");
    assert_eq!(record["scheduler"]["picked_by"], "auto");
    // Not asked, an engine that draws one row, too few chunks, or a trace (which batched refuses): auto as before.
    for (why, rows, asks, paragraphs, traced) in [
        ("not asked", 4, false, six.clone(), false),
        ("one row", 1, true, six.clone(), false),
        ("one chunk", 4, true, stories()[0].clone(), false),
        ("traced", 4, true, six.clone(), true),
    ] {
        let r = auto(rows, asks, &paragraphs, traced);
        assert!(r.batches.is_empty(), "{why}: {:?}", r.batches);
    }
    // A record with no batches keeps the scheduler it had.
    let mut record = serde_json::json!({"scheduler": {"name": "overlapped", "identity": "exact"}});
    ggtts_core::options::record_ran(&mut record, &[], None);
    assert_eq!(record["scheduler"]["name"], "overlapped");
}

/// #971: under `auto`, a read one pass holds (two to four chunks at four rows) is drawn in that pass, its first chunk
/// included, since one row of generation is slower than real time on a phone; a longer read still draws its first
/// chunk alone, heard early, then the rest. On this exact fake the samples are `sequential`'s either way.
#[test]
fn auto_draws_a_read_one_pass_holds_in_that_pass() {
    let three = &stories()[1];
    let two: Vec<String> = three[..2].to_vec();
    for (why, paragraphs, want) in [
        ("two chunks", two, vec![vec![0, 1]]),
        ("three chunks", three.clone(), vec![vec![0, 1, 2]]),
        ("six chunks", stories()[2].clone(), vec![vec![1, 2, 3, 4]]),
    ] {
        let seq = run_untraced(&mut batching(4), &paragraphs, &opts_for("sequential", 0))
            .read
            .unwrap();
        let mut e = batching(4);
        e.gen.auto_batches = true;
        let r = run_untraced(&mut e, &paragraphs, &opts_for("auto", 0));
        assert_eq!(r.started, Some("batched"), "{why}");
        let read = r.read.expect("auto never refuses");
        assert_eq!(read.batches, want, "{why}");
        assert_eq!(bits(&read.samples), bits(&seq.samples), "{why}: sequential's samples");
    }
    // A named `batched` keeps its lone first chunk, as before.
    let r = run_untraced(&mut batching(4), &stories()[1], &opts_for("batched", 0));
    assert_eq!(r.read.unwrap().batches, vec![vec![1, 2]], "named batched");
}

/// #899: the scheduler `auto` names before the run is the one it runs, from the same decision ([`Scheduler::resolve`]):
/// `batched` exactly when batches were drawn, otherwise the scheduler `auto` falls back to. The record a front end
/// logs at the start then names it, with its identity and `picked_by` `auto`; a record already naming what ran keeps
/// its fields.
#[test]
fn auto_names_the_scheduler_it_runs_before_the_run() {
    let six = &stories()[2];
    for (why, rows, asks, paragraphs) in [
        ("asked", 4, true, six.clone()),
        ("not asked", 4, false, six.clone()),
        ("one row", 1, true, six.clone()),
        ("one chunk", 4, true, stories()[0].clone()),
    ] {
        let mut e = batching(rows);
        e.gen.auto_batches = asks;
        let r = run_untraced(&mut e, &paragraphs, &opts_for("auto", 0));
        let read = r.read.expect("auto never refuses");
        let started = r.started.expect("on_start is called before the run");
        assert_eq!(
            started == "batched",
            !read.batches.is_empty(),
            "{why}: started {started}, batches {:?}",
            read.batches
        );
        if why == "asked" {
            assert_eq!(started, "batched", "{why}");
        } else {
            assert_ne!(started, "batched", "{why}");
        }
        // What `options::record` predicts without the plan: never `batched`.
        let mut record = serde_json::json!({"scheduler": {"name": "overlapped", "identity": "exact"}});
        ggtts_core::options::record_scheduler(&mut record, started);
        assert_eq!(record["scheduler"]["name"], started, "{why}");
        let identity = ggtts_core::variants::scheduler(started).map(|v| v.identity.name());
        assert_eq!(record["scheduler"]["identity"], serde_json::json!(identity), "{why}");
        let picked = record["scheduler"].get("picked_by").cloned();
        assert_eq!(picked.is_some(), started != "overlapped", "{why}: {record}");
    }
    // A named scheduler resolves to itself.
    let r = run_untraced(&mut batching(4), six, &opts_for("sequential", 0));
    assert_eq!(r.started, Some("sequential"));
}

/// #918: a completed first batch row must reach the ordered output before a
/// later row completes. This goes red if row results wait for batch return.
#[test]
fn a_finished_batch_row_is_delivered_before_the_batch_ends() {
    let paragraphs = &stories()[2];
    let mut engine = batching(4);
    engine.gen.refills = true;
    engine.gen.delay = Duration::from_millis(80);
    engine.dec.delay = Duration::from_millis(1);
    let log = engine.gen.log.clone();
    let mut on_piece = move |i: usize| {
        log.lock().unwrap().lines.push(format!("piece {i}"));
        Ok(())
    };
    let signal = CancelSignal::new();
    let result = run(
        &mut engine,
        paragraphs,
        &opts_for("batched", 0),
        &mut DurationJudge,
        Some(&signal),
        Some(&mut on_piece),
    );
    result.read.unwrap();
    let lines = engine.lines();
    let delivered = lines
        .iter()
        .position(|l| l == "piece 1")
        .expect("chunk 1 was never delivered");
    let finished = lines.iter().position(|l| l == "end of batch").expect("no batch ran");
    assert!(
        delivered < finished,
        "chunk 1 arrived only after the batch ended: {lines:?}"
    );
}

/// Early decoding may finish out of order, but the sink is still ordered and
/// all component totals must cover both the alone draw and the batch.
#[test]
fn early_batch_delivery_stays_ordered_and_keeps_timing_totals() {
    let paragraphs = &stories()[2];
    let mut engine = batching(4);
    engine.gen.refills = true;
    engine.gen.components = true;
    engine.gen.delay = Duration::from_millis(60);
    engine.dec.delay = Duration::from_millis(2);
    let mut options = opts_for("batched", 0);
    options.measure_timings = true;
    let mut received = Vec::new();
    let mut sink = |i| {
        received.push(i);
        Ok(())
    };
    let signal = CancelSignal::new();
    let read = run(
        &mut engine,
        paragraphs,
        &options,
        &mut DurationJudge,
        Some(&signal),
        Some(&mut sink),
    )
    .read
    .unwrap();
    assert_eq!(received, vec![0, 1, 2, 3, 4, 5]);
    let t = read.timings.expect("timings");
    assert!(t.generate_ns >= 180_000_000, "batch generation time was lost");
    let c = t.components.expect("components");
    assert_eq!(c.talker_steps, Some(2), "one alone draw and one batch");
    assert_eq!(c.code_predictor_calls, Some(2));
}

#[test]
fn batched_generation_is_aggregate_and_decode_stays_per_row() {
    let paragraphs = &stories()[2];
    let render = |scheduler| {
        let mut engine = batching(4);
        engine.gen.refills = true;
        engine.gen.delay = Duration::from_millis(1);
        engine.dec.delay = Duration::from_millis(1);
        engine.dec.vary_delay = true;
        let mut opts = opts_for(scheduler, 0);
        opts.measure_timings = true;
        run(&mut engine, paragraphs, &opts, &mut DurationJudge, None, None)
            .read
            .unwrap()
    };
    let batched = render("batched");
    assert!(batched.timings.unwrap().generate_ns > 0);
    let shared = batched
        .chunks
        .iter()
        .filter(|chunk| (1..4).contains(&chunk.i))
        .collect::<Vec<_>>();
    assert!(shared.len() >= 2);
    assert!(shared
        .iter()
        .all(|chunk| chunk.stage_timings.unwrap().generate_ns.is_none()));
    let decode = shared
        .iter()
        .map(|chunk| chunk.stage_timings.unwrap().decode_ns.unwrap())
        .collect::<Vec<_>>();
    assert!(
        decode.windows(2).any(|pair| pair[0] != pair[1]),
        "decode measurements were not row-specific: {decode:?}"
    );

    let sequential = render("sequential");
    assert!(sequential
        .chunks
        .iter()
        .all(|chunk| chunk.stage_timings.unwrap().generate_ns.is_some()));
}

/// Once a sink refuses an early row, no subsequent chunk may be handed out,
/// even if more rows had already finished.
#[test]
fn an_early_batch_sink_refusal_never_emits_later_rows() {
    let paragraphs = &stories()[2];
    let mut engine = batching(4);
    engine.gen.refills = true;
    engine.gen.delay = Duration::from_millis(60);
    engine.dec.delay = Duration::from_millis(1);
    let mut received = Vec::new();
    let mut sink = |i| {
        received.push(i);
        if i == 1 {
            Err("stop".to_string())
        } else {
            Ok(())
        }
    };
    let signal = CancelSignal::new();
    let result = run(
        &mut engine,
        paragraphs,
        &opts_for("batched", 0),
        &mut DurationJudge,
        Some(&signal),
        Some(&mut sink),
    );
    assert!(matches!(result.read, Err(RenderError::Sink(_))));
    assert_eq!(received, vec![0, 1]);
}

#[test]
fn a_later_rows_decode_can_finish_before_an_earlier_row_without_reordering_output() {
    let paragraphs = &stories()[2];
    let mut engine = batching(4);
    engine.gen.refills = true;
    engine.gen.reverse_ends = true;
    engine.gen.delay = Duration::from_millis(80);
    engine.dec.delay = Duration::from_millis(2);
    let mut sink = |_: usize| Ok(());
    let signal = CancelSignal::new();
    let result = run(
        &mut engine,
        paragraphs,
        &opts_for("batched", 0),
        &mut DurationJudge,
        Some(&signal),
        Some(&mut sink),
    );
    result.read.unwrap();
    assert_eq!(result.pieces, [0, 1, 2, 3, 4, 5]);
    let lines = engine.lines();
    let second_decode_end = lines
        .iter()
        .enumerate()
        .filter(|(_, l)| l.starts_with("decode end"))
        .nth(1)
        .unwrap()
        .0;
    let first_row_end = lines.iter().position(|l| l == "row end 1").unwrap();
    assert!(
        second_decode_end < first_row_end,
        "later row must decode first: {lines:?}"
    );
}

/// The same monotonic origin follows the true row-stop and decoder worker clocks.
#[test]
fn piece_stage_observations_follow_planted_delays_and_keep_delivery_order() {
    use ggtts_core::read_timing::{events_for_observed_read, ObservedBoundaries};
    use std::time::Instant;

    struct DelayedJudge(u64);
    impl Judge for DelayedJudge {
        fn judge(&mut self, p: &Profile, samples: &[f32], rate: u32, text: &str) -> ggtts_core::audio::Judgement {
            std::thread::sleep(Duration::from_millis(self.0));
            DurationJudge.judge(p, samples, rate, text)
        }
    }

    let paragraphs = &stories()[2];
    let observe = |row_delay, decode_delay, judge_delay, row_ends, enabled| {
        let mut engine = batching(4);
        engine.gen.refills = true;
        engine.gen.reverse_ends = true;
        engine.gen.row_ends = row_ends;
        engine.gen.delay = Duration::from_millis(row_delay);
        engine.dec.delay = Duration::from_millis(decode_delay);
        let profile = *engine.profile();
        let plan = plan_story(&profile, paragraphs).unwrap();
        let origin = Instant::now();
        let mut callbacks = Vec::new();
        let mut opts = opts_for("batched", 0);
        opts.measure_timings = enabled;
        let result = run(
            &mut engine,
            paragraphs,
            &opts,
            &mut DelayedJudge(judge_delay),
            Some(&CancelSignal::new()),
            Some(&mut |_| {
                callbacks.push(origin.elapsed().as_millis() as u64);
                Ok(())
            }),
        );
        assert_eq!(result.pieces, [0, 1, 2, 3, 4, 5]);
        let read = result.read.unwrap();
        let values = events_for_observed_read(
            "r0",
            &read,
            &plan,
            &paragraphs.join("\n"),
            &profile,
            &callbacks,
            Some(ObservedBoundaries {
                origin,
                callback_end_ms: &callbacks,
            }),
        )
        .unwrap()
        .into_iter()
        .map(|event| event.to_json())
        .collect::<Vec<_>>();
        (values, bits(&read.samples))
    };
    // Row 1 stops 400 ms after row 2, twenty decodes of room: a shared CI machine can hold a thread back past 70 ms.
    let (stages, traced_pcm) = observe(400, 20, 40, true, true);
    let (old, untraced_pcm) = observe(0, 0, 0, false, false);
    assert_eq!(traced_pcm, untraced_pcm, "timing must preserve all PCM bits");
    let (no_row_callback, _) = observe(0, 0, 0, false, true);
    fn stage(events: &[Value], order: u64, stage: &str) -> Value {
        events
            .iter()
            .find(|v| v["ev"] == "piece_stage" && v["order"] == order && v["stage"] == stage)
            .unwrap()
            .clone()
    }
    let offset = |i, name| stage(&stages, i, name)["offset_ms"].as_u64().unwrap();
    let duration = |i, name| stage(&stages, i, name)["duration_ms"].as_u64().unwrap();
    assert!(offset(1, "row_completion") >= offset(2, "row_completion") + 399);
    assert!(offset(2, "decode") + duration(2, "decode") < offset(1, "row_completion"));
    assert!(duration(2, "decode") >= 19);
    assert!(duration(2, "judge") >= 39);
    assert_eq!(offset(2, "ordered_wait"), offset(2, "decode") + duration(2, "decode"));
    // Row 2 waits its turn until row 1 is in: its wait covers the rest of the planted delay.
    assert!(offset(2, "ordered_wait") + duration(2, "ordered_wait") >= offset(1, "row_completion"));
    assert!(offset(2, "ordered_wait") + duration(2, "ordered_wait") <= offset(2, "judge"));
    assert!(offset(2, "judge") + duration(2, "judge") <= offset(2, "piece_ready"));
    assert!(offset(2, "piece_ready") <= offset(2, "delivery"));
    assert!(offset(1, "delivery") <= offset(2, "delivery"));
    assert_eq!(stage(&stages, 2, "generate")["status"], "unsupported");
    assert_eq!(stage(&no_row_callback, 2, "row_completion")["status"], "unsupported");
    for name in ["row_completion", "decode", "judge", "ordered_wait", "piece_ready"] {
        let missing = stage(&old, 2, name);
        assert_eq!(missing["status"], "unsupported");
        assert!(missing.get("offset_ms").is_none() && missing.get("duration_ms").is_none());
    }
}

#[test]
fn cancelling_after_an_early_batch_piece_stops_later_delivery() {
    let paragraphs = &stories()[2];
    let mut engine = batching(4);
    engine.gen.refills = true;
    engine.gen.delay = Duration::from_millis(80);
    engine.dec.delay = Duration::from_millis(1);
    let signal = CancelSignal::new();
    let mut sink = |i: usize| {
        if i == 1 {
            signal.cancel();
        }
        Ok(())
    };
    let result = run(
        &mut engine,
        paragraphs,
        &opts_for("batched", 0),
        &mut DurationJudge,
        Some(&signal),
        Some(&mut sink),
    );
    assert!(matches!(result.read, Err(RenderError::Stopped)));
    assert_eq!(result.pieces, [0, 1]);
    assert!(!engine.lines().iter().any(|l| l == "end of batch"));
}

struct RejectBatchLastOnce {
    rejected: bool,
}
impl Judge for RejectBatchLastOnce {
    fn judge(&mut self, _: &Profile, _: &[f32], _: u32, text: &str) -> ggtts_core::audio::Judgement {
        std::thread::sleep(Duration::from_millis(2));
        let reject = text == "五。" && !self.rejected;
        if reject {
            self.rejected = true;
        }
        ggtts_core::audio::Judgement {
            verdict: if reject {
                Some(ggtts_core::audio::Verdict::Runaway)
            } else {
                None
            },
            s_per_char: 0.2,
        }
    }
}

#[test]
fn early_row_redraw_preserves_order_and_component_accounting() {
    let paragraphs = &stories()[2];
    let mut engine = batching(4);
    engine.gen.refills = true;
    engine.gen.components = true;
    engine.gen.delay = Duration::from_millis(80);
    engine.dec.delay = Duration::from_millis(10);
    let mut opts = opts_for("batched", 1);
    opts.measure_timings = true;
    let signal = CancelSignal::new();
    let mut sink = |_: usize| Ok(());
    let result = run(
        &mut engine,
        paragraphs,
        &opts,
        &mut RejectBatchLastOnce { rejected: false },
        Some(&signal),
        Some(&mut sink),
    );
    let read = result.read.unwrap();
    assert_eq!(result.pieces, [0, 1, 2, 3, 4, 5]);
    assert!(engine.lines().iter().any(|l| l == "gen 4 1"), "{:?}", engine.lines());
    let timing = read.timings.unwrap();
    assert!(timing.generate_ns >= 240_000_000);
    // Six chunks plus the rejected draw must all reach the totals.
    assert!(timing.decode_ns >= 70_000_000, "decode time lost: {timing:?}");
    assert!(timing.judge_ns >= 14_000_000, "judge time lost: {timing:?}");
    let redraw_piece = read.chunks.iter().find(|chunk| chunk.i == 4).unwrap();
    assert!(
        redraw_piece.stage_timings.unwrap().decode_ns.unwrap() < redraw_piece.timings.unwrap().decode_ns,
        "redraw row timing included deferred prior-row decode: {redraw_piece:?}"
    );
    let components = timing.components.unwrap();
    assert_eq!(components.talker_steps, Some(3));
    assert_eq!(components.code_predictor_calls, Some(3));
    assert_eq!(components.live_row_calls(), (Some(6), Some(6)));
    let report = ggtts_core::components::ComponentTimings::report(Some(&components));
    let bins = report["batch_by_live_rows"].as_array().unwrap();
    assert_eq!(bins.len(), 4);
    assert_eq!(bins[3]["live_rows"], 4);
    for stage in [
        "talker_steps",
        "talker_step_ns",
        "code_predictor_calls",
        "code_predictor_ns",
    ] {
        assert_eq!(bins[3][stage], 1);
        assert_eq!(report[stage], 3);
        assert!(bins[..3].iter().all(|bin| bin[stage] == 0));
    }
}

#[test]
fn kept_plan_overlaps_with_exact_ordered_draws() {
    use ggtts_core::pipeline::render_kept_plan;
    use ggtts_core::trace::NullEvents;
    let paragraphs = &stories()[2];
    let profile = *SplitFake::new(0).profile();
    let plan = plan_story(&profile, paragraphs).unwrap();
    let run_kept = |scheduler: &str| {
        let mut engine = SplitFake::new(0);
        let opts = opts_for(scheduler, 2);
        let seeds = StorySeeds {
            story_id: "kept",
            salt: &opts.seed_salt,
        };
        let mut events = NullEvents;
        let mut hooks = Hooks::new();
        let mut obs = Observers::new(&mut events, &mut hooks);
        let mut chunks = Vec::new();
        render_kept_plan(
            &mut engine,
            &plan,
            &seeds,
            &mut DurationJudge,
            &opts,
            &mut obs,
            &mut |i, kept| {
                chunks.push((i, kept));
                Ok(())
            },
        )
        .unwrap();
        chunks
    };
    let sequential = run_kept("sequential");
    let overlapped = run_kept("overlapped");
    assert_eq!(sequential.len(), plan.len());
    for ((a, left), (b, right)) in sequential.iter().zip(&overlapped) {
        assert_eq!(a, b);
        assert_eq!(left.draws, right.draws);
        assert_eq!(
            left.samples.iter().map(|s| s.to_bits()).collect::<Vec<_>>(),
            right.samples.iter().map(|s| s.to_bits()).collect::<Vec<_>>()
        );
    }
}

#[test]
fn kept_plan_stops_delivering_when_persistence_fails() {
    use ggtts_core::pipeline::render_kept_plan;
    use ggtts_core::trace::NullEvents;
    let paragraphs = &stories()[2];
    let mut engine = SplitFake::new(0);
    let plan = plan_story(engine.profile(), paragraphs).unwrap();
    let opts = opts_for("overlapped", 0);
    let seeds = StorySeeds {
        story_id: "kept",
        salt: &opts.seed_salt,
    };
    let mut events = NullEvents;
    let mut hooks = Hooks::new();
    let mut obs = Observers::new(&mut events, &mut hooks);
    let mut seen = Vec::new();
    let result = render_kept_plan(
        &mut engine,
        &plan,
        &seeds,
        &mut DurationJudge,
        &opts,
        &mut obs,
        &mut |i, _| {
            seen.push(i);
            Err("disk failed".into())
        },
    );
    assert!(matches!(result, Err(RenderError::Sink(_))));
    assert_eq!(seen, [0]);
    assert!(!engine.lines().iter().any(|line| line.starts_with("gen 2 ")));
}

#[test]
fn batched_incremental_keeps_global_seeds_offsets_and_paragraph_gaps() {
    use ggtts_core::incremental::render_incremental;
    use ggtts_core::pipeline::BoundaryStreamEvent;
    use ggtts_core::planning::PlanningChoice;
    use ggtts_core::trace::NullEvents;

    let text = "One, two, three, four, five.\nSix, seven, eight, nine, ten.";
    let run = |scheduler: &str| {
        let mut engine = SplitFake::new(0);
        engine.gen.rows = 3;
        let mut opts = RenderOptions::for_profile(engine.profile());
        opts.scheduler = scheduler.into();
        opts.redraw = 0;
        let seeds = StorySeeds {
            story_id: "incremental-batch",
            salt: &opts.seed_salt,
        };
        let mut hooks = Hooks::new();
        let mut events = NullEvents;
        let mut obs = Observers::new(&mut events, &mut hooks);
        let mut samples = Vec::new();
        let mut boundaries = Vec::new();
        let report = render_incremental(
            &mut engine,
            text,
            &ggtts_qwen3_tts::PROFILE,
            &seeds,
            &mut DurationJudge,
            &opts,
            &mut obs,
            &mut |_| PlanningChoice {
                ceiling: 8,
                opening_ceiling: None,
            },
            &mut |event| {
                match event {
                    BoundaryStreamEvent::Pcm {
                        start, samples: piece, ..
                    } => {
                        assert_eq!(start, samples.len());
                        samples.extend_from_slice(piece);
                    }
                    BoundaryStreamEvent::ChunkComplete {
                        chunk,
                        end,
                        end_of_input,
                        ..
                    } => {
                        assert_eq!(end, samples.len());
                        boundaries.push((chunk, end_of_input));
                    }
                }
                Ok(())
            },
        )
        .unwrap();
        let lines = engine.lines();
        let batched = lines.iter().any(|line| line.starts_with("batch "));
        let solo_first = lines.iter().filter(|line| *line == "gen 0 0").count();
        (
            samples.iter().map(|x| x.to_bits()).collect::<Vec<_>>(),
            boundaries,
            report,
            batched,
            solo_first,
        )
    };
    let (expected, expected_boundaries, expected_report, _, _) = run("sequential");
    let (actual, boundaries, report, batched, solo_first) = run("batched");
    assert!(batched, "the test must exercise a batched generation");
    assert_eq!(
        solo_first, 1,
        "only the first window should begin with a solo first draw"
    );
    assert_eq!(actual, expected);
    assert_eq!(boundaries, expected_boundaries);
    assert_eq!(report, expected_report);
    assert_eq!(boundaries.iter().filter(|(_, end)| *end).count(), 1);
}

#[test]
fn batched_incremental_stop_after_audio_emits_no_boundary() {
    use ggtts_core::incremental::render_incremental;
    use ggtts_core::pipeline::BoundaryStreamEvent;
    use ggtts_core::planning::PlanningChoice;
    use ggtts_core::trace::NullEvents;
    let mut engine = SplitFake::new(0);
    engine.gen.rows = 3;
    let mut opts = RenderOptions::for_profile(engine.profile());
    opts.scheduler = "batched".into();
    let seeds = StorySeeds {
        story_id: "stop",
        salt: &opts.seed_salt,
    };
    let signal = CancelSignal::new();
    let mut hooks = Hooks::new();
    let mut events = NullEvents;
    let mut obs = Observers::new(&mut events, &mut hooks).with_cancel(&signal);
    let mut planned = Vec::new();
    let mut boundaries = 0;
    let result = render_incremental(
        &mut engine,
        "First, second, third.\nAnother paragraph.",
        &ggtts_qwen3_tts::PROFILE,
        &seeds,
        &mut DurationJudge,
        &opts,
        &mut obs,
        &mut |p| {
            planned.push(p);
            PlanningChoice {
                ceiling: 3,
                opening_ceiling: None,
            }
        },
        &mut |event| {
            match event {
                BoundaryStreamEvent::Pcm { .. } => signal.cancel(),
                BoundaryStreamEvent::ChunkComplete { .. } => boundaries += 1,
            }
            Ok(())
        },
    );
    assert!(matches!(result, Err(RenderError::Stopped)));
    assert_eq!(planned, vec![0, 0, 0, 1, 1, 1]);
    assert_eq!(boundaries, 0);
}

#[test]
fn batched_incremental_cancellation_during_paragraph_gap_stops_before_boundary() {
    use ggtts_core::incremental::render_incremental;
    use ggtts_core::pipeline::BoundaryStreamEvent;
    use ggtts_core::planning::PlanningChoice;
    use ggtts_core::trace::NullEvents;
    let mut engine = SplitFake::new(0);
    engine.gen.rows = 3;
    let mut opts = RenderOptions::for_profile(engine.profile());
    opts.scheduler = "batched".into();
    let seeds = StorySeeds {
        story_id: "stop-gap",
        salt: &opts.seed_salt,
    };
    let signal = CancelSignal::new();
    let mut hooks = Hooks::new();
    let mut events = NullEvents;
    let mut obs = Observers::new(&mut events, &mut hooks).with_cancel(&signal);
    let mut saw_gap = false;
    let mut boundaries = 0;
    let result = render_incremental(
        &mut engine,
        "One.\nTwo.\nThree.\nFour.\nFive.\nSix.\nSeven.\nEight.\nNine.\nTen.",
        &ggtts_qwen3_tts::PROFILE,
        &seeds,
        &mut DurationJudge,
        &opts,
        &mut obs,
        &mut |_| PlanningChoice {
            ceiling: 8,
            opening_ceiling: None,
        },
        &mut |event| {
            match event {
                BoundaryStreamEvent::Pcm { samples, .. }
                    if !samples.is_empty() && samples.iter().all(|x| *x == 0.0) =>
                {
                    saw_gap = true;
                    signal.cancel();
                }
                BoundaryStreamEvent::ChunkComplete {
                    paragraph_end: true, ..
                } => boundaries += 1,
                _ => {}
            }
            Ok(())
        },
    );
    assert!(saw_gap, "the test must cancel in the inserted paragraph gap");
    assert!(matches!(result, Err(RenderError::Stopped)));
    assert_eq!(boundaries, 8);
}

#[test]
fn incremental_batch_crosses_paragraphs_with_ordered_gaps_and_flags() {
    use ggtts_core::incremental::render_incremental;
    use ggtts_core::pipeline::BoundaryStreamEvent;
    use ggtts_core::planning::PlanningChoice;
    use ggtts_core::trace::NullEvents;
    let run = |scheduler: &str| {
        let mut engine = SplitFake::new(0);
        engine.gen.rows = 3;
        let mut opts = RenderOptions::for_profile(engine.profile());
        opts.scheduler = scheduler.into();
        opts.redraw = 0;
        let seeds = StorySeeds {
            story_id: "cross-para",
            salt: &opts.seed_salt,
        };
        let mut hooks = Hooks::new();
        let mut events = NullEvents;
        let mut obs = Observers::new(&mut events, &mut hooks);
        let mut samples = Vec::new();
        let mut flags = Vec::new();
        render_incremental(
            &mut engine,
            "One.\nTwo.\nThree.\nFour.\nFive.\nSix.",
            &ggtts_qwen3_tts::PROFILE,
            &seeds,
            &mut DurationJudge,
            &opts,
            &mut obs,
            &mut |_| PlanningChoice {
                ceiling: 45,
                opening_ceiling: None,
            },
            &mut |event| {
                match event {
                    BoundaryStreamEvent::Pcm {
                        start, samples: piece, ..
                    } => {
                        assert_eq!(start, samples.len());
                        samples.extend_from_slice(piece);
                    }
                    BoundaryStreamEvent::ChunkComplete {
                        chunk,
                        end,
                        sentence_end,
                        paragraph_end,
                        end_of_input,
                        ..
                    } => {
                        assert_eq!(end, samples.len());
                        flags.push((chunk, sentence_end, paragraph_end, end_of_input));
                    }
                }
                Ok(())
            },
        )
        .unwrap();
        let lines = engine.lines();
        (samples.iter().map(|x| x.to_bits()).collect::<Vec<_>>(), flags, lines)
    };
    let (expected, expected_flags, _) = run("sequential");
    let (actual, flags, lines) = run("batched");
    assert!(
        lines.iter().any(|line| line.starts_with("batch 1/0 2/0 3/0")),
        "batch must cross paragraphs: {lines:?}"
    );
    assert!(
        lines.iter().any(|line| line.starts_with("batch 4/0 5/0")),
        "later windows must use global engine IDs: {lines:?}"
    );
    assert_eq!(actual, expected);
    assert_eq!(flags, expected_flags);
    assert!(flags.iter().all(|(_, _, paragraph, _)| *paragraph));
}

#[test]
fn incremental_batch_limits_completed_chunks_per_window() {
    use ggtts_core::incremental::render_incremental;
    use ggtts_core::pipeline::BoundaryStreamEvent;
    use ggtts_core::planning::PlanningChoice;
    use ggtts_core::trace::NullEvents;
    use std::cell::{Cell, RefCell};
    let mut engine = SplitFake::new(0);
    engine.gen.rows = 3;
    let mut opts = RenderOptions::for_profile(engine.profile());
    opts.scheduler = "batched".into();
    opts.redraw = 0;
    let seeds = StorySeeds {
        story_id: "window-bound",
        salt: &opts.seed_salt,
    };
    let mut hooks = Hooks::new();
    let mut events = NullEvents;
    let current = Cell::new(0usize);
    let counts = RefCell::new(Vec::<usize>::new());
    let mut on_start = |_| {
        let mut c = counts.borrow_mut();
        c.push(0);
        current.set(c.len() - 1);
    };
    let mut obs = Observers::new(&mut events, &mut hooks).with_on_start(&mut on_start);
    let mut actual = 0;
    let report = render_incremental(
        &mut engine,
        "One, two, three, four, five, six, seven, eight, nine, ten.",
        &ggtts_qwen3_tts::PROFILE,
        &seeds,
        &mut DurationJudge,
        &opts,
        &mut obs,
        &mut |_| PlanningChoice {
            ceiling: 2,
            opening_ceiling: None,
        },
        &mut |event| {
            if matches!(event, BoundaryStreamEvent::ChunkComplete { .. }) {
                counts.borrow_mut()[current.get()] += 1;
                actual += 1;
            }
            Ok(())
        },
    )
    .unwrap();
    let counts = counts.into_inner();
    assert!(counts.len() > 1, "the test must exercise multiple windows");
    assert!(counts.iter().all(|n| *n > 0 && *n <= 9), "{counts:?}");
    assert_eq!(actual, report.chunks);
}

#[test]
fn rolling_batch_uses_global_ids_for_later_solo_and_redraw_requests() {
    use ggtts_core::incremental::render_incremental;
    use ggtts_core::planning::PlanningChoice;
    use ggtts_core::trace::NullEvents;
    let run = |text: &str, redraw: u32| {
        let mut engine = SplitFake::new(0);
        engine.gen.rows = 3;
        let mut opts = RenderOptions::for_profile(engine.profile());
        opts.scheduler = "batched".into();
        opts.redraw = redraw;
        let seeds = |_: usize, _: &str, draw: u32| draw;
        let mut hooks = Hooks::new();
        let mut events = NullEvents;
        let mut obs = Observers::new(&mut events, &mut hooks);
        render_incremental(
            &mut engine,
            text,
            &ggtts_qwen3_tts::PROFILE,
            &seeds,
            &mut DurationJudge,
            &opts,
            &mut obs,
            &mut |_| PlanningChoice {
                ceiling: 45,
                opening_ceiling: None,
            },
            &mut |_| Ok(()),
        )
        .unwrap();
        engine.lines()
    };
    let solo = run("One.\nTwo.\nThree.\nFour.\nFive.\nSix.\nSeven.\nEight.\nNine.\nTen.", 0);
    assert!(
        solo.iter().any(|line| line == "gen 9 0"),
        "later solo request must use global ID: {solo:?}"
    );
    let redraw = run(
        "One.\nTwo.\nThree.\nFour.\nFive.\nSix.\nSeven.\nEight.\nNine.\nTen.\nEleven.",
        1,
    );
    assert!(
        redraw.iter().any(|line| line == "gen 9 1"),
        "later redraw request must use global ID: {redraw:?}"
    );
}

#[test]
fn rolling_batch_replans_unadmitted_work_after_feedback_changes() {
    use ggtts_core::incremental::render_incremental;
    use ggtts_core::pipeline::BoundaryStreamEvent;
    use ggtts_core::planning::PlanningChoice;
    use ggtts_core::trace::NullEvents;
    use std::cell::Cell;
    let mut engine = SplitFake::new(0);
    engine.gen.rows = 3;
    let mut opts = RenderOptions::for_profile(engine.profile());
    opts.scheduler = "batched".into();
    opts.redraw = 0;
    let seeds = StorySeeds {
        story_id: "adaptive",
        salt: &opts.seed_salt,
    };
    let mut hooks = Hooks::new();
    let mut events = NullEvents;
    let mut obs = Observers::new(&mut events, &mut hooks);
    let played = Cell::new(false);
    let mut texts = Vec::new();
    render_incremental(
        &mut engine,
        "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ",
        &ggtts_qwen3_tts::PROFILE,
        &seeds,
        &mut DurationJudge,
        &opts,
        &mut obs,
        &mut |_| PlanningChoice {
            ceiling: if played.get() { 3 } else { 8 },
            opening_ceiling: None,
        },
        &mut |event| {
            if let BoundaryStreamEvent::ChunkComplete { text, .. } = event {
                texts.push(text.to_string());
                played.set(true);
            }
            Ok(())
        },
    )
    .unwrap();
    assert_eq!(texts.concat(), "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ");
    assert_eq!(
        texts.iter().take(9).map(|t| t.chars().count()).collect::<Vec<_>>(),
        [8; 9]
    );
    assert!(texts.iter().skip(9).all(|t| t.chars().count() <= 3));
}

#[test]
fn adaptive_auto_batches_only_when_the_engine_can_and_asks() {
    use ggtts_core::incremental::render_incremental;
    use ggtts_core::planning::PlanningChoice;
    use ggtts_core::trace::NullEvents;
    let run = |asks: bool, sendable: bool, rows: usize| {
        let mut engine = SplitFake::new(0);
        engine.gen.rows = rows;
        engine.gen.auto_batches = asks;
        engine.dec.sendable = sendable;
        let mut opts = RenderOptions::for_profile(engine.profile());
        opts.scheduler = "auto".into();
        opts.redraw = 0;
        let seeds = StorySeeds {
            story_id: "adaptive-auto",
            salt: &opts.seed_salt,
        };
        let mut hooks = Hooks::new();
        let mut events = NullEvents;
        let mut obs = Observers::new(&mut events, &mut hooks);
        render_incremental(
            &mut engine,
            "One.\nTwo.\nThree.\nFour.",
            &ggtts_qwen3_tts::PROFILE,
            &seeds,
            &mut DurationJudge,
            &opts,
            &mut obs,
            &mut |_| PlanningChoice {
                ceiling: 45,
                opening_ceiling: None,
            },
            &mut |_| Ok(()),
        )
        .unwrap();
        engine.lines().iter().any(|line| line.starts_with("batch "))
    };
    assert!(run(true, true, 3));
    assert!(!run(false, true, 3));
    assert!(!run(true, false, 3));
    assert!(!run(true, true, 1));
}

/// #977: `render.batch_decode` `carried` decodes each batched draw block by block as its frames are generated, on a
/// decoder that has carried-state blocks, and keeps what the whole decode keeps; `whole` never asks for a block, and
/// `auto` takes blocks where the decoder has them. `carried` on a decoder without them is refused before anything is
/// drawn.
#[test]
fn a_carried_batch_decode_runs_beside_generation_and_keeps_the_same_read() {
    let three = &stories()[1];
    let run_with = |mode: &str, carried: Option<usize>| {
        let mut e = batching(4);
        e.gen.reverse_ends = true;
        e.gen.await_block = mode != "whole" && carried.is_some();
        e.dec.carried = carried;
        let mut opts = opts_for("batched", 0);
        opts.batch_decode = mode.into();
        let r = run_untraced(&mut e, three, &opts);
        let lines = e.dec.log.lock().unwrap().lines.clone();
        (r, lines)
    };
    let (whole, whole_log) = run_with("whole", Some(1));
    let whole = whole.read.unwrap();
    assert!(
        !whole_log.iter().any(|l| l.starts_with("carried block")),
        "whole asks for no block"
    );
    assert_eq!(whole.batch_decode, Some("whole"), "the read names the decode that ran");
    for mode in ["carried", "auto"] {
        let (r, log) = run_with(mode, Some(1));
        let read = r.read.unwrap();
        assert_eq!(bits(&read.samples), bits(&whole.samples), "{mode}: the same read");
        assert_eq!(
            read.batch_decode,
            Some("carried"),
            "{mode}: the read names the decode that ran"
        );
        // A draw that sent no blocks (here the opener, drawn alone) is decoded whole, as before.
        let lone = read.chunks.len() - read.batches.iter().map(Vec::len).sum::<usize>();
        assert!(lone > 0, "{mode}: the story has a chunk drawn alone");
        let count = |prefix: &str| log.iter().filter(|l| l.starts_with(prefix)).count();
        assert_eq!(
            count("decode start") - count("carried decode"),
            lone,
            "{mode}: only the lone draws decode whole: {log:?}"
        );
        assert_eq!(
            count("carried decode"),
            read.batches.iter().map(Vec::len).sum::<usize>(),
            "{mode}: every batched draw decodes in blocks: {log:?}"
        );
        // No row ends at the first step (`reverse_ends`), so a block decoded then came from generation, not a
        // row's end; the generator waited for it.
        assert!(
            !log.iter().any(|l| l.starts_with("timeout")),
            "{mode}: no block during generation: {log:?}"
        );
        let first_end = log.iter().position(|l| l.starts_with("row end")).expect("rows end");
        assert!(
            log[..first_end].iter().any(|l| l.starts_with("carried block")),
            "{mode}: a block decoded before any row ended: {log:?}"
        );
    }
    let (r, log) = run_with("auto", None);
    let read = r.read.unwrap();
    assert_eq!(
        bits(&read.samples),
        bits(&whole.samples),
        "auto without blocks decodes whole"
    );
    assert_eq!(
        read.batch_decode,
        Some("whole"),
        "auto without blocks is recorded as whole"
    );
    assert!(!log.iter().any(|l| l.starts_with("carried block")));
    let (r, _) = run_with("carried", None);
    match r.read {
        Err(ggtts_core::pipeline::RenderError::Refused(refusal)) => assert_eq!(refusal.key, "render.batch_decode"),
        other => panic!("carried without blocks must refuse, got {other:?}"),
    }
}
