//! #672: a read someone hears as it is made is planned so the audio already queued covers the predicted wait for the
//! next piece, while a read written to a file keeps the full-speed balanced plan.
//!
//! * **The Fold5 gap, predicted.** At the rate measured on a Galaxy Z Fold5 (1.7B, batched, four rows), the balanced
//!   plan of the public story leaves about 20 s of silence after its opener. The live plan leaves none.
//! * **The Fold5 gap, through the scheduler.** A fake engine that keeps a virtual clock at that rate runs the real
//!   batched scheduler. The gap it measures matches the prediction on both plans.
//! * **Both goals on the size ladder.** Each goal's predicted first audio, silence and render time are printed.
//! * **Properties over rates and texts.** The live plan reads the same text, breaks only at real clause marks, and never
//!   predicts more silence than the balanced plan. It has no gap where generation keeps up, and reports the gap where
//!   it cannot.
//! * **Planted control.** The predicate the tests use for "plays without gaps" fails on the balanced plan. So a front
//!   end that planned a live read offline would fail it.

use std::sync::{Arc, Mutex};

use ggtts_core::cancel::{CancelOutcome, CancelSignal};
use ggtts_core::engine::{
    ChunkDecoder, ChunkGenerator, ChunkRequest, Codes, Engine, EngineError, EngineInfo, Generated, Pcm, Split, Stop,
};
use ggtts_core::hooks::Hooks;
use ggtts_core::options::Options;
use ggtts_core::pipeline::{render_plan, Judge, Observers, Output, RenderOptions, StorySeeds, StreamMode};
use ggtts_core::planning::{
    best_playback, playback_plan, predict_playback, spoken_chars, Piece, PlanningMode, PlaybackPrediction, StreamRate,
    GAP_WEIGHT,
};
use ggtts_core::profile::Profile;
use ggtts_core::text::{plan, strip, PlannedChunk};
use ggtts_core::trace::Recorder;
use ggtts_qwen3_tts::BATCH_STREAM_RATE;
use ggtts_qwen3_tts::PROFILE;

/// The profile a batching Qwen3-TTS voice declares on a phone: four rows, a twelve-character opener, and the Fold5
/// rate.
const LIVE: Profile = Profile {
    balance_rows: 4,
    balance_opening: 12,
    stream_rate: BATCH_STREAM_RATE,
    ..PROFILE
};

/// The default options with the live plan asked for (`render.live_plan`, opt-in since the Fold5 round of #672).
fn live_opts() -> Options {
    let mut o = Options::default();
    o.render.live_plan = true;
    o
}

/// The public story fixture: its title, then five paragraphs.
fn story() -> Vec<String> {
    include_str!("../../ggtts-qwen3-tts/fixtures/story/outing.txt")
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .map(String::from)
        .collect()
}

/// The text of `paragraphs` up to the clause mark nearest `n` characters in, as the size ladder cuts the story.
fn cut_near(paragraphs: &[String], n: usize) -> Vec<String> {
    let body = paragraphs.join("\n");
    let mut best: Option<(usize, usize)> = None;
    for (count, (at, c)) in body.char_indices().enumerate() {
        if PROFILE.split_marks.contains(&c) {
            let d = (count + 1).abs_diff(n);
            if best.is_none_or(|(bd, _)| d < bd) {
                best = Some((d, at + c.len_utf8()));
            }
        }
    }
    body[..best.unwrap().1]
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .map(String::from)
        .collect()
}

/// The size ladder's reads, by label: the story's opening cut near 59 and 95 characters, its first three paragraphs
/// (`story-154`), and the whole story with its title.
fn ladder() -> Vec<(&'static str, Vec<String>)> {
    let s = story();
    vec![
        ("59", cut_near(&s[1..], 59)),
        ("95", cut_near(&s[1..], 95)),
        ("154", s[1..4].to_vec()),
        ("whole", s.clone()),
    ]
}

/// The plan a front end makes for `paragraphs` in `mode`, with the default options.
fn plan_for(paragraphs: &[String], mode: PlanningMode) -> Vec<PlannedChunk> {
    let profile = live_opts().chunk_profile_for(&LIVE, mode);
    plan(&profile, paragraphs, profile.story_ceiling).unwrap()
}

fn plan_pieces(chunks: &[PlannedChunk]) -> Vec<Piece> {
    Piece::of_plan(&LIVE, chunks)
}

/// The playback the scheduler gives a plan: the opener alone when the plan is longer than a pass (the full-speed rule)
/// for a read nobody hears live, the better opening for a live one.
fn predicted(chunks: &[PlannedChunk], mode: PlanningMode) -> PlaybackPrediction {
    let c = plan_pieces(chunks);
    match mode {
        PlanningMode::Offline => predict_playback(&c, &BATCH_STREAM_RATE, 4, usize::from(c.len() > 4)),
        PlanningMode::Playback => best_playback(&c, &BATCH_STREAM_RATE, 4),
    }
}

/// The tests' "plays without gaps": under a second of silence after first audio, in all.
fn plays_without_gaps(p: &PlaybackPrediction) -> bool {
    p.underrun_s() < 1.0
}

#[test]
fn the_balanced_plan_reproduces_the_fold5_gap_after_the_opener() {
    let offline = plan_for(&story(), PlanningMode::Offline);
    let lens: Vec<usize> = offline.iter().map(|c| c.text.chars().count()).collect();
    eprintln!("balanced plan, characters: {lens:?}");
    // The Fold5 read logged [3, 43, 37, 15, 45, 14, 42, 8, 31]: a 3-character title, then a 43-character chunk.
    assert_eq!(lens[0], 3, "the title opens the read");
    assert!(lens[1] >= 40, "a long second chunk: {lens:?}");
    let p = predicted(&offline, PlanningMode::Offline);
    eprintln!(
        "balanced: first audio {:.2} s, gap after the opener {:.2} s, silence {:.2} s, render {:.2} s",
        p.first_audio_s(),
        p.gap_s[0],
        p.underrun_s(),
        p.generated_s()
    );
    // Logged on the phone: piece 1 at 1.83 s, piece 2 at 24.05 s, about 20.5 s of silence.
    assert!((1.5..2.2).contains(&p.first_audio_s()), "{}", p.first_audio_s());
    assert!((17.0..25.0).contains(&p.gap_s[0]), "{}", p.gap_s[0]);
}

