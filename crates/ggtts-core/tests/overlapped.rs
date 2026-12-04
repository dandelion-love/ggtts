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
}

struct Dec {
    log: Shared,
    delay: Duration,
    sendable: bool,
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
            },
            dec: Dec {
                log,
                delay,
                sendable: true,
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
        std::thread::sleep(self.delay);
        let chars = req.text.chars().count() as u64;
        // A third of the seeds run away (2 s a character); the rest speak at 0.15 s a character.
        let ms = if req.seed % 3 == 0 { chars * 2000 } else { chars * 150 };
        let amp = 200 + (req.seed % 500) as u16;
        Ok(Generated {
            codes: Codes {
                codebooks: 3,
                frames: vec![(ms >> 16) as u16, ms as u16, amp],
            },
            stop: Stop::Eos,
        })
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
}

impl ChunkDecoder for Dec {
    fn decode(&mut self, codes: &Codes) -> Result<Pcm, EngineError> {
        let f = &codes.frames;
        let ms = (u64::from(f[0]) << 16) | u64::from(f[1]);
        {
            let mut log = self.log.lock().unwrap();
            log.lines.push(format!("decode start {ms}"));
            log.decode_threads.push(std::thread::current().id());
        }
        std::thread::sleep(self.delay);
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
    fn decode(&mut self, codes: &Codes) -> Result<Pcm, EngineError> {
        self.dec.decode(codes)
    }
    fn split(&mut self) -> Option<Split<'_>> {
        self.split.then(|| Split {
            generator: &mut self.gen,
            decoder: &mut self.dec,
        })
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
    let mut trace = Recorder::new(if cancel.is_some() { 0 } else { 1 });
    let mut hooks = Hooks::new();
    let mut pieces = Vec::new();
    let read = {
        let mut obs = Observers::new(&mut trace, &mut hooks).with_codes(&mut keep);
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
    // Between chunk 0's decode starting and ending, chunk 1's first draw was generated.
    let lines = &log.lines;
    let start = lines.iter().position(|l| l.starts_with("decode start")).unwrap();
    let end = lines.iter().position(|l| l.starts_with("decode end")).unwrap();
    let gen1 = lines.iter().position(|l| l == "gen 1 0").unwrap();
    assert!(
        start < gen1 && gen1 < end,
        "chunk 1 did not generate during chunk 0's decode: {lines:?}"
    );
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
    let mut e = SplitFake::new(0);
    let opts = opts_for("overlapped", 0);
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