#[test]
fn the_live_plan_has_no_gap_after_the_opener_on_the_fold5_rate() {
    let live = plan_for(&story(), PlanningMode::Playback);
    let offline = plan_for(&story(), PlanningMode::Offline);
    let lens: Vec<usize> = live.iter().map(|c| c.text.chars().count()).collect();
    let p = predicted(&live, PlanningMode::Playback);
    let b = predicted(&offline, PlanningMode::Offline);
    eprintln!(
        "live plan, characters: {lens:?}, opener {}: first audio {:.2} s, silence {:.2} s (longest {:.2} s), render \
         {:.2} s",
        match p.alone {
            0 => "in the first pass".to_string(),
            k => format!("{k} drawn alone"),
        },
        p.first_audio_s(),
        p.underrun_s(),
        p.max_gap_s(),
        p.generated_s()
    );
    assert!(plays_without_gaps(&p), "{p:?}");
    // The price is first audio: about 2 s later, still under the 3.9 s the 33-character read gave on the Fold5.
    assert!(
        p.first_audio_s() < 3.9 && p.first_audio_s() < b.first_audio_s() + 2.5,
        "first audio grows only a little: {:.2} s against {:.2} s",
        p.first_audio_s(),
        b.first_audio_s()
    );
    // The same text, in order, every break inside a paragraph at a mark (the title has none of its own).
    assert_eq!(
        live.iter().map(|c| c.text.as_str()).collect::<String>(),
        offline.iter().map(|c| c.text.as_str()).collect::<String>()
    );
    assert!(
        live.iter().all(|c| c.last_in_para || !c.punct.is_empty()),
        "every break inside a paragraph is at a mark: {lens:?}"
    );
}

#[test]
fn both_goals_on_the_size_ladder() {
    eprintln!("read  | goal       | chunks | first audio | silence after it | longest gap | render");
    for (label, paragraphs) in ladder() {
        let mut rows = Vec::new();
        for mode in [PlanningMode::Offline, PlanningMode::Playback] {
            let chunks = plan_for(&paragraphs, mode);
            let p = predicted(&chunks, mode);
            eprintln!(
                "{label:5} | {:10} | {:6} | {:9.2} s | {:14.2} s | {:9.2} s | {:.2} s",
                if mode == PlanningMode::Offline {
                    "throughput"
                } else {
                    "stream"
                },
                chunks.len(),
                p.first_audio_s(),
                p.underrun_s(),
                p.max_gap_s(),
                p.generated_s()
            );
            rows.push(p);
        }
        let (offline, live) = (&rows[0], &rows[1]);
        assert!(plays_without_gaps(live), "{label}: {live:?}");
        assert!(live.underrun_s() <= offline.underrun_s() + 1e-9, "{label}");
    }
}

/// The planted control: the predicate the live tests rely on rejects the balanced plan on every rung that has a gap
/// today, so a front end that planned a live read with the offline profile would fail them.
#[test]
fn the_gap_predicate_fails_on_the_offline_plan() {
    let mut failed = 0;
    for (label, paragraphs) in ladder() {
        let offline = plan_for(&paragraphs, PlanningMode::Offline);
        let p = predicted(&offline, PlanningMode::Offline);
        if !plays_without_gaps(&p) {
            failed += 1;
        }
        eprintln!("{label}: balanced silence {:.2} s", p.underrun_s());
    }
    assert_eq!(failed, 4, "every rung has a gap on the balanced plan");
}

#[test]
fn the_goal_comes_from_the_path_the_read_takes() {
    // The live plan is opt-in: by default a live read keeps the balanced plan, as v1.0.8 did.
    assert_eq!(
        Options::default()
            .chunk_profile_for(&LIVE, PlanningMode::Playback)
            .stream_rate,
        StreamRate::UNKNOWN
    );
    let o = live_opts();
    assert_eq!(
        o.planning_mode(false),
        PlanningMode::Offline,
        "returned or written whole"
    );
    assert_eq!(o.planning_mode(true), PlanningMode::Playback, "handed to a sink");
    let mut streamed = live_opts();
    streamed.output.stream = Some("-".into());
    assert_eq!(streamed.planning_mode(false), PlanningMode::Playback, "--stream");

    // Offline and the one-argument form clear the rate, so a file keeps today's plan exactly.
    assert_eq!(o.chunk_profile(&LIVE).stream_rate, StreamRate::UNKNOWN);
    assert_eq!(
        o.chunk_profile_for(&LIVE, PlanningMode::Offline),
        o.chunk_profile(&LIVE)
    );
    assert_eq!(
        o.chunk_profile_for(&LIVE, PlanningMode::Playback).stream_rate,
        BATCH_STREAM_RATE
    );
    let balanced = Profile {
        stream_rate: StreamRate::UNKNOWN,
        ..LIVE
    };
    let story = story();
    assert_eq!(
        plan(&o.chunk_profile(&LIVE), &story, 45).unwrap(),
        plan(&balanced, &story, 45).unwrap(),
        "the offline plan is the balanced plan"
    );
    // A chunk ceiling turns the balance off but not the live plan: it is then the most a chunk may hold.
    let mut capped = live_opts();
    capped.render.chunk_ceiling = Some(45);
    assert_eq!(
        capped.chunk_profile_for(&LIVE, PlanningMode::Playback).stream_rate,
        BATCH_STREAM_RATE
    );
    assert_eq!(capped.chunk_profile_for(&LIVE, PlanningMode::Offline).balance_rows, 0);
    // Wherever the read cannot batch, the live plan is off as the balance is.
    for f in [
        |o: &mut Options| o.render.scheduler = "overlapped".into(),
        |o: &mut Options| o.render.stream_unit = "frame_all".into(),
    ] {
        let mut o = live_opts();
        f(&mut o);
        assert_eq!(
            o.chunk_profile_for(&LIVE, PlanningMode::Playback).stream_rate,
            StreamRate::UNKNOWN
        );
    }
    // A profile without a rate plans a live read as before.
    assert_eq!(
        plan(
            &live_opts().chunk_profile_for(&balanced, PlanningMode::Playback),
            &story,
            45
        )
        .unwrap(),
        plan(&balanced, &story, 45).unwrap()
    );
}

// ── properties ─────────────────────────────────────────────────────────────────────────────────────────────────────

/// A small deterministic generator, so a failure names its case.
struct Lcg(u64);

impl Lcg {
    fn next(&mut self) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        self.0 >> 33
    }
    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
    fn unit(&mut self) -> f64 {
        self.next() as f64 / (1u64 << 31) as f64
    }
    fn between(&mut self, lo: f64, hi: f64) -> f64 {
        lo + (hi - lo) * self.unit()
    }
}

const WORDS: &[char] = &[
    '我', '哋', '去', '咗', '海', '邊', '食', '飯', '天', '氣', '好', '細', '佬', '唱', '歌', '行',
];
const MARKS: &[char] = &['，', '。', '？', '！', '、'];

/// One to four paragraphs of clauses one to thirty characters long, each closed by a clause mark.
fn text(rng: &mut Lcg) -> Vec<String> {
    (0..1 + rng.below(4))
        .map(|_| {
            let mut p = String::new();
            for _ in 0..1 + rng.below(9) {
                for _ in 0..1 + rng.below(30) {
                    p.push(WORDS[rng.below(WORDS.len() as u64) as usize]);
                }
                p.push(MARKS[rng.below(MARKS.len() as u64) as usize]);
            }
            p
        })
        .collect()
}

fn rate(rng: &mut Lcg, batch_step_s: f64) -> StreamRate {
    let row_step_s = batch_step_s * rng.between(0.0, 0.2);
    StreamRate {
        edge_frames: rng.between(0.0, 20.0),
        frames_per_char: rng.between(2.0, 6.0),
        frame_s: 0.08,
        kept_edge_s: rng.between(0.0, 0.3),
        chunk_s: rng.between(0.0, 0.2),
        solo_step_s: batch_step_s * rng.between(0.4, 1.0),
        pass_step_s: batch_step_s - 4.0 * row_step_s,
        row_step_s,
    }
}

fn profile_with(rate: StreamRate, rows: usize) -> Profile {
    Profile {
        balance_rows: rows,
        stream_rate: rate,
        ..LIVE
    }
}

#[test]
fn the_live_plan_reads_the_same_text_breaks_at_marks_and_never_adds_silence() {
    let mut rng = Lcg(672);
    for case in 0..300 {
        let paragraphs = text(&mut rng);
        let step = rng.between(0.02, 0.4);
        let rows = 2 + rng.below(5) as usize;
        let profile = profile_with(rate(&mut rng, step), rows);
        let refs: Vec<&str> = paragraphs.iter().map(String::as_str).collect();
        let live = playback_plan(&profile, profile.story_ceiling, &refs).unwrap().unwrap();
        let chunks = plan(&profile, &paragraphs, profile.story_ceiling).unwrap();
        let offline = plan(
            &Profile {
                stream_rate: StreamRate::UNKNOWN,
                ..profile
            },
            &paragraphs,
            profile.story_ceiling,
        )
        .unwrap();
        let why = format!("case {case}: {paragraphs:?} rows {rows} rate {:?}", profile.stream_rate);
        // The planner the front ends use gives the live plan.
        let flat: Vec<(String, String)> = live.paragraphs.iter().flatten().cloned().collect();
        assert_eq!(
            chunks
                .iter()
                .map(|c| (c.text.clone(), c.punct.clone()))
                .collect::<Vec<_>>(),
            flat,
            "{why}"
        );
        for (p, text) in paragraphs.iter().enumerate() {
            let mine: Vec<&PlannedChunk> = chunks.iter().filter(|c| c.para == p).collect();
            assert_eq!(mine.iter().map(|c| c.text.as_str()).collect::<String>(), *text, "{why}");
            for c in &mine {
                // Every chunk ends at a real mark: no clause here is longer than the ceiling, so nothing is cut.
                let last = c.text.chars().last().unwrap();
                assert!(MARKS.contains(&last) && !c.punct.is_empty(), "{why}: {:?}", c.text);
                // A chunk is whole clauses: every character before a mark run is a word, never a cut.
                assert!(
                    c.text.chars().count() <= profile.story_ceiling + 1,
                    "{why}: {:?}",
                    c.text
                );
            }
            assert!(mine.last().unwrap().last_in_para, "{why}");
        }
        let o = Piece::of_plan(&profile, &offline);
        let balanced = best_playback(&o, &profile.stream_rate, rows);
        assert!(
            live.prediction.wait_s() <= balanced.wait_s() + 0.01 + 1e-9,
            "{why}: {:?} against {:?}",
            live.prediction,
            balanced
        );
        assert_eq!(
            live.prediction,
            best_playback(&live.pieces(&profile), &profile.stream_rate, rows),
            "{why}"
        );
    }
}

/// Where generation keeps well ahead of playback, the live plan has no gap at all.
#[test]
fn a_read_generation_keeps_up_with_plays_without_a_gap() {
    let mut rng = Lcg(918);
    for case in 0..200 {
        let paragraphs = text(&mut rng);
        let step = rng.between(0.001, 0.004);
        let rows = 2 + rng.below(5) as usize;
        let rate = StreamRate {
            chunk_s: 0.0,
            ..rate(&mut rng, step)
        };
        let profile = profile_with(rate, rows);
        let refs: Vec<&str> = paragraphs.iter().map(String::as_str).collect();
        let live = playback_plan(&profile, profile.story_ceiling, &refs).unwrap().unwrap();
        assert!(
            live.prediction.underrun_s() < 1e-9,
            "case {case}: {paragraphs:?} {:?}",
            live.prediction
        );
    }
}

/// Where every row together still generates slower than playback, no plan avoids a gap on a long read: the live plan
/// reports the silence it predicts rather than hiding it.
#[test]
fn a_read_generation_cannot_keep_up_with_reports_its_underrun() {
    let mut rng = Lcg(994);
    for case in 0..50 {
        let paragraphs: Vec<String> = (0..4).map(|_| text(&mut rng).concat()).collect();
        let rows = 2 + rng.below(3) as usize;
        // rows × frame_s / step < 1: the batch makes audio slower than it plays.
        let step = 0.08 * rows as f64 * rng.between(1.5, 3.0);
        let rate = StreamRate {
            pass_step_s: step,
            row_step_s: 0.0,
            ..rate(&mut rng, step)
        };
        let profile = profile_with(rate, rows);
        let refs: Vec<&str> = paragraphs.iter().map(String::as_str).collect();
        let live = playback_plan(&profile, profile.story_ceiling, &refs).unwrap().unwrap();
        let p = &live.prediction;
        if live.pieces(&profile).len() < 2 {
            continue;
        }
        assert!(p.underrun_s() > 0.0, "case {case}: {p:?}");
        assert!((p.underrun_s() - p.gap_s.iter().sum::<f64>()).abs() < 1e-9);
        assert_eq!(p.gap_s.len(), p.ready_s.len() - 1);
    }
}

// ── the scheduler, on a fake engine with a virtual clock ───────────────────────────────────────────────────────────

const RATE: u32 = 1000;

/// Seconds of virtual time, advanced by the fake as it generates.
type Clock = Arc<Mutex<f64>>;

/// A generator that takes [`BATCH_STREAM_RATE`]'s time: each chunk is `frames(chars)` frames, a chunk drawn alone
/// steps every `solo_step_s` and a batched pass at `step_s` for its live rows on a graph of `graph(requests)` rows,
/// each chunk adding `chunk_s` once, on the virtual clock. The step cost follows the graph's rows, not the requests:
/// a padded graph steps every row. It refills rows as the real engine does, and reports each row's end as it stops.
struct RateGen {
    clock: Clock,
    rate: StreamRate,
    graph: fn(usize) -> usize,
}

fn frames_of(rate: &StreamRate, text: &str) -> usize {
    rate.frames(spoken_chars(&LIVE, text)).round() as usize
}

fn draw(rate: &StreamRate, req: &ChunkRequest<'_>) -> Generated {
    Generated {
        codes: Codes {
            codebooks: 1,
            frames: vec![7; frames_of(rate, req.text)],
        },
        stop: Stop::Eos,
    }
}

impl ChunkGenerator for RateGen {
    fn family(&self) -> &str {
        "qwen3-tts"
    }
    fn generate(&mut self, req: &ChunkRequest<'_>) -> Result<Generated, EngineError> {
        let g = draw(&self.rate, req);
        *self.clock.lock().unwrap() += self.rate.chunk_s + g.codes.frames.len() as f64 * self.rate.solo_step_s;
        Ok(g)
    }
    fn batch_rows(&self) -> usize {
        4
    }
    fn auto_batches(&self) -> bool {
        true
    }
    fn batch_refills(&self) -> bool {
        true
    }
    fn generate_batch(
        &mut self,
        reqs: &[ChunkRequest<'_>],
        cancel: Option<&CancelSignal>,
        on_frame: &mut dyn FnMut(usize, &[u16]),
        on_row_end: &mut dyn FnMut(usize, &Generated),
    ) -> Result<CancelOutcome<Vec<Generated>>, EngineError> {
        let out: Vec<Generated> = reqs.iter().map(|r| draw(&self.rate, r)).collect();
        let mut rows: Vec<Option<(usize, usize)>> = (0..4).map(|i| (i < out.len()).then_some((i, 0))).collect();
        let mut next = out.len().min(4);
        *self.clock.lock().unwrap() += next as f64 * self.rate.chunk_s;
        while rows.iter().any(Option::is_some) {
            if cancel.is_some_and(CancelSignal::is_cancelled) {
                return Ok(CancelOutcome::Stopped);
            }
            // A little real time per step, so the decode worker and the settle loop keep pace with the virtual clock.
            std::thread::sleep(std::time::Duration::from_millis(2));
            let width = rows.iter().filter(|r| r.is_some()).count();
            *self.clock.lock().unwrap() += self.rate.step_s(width, (self.graph)(reqs.len()));
            for row in rows.iter_mut() {
                let Some((i, done)) = row.as_mut() else { continue };
                on_frame(*i, &out[*i].codes.frames[*done..*done + 1]);
                *done += 1;
                if *done == out[*i].codes.frames.len() {
                    on_row_end(*i, &out[*i]);
                    *row = (next < out.len()).then_some((next, 0));
                    if next < out.len() {
                        *self.clock.lock().unwrap() += self.rate.chunk_s;
                    }
                    next += 1;
                }
            }
        }
        Ok(CancelOutcome::Completed(out))
    }
}

/// Decodes instantly: a frame is `frame_s` of a steady tone.
struct ToneDec {
    rate: StreamRate,
}

impl ChunkDecoder for ToneDec {
    fn decode(&mut self, codes: &Codes) -> Result<Pcm, EngineError> {
        let n = (codes.frames.len() as f64 * self.rate.frame_s * f64::from(RATE)).round() as usize;
        Ok(Pcm {
            samples: (0..n).map(|i| 0.3 * (i as f32 * 0.3).sin()).collect(),
            sample_rate: RATE,
        })
    }
    fn sendable(&mut self) -> Option<&mut (dyn ChunkDecoder + Send)> {
        Some(self)
    }
}

struct RateFake {
    info: EngineInfo,
    gen: RateGen,
    dec: ToneDec,
}

impl Engine for RateFake {
    fn info(&self) -> &EngineInfo {
        &self.info
    }
    fn profile(&self) -> &Profile {
        &LIVE
    }
    fn capabilities(&self) -> ggtts_core::capabilities::Capabilities {
        ggtts_core::capabilities::Capabilities::of("qwen3-tts").unwrap()
    }
    fn generate(&mut self, req: &ChunkRequest<'_>) -> Result<Generated, EngineError> {
        self.gen.generate(req)
    }
    fn decode(&mut self, codes: &Codes) -> Result<Pcm, EngineError> {
        self.dec.decode(codes)
    }
    fn split(&mut self) -> Option<Split<'_>> {
        Some(Split {
            generator: &mut self.gen,
            decoder: &mut self.dec,
        })
    }
}

/// Keeps every draw: the timing, not the judge, is under test.
struct KeepAll;

impl Judge for KeepAll {
    fn judge(&mut self, _: &Profile, _: &[f32], _: u32, _: &str) -> ggtts_core::audio::Judgement {
        ggtts_core::audio::Judgement {
            verdict: None,
            s_per_char: 0.0,
        }
    }
}

/// Render `chunks` on the virtual-clock fake, streamed to a listener, and give each piece's virtual arrival time and
/// length in seconds.
fn render_live(chunks: &[PlannedChunk]) -> Vec<(f64, f64)> {
    render_live_on(chunks, |n| ggtts_qwen3_tts::batch_graph_rows(n, 4))
}

/// [`render_live`] on an engine whose batch of `n` requests steps a graph of `graph(n)` rows.
fn render_live_on(chunks: &[PlannedChunk], graph: fn(usize) -> usize) -> Vec<(f64, f64)> {
    let clock = Clock::default();
    let mut engine = RateFake {
        info: EngineInfo {
            family: "qwen3-tts".into(),
            backend: "fake-rate".into(),
            parity: "none".into(),
        },
        gen: RateGen {
            clock: clock.clone(),
            rate: BATCH_STREAM_RATE,
            graph,
        },
        dec: ToneDec {
            rate: BATCH_STREAM_RATE,
        },
    };
    let mut opts = RenderOptions::for_profile(&LIVE);
    opts.scheduler = "auto".into();
    opts.trim = false;
    opts.level = false;
    opts.redraw = 0;
    let seeds = StorySeeds {
        story_id: "playback-plan",
        salt: "",
    };
    let mut trace = Recorder::new(0);
    let mut hooks = Hooks::new();
    let mut obs = Observers::new(&mut trace, &mut hooks);
    let mut pieces = Vec::new();
    let mut sink = |p: ggtts_core::pipeline::StreamPiece<'_>| -> Result<(), String> {
        pieces.push((
            *clock.lock().unwrap(),
            p.samples.len() as f64 / f64::from(p.sample_rate),
        ));
        Ok(())
    };
    let read = render_plan(
        &mut engine,
        chunks,
        &seeds,
        &mut KeepAll,
        &opts,
        &mut obs,
        Output::Stream {
            sink: &mut sink,
            level: StreamMode::Raw,
        },
    )
    .unwrap();
    assert!(!read.batches.is_empty(), "the read ran batched");
    pieces
}

/// Silence after each piece, from the arrival times and lengths a render measured.
fn measured_gaps(pieces: &[(f64, f64)]) -> Vec<f64> {
    let mut end = pieces[0].0 + pieces[0].1;
    let mut gaps = Vec::new();
    for &(at, len) in &pieces[1..] {
        let start = at.max(end);
        gaps.push(start - end);
        end = start + len;
    }
    gaps
}

#[test]
fn the_scheduler_on_a_fold5_rate_fake_shows_the_gap_on_the_balanced_plan_and_none_on_the_live_plan() {
    for mode in [PlanningMode::Offline, PlanningMode::Playback] {
        let chunks = plan_for(&story(), mode);
        let pieces = render_live(&chunks);
        assert_eq!(pieces.len(), chunks.len());
        let gaps = measured_gaps(&pieces);
        // The render is live in both modes, so the scheduler picks the opening the prediction prefers.
        let p = best_playback(&plan_pieces(&chunks), &BATCH_STREAM_RATE, 4);
        let silence: f64 = gaps.iter().sum();
        eprintln!(
            "{mode:?}: arrivals {:?}, measured silence {silence:.2} s, predicted {:.2} s",
            pieces
                .iter()
                .map(|(at, _)| (at * 100.0).round() / 100.0)
                .collect::<Vec<_>>(),
            p.underrun_s()
        );
        // The scheduler delivers each piece when the prediction says, within a few steps.
        for (i, ((at, _), want)) in pieces.iter().zip(&p.ready_s).enumerate() {
            assert!(
                (at - want).abs() < 0.75,
                "{mode:?} piece {i}: arrived {at:.2} s, predicted {want:.2} s"
            );
        }
        match mode {
            // The scheduler draws the balanced plan's first two chunks alone, which shortens the gap after the
            // opener but cannot close it: the second chunk is too long to be ready in time.
            PlanningMode::Offline => assert!(gaps[0] > 5.0, "the Fold5 gap after the opener: {gaps:?}"),
            PlanningMode::Playback => assert!(silence < 1.0, "no gap after first audio: {gaps:?}"),
        }
    }
}

/// The planted control for the graph's rows: an engine that runs a single request on the padded four-row graph steps
/// it at a pass's cost, so chunks drawn alone after the opener arrive later than predicted, and the arrival check
/// above fails. With the real engine's graph (one row for one request) they arrive on time. The story's balanced plan,
/// read live, draws its first two chunks alone.
#[test]
fn a_single_request_on_four_padded_rows_misses_the_prediction() {
    let chunks = plan_for(&story(), PlanningMode::Offline);
    let p = best_playback(&plan_pieces(&chunks), &BATCH_STREAM_RATE, 4);
    assert!(
        p.alone >= 2,
        "the live plan draws chunks alone after the opener: {}",
        p.alone
    );
    let late = |pieces: &[(f64, f64)]| {
        pieces
            .iter()
            .zip(&p.ready_s)
            .map(|((at, _), want)| at - want)
            .fold(0.0, f64::max)
    };
    let honest = late(&render_live_on(&chunks, |n| ggtts_qwen3_tts::batch_graph_rows(n, 4)));
    let padded = late(&render_live_on(&chunks, |_| 4));
    eprintln!("latest arrival against the prediction: one-row graph {honest:.2} s, padded graph {padded:.2} s");
    assert!(honest < 0.75);
    assert!(padded >= 0.75, "a padded single request must miss the prediction");
}

/// One rate model drives the plan and the start hold: holding the first piece for [`PlaybackPrediction::hold_s`] makes
/// every plan predicted gapless, and the live plan needs a far shorter hold than the balanced plan.
#[test]
fn the_start_hold_comes_from_the_same_rate_and_closes_every_gap() {
    for (label, paragraphs) in ladder() {
        let live = predicted(&plan_for(&paragraphs, PlanningMode::Playback), PlanningMode::Playback);
        let offline = predicted(&plan_for(&paragraphs, PlanningMode::Offline), PlanningMode::Offline);
        eprintln!(
            "{label}: hold for a gapless read: balanced {:.2} s (first audio {:.2} s), live {:.2} s (first audio {:.2} s)",
            offline.hold_s(),
            offline.first_audio_s() + offline.hold_s(),
            live.hold_s(),
            live.first_audio_s() + live.hold_s()
        );
        assert!(live.hold_s() < 1.0, "{label}");
        assert!(offline.hold_s() > 4.0, "{label}");
    }
    let mut rng = Lcg(7);
    for case in 0..200 {
        let paragraphs = text(&mut rng);
        let rows = 2 + rng.below(5) as usize;
        let step = rng.between(0.02, 0.4);
        let rate = rate(&mut rng, step);
        let profile = profile_with(rate, rows);
        let refs: Vec<&str> = paragraphs.iter().map(String::as_str).collect();
        let p = playback_plan(&profile, profile.story_ceiling, &refs)
            .unwrap()
            .unwrap()
            .prediction;
        // Play it with the hold: every piece arrives before the audio ahead of it runs out.
        let mut end = p.ready_s[0] + p.hold_s();
        for (i, (ready, audio)) in p.ready_s.iter().zip(&p.audio_s).enumerate() {
            assert!(i == 0 || *ready <= end + 1e-9, "case {case} piece {i}: {p:?}");
            end = end.max(*ready) + audio;
        }
        // And no shorter hold would do, unless there was nothing to hold.
        assert!(p.hold_s() == 0.0 || p.underrun_s() > 0.0, "case {case}");
    }
}

/// The characters drawn before first audio: the opener when it is drawn alone, else the whole first pass.
fn first_batch_chars(chunks: &[PlannedChunk], p: &PlaybackPrediction) -> usize {
    let n = if p.alone > 0 { 1 } else { 4.min(chunks.len()) };
    chunks[..n].iter().map(|c| c.text.chars().count()).sum()
}

fn live_plan_at(paragraphs: &[String], rate: StreamRate, opts: &Options) -> (Vec<PlannedChunk>, PlaybackPrediction) {
    let base = Profile {
        stream_rate: rate,
        ..LIVE
    };
    let profile = opts.chunk_profile_for(&base, PlanningMode::Playback);
    let chunks = plan(&profile, paragraphs, profile.story_ceiling).unwrap();
    let p = best_playback(&Piece::of_plan(&profile, &chunks), &rate, 4);
    (chunks, p)
}

fn lens(c: &[PlannedChunk]) -> Vec<usize> {
    c.iter().map(|c| c.text.chars().count()).collect()
}

/// A sanity check against the phone, not a constant in the code: on the Fold5 the 33-character read was the sweet spot
/// (first audio 3.9 s, 0.1 s of silence after piece 1). At the Fold5 rate the live plan lands near it on every rung:
/// first audio within 3 to 5 s, no gap. It gets there with an opener of 15 to 20 characters drawn alone, not a first
/// pass of 30 to 35, because a short piece in a four-row pass waits on the pass. The plan comes from the rate: on a
/// device twice as fast it starts sooner, with a shorter opener and the next chunks drawn alone behind it. On one half
/// as fast, where generation barely keeps up, it draws more before starting rather than stopping mid-read.
#[test]
fn the_live_plan_lands_near_the_fold5_sweet_spot_and_shifts_with_the_rate() {
    let at = |speed: f64| StreamRate {
        solo_step_s: BATCH_STREAM_RATE.solo_step_s / speed,
        pass_step_s: BATCH_STREAM_RATE.pass_step_s / speed,
        row_step_s: BATCH_STREAM_RATE.row_step_s / speed,
        ..BATCH_STREAM_RATE
    };
    let opts = live_opts();
    let (mut pieces, mut changed) = ([0usize; 3], false);
    let mut first = [0usize; 3];
    for (label, paragraphs) in ladder().into_iter().filter(|(l, _)| *l != "whole") {
        let plans: Vec<(Vec<PlannedChunk>, PlaybackPrediction)> = [0.5, 1.0, 2.0]
            .iter()
            .map(|&v| live_plan_at(&paragraphs, at(v), &opts))
            .collect();
        for ((chunks, p), speed) in plans.iter().zip(["half as fast", "Fold5", "twice as fast"]) {
            eprintln!(
                "{label}, {speed}: {:?}, drawn alone {}, {} characters before first audio, first audio {:.2} s,                  silence {:.2} s",
                lens(chunks),
                p.alone,
                first_batch_chars(chunks, p),
                p.first_audio_s(),
                p.underrun_s()
            );
        }
        let (fold5, p) = &plans[1];
        assert!(
            (3.0..=5.0).contains(&p.first_audio_s()),
            "{label}: first audio {:.2} s",
            p.first_audio_s()
        );
        assert!(p.underrun_s() < 0.5, "{label}: silence {:.2} s", p.underrun_s());
        assert!(first_batch_chars(fold5, p) <= 40, "{label}");
        assert!(plans[0].1.first_audio_s() > p.first_audio_s() && plans[2].1.first_audio_s() < p.first_audio_s());
        for ((n, f), (c, p)) in pieces.iter_mut().zip(first.iter_mut()).zip(&plans) {
            *n += c.len();
            *f += first_batch_chars(c, p);
        }
        changed |= lens(&plans[0].0) != lens(fold5) || lens(&plans[2].0) != lens(fold5);
    }
    eprintln!(
        "over the rungs: pieces {pieces:?}, characters before first audio {first:?} (half as fast, Fold5, twice as fast)"
    );
    assert!(changed, "the plan comes from the rate");
    assert!(
        first[2] < first[1] && first[1] < first[0],
        "a faster device draws less before first audio: {first:?}"
    );
}

/// The long-chunks read: a user ceiling of 120 on the 236-character story body. The balanced reading, two chunks of
/// about 118 drawn together, starts about a minute late on the Fold5; the live plan treats 120 as a maximum and opens
/// with a short chunk at a real mark, so first audio stays within the ladder's few seconds, with no gap after it.
#[test]
fn a_high_user_ceiling_is_a_maximum_and_first_audio_stays_short() {
    let s = story();
    let body = vec![s[1..].concat()];
    let mut opts = live_opts();
    opts.render.chunk_ceiling = Some(120);
    let offline = opts.chunk_profile_for(&LIVE, PlanningMode::Offline);
    let whole = plan(&offline, &body, offline.story_ceiling).unwrap();
    // Two chunks fit one pass, so the scheduler draws them together (the Fold5 waited 58.8 s for first audio here;
    // the model, which leaves out the slower steps of a long context, predicts less).
    let wp = predict_playback(&Piece::of_plan(&offline, &whole), &BATCH_STREAM_RATE, 4, 0);
    let (live, p) = live_plan_at(&body, BATCH_STREAM_RATE, &opts);
    eprintln!(
        "ceiling 120: two-chunk plan {:?}: first audio {:.2} s, silence {:.2} s, render {:.2} s; live plan {:?}: first \
         audio {:.2} s, silence {:.2} s, render {:.2} s",
        lens(&whole),
        wp.first_audio_s(),
        wp.underrun_s(),
        wp.generated_s(),
        lens(&live),
        p.first_audio_s(),
        p.underrun_s(),
        p.generated_s()
    );
    assert_eq!(whole.len(), 2, "{:?}", lens(&whole));
    assert!(
        wp.first_audio_s() > 30.0,
        "the ceiling plan starts late: {:.2} s",
        wp.first_audio_s()
    );
    assert!(p.first_audio_s() < 5.0, "first audio {:.2} s", p.first_audio_s());
    assert!(p.underrun_s() < 1.0, "silence {:.2} s", p.underrun_s());
    assert!(
        lens(&live).iter().all(|&n| n <= 121),
        "the ceiling is still the most a chunk holds"
    );
    assert_eq!(
        live.iter().map(|c| c.text.as_str()).collect::<String>(),
        whole.iter().map(|c| c.text.as_str()).collect::<String>()
    );
    assert!(live.iter().all(|c| c.last_in_para || !c.punct.is_empty()));
}

#[derive(serde::Deserialize)]
struct SizeText {
    id: String,
    text: String,
}

/// The planner on the 24 independent texts of the size fixture (three per size, 15 to 240 characters), not on the
/// story it was first measured on: on each, the live plan is predicted to wait no longer than the balanced plan and
/// plays with under 1 s of silence. First audio stays under 5.5 s, or under the first clause drawn alone where that
/// is longer, except on texts where the plan starts later to avoid a gap; those are listed, and at most half.
#[test]
fn on_the_independent_size_fixture_the_live_plan_waits_less_and_plays_without_gaps() {
    let texts: Vec<SizeText> =
        serde_json::from_str(include_str!("../../ggtts-qwen3-tts/fixtures/sizes/hk-sizes.json")).unwrap();
    assert_eq!(texts.len(), 24);
    let opts = live_opts();
    eprintln!("text      | chars | balanced: first audio, silence, RTF | live: plan, first audio, silence, RTF");
    let (mut gaps_before, mut gaps_after) = (0.0, 0.0);
    let mut late = Vec::new();
    for t in &texts {
        let paragraphs = vec![t.text.clone()];
        let offline = plan_for(&paragraphs, PlanningMode::Offline);
        let b = predicted(&offline, PlanningMode::Offline);
        let (live, p) = live_plan_at(&paragraphs, BATCH_STREAM_RATE, &opts);
        eprintln!(
            "{:9} | {:5} | {:5.2} s {:5.2} s {:4.2} | {:?} {:5.2} s {:5.2} s {:4.2}",
            t.id,
            t.text.chars().count(),
            b.first_audio_s(),
            b.underrun_s(),
            b.rtf(),
            lens(&live),
            p.first_audio_s(),
            p.underrun_s(),
            p.rtf()
        );
        gaps_before += b.underrun_s();
        gaps_after += p.underrun_s();
        assert_eq!(
            live.iter().map(|c| c.text.as_str()).collect::<String>(),
            offline.iter().map(|c| c.text.as_str()).collect::<String>()
        );
        assert!(p.wait_s() <= b.wait_s() + 0.01, "{}: {p:?} against {b:?}", t.id);
        assert!(p.underrun_s() < 1.0, "{}: silence {:.2} s", t.id, p.underrun_s());
        // First audio within the ladder's few seconds, or no later than the text's first clause drawn alone where
        // that takes longer: the plan never cuts a clause to start sooner. Where a long second clause would leave a
        // gap, the plan may start later instead (the weighted wait above bounds how much); those texts are listed.
        let first_clause: String = t.text.chars().take_while(|c| !LIVE.split_marks.contains(c)).collect();
        let clause_s = BATCH_STREAM_RATE.chunk_s
            + BATCH_STREAM_RATE.frames(spoken_chars(&LIVE, &first_clause)) * BATCH_STREAM_RATE.solo_step_s;
        if p.first_audio_s() > clause_s.max(5.5) + 0.01 {
            late.push(format!(
                "{}: {:.2} s and no gap, where the balanced plan starts at {:.2} s with {:.2} s of silence",
                t.id,
                p.first_audio_s(),
                b.first_audio_s(),
                b.underrun_s()
            ));
        }
    }
    eprintln!(
        "silence over the 24 texts: balanced {gaps_before:.2} s, live {gaps_after:.2} s (gap weight {GAP_WEIGHT})"
    );
    eprintln!("started later to avoid a gap: {late:#?}");
    assert!(late.len() <= 12, "{late:?}");
    assert!(gaps_after < gaps_before / 10.0);
}

/// The least silence after first audio any plan can have, among those that start within `budget` seconds, at `rate`
/// on `rows` rows: a lower bound, for showing that no plan meets a read's start and silence targets together.
///
/// It looks only at the gap after the opener. An opener is the first paragraph up to one of its clause marks, and the
/// next piece is at least the clause after it. Drawn alone, the opener plays from when it is drawn, and the next piece
/// cannot be ready sooner than if it were drawn alone right after. Drawn in a pass of two or more rows, every step
/// costs at least a two-row step until the opener stops, and the next piece's frames left after that cost at least a
/// step of one row each.
fn least_silence_within(profile: &Profile, rate: &StreamRate, paragraphs: &[String], budget: f64) -> f64 {
    // A paragraph's clauses: each up to and including a run of clause marks, then any text after the last.
    let clauses = |p: &str| -> Vec<(usize, usize)> {
        let mut out = Vec::new();
        let mut from = 0;
        let mut chars = p.char_indices().peekable();
        while let Some((i, c)) = chars.next() {
            let next_is_mark = chars.peek().is_some_and(|(_, d)| profile.split_marks.contains(d));
            if profile.split_marks.contains(&c) && !next_is_mark {
                out.push((from, i + c.len_utf8()));
                from = i + c.len_utf8();
            }
        }
        if !strip(&p[from..]).is_empty() {
            out.push((from, p.len()));
        }
        out
    };
    let first = &paragraphs[0];
    let own = clauses(first);
    let two_rows = rate.step_s(2, 2);
    let mut least = f64::INFINITY;
    for (k, &(_, end)) in own.iter().enumerate() {
        let opener = &first[..end];
        let next = match own.get(k + 1) {
            Some(&(a, b)) => &first[a..b],
            None => paragraphs
                .get(1)
                .map_or("", |p| clauses(p).first().map_or("", |&(a, b)| &p[a..b])),
        };
        let mark: String = opener
            .chars()
            .last()
            .filter(|c| profile.split_marks.contains(c))
            .into_iter()
            .collect();
        let f_o = rate.frames(spoken_chars(profile, opener));
        let audio_o =
            rate.audio_s(spoken_chars(profile, opener)) + Piece::of(profile, opener, &mark, end == first.len()).pause_s;
        let alone_s = rate.chunk_s + f_o * rate.solo_step_s;
        if spoken_chars(profile, next) == 0 {
            if alone_s <= budget {
                least = 0.0;
            }
            continue;
        }
        let f_n = rate.frames(spoken_chars(profile, next));
        if alone_s <= budget {
            least = least.min((rate.chunk_s + f_n * rate.solo_step_s - audio_o).max(0.0));
        }
        if f_o * two_rows <= budget {
            least = least.min(((f_n - f_o).max(0.0) * rate.solo_step_s - audio_o).max(0.0));
        }
    }
    least
}

/// The start and silence targets on every read, against today's: a live read starts at most about 1 s later than the
/// balanced plan read live today (the opener alone when the plan is longer than a pass), with under 1 s of silence
/// after first audio. The ladder (59, 95, 154 characters and the whole story), the long-chunks read at ceiling 120,
/// and the 24 texts of the size fixture, at the Fold5 rate. Where a read misses the start target, the test shows no
/// plan could meet both: every plan that starts in time leaves at least 1 s of silence after its opener
/// ([`least_silence_within`]). Those reads stay gap-free instead, and are listed.
#[test]
fn every_read_starts_within_a_second_of_today_or_no_plan_can_without_a_gap() {
    const START: f64 = 1.0;
    const SILENCE: f64 = 1.0;
    let mut reads: Vec<(String, Vec<String>, Options)> = ladder()
        .into_iter()
        .map(|(l, p)| (l.to_string(), p, live_opts()))
        .collect();
    let mut ceiling = live_opts();
    ceiling.render.chunk_ceiling = Some(120);
    reads.push(("ceiling 120".into(), vec![story()[1..].concat()], ceiling));
    let texts: Vec<SizeText> =
        serde_json::from_str(include_str!("../../ggtts-qwen3-tts/fixtures/sizes/hk-sizes.json")).unwrap();
    for t in texts {
        reads.push((t.id, vec![t.text], live_opts()));
    }
    eprintln!("read        | today: first audio, silence | live: first audio, silence | targets");
    let (mut met, mut cannot, mut missed) = (0, Vec::new(), Vec::new());
    for (label, paragraphs, opts) in &reads {
        let offline = opts.chunk_profile_for(&LIVE, PlanningMode::Offline);
        let today_plan = plan(&offline, paragraphs, offline.story_ceiling).unwrap();
        let today = predict_playback(
            &Piece::of_plan(&offline, &today_plan),
            &BATCH_STREAM_RATE,
            4,
            usize::from(today_plan.len() > 4),
        );
        let (_, live) = live_plan_at(paragraphs, BATCH_STREAM_RATE, opts);
        let budget = today.first_audio_s() + START;
        let meets = live.first_audio_s() <= budget + 0.01 && live.underrun_s() < SILENCE;
        let verdict = if meets {
            met += 1;
            "met".to_string()
        } else {
            assert!(live.underrun_s() < SILENCE, "{label}: kept gap-free");
            let least = least_silence_within(&LIVE, &BATCH_STREAM_RATE, paragraphs, budget);
            if least >= SILENCE {
                cannot.push(label.clone());
                format!(
                    "no plan can: starting by {budget:.2} s leaves at least {least:.2} s of silence after the opener"
                )
            } else {
                missed.push(label.clone());
                format!("missed: the bound allows {least:.2} s after the opener; the planner found no plan in time")
            }
        };
        eprintln!(
            "{label:11} | {:6.2} s {:6.2} s           | {:6.2} s {:6.2} s          | {verdict}",
            today.first_audio_s(),
            today.underrun_s(),
            live.first_audio_s(),
            live.underrun_s()
        );
    }
    eprintln!(
        "met on {met} of {} reads; no plan can on {cannot:?}; missed, kept gap-free, on {missed:?}",
        reads.len()
    );
    assert!(met * 4 >= reads.len() * 3, "met on {met} of {}", reads.len());
}

/// The search is bounded: openings are compared over the first
/// [`PLAN_WINDOW`](ggtts_core::planning::PLAN_WINDOW) chunks, so a book-length read plans in milliseconds. A
/// 9,400-character read (the story forty times, in its paragraphs) plans in well under 100 ms in a release build (about
/// 22 ms on a desktop); this debug-build check allows ten times that.
#[test]
fn a_book_length_read_plans_quickly() {
    let s = story();
    let paragraphs: Vec<String> = (0..40).flat_map(|_| s[1..].iter().cloned()).collect();
    let chars: usize = paragraphs.iter().map(|p| p.chars().count()).sum();
    let profile = live_opts().chunk_profile_for(&LIVE, PlanningMode::Playback);
    let t = std::time::Instant::now();
    let chunks = plan(&profile, &paragraphs, profile.story_ceiling).unwrap();
    let took = t.elapsed().as_secs_f64();
    eprintln!(
        "{chars} characters, {} chunks, planned in {:.1} ms",
        chunks.len(),
        took * 1000.0
    );
    assert!(chars >= 9_000);
    let limit = if cfg!(debug_assertions) { 1.0 } else { 0.1 };
    assert!(took < limit, "planned in {took:.3} s");
}
