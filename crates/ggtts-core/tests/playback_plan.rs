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
//! * **#1003.** The one-row cost refitted to whole-frame Fold5 timings predicts v1.0.8's measured first audio within
//!   0.7 s on all eight ladder sizes. Plans are also scored at 1.4 times the step times, which rejects a just-in-time
//!   plan. A live read holds the silence it cannot avoid at the marks between its chunks, within each mark's cap, and
//!   moves what they cannot absorb before first audio; the holds are planned again from each arrival. A read written
//!   whole is byte-identical with holds on or off.

use std::sync::{Arc, Mutex};

use ggtts_core::cancel::{CancelOutcome, CancelSignal};
use ggtts_core::engine::{
    ChunkDecoder, ChunkGenerator, ChunkRequest, Codes, Engine, EngineError, EngineInfo, Generated, Pcm, Split, Stop,
    Units, UnitsRef,
};
use ggtts_core::hooks::Hooks;
use ggtts_core::options::Options;
use ggtts_core::pipeline::{render_plan, Judge, Observers, Output, RenderOptions, StorySeeds, StreamMode};
use ggtts_core::planning::{
    best_playback, best_playback_with, choose_playback, flow_step_s, frame_stream_fits, frame_stream_gap_s,
    playback_plan, predict_playback, spoken_chars, Objectives, Piece, PlanningMode, PlaybackPrediction, StreamRate,
};
use ggtts_core::profile::Profile;
use ggtts_core::text::{plan, strip, PlannedChunk};
use ggtts_core::trace::Recorder;
use ggtts_qwen3_tts::BATCH_STREAM_RATE;
use ggtts_qwen3_tts::PROFILE;

/// The profile a batching Qwen3-TTS voice declares on a phone: four rows, a twelve-character opener, and the Fold5
/// rate, and the default objectives ([`Objectives::DEFAULT`]).
const LIVE: Profile = Profile {
    balance_rows: 4,
    balance_opening: 12,
    stream_rate: BATCH_STREAM_RATE,
    ..PROFILE
};

/// The longest gap a prediction leaves mid-read, at the rate or at 1.4 times the step times.
fn worst_gap(p: &PlaybackPrediction) -> f64 {
    p.max_gap_s().max(p.pessimistic_max_gap_s.unwrap_or(0.0))
}

/// The default options with the live plan asked for explicitly (`render.live_plan`, the default since #1003).
fn live_opts() -> Options {
    let mut o = Options::default();
    o.render.live_plan = Some(true);
    o
}

/// [`live_opts`] with every RTF a tie (`render.rtf_tie` 100, #1003), so the objectives read: no long gap, then the
/// earliest first audio. The start-time tests below read that order, the one the live plan had before RTF came second;
/// the default order is tested at the end of this file.
fn start_first_opts() -> Options {
    let mut o = live_opts();
    o.render.rtf_tie = Some(100.0);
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

/// The plan a front end makes for `paragraphs` in `mode`, with the live plan on, for an engine that declares holds
/// (a read in [`PlanningMode::Offline`] holds nothing whatever the engine declares).
fn plan_for(paragraphs: &[String], mode: PlanningMode) -> Vec<PlannedChunk> {
    let profile = live_opts().chunk_profile_for(&LIVE_HOLDS, mode);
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
        PlanningMode::Playback => best_playback(&Piece::of_plan(&LIVE_HOLDS, chunks), &BATCH_STREAM_RATE, 4),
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
    // Logged on the phone: piece 1 at 1.83 s, piece 2 at 24.05 s, about 20.5 s of silence. The refitted one-row cost
    // (#1003) puts first audio at 2.25 s, against 1.9 s measured on v1.0.8.
    assert!((1.5..2.6).contains(&p.first_audio_s()), "{}", p.first_audio_s());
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
    // The price is first audio: about 2 s later. Since #1022 (the costs refitted to the Fold5's live reads, and later
    // pieces held for their draw spread) about 5.1 s, within 3 s of the balanced plan's.
    assert!(
        p.first_audio_s() < 5.3 && p.first_audio_s() < b.first_audio_s() + 3.0,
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
    // The live plan is the default (#1003); set false, a live read keeps the balanced plan, as v1.0.8 did.
    assert_eq!(
        Options::default()
            .chunk_profile_for(&LIVE, PlanningMode::Playback)
            .stream_rate,
        LIVE.stream_rate
    );
    let mut off = Options::default();
    off.render.live_plan = Some(false);
    assert_eq!(
        off.chunk_profile_for(&LIVE, PlanningMode::Playback).stream_rate,
        StreamRate::UNKNOWN
    );
    assert_eq!(
        Options::default()
            .chunk_profile_for(&LIVE, PlanningMode::Offline)
            .stream_rate,
        StreamRate::UNKNOWN,
        "an offline read keeps the balanced plan by default"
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
        edge_steps: rng.between(0.0, 20.0),
        steps_per_char: rng.between(2.0, 6.0),
        step_audio_s: 0.08,
        kept_edge_s: rng.between(0.0, 0.3),
        chunk_s: rng.between(0.0, 0.2),
        solo_step_s: batch_step_s * rng.between(0.4, 1.0),
        pass_step_s: batch_step_s - 4.0 * row_step_s,
        row_step_s,
        kv_step_s: 0.0,
        decode_s_per_audio_s: 0.0,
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
        // The balanced plan is a candidate, so the live plan never leaves a longer gap than it unless that gap is short.
        assert!(
            worst_gap(&live.prediction) <= worst_gap(&balanced).max(Objectives::DEFAULT.max_gap_s) + 1e-9,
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
        // rows × step_audio_s / step < 1: the batch makes audio slower than it plays.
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
    rate.steps(spoken_chars(&LIVE, text)).round() as usize
}

fn draw(rate: &StreamRate, req: &ChunkRequest<'_>) -> Generated {
    Generated {
        units: Units::Codes(Codes {
            codebooks: 1,
            frames: vec![7; frames_of(rate, req.text)],
        }),
        stop: Stop::Eos,
    }
}

impl ChunkGenerator for RateGen {
    fn family(&self) -> &str {
        "qwen3-tts"
    }
    fn generate(&mut self, req: &ChunkRequest<'_>) -> Result<Generated, EngineError> {
        let g = draw(&self.rate, req);
        let frames = g.expect_codes().frames.len() as f64;
        *self.clock.lock().unwrap() += self.rate.chunk_s + frames * self.rate.solo_step_s;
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
        on_frame: &mut dyn FnMut(usize, UnitsRef<'_>),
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
            // Each step also costs the context its live rows have made, on average, as the cost model counts it.
            let made = rows.iter().flatten().map(|(_, done)| *done as f64).sum::<f64>() / width as f64;
            let graph = (self.graph)(reqs.len());
            let step = self.rate.step_s(width, graph);
            *self.clock.lock().unwrap() += if graph > 1 {
                self.rate.steps_s(1.0, step, made)
            } else {
                step
            };
            for row in rows.iter_mut() {
                let Some((i, done)) = row.as_mut() else { continue };
                on_frame(
                    *i,
                    UnitsRef::code_frame(&out[*i].expect_codes().frames[*done..*done + 1]),
                );
                *done += 1;
                if *done == out[*i].expect_codes().frames.len() {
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

/// Decodes instantly: a frame is `step_audio_s` of a steady tone.
struct ToneDec {
    rate: StreamRate,
}

impl ChunkDecoder for ToneDec {
    fn decode(&mut self, req: &ggtts_core::engine::DecodeRequest<'_>) -> Result<Pcm, EngineError> {
        let codes = req.units;
        let codes = codes.codes_for("this decoder")?;
        let n = (codes.frames.len() as f64 * self.rate.step_audio_s * f64::from(RATE)).round() as usize;
        Ok(Pcm {
            samples: (0..n).map(|i| 0.3 * (i as f32 * 0.3).sin()).collect(),
            sample_rate: RATE,
        })
    }
    fn sendable(&mut self) -> Option<&mut (dyn ChunkDecoder + Send)> {
        Some(self)
    }
    fn contract(&mut self) -> ggtts_core::engine::DecodeContract {
        ggtts_core::engine::DecodeContract::whole_chunk(RATE).on_another_thread()
    }
}

struct RateFake {
    info: EngineInfo,
    gen: RateGen,
    dec: ToneDec,
    profile: Profile,
}

impl Engine for RateFake {
    fn info(&self) -> &EngineInfo {
        &self.info
    }
    fn profile(&self) -> &Profile {
        &self.profile
    }
    fn capabilities(&self) -> ggtts_core::capabilities::Capabilities {
        ggtts_core::capabilities::Capabilities::of("qwen3-tts").unwrap()
    }
    fn generate(&mut self, req: &ChunkRequest<'_>) -> Result<Generated, EngineError> {
        self.gen.generate(req)
    }
    fn decode(&mut self, req: &ggtts_core::engine::DecodeRequest<'_>) -> Result<Pcm, EngineError> {
        self.dec.decode(req)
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
    render_live_at(chunks, graph, LIVE)
}

/// [`render_live_on`] for an engine with `profile`, timed at its stream rate.
fn render_live_at(chunks: &[PlannedChunk], graph: fn(usize) -> usize, profile: Profile) -> Vec<(f64, f64)> {
    let clock = Clock::default();
    let mut engine = RateFake {
        info: EngineInfo {
            family: "qwen3-tts".into(),
            backend: "fake-rate".into(),
            parity: "none".into(),
        },
        gen: RateGen {
            clock: clock.clone(),
            rate: profile.stream_rate,
            graph,
        },
        dec: ToneDec {
            rate: profile.stream_rate,
        },
        profile,
    };
    let mut opts = RenderOptions::for_profile(&LIVE);
    opts.live_plan = true;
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
/// read live at the talker-only one-row cost the plan was first built on (61 ms a frame), draws its first two chunks
/// alone; the control runs there, since at the refitted whole-frame cost (#1003) no ladder plan draws two alone.
#[test]
fn a_single_request_on_four_padded_rows_misses_the_prediction() {
    const TALKER_ONLY: StreamRate = StreamRate {
        solo_step_s: 0.061,
        ..BATCH_STREAM_RATE
    };
    let control = Profile {
        stream_rate: TALKER_ONLY,
        ..LIVE
    };
    let chunks = plan_for(&story(), PlanningMode::Offline);
    let p = best_playback(&Piece::of_plan(&control, &chunks), &TALKER_ONLY, 4);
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
    let honest = late(&render_live_at(
        &chunks,
        |n| ggtts_qwen3_tts::batch_graph_rows(n, 4),
        control,
    ));
    let padded = late(&render_live_at(&chunks, |_| 4, control));
    eprintln!("latest arrival against the prediction: one-row graph {honest:.2} s, padded graph {padded:.2} s");
    assert!(honest < 0.75);
    assert!(padded >= 0.75, "a padded single request must miss the prediction");
}

/// One rate model drives the plan and the start hold: holding the first piece for [`PlaybackPrediction::hold_s`] makes
/// every plan predicted gapless, and the live plan starts within its start ceiling.
#[test]
fn the_start_hold_comes_from_the_same_rate_and_closes_every_gap() {
    for (label, paragraphs) in ladder() {
        let live = predicted(&plan_for(&paragraphs, PlanningMode::Playback), PlanningMode::Playback);
        let offline = predicted(&plan_for(&paragraphs, PlanningMode::Offline), PlanningMode::Offline);
        eprintln!(
            "{label}: hold for a gapless read: balanced {:.2} s (first audio {:.2} s), live {:.2} s; live plan, {} \
             alone: start hold {:.2} s, first audio {:.2} s",
            offline.hold_s(),
            offline.first_audio_s() + offline.hold_s(),
            live.hold_s(),
            live.alone,
            live.start_hold_s,
            live.first_audio_s()
        );
        // Since #1003 the live plan spends what its plan cannot avoid at the marks between its chunks, within their
        // caps, and plays without a gap.
        // Since #1022 the holds also cover each later piece's draw spread, and the live plan starts later: start hold
        // and first audio went from 0.61 s and 5.23 s to 2.59 s and 7.08 s at 59 characters, from 0.90 s and 5.52 s
        // to 5.25 s and 9.74 s at 95, from 0.90 s and 5.52 s to 2.51 s and 6.99 s at 154, and from 0 and 3.66 s to
        // 1.60 s and 5.11 s on the whole story. Pinned about 0.2 s above those, so a further rise fails here.
        let (hold, first) = match label {
            "59" => (2.8, 7.3),
            "95" => (5.5, 9.95),
            "154" => (2.7, 7.2),
            _ => (1.8, 5.3),
        };
        assert!(
            live.start_hold_s <= hold && live.first_audio_s() <= first && live.underrun_s() < 1e-6,
            "{label}: {live:?}"
        );
        assert!(
            live.hold_s() <= live.start_hold_s + live.holds_s.iter().sum::<f64>() + 1e-6,
            "{label}"
        );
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

/// The characters drawn before first audio: the opener's. Drawn alone, it plays when it is drawn; drawn in the first
/// pass, it plays when its own row stops, while the pass's other rows go on drawing, so their characters do not delay
/// it. (Until #1003 this counted the whole first pass, which first audio does not wait for.) What a pass costs the
/// opener is its slower step, which [`PlaybackPrediction::first_audio_s`] carries.
fn first_batch_chars(chunks: &[PlannedChunk], _p: &PlaybackPrediction) -> usize {
    chunks[0].text.chars().count()
}

fn live_plan_at(paragraphs: &[String], rate: StreamRate, opts: &Options) -> (Vec<PlannedChunk>, PlaybackPrediction) {
    let base = Profile {
        stream_rate: rate,
        ..LIVE_HOLDS
    };
    let profile = opts.chunk_profile_for(&base, PlanningMode::Playback);
    let chunks = plan(&profile, paragraphs, profile.story_ceiling).unwrap();
    let p = best_playback_with(&Piece::of_plan(&profile, &chunks), &rate, 4, &profile.objectives);
    (chunks, p)
}

fn lens(c: &[PlannedChunk]) -> Vec<usize> {
    c.iter().map(|c| c.text.chars().count()).collect()
}

/// A sanity check against the phone, not a constant in the code: on the Fold5 the 33-character read was the sweet spot
/// (first audio 3.9 s, 0.1 s of silence after piece 1). At the refitted Fold5 rate (#1003) the live plan lands within
/// 3 to 6 s on every rung with no gap: a 6-character opener in a first pass of short chunks, with holds at its marks.
/// The plan comes from the rate: on a device twice as fast it starts sooner; on one half as fast, where generation
/// barely keeps up, it opens with a longer chunk and starts later rather than stopping mid-read.
#[test]
fn the_live_plan_lands_near_the_fold5_sweet_spot_and_shifts_with_the_rate() {
    let at = |speed: f64| StreamRate {
        solo_step_s: BATCH_STREAM_RATE.solo_step_s / speed,
        pass_step_s: BATCH_STREAM_RATE.pass_step_s / speed,
        row_step_s: BATCH_STREAM_RATE.row_step_s / speed,
        kv_step_s: BATCH_STREAM_RATE.kv_step_s / speed,
        ..BATCH_STREAM_RATE
    };
    let opts = start_first_opts();
    let (mut pieces, mut changed) = ([0usize; 3], false);
    let mut first = [0usize; 3];
    let mut alone = [0usize; 3];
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
        // At the refitted one-row cost (#1003) a short opener in the first pass is heard after 5.2 to 5.5 s on the
        // 59 to 154-character rungs; the old 3 to 5 s rested on a 61 ms frame the phone does not run. With the batched
        // costs refitted to the Fold5's live reads (#1022), about 6.4 s.
        assert!(
            (3.0..=7.0).contains(&p.first_audio_s()),
            "{label}: first audio {:.2} s",
            p.first_audio_s()
        );
        assert!(p.underrun_s() < 0.5, "{label}: silence {:.2} s", p.underrun_s());
        // A short opener, drawn alone or in the first pass: the plan never buys its start with a long first chunk.
        assert!(first_batch_chars(fold5, p) <= 20, "{label}: {:?}", lens(fold5));
        assert!(plans[0].1.first_audio_s() > p.first_audio_s() && plans[2].1.first_audio_s() < p.first_audio_s());
        for (((n, f), a), (c, p)) in pieces
            .iter_mut()
            .zip(first.iter_mut())
            .zip(alone.iter_mut())
            .zip(&plans)
        {
            *n += c.len();
            *f += first_batch_chars(c, p);
            *a += p.alone;
        }
        changed |= lens(&plans[0].0) != lens(fold5) || lens(&plans[2].0) != lens(fold5);
    }
    eprintln!(
        "over the rungs: pieces {pieces:?}, opener characters {first:?}, chunks drawn alone {alone:?} (half as fast, Fold5, twice as fast)"
    );
    assert!(changed, "the plan comes from the rate");
    // Since the one-row refit (#1003) every rung opens with its first clause (6 characters) at every speed, so the
    // opener's length no longer tracks the rate; what does is how the read is drawn behind it. On a device twice as
    // fast a lone row keeps up, so chunks after the opener are drawn alone and heard sooner; at the Fold5's speed
    // none are.
    assert!(
        alone[2] > alone[1],
        "a faster device draws chunks alone behind the opener: {alone:?}"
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
    // since #1022 the model's context term, fitted on chunks up to about 45 characters, predicts more: about 80 s).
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
    // At the refitted one-row cost and scored also at 1.4 times the step times (#1003), the plan opens with a
    // 6-character chunk in a first pass of short chunks and is heard after about 5.5 s: an eighth of the ceiling plan's
    // wait. With the batched costs refitted to the Fold5's live reads (#1022), about 6.4 s.
    assert!(p.first_audio_s() < 8.0, "first audio {:.2} s", p.first_audio_s());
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
/// story it was first measured on: on each, the live plan is predicted to score no worse than the balanced plan and
/// plays with under 1 s of silence. First audio stays under 9 s, or under the first clause drawn alone where that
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
        assert!(
            worst_gap(&p) <= worst_gap(&b).max(Objectives::DEFAULT.max_gap_s) + 1e-9,
            "{}: {p:?} against {b:?}",
            t.id
        );
        assert!(p.underrun_s() < 1.0, "{}: silence {:.2} s", t.id, p.underrun_s());
        // First audio within the ladder's few seconds, or no later than the text's first clause drawn alone where
        // that takes longer: the plan never cuts a clause to start sooner. Where a long second clause would leave a
        // gap, the plan may start later instead (the start ceiling bounds how much); those texts are listed.
        let first_clause: String = t.text.chars().take_while(|c| !LIVE.split_marks.contains(c)).collect();
        let clause_s = BATCH_STREAM_RATE.chunk_s
            + BATCH_STREAM_RATE.steps(spoken_chars(&LIVE, &first_clause)) * BATCH_STREAM_RATE.solo_step_s;
        // 9 s since the one-row refit (#1003): a clause of 19 characters drawn alone is heard after about 6.4 s.
        if p.first_audio_s() > clause_s.max(9.0) + 0.01 {
            late.push(format!(
                "{}: {:.2} s and no gap, where the balanced plan starts at {:.2} s with {:.2} s of silence",
                t.id,
                p.first_audio_s(),
                b.first_audio_s(),
                b.underrun_s()
            ));
        }
    }
    eprintln!("silence over the 24 texts: balanced {gaps_before:.2} s, live {gaps_after:.2} s");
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
        let f_o = rate.steps(spoken_chars(profile, opener));
        let audio_o =
            rate.audio_s(spoken_chars(profile, opener)) + Piece::of(profile, opener, &mark, end == first.len()).pause_s;
        let alone_s = rate.chunk_s + f_o * rate.solo_step_s;
        if spoken_chars(profile, next) == 0 {
            if alone_s <= budget {
                least = 0.0;
            }
            continue;
        }
        let f_n = rate.steps(spoken_chars(profile, next));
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
/// ([`least_silence_within`]). Those reads stay gap-free instead, and are listed. Since the one-row refit and the
/// pessimistic score (#1003) two thirds of the reads meet both targets, not three quarters.
#[test]
fn every_read_starts_within_a_second_of_today_or_no_plan_can_without_a_gap() {
    const START: f64 = 1.0;
    const SILENCE: f64 = 1.0;
    let mut reads: Vec<(String, Vec<String>, Options)> = ladder()
        .into_iter()
        .map(|(l, p)| (l.to_string(), p, start_first_opts()))
        .collect();
    let mut ceiling = start_first_opts();
    ceiling.render.chunk_ceiling = Some(120);
    reads.push(("ceiling 120".into(), vec![story()[1..].concat()], ceiling));
    let texts: Vec<SizeText> =
        serde_json::from_str(include_str!("../../ggtts-qwen3-tts/fixtures/sizes/hk-sizes.json")).unwrap();
    for t in texts {
        reads.push((t.id, vec![t.text], start_first_opts()));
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
    // Since #1003 a plan is also scored at 1.4 times the step times, with its start hold re-planned there. On the
    // ladder's 59, 95, 154 and 238-character reads (and hk-150-b), starting within a second of the balanced plan's
    // 2.25 to 2.85 s means a first pass whose later pieces come late on a warm phone; the plan starts at 3.7 to 5.5 s
    // instead, gap-free at both rates. So 20 of 29 met both targets and 4 more could not. Since #1022 the cost model
    // is refitted to the Fold5's own live reads, which ran later than it predicted, and a plan is also scored with each
    // later piece a fifth of its own generation time late (`DRAW_SPREAD`): 17 of 29 meet both.
    assert!(met >= 17, "met on {met} of {}", reads.len());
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

// ── #1003: the refitted one-row cost, the pessimistic score, and holds at the marks ──

/// [`LIVE`] with the holds a batching Qwen3-TTS voice declares ([`ggtts_qwen3_tts::BATCH_HOLDS`]): up to 0.4 s at a
/// clause mark and 0.8 s at a sentence or paragraph end.
const LIVE_HOLDS: Profile = Profile {
    hold_clause_s: ggtts_qwen3_tts::BATCH_HOLDS.0,
    hold_sentence_s: ggtts_qwen3_tts::BATCH_HOLDS.1,
    ..LIVE
};

/// The 15-character line of the device ladder.
const SHORT: &str = "今日天氣幾好，我哋出去行下啦。";

/// The device ladder's eight reads, by character count, with v1.0.8's first audio measured on a Galaxy Z Fold5 (one
/// app round each, in seconds).
fn ladder8() -> Vec<(&'static str, Vec<String>, f64)> {
    let s = story();
    vec![
        ("15", vec![SHORT.to_string()], 4.8),
        ("19", cut_near(&s[1..], 20), 3.5),
        ("24", cut_near(&s[1..], 25), 3.7),
        ("33", cut_near(&s[1..], 30), 3.9),
        ("59", cut_near(&s[1..], 59), 2.8),
        ("95", cut_near(&s[1..], 95), 2.5),
        ("154", s[1..4].to_vec(), 2.5),
        ("238", s.clone(), 1.9),
    ]
}

/// The refitted one-row cost (85 ms a whole frame, from the Fold5's one-row bench) predicts v1.0.8's measured first
/// audio within 0.7 s on all eight sizes. At the old 61 ms the reads of 59 characters and more were predicted about
/// 0.8 s early, and the live plan built on it lost on the phone.
#[test]
fn the_refitted_rate_predicts_v1_0_8_first_audio_within_0_7_s() {
    assert!((BATCH_STREAM_RATE.solo_step_s - 0.085).abs() < 1e-12);
    for (label, paragraphs, measured) in ladder8() {
        let p = predicted(&plan_for(&paragraphs, PlanningMode::Offline), PlanningMode::Offline);
        let off = p.first_audio_s() - measured;
        eprintln!(
            "{label}: v1.0.8 first audio predicted {:.2} s, measured {measured:.1} s ({off:+.2} s)",
            p.first_audio_s()
        );
        assert!(
            off.abs() <= 0.7,
            "{label}: predicted {:.2} s against {measured} s",
            p.first_audio_s()
        );
    }
}

/// Plans are judged at the rate and at [`PESSIMISM`] times the step times. A plan whose pieces arrive just in time at
/// the rate plays as gap-free there as one with slack, but stops mid-read when steps run 1.4 times as long, as the
/// Fold5's run warm; the rule drops it for the plan with slack, whatever its RTF.
#[test]
fn the_slower_rate_rejects_a_just_in_time_plan() {
    let rate = BATCH_STREAM_RATE;
    let piece = |chars| Piece {
        chars,
        pause_s: 0.3,
        hold_cap_s: 0.0,
    };
    // An opener drawn alone, then three chunks in one pass. The longest pass that keeps up at the rate is just in
    // time; one a few characters shorter has slack.
    let plan = |x: usize| vec![piece(30), piece(x), piece(x), piece(x)];
    let jit = (4..60)
        .take_while(|&x| predict_playback(&plan(x), &rate, 4, 1).underrun_s() == 0.0)
        .last()
        .unwrap();
    let just_in_time = predict_playback(&plan(jit), &rate, 4, 1);
    let shorter = (4..jit)
        .rev()
        .find(|&x| predict_playback(&plan(x), &rate, 4, 1).pessimistic_max_gap_s.unwrap() <= 0.8)
        .unwrap();
    let slack = predict_playback(&plan(shorter), &rate, 4, 1);
    eprintln!(
        "just in time ({jit} a chunk): gap {:.2} s, at 1.4x {:.2} s, RTF {:.2}; slack ({shorter}): gap {:.2} s, at 1.4x \
         {:.2} s, RTF {:.2}",
        just_in_time.max_gap_s(),
        just_in_time.pessimistic_max_gap_s.unwrap(),
        just_in_time.rtf(),
        slack.max_gap_s(),
        slack.pessimistic_max_gap_s.unwrap(),
        slack.rtf()
    );
    assert_eq!(just_in_time.max_gap_s(), 0.0);
    assert!(just_in_time.pessimistic_max_gap_s.unwrap() > 0.8);
    assert_eq!(
        choose_playback(&[just_in_time.clone(), slack.clone()], &Objectives::DEFAULT),
        Some(1)
    );
    assert_eq!(choose_playback(&[slack, just_in_time], &Objectives::DEFAULT), Some(0));
}

/// The holds spread a read's debt across its marks: a 33 s read at RTF 1.2 owes 6.6 s, and over ten marks that is
/// 0.66 s each, not 6.6 s at the last.
#[test]
fn spread_holds_spreads_a_debt_across_the_marks() {
    let mut need = vec![0.0; 10];
    need[9] = 6.6;
    let holds = ggtts_core::planning::spread_holds(&need, &[0.8; 10]);
    for h in &holds {
        assert!((h - 0.66).abs() < 1e-6, "{holds:?}");
    }
    // A cap is never passed: what the caps cannot cover stays a gap for the caller.
    let holds = ggtts_core::planning::spread_holds(&need, &[0.4; 10]);
    assert!(holds.iter().all(|h| (h - 0.4).abs() < 1e-9), "{holds:?}");
    // An early need is met at the marks before it, evenly.
    let holds = ggtts_core::planning::spread_holds(&[0.0, 0.6, 0.6, 0.6], &[0.8, 0.4, 0.8, 0.8]);
    assert!(
        (holds[0] - 0.3).abs() < 1e-6 && (holds[1] - 0.3).abs() < 1e-6,
        "{holds:?}"
    );
    assert!(holds[2].abs() < 1e-9 && holds[3].abs() < 1e-9, "{holds:?}");
}

/// Given the predicted arrivals, a live plan's holds land only at marks, never pass a mark's cap, and leave no gap
/// inside the read when the rate matches the prediction: what the marks cannot absorb is held before first audio.
#[test]
fn holds_land_only_at_marks_within_caps_and_leave_no_gap_at_the_predicted_rate() {
    let check = |label: &str, profile: &Profile, paragraphs: &[String]| {
        let refs: Vec<&str> = paragraphs.iter().map(String::as_str).collect();
        let plan = playback_plan(profile, profile.story_ceiling, &refs).unwrap().unwrap();
        let pieces = plan.pieces(profile);
        let p = &plan.prediction;
        assert_eq!(p.holds_s.len(), pieces.len() - 1, "{label}");
        let chunks: Vec<&(String, String)> = plan.paragraphs.iter().flatten().collect();
        for (i, h) in p.holds_s.iter().enumerate() {
            assert!(
                *h >= 0.0 && *h <= pieces[i].hold_cap_s + 1e-9,
                "{label} hold {i}: {h} over {}",
                pieces[i].hold_cap_s
            );
            if chunks[i].1.is_empty() {
                assert_eq!(*h, 0.0, "{label} hold {i} at no mark");
            }
        }
        assert!(p.underrun_s() < 1e-6, "{label}: a gap {:?}", p.gap_s);
        // The holds cover the read's debt from the latest start the caps allow.
        let mut end = p.ready_s[0] + p.start_hold_s;
        for i in 0..pieces.len() {
            assert!(p.ready_s[i] <= end + 1e-6, "{label} piece {i} late");
            end = end.max(p.ready_s[i]) + p.audio_s[i] + p.holds_s.get(i).copied().unwrap_or(0.0);
        }
    };
    let opts = live_opts();
    let profile = opts.chunk_profile_for(&LIVE_HOLDS, PlanningMode::Playback);
    for (label, paragraphs, _) in ladder8() {
        check(label, &profile, &paragraphs);
    }
    let mut rng = Lcg(1003);
    for case in 0..150 {
        let paragraphs = text(&mut rng);
        let rows = 2 + rng.below(5) as usize;
        let step = rng.between(0.02, 0.4);
        let rate = rate(&mut rng, step);
        let profile = Profile {
            hold_clause_s: rng.between(0.1, 0.6),
            hold_sentence_s: rng.between(0.3, 1.2),
            ..profile_with(rate, rows)
        };
        check(&format!("case {case}"), &profile, &paragraphs);
    }
}

/// The holds are planned again as each piece arrives: fed the predicted arrivals, the live loop holds what the plan
/// predicted; fed a slower run, it holds more at the marks, within their caps, and never mid-piece.
#[test]
fn live_holds_are_planned_again_from_each_arrival() {
    let opts = live_opts();
    let profile = opts.chunk_profile_for(&LIVE_HOLDS, PlanningMode::Playback);
    let paragraphs = story();
    let refs: Vec<&str> = paragraphs.iter().map(String::as_str).collect();
    let plan = playback_plan(&profile, profile.story_ceiling, &refs).unwrap().unwrap();
    let pieces = plan.pieces(&profile);
    let p = &plan.prediction;
    let speech = |i: usize| p.audio_s[i] - pieces[i].pause_s;
    let run = |slow: f64| {
        let mut live = ggtts_core::planning::LiveHolds::new(&pieces, &BATCH_STREAM_RATE, 4, p.alone).unwrap();
        let mut got = Vec::new();
        for i in 0..pieces.len() {
            got.push(live.on_piece(i, p.ready_s[i] * slow, speech(i)));
        }
        got
    };
    let on_time = run(1.0);
    assert!(
        (on_time[0].0 - p.start_hold_s).abs() < 1e-6,
        "{on_time:?} against {}",
        p.start_hold_s
    );
    for (i, (lead, hold)) in on_time.iter().enumerate() {
        assert!(i == 0 || *lead == 0.0);
        assert!(*hold <= pieces[i].hold_cap_s + 1e-9);
    }
    let held = |r: &[(f64, f64)]| r.iter().map(|(l, h)| l + h).sum::<f64>();
    let late = run(1.3);
    eprintln!(
        "on time: held {:.2} s; 1.3 times slower: held {:.2} s",
        held(&on_time),
        held(&late)
    );
    assert!(held(&late) > held(&on_time));
    for (i, (_, hold)) in late.iter().enumerate() {
        assert!(*hold <= pieces[i].hold_cap_s + 1e-9);
    }
}

/// Render `chunks` on the virtual-clock fake with `profile`, the live plan on, holds as asked, whole or streamed. Gives
/// the streamed samples, in order (empty for a read returned whole), and the read.
fn render_holds(
    profile: Profile,
    chunks: &[PlannedChunk],
    pause_holds: bool,
    streamed: bool,
) -> (Vec<f32>, ggtts_core::pipeline::Read) {
    let (out, read, _) = render_holds_timed(profile, chunks, pause_holds, streamed, None, None);
    (out, read)
}

/// [`render_holds`], with when each chunk reached the stream on the virtual clock (its first piece's time; empty for a
/// read returned whole): the arrival the read's holds were planned from.
fn render_holds_timed(
    profile: Profile,
    chunks: &[PlannedChunk],
    pause_holds: bool,
    streamed: bool,
    progress: Option<ggtts_core::pipeline::ProgressObserver<'_>>,
    fixed_arrivals: Option<&[f64]>,
) -> (Vec<f32>, ggtts_core::pipeline::Read, Vec<f64>) {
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
            graph: |n| ggtts_qwen3_tts::batch_graph_rows(n, 4),
        },
        dec: ToneDec {
            rate: BATCH_STREAM_RATE,
        },
        profile,
    };
    let mut opts = RenderOptions::for_profile(&profile);
    opts.live_plan = true;
    opts.pause_holds = pause_holds;
    opts.scheduler = "auto".into();
    opts.trim = false;
    opts.level = false;
    opts.redraw = 0;
    let read_clock = clock.clone();
    opts.clock = ggtts_core::pipeline::ReadClock(Some(match fixed_arrivals {
        Some(arrivals) => {
            let arrivals = arrivals.to_vec();
            let next = std::sync::atomic::AtomicUsize::new(0);
            Arc::new(move || arrivals[next.fetch_add(1, std::sync::atomic::Ordering::Relaxed)])
        }
        None => Arc::new(move || *read_clock.lock().unwrap()),
    }));
    let seeds = StorySeeds {
        story_id: "pause-holds",
        salt: "",
    };
    let mut trace = Recorder::new(0);
    let mut hooks = Hooks::new();
    let mut obs = Observers::new(&mut trace, &mut hooks);
    if let Some(observer) = progress {
        obs = obs.with_progress(observer);
    }
    let mut out = Vec::new();
    let mut arrived: Vec<f64> = Vec::new();
    let sink_clock = clock.clone();
    let mut sink = |p: ggtts_core::pipeline::StreamPiece<'_>| -> Result<(), String> {
        if arrived.len() == p.chunk {
            arrived.push(*sink_clock.lock().unwrap());
        }
        out.extend_from_slice(p.samples);
        Ok(())
    };
    let output = if streamed {
        Output::Stream {
            sink: &mut sink,
            level: StreamMode::Raw,
        }
    } else {
        Output::Whole
    };
    let read = render_plan(&mut engine, chunks, &seeds, &mut KeepAll, &opts, &mut obs, output).unwrap();
    (out, read, arrived)
}

/// Offline rendering inserts no holds: a read returned whole is byte-identical with holds asked for or not, and to
/// the same plan streamed without holds. Streamed with holds, the read differs only in silence at its joins (and
/// before its first piece), each join's extra silence within its mark's cap, and every piece's speech unchanged.
#[test]
fn offline_output_is_unchanged_and_live_holds_add_silence_only_at_joins() {
    let opts = live_opts();
    let profile = opts.chunk_profile_for(&LIVE_HOLDS, PlanningMode::Playback);
    // The story's first three paragraphs: the live plan holds silence at their marks (0.4 s predicted).
    let paragraphs = story()[1..4].to_vec();
    let chunks = plan(&profile, &paragraphs, profile.story_ceiling).unwrap();
    let (_, whole_on) = render_holds(LIVE_HOLDS, &chunks, true, false);
    let (_, whole_off) = render_holds(LIVE_HOLDS, &chunks, false, false);
    assert_eq!(
        whole_on.samples, whole_off.samples,
        "a read returned whole holds nothing"
    );
    let (stream_off, read_off) = render_holds(LIVE_HOLDS, &chunks, false, true);
    assert_eq!(
        stream_off, whole_off.samples,
        "streamed without holds, the read is the same samples"
    );
    assert_eq!(read_off.samples, whole_off.samples);
    let (stream_on, read_on) = render_holds(LIVE_HOLDS, &chunks, true, true);
    assert_eq!(stream_on, read_on.samples, "the streamed pieces are the read");
    assert!(stream_on.len() > stream_off.len(), "the live read held some silence");
    let pieces = Piece::of_plan(&profile, &chunks);
    let rate = f64::from(read_on.sample_rate);
    let mut held = 0usize;
    for (i, (on, off)) in read_on.chunks.iter().zip(&read_off.chunks).enumerate() {
        assert_eq!(
            &read_on.samples[on.span.0..on.span.1],
            &read_off.samples[off.span.0..off.span.1],
            "chunk {i}'s speech"
        );
        // Everything before this chunk's speech and after the last chunk's is silence.
        let from = if i == 0 { 0 } else { read_on.chunks[i - 1].span.1 };
        assert!(
            read_on.samples[from..on.span.0].iter().all(|s| *s == 0.0),
            "only silence at join {i}"
        );
        if i > 0 {
            let gap_on = on.span.0 - read_on.chunks[i - 1].span.1;
            let gap_off = off.span.0 - read_off.chunks[i - 1].span.1;
            let extra = gap_on - gap_off;
            assert!(
                extra as f64 <= pieces[i - 1].hold_cap_s * rate + 1.0,
                "join {i}: {extra} samples"
            );
            held += extra;
        }
    }
    eprintln!(
        "streamed with holds: {:.2} s before the first piece, {:.2} s held at joins",
        read_on.chunks[0].span.0 as f64 / rate,
        held as f64 / rate
    );
}

#[test]
fn read_progress_reports_the_actual_hold_already_embedded_in_each_chunk() {
    use ggtts_core::pipeline::ReadProgress;
    let profile = live_opts().chunk_profile_for(&LIVE_HOLDS, PlanningMode::Playback);
    let paragraphs = story()[1..4].to_vec();
    let chunks = plan(&profile, &paragraphs, profile.story_ceiling).unwrap();
    let pieces = Piece::of_plan(&LIVE_HOLDS, &chunks);
    let alone = ggtts_core::planning::playback_alone(
        &pieces,
        &LIVE_HOLDS.stream_rate,
        4,
        &RenderOptions::for_profile(&LIVE_HOLDS).objectives,
    );
    let predicted = predict_playback(&pieces, &LIVE_HOLDS.stream_rate, 4, alone);
    // Replay the same piece arrivals for both renders. The asynchronous decode worker can
    // settle on different generation steps in separate runs, shifting actual live holds.
    let arrivals = Some(predicted.ready_s.as_slice());
    let (_, without_holds) = render_holds(LIVE_HOLDS, &chunks, false, true);
    let (plain_pcm, _, _) = render_holds_timed(LIVE_HOLDS, &chunks, true, true, None, arrivals);
    let mut progress = Vec::new();
    let (pcm, read, _) = render_holds_timed(
        LIVE_HOLDS,
        &chunks,
        true,
        true,
        Some(&mut |event| progress.push(event)),
        arrivals,
    );
    assert!(pcm == plain_pcm, "progress changed PCM with identical arrivals");
    assert_eq!(progress.len(), chunks.len() + 1);
    let generation_ms = (predicted.generated_s() * 1_000.0).round() as u64;
    let playback_ms = (predicted.end_s * 1_000.0).round() as u64;
    assert!(
        generation_ms > 0 && generation_ms < playback_ms,
        "fixture separates the clocks"
    );
    assert_eq!(
        progress[0],
        ReadProgress::Plan {
            chunks: chunks.len(),
            predicted_generation_end_ms: Some(generation_ms),
        }
    );
    let mut inserted = 0;
    for (i, event) in progress[1..].iter().enumerate() {
        let expected = if i + 1 < chunks.len() {
            let live_gap = read.chunks[i + 1].span.0 - read.chunks[i].span.1;
            let base_gap = without_holds.chunks[i + 1].span.0 - without_holds.chunks[i].span.1;
            live_gap - base_gap
        } else {
            0
        };
        inserted += expected;
        assert_eq!(
            *event,
            ReadProgress::Piece {
                index: i,
                trailing_hold_samples: expected,
                sample_rate: read.sample_rate,
            }
        );
    }
    assert!(inserted > 0, "fixture must exercise a nonzero trailing hold");
}

/// The comparison #1003 asks for before any phone round, at the refitted rate: v1.0.8's plan as it plays today, the
/// live scheduler with holds, and both at 1.4 times the step times. Silence counts gaps and holds; the live scheduler
/// never scores worse than v1.0.8's plan, which is one of its candidates.
#[test]
fn comparison_holds_against_v1_0_8_on_the_ladder() {
    let opts = live_opts();
    let profile = opts.chunk_profile_for(&LIVE_HOLDS, PlanningMode::Playback);
    let slow = BATCH_STREAM_RATE.slower(ggtts_core::planning::PESSIMISM);
    eprintln!("| chars | plan | first audio | longest gap | gaps | held at marks | first audio x1.4 | gaps x1.4 |");
    for (label, paragraphs, _) in ladder8() {
        let old_chunks = plan_for(&paragraphs, PlanningMode::Offline);
        let old_pieces = plan_pieces(&old_chunks);
        let old_alone = usize::from(old_pieces.len() > 4);
        let old = predict_playback(&old_pieces, &BATCH_STREAM_RATE, 4, old_alone);
        let old_slow = predict_playback(&old_pieces, &slow, 4, old_alone);
        let refs: Vec<&str> = paragraphs.iter().map(String::as_str).collect();
        let plan = playback_plan(&profile, profile.story_ceiling, &refs).unwrap().unwrap();
        let new = &plan.prediction;
        let new_pieces = plan.pieces(&profile);
        let lens: Vec<usize> = plan
            .paragraphs
            .iter()
            .flatten()
            .map(|(t, _)| t.chars().count())
            .collect();
        let old_lens = lens_of(&old_chunks);
        let new_slow = ggtts_core::planning::predict_playback(&new_pieces, &slow, 4, new.alone);
        eprintln!(
            "| {label} | v1.0.8 {old_lens:?} | {:.2} | {:.2} | {:.2} | 0.00 | {:.2} | {:.2} |",
            old.first_audio_s(),
            old.max_gap_s(),
            old.underrun_s(),
            old_slow.first_audio_s(),
            old_slow.underrun_s()
        );
        eprintln!(
            "| {label} | live+holds {lens:?} | {:.2} | {:.2} | {:.2} | {:.2} | {:.2} | {:.2} |",
            new.first_audio_s(),
            new.max_gap_s(),
            new.underrun_s(),
            new.held_s(),
            new_slow.first_audio_s(),
            new_slow.underrun_s()
        );
        // The v1.0.8 plan's gaps are long; the live plan leaves none longer than the objective's.
        assert!(
            worst_gap(new) <= Objectives::DEFAULT.max_gap_s + 1e-9,
            "{label}: {new:?}"
        );
        assert!(new.underrun_s() < 1e-6, "{label}");
    }
}

fn lens_of(c: &[PlannedChunk]) -> Vec<usize> {
    c.iter().map(|c| c.text.chars().count()).collect()
}

// ── #1003: the live plan's objectives, in order: no long gap, then RTF, then first audio ──

/// The live profile a batching Qwen3-TTS voice plans with, holds on, with `set` applied to the options.
fn live_with(set: impl FnOnce(&mut Options)) -> Profile {
    let mut opts = live_opts();
    set(&mut opts);
    opts.chunk_profile_for(&LIVE_HOLDS, PlanningMode::Playback)
}

/// The live plan of `paragraphs` under `profile`: its chunk lengths and prediction.
fn live_plan_of(profile: &Profile, paragraphs: &[String]) -> (Vec<usize>, PlaybackPrediction) {
    let refs: Vec<&str> = paragraphs.iter().map(String::as_str).collect();
    let plan = playback_plan(profile, profile.story_ceiling, &refs).unwrap().unwrap();
    let lens = plan
        .paragraphs
        .iter()
        .flatten()
        .map(|(t, _)| t.chars().count())
        .collect();
    (lens, plan.prediction)
}

/// The size fixture's texts.
fn size_texts() -> Vec<SizeText> {
    serde_json::from_str(include_str!("../../ggtts-qwen3-tts/fixtures/sizes/hk-sizes.json")).unwrap()
}

/// A planted prediction: two pieces of `audio_s` each, first audio at `first`, the read generated by `generated`, a
/// gap of `gap` between them at the rate and `slow_gap` at 1.4 times the step times. Its RTF is `generated / (2 *
/// audio_s)`.
fn planted(first: f64, generated: f64, gap: f64, slow_gap: f64) -> PlaybackPrediction {
    let audio = 5.0;
    PlaybackPrediction {
        alone: 0,
        ready_s: vec![first, generated],
        start_s: vec![first, first + audio + gap],
        gap_s: vec![gap],
        start_hold_s: 0.0,
        holds_s: vec![0.0],
        pessimistic_max_gap_s: Some(slow_gap),
        pessimistic_first_audio_s: Some(first * 1.4),
        audio_s: vec![audio, audio],
        last_pause_s: 0.0,
        end_s: first + 2.0 * audio + gap,
    }
}

#[test]
fn the_profile_and_the_options_carry_the_objectives() {
    let d = Objectives::DEFAULT;
    assert_eq!((d.max_gap_s, d.max_first_audio_s, d.rtf_tie), (0.8, 10.0, 0.05));
    assert_eq!(
        d.max_gap_s,
        ggtts_qwen3_tts::BATCH_HOLDS.1,
        "the default gap is a sentence's hold cap"
    );
    assert_eq!(PROFILE.objectives, d);
    assert_eq!(live_with(|_| {}).objectives, d);
    let set = |o: &mut Options| {
        o.render.max_gap_s = Some(0.3);
        o.render.max_first_audio_s = Some(7.0);
        o.render.rtf_tie = Some(0.1);
    };
    let want = Objectives {
        max_gap_s: 0.3,
        max_first_audio_s: 7.0,
        rtf_tie: 0.1,
    };
    assert_eq!(live_with(set).objectives, want, "the planner's");
    let mut opts = live_opts();
    set(&mut opts);
    assert_eq!(
        opts.render_options(&PROFILE).unwrap().objectives,
        want,
        "the scheduler's"
    );
    assert_eq!(live_opts().render_options(&PROFILE).unwrap().objectives, d);
    // They need no explicit live plan: it is on unless set false.
    let mut unset = Options::default();
    set(&mut unset);
    assert_eq!(unset.render.live_plan, None);
    assert_eq!(unset.render_options(&PROFILE).unwrap().objectives, want);
}

/// Step 1 first: a plan with a gap mid-read longer than `max_gap_s`, at the rate or at 1.4 times the step times, never
/// wins over one without, however early it starts or however low its RTF. A gap within the bound is not long. Where
/// every plan has a long gap, the shortest at the slower rate wins. Over random texts, rates and objectives, the live
/// plan never leaves a long gap the balanced plan (one of its candidates) avoids, and the scheduler's opening is the
/// planner's.
#[test]
fn no_plan_with_a_long_gap_ever_wins_over_one_without() {
    let o = Objectives::DEFAULT;
    let clean = planted(6.0, 12.0, 0.0, 0.0);
    let gap_now = planted(2.0, 6.0, 1.0, 1.4);
    let gap_slow = planted(2.0, 6.0, 0.0, 0.9);
    let short_gap = planted(2.0, 6.0, 0.3, 0.7);
    assert_eq!(
        choose_playback(&[gap_now.clone(), clean.clone()], &o),
        Some(1),
        "a long gap at the rate"
    );
    assert_eq!(
        choose_playback(&[gap_slow.clone(), clean.clone()], &o),
        Some(1),
        "a long gap at 1.4x"
    );
    assert_eq!(
        choose_playback(&[clean.clone(), short_gap], &o),
        Some(1),
        "a short gap is no gap: RTF decides"
    );
    assert_eq!(
        choose_playback(&[gap_now, gap_slow], &o),
        Some(1),
        "all long: the shortest at 1.4x"
    );
    let mut rng = Lcg(10033);
    for case in 0..200 {
        let paragraphs = text(&mut rng);
        let rows = 2 + rng.below(5) as usize;
        let step = rng.between(0.02, 0.4);
        let rate = rate(&mut rng, step);
        let objectives = Objectives {
            max_gap_s: rng.between(0.0, 2.0),
            max_first_audio_s: rng.between(2.0, 15.0),
            rtf_tie: rng.between(0.0, 0.2),
        };
        let holds = rng.below(2) == 0;
        let profile = Profile {
            hold_clause_s: if holds { 0.4 } else { 0.0 },
            hold_sentence_s: if holds { 0.8 } else { 0.0 },
            objectives,
            ..profile_with(rate, rows)
        };
        let refs: Vec<&str> = paragraphs.iter().map(String::as_str).collect();
        let live = playback_plan(&profile, profile.story_ceiling, &refs).unwrap().unwrap();
        let why = format!("case {case}: rows {rows} holds {holds} {objectives:?}");
        assert!(
            worst_gap(&live.prediction) <= worst_gap(&live.balanced).max(objectives.max_gap_s) + 1e-9,
            "{why}: {:?} against {:?}",
            live.prediction,
            live.balanced
        );
        let pieces = live.pieces(&profile);
        if pieces.len() >= 2 {
            assert_eq!(
                ggtts_core::planning::playback_alone(&pieces, &rate, rows, &objectives),
                live.prediction.alone,
                "{why}"
            );
        }
    }
}

/// Step 2 before step 3: among plans with no long gap, within the start ceiling, the lowest RTF wins over an earlier
/// start; within the RTF tie, the earlier start wins. On the size fixture, every 25 and 30-character text draws all
/// its chunks in one pass, the lowest-RTF opening: on a Galaxy Z Fold5 that gave RTF 0.83 and 0.96 at those sizes,
/// against 1.14 and 1.11 with the first chunk drawn alone.
#[test]
fn rtf_beats_start_and_the_tie_goes_to_the_earlier_start() {
    let o = Objectives::DEFAULT;
    let quick = planted(3.0, 12.0, 0.0, 0.0); // RTF 1.2
    let efficient = planted(6.0, 8.0, 0.0, 0.0); // RTF 0.8
    let tied = planted(4.0, 8.2, 0.0, 0.0); // RTF 0.82, within 5% of 0.8
    assert_eq!(choose_playback(&[quick.clone(), efficient.clone()], &o), Some(1));
    assert_eq!(choose_playback(&[quick, efficient.clone(), tied.clone()], &o), Some(2));
    let no_tie = Objectives { rtf_tie: 0.0, ..o };
    assert_eq!(choose_playback(&[efficient, tied], &no_tie), Some(0));
    let profile = live_with(|_| {});
    for t in size_texts()
        .into_iter()
        .filter(|t| t.id.starts_with("hk-025") || t.id.starts_with("hk-030"))
    {
        let (lens, p) = live_plan_of(&profile, &[t.text.clone()]);
        eprintln!(
            "{}: {lens:?} alone {} first audio {:.2} s RTF {:.2}",
            t.id,
            p.alone,
            p.first_audio_s(),
            p.rtf()
        );
        assert_eq!(p.alone, 0, "{}: every chunk in one pass", t.id);
        assert!(worst_gap(&p) <= o.max_gap_s, "{}", t.id);
    }
}

/// The start ceiling: a plan predicted to start after `max_first_audio_s` is dropped before RTF is compared, unless
/// every plan starts after it, when the earliest is taken. On every ladder read and fixture text, at ceilings of 8, 10
/// and 12 s, first audio is within the ceiling or no later than the read's quickest start without a long gap.
#[test]
fn the_start_ceiling_holds() {
    let o = Objectives::DEFAULT;
    let late = planted(12.0, 8.0, 0.0, 0.0);
    let in_time = planted(9.0, 10.0, 0.0, 0.0);
    let later = planted(14.0, 6.0, 0.0, 0.0);
    assert_eq!(
        choose_playback(&[late.clone(), in_time], &o),
        Some(1),
        "past the ceiling, dropped"
    );
    assert_eq!(
        choose_playback(&[later, late], &o),
        Some(1),
        "all past it: the earliest"
    );
    let mut reads: Vec<(String, Vec<String>)> = ladder8().into_iter().map(|(l, p, _)| (l.to_string(), p)).collect();
    reads.extend(size_texts().into_iter().map(|t| (t.id, vec![t.text])));
    for ceiling in [8.0, 10.0, 12.0] {
        let profile = live_with(|o| o.render.max_first_audio_s = Some(ceiling));
        let quickest = live_with(|o| o.render.max_first_audio_s = Some(0.0));
        for (label, paragraphs) in &reads {
            let (_, p) = live_plan_of(&profile, paragraphs);
            let (_, q) = live_plan_of(&quickest, paragraphs);
            assert!(
                p.first_audio_s() <= ceiling + 1e-9 || p.first_audio_s() <= q.first_audio_s() + 1e-9,
                "{label} at {ceiling} s: {:.2} s, quickest {:.2} s",
                p.first_audio_s(),
                q.first_audio_s()
            );
        }
    }
}

/// From 150 characters up the live read still removes the long gaps the balanced plan leaves: none longer than
/// 0.8 s at the rate or at 1.4 times the step times, on the ladder's 154 and 238-character reads and the size
/// fixture's 150 and 240-character texts.
#[test]
fn long_reads_still_remove_the_long_gaps() {
    let mut reads: Vec<(String, Vec<String>)> = vec![("154".into(), story()[1..4].to_vec()), ("238".into(), story())];
    for t in size_texts()
        .into_iter()
        .filter(|t| t.id.starts_with("hk-150") || t.id.starts_with("hk-240"))
    {
        reads.push((t.id, vec![t.text]));
    }
    let profile = live_with(|_| {});
    for (label, paragraphs) in reads {
        let old = predicted(&plan_for(&paragraphs, PlanningMode::Offline), PlanningMode::Offline);
        let (lens, p) = live_plan_of(&profile, &paragraphs);
        eprintln!(
            "{label}: balanced longest gap {:.2} s; live {lens:?}: first audio {:.2} s, longest gap {:.2} s (1.4x {:.2} \
             s), RTF {:.2}",
            old.max_gap_s(),
            p.first_audio_s(),
            p.max_gap_s(),
            p.pessimistic_max_gap_s.unwrap(),
            p.rtf()
        );
        assert!(old.max_gap_s() > 1.0, "{label}: the balanced plan leaves a long gap");
        assert!(worst_gap(&p) <= 0.8 + 1e-9, "{label}: {p:?}");
    }
}

/// Offline is unchanged by the objectives: a read nobody hears live gets the same plan, and the same samples, whatever
/// they are.
#[test]
fn offline_is_unchanged_by_the_objectives() {
    let variants: [fn(&mut Options); 3] = [
        |_| {},
        |o| o.render.max_first_audio_s = Some(3.0),
        |o| {
            o.render.max_gap_s = Some(0.0);
            o.render.rtf_tie = Some(0.5);
        },
    ];
    for (label, paragraphs, _) in ladder8() {
        let plans: Vec<Vec<PlannedChunk>> = variants
            .iter()
            .map(|set| {
                let mut o = live_opts();
                set(&mut o);
                let p = o.chunk_profile_for(&LIVE_HOLDS, PlanningMode::Offline);
                plan(&p, &paragraphs, p.story_ceiling).unwrap()
            })
            .collect();
        assert_eq!(plans[0], plans[1], "{label}");
        assert_eq!(plans[0], plans[2], "{label}");
    }
    let chunks = plan_for(&story()[1..4], PlanningMode::Offline);
    let other = Profile {
        objectives: Objectives {
            max_first_audio_s: 3.0,
            ..Objectives::DEFAULT
        },
        ..LIVE_HOLDS
    };
    let (_, a) = render_holds(LIVE_HOLDS, &chunks, true, false);
    let (_, b) = render_holds(other, &chunks, true, false);
    assert_eq!(a.samples, b.samples, "a read returned whole");
}

/// The holds a streamed read left, in seconds: before its first piece, then after each piece but the last, on top of
/// the gap the same read leaves without holds.
fn holds_heard(on: &ggtts_core::pipeline::Read, off: &ggtts_core::pipeline::Read) -> Vec<f64> {
    let rate = f64::from(on.sample_rate);
    let mut got = vec![on.chunks[0].span.0 as f64 / rate];
    for i in 1..on.chunks.len() {
        let gap_on = on.chunks[i].span.0 - on.chunks[i - 1].span.1;
        let gap_off = off.chunks[i].span.0 - off.chunks[i - 1].span.1;
        got.push((gap_on - gap_off) as f64 / rate);
    }
    got
}

/// The holds [`LiveHolds`](ggtts_core::planning::LiveHolds) plans for `chunks` opened with `alone` drawn alone, from
/// the arrivals and speech a read heard: in the order [`holds_heard`] gives them.
fn holds_planned(
    profile: &Profile,
    chunks: &[PlannedChunk],
    alone: usize,
    read: &ggtts_core::pipeline::Read,
    arrived: &[f64],
) -> Vec<f64> {
    let pieces = Piece::of_plan(profile, chunks);
    let rate = f64::from(read.sample_rate);
    let Some(mut live) =
        ggtts_core::planning::LiveHolds::new(&pieces, &profile.stream_rate, profile.balance_rows, alone)
    else {
        return vec![0.0; chunks.len()];
    };
    let mut got = Vec::new();
    for (i, c) in read.chunks.iter().enumerate() {
        let (lead, hold) = live.on_piece(i, arrived[i], (c.span.1 - c.span.0) as f64 / rate);
        if i == 0 {
            got.push(lead);
        }
        if i + 1 < read.chunks.len() {
            got.push(hold);
        }
    }
    got
}

/// End to end on the virtual-clock fake: the batched scheduler draws alone exactly the chunks the planner chose to,
/// under the default objectives and under a tighter start ceiling, so the opening heard is the one predicted; and the
/// holds the read leaves are the ones planned on that same opening. Holds planned on the opening the default objectives
/// would take differ on at least one read here, so holds that took their opening anywhere else would fail.
#[test]
fn the_scheduler_opens_as_the_planner_chose() {
    let mut reads: Vec<(String, Vec<String>)> = vec![
        ("15".into(), vec![SHORT.to_string()]),
        ("59".into(), cut_near(&story()[1..], 59)),
    ];
    for id in ["hk-020-a", "hk-025-c", "hk-030-a", "hk-060-c", "hk-100-b"] {
        let t = size_texts().into_iter().find(|t| t.id == id).unwrap();
        reads.push((t.id, vec![t.text]));
    }
    let mut openings = std::collections::BTreeSet::new();
    let mut differing = 0;
    for ceiling in [10.0, 5.0] {
        let profile = live_with(|o| o.render.max_first_audio_s = Some(ceiling));
        for (label, paragraphs) in &reads {
            let chunks = plan(&profile, paragraphs, profile.story_ceiling).unwrap();
            let (_, p) = live_plan_of(&profile, paragraphs);
            let (_, read, arrived) = render_holds_timed(profile, &chunks, true, true, None, None);
            let (_, read_off) = render_holds(profile, &chunks, false, true);
            // The opener is drawn alone and each later chunk drawn alone as a pass of one row; the first pass of more
            // rows starts at the first chunk not drawn alone.
            let drawn_alone = read
                .batches
                .iter()
                .find(|b| b.len() > 1)
                .map_or(chunks.len(), |b| *b.iter().min().unwrap());
            eprintln!(
                "{label} at {ceiling} s: planned {} alone, the scheduler drew {drawn_alone} alone",
                p.alone
            );
            // A plan of one chunk is drawn on one row however it is opened.
            let expected = if chunks.len() == 1 {
                1
            } else {
                p.alone.min(chunks.len())
            };
            assert_eq!(drawn_alone, expected, "{label} at {ceiling} s");
            openings.insert(p.alone);
            // The holds heard are the ones planned on the scheduler's opening, to the sample.
            let heard = holds_heard(&read, &read_off);
            let planned = holds_planned(&profile, &chunks, p.alone, &read, &arrived);
            let sample = 1.0 / f64::from(read.sample_rate);
            assert_eq!(heard.len(), planned.len(), "{label} at {ceiling} s");
            for (k, (h, w)) in heard.iter().zip(&planned).enumerate() {
                assert!(
                    (h - w).abs() <= sample,
                    "{label} at {ceiling} s, hold {k}: heard {h:.4} s, planned {w:.4} s"
                );
            }
            // The same read's holds, planned on the opening the default objectives take.
            let default_alone = {
                let pieces = Piece::of_plan(&profile, &chunks);
                ggtts_core::planning::playback_alone(
                    &pieces,
                    &profile.stream_rate,
                    profile.balance_rows,
                    &Objectives::DEFAULT,
                )
            };
            let other = holds_planned(&profile, &chunks, default_alone, &read, &arrived);
            if other.iter().zip(&planned).any(|(a, b)| (a - b).abs() > sample) {
                differing += 1;
            }
            eprintln!(
                "{label} at {ceiling} s: held {:.2} s (default objectives' opening {default_alone}: {:.2} s)",
                heard.iter().sum::<f64>(),
                other.iter().sum::<f64>()
            );
        }
    }
    assert!(openings.len() >= 2, "both kinds of opening are exercised: {openings:?}");
    assert!(
        differing >= 1,
        "holds planned on another opening differ somewhere, so the check can fail"
    );
}

fn table_row(label: &str, profile: &Profile, paragraphs: &[String]) -> String {
    let refs: Vec<&str> = paragraphs.iter().map(String::as_str).collect();
    let plan = playback_plan(profile, profile.story_ceiling, &refs).unwrap().unwrap();
    let p = &plan.prediction;
    let pieces = plan.pieces(profile);
    let slow = predict_playback(
        &pieces,
        &profile.stream_rate.slower(ggtts_core::planning::PESSIMISM),
        profile.balance_rows,
        p.alone,
    );
    let lens: Vec<usize> = plan
        .paragraphs
        .iter()
        .flatten()
        .map(|(t, _)| t.chars().count())
        .collect();
    format!(
        "TABLE|{label}|{lens:?}|{}|{:.2}|{:.2}|{:.2}|{:.2}|{:.2}|{:.2}|{:.2}|{:.2}",
        p.alone,
        p.first_audio_s(),
        p.max_gap_s(),
        p.generated_s(),
        p.rtf(),
        slow.first_audio_s(),
        slow.max_gap_s(),
        slow.generated_s(),
        slow.rtf()
    )
}

/// The comparison for #1003: every ladder read and fixture text, planned under the objectives at start ceilings of 8,
/// 10 and 12 s, with first audio, longest gap, generation time and RTF at the rate and at 1.4 times the step times.
#[test]
fn comparison_objectives_on_the_ladder() {
    let mut reads: Vec<(String, Vec<String>)> = ladder8().into_iter().map(|(l, p, _)| (l.to_string(), p)).collect();
    reads.extend(size_texts().into_iter().map(|t| (t.id, vec![t.text])));
    for ceiling in [8.0, 10.0, 12.0] {
        let profile = live_with(|o| o.render.max_first_audio_s = Some(ceiling));
        for (label, paragraphs) in &reads {
            eprintln!("{ceiling}{}", table_row(label, &profile, paragraphs));
        }
    }
}

/// The live plan of each of the 24 size-fixture texts at Qwen3-TTS's rate, and the playback it is predicted to give,
/// as recorded before the cost model was restated in generation steps (#1158): the chunk lengths, the opening, and
/// every predicted time to the bit. A change to the model that is meant to leave Qwen3-TTS's plans alone leaves this
/// file alone. `GGTTS_BLESS=1` rewrites it; the diff is then reviewed.
#[test]
fn the_size_fixtures_live_plans_are_the_recorded_ones() {
    const RECORDED: &str = "tests/fixtures/hk-sizes-live-plans.json";
    let texts: Vec<SizeText> =
        serde_json::from_str(include_str!("../../ggtts-qwen3-tts/fixtures/sizes/hk-sizes.json")).unwrap();
    assert_eq!(texts.len(), 24);
    let opts = live_opts();
    let plans: Vec<serde_json::Value> = texts
        .iter()
        .map(|t| {
            let (chunks, p) = live_plan_at(std::slice::from_ref(&t.text), BATCH_STREAM_RATE, &opts);
            serde_json::json!({
                "id": t.id,
                "chunk_chars": lens(&chunks),
                "alone": p.alone,
                "ready_s": p.ready_s,
                "start_s": p.start_s,
                "gap_s": p.gap_s,
                "start_hold_s": p.start_hold_s,
                "holds_s": p.holds_s,
                "pessimistic_max_gap_s": p.pessimistic_max_gap_s,
                "pessimistic_first_audio_s": p.pessimistic_first_audio_s,
                "audio_s": p.audio_s,
                "end_s": p.end_s,
            })
        })
        .collect();
    let now = serde_json::to_string_pretty(&plans).unwrap() + "\n";
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(RECORDED);
    if std::env::var_os("GGTTS_BLESS").is_some() {
        std::fs::write(&path, &now).unwrap();
    }
    let recorded = std::fs::read_to_string(&path).unwrap_or_default().replace("\r\n", "\n");
    assert!(
        recorded == now,
        "{RECORDED} is not the live plans of the size fixture: a plan or a predicted time changed. If that is meant, \
         run the test with GGTTS_BLESS=1 and review the diff"
    );
}

/// Three pieces of ten characters, a pause after each, a hold allowed at each mark.
fn three_pieces() -> Vec<Piece> {
    vec![
        Piece {
            chars: 10,
            pause_s: 0.3,
            hold_cap_s: 0.8,
        };
        3
    ]
}

/// A rate in round numbers: a step makes 0.1 s of audio and costs `step_s` alone or in a pass.
fn round_rate(step_s: f64) -> StreamRate {
    StreamRate {
        edge_steps: 10.0,
        steps_per_char: 3.0,
        step_audio_s: 0.1,
        kept_edge_s: 0.0,
        chunk_s: 0.0,
        solo_step_s: step_s,
        pass_step_s: step_s,
        row_step_s: 0.0,
        kv_step_s: 0.0,
        decode_s_per_audio_s: 0.0,
    }
}

/// #1158: a decoder that shares the generator's processor costs time generation waits for. Each chunk's arrival
/// moves out by its own decode and by that of every chunk decoded before it; a decoder with no cost changes nothing.
#[test]
fn a_decode_cost_delays_each_piece_by_the_decodes_before_it() {
    let pieces = three_pieces();
    let free = round_rate(0.05);
    let costly = StreamRate {
        decode_s_per_audio_s: 0.25,
        ..free
    };
    // Each chunk is 40 steps, 4 s of generated audio: a second of decode.
    assert!((costly.decode_s(costly.steps(10)) - 1.0).abs() < 1e-12);
    assert_eq!(free.decode_s(free.steps(10)), 0.0);
    // Drawn one after another, alone: piece i waits for i + 1 decodes.
    let (a, b) = (
        predict_playback(&pieces, &free, 1, 3),
        predict_playback(&pieces, &costly, 1, 3),
    );
    for i in 0..3 {
        let late = b.ready_s[i] - a.ready_s[i];
        assert!((late - (i + 1) as f64).abs() < 1e-9, "piece {i} is {late} s later");
    }
    // Drawn together in one pass of three rows: all finish on the same step, and are decoded in row order.
    let (a, b) = (
        predict_playback(&pieces, &free, 3, 0),
        predict_playback(&pieces, &costly, 3, 0),
    );
    assert!((b.ready_s[0] - a.ready_s[0] - 1.0).abs() < 1e-9);
    assert!((b.ready_s[2] - a.ready_s[2] - 3.0).abs() < 1e-9);
    assert!(b.first_audio_s() > a.first_audio_s());
    assert!(b.rtf() > a.rtf());
    // The live plan is made against it: a plan chosen with the decode counted is predicted to start later.
    let text = vec!["今日天氣好好，我哋一齊去公園散步啦。公園入面有好多人，有啲喺度跑步，有啲喺度打太極。".to_string()];
    let (_, quick) = live_plan_at(&text, BATCH_STREAM_RATE, &live_opts());
    let (_, slow) = live_plan_at(
        &text,
        StreamRate {
            decode_s_per_audio_s: 0.25,
            ..BATCH_STREAM_RATE
        },
        &live_opts(),
    );
    assert!(slow.first_audio_s() > quick.first_audio_s());
    assert!(slow.generated_s() > quick.generated_s());
}

#[test]
fn the_decode_term_is_part_of_a_usable_rate_and_slows_with_it() {
    let rate = StreamRate {
        decode_s_per_audio_s: 0.2,
        ..round_rate(0.05)
    };
    assert!(rate.is_known());
    assert!((rate.slower(1.5).decode_s_per_audio_s - 0.3).abs() < 1e-12);
    for bad in [-0.1, f64::NAN, f64::INFINITY] {
        let rate = StreamRate {
            decode_s_per_audio_s: bad,
            ..rate
        };
        assert!(!rate.is_known(), "a decode cost of {bad} is no rate");
    }
    // Qwen3-TTS's decoder runs beside generation: no decode term, so its plans are the ones it had.
    assert_eq!(BATCH_STREAM_RATE.decode_s_per_audio_s, 0.0);
    // A flow engine's step is its language model's step and the solver's evaluations.
    assert!((flow_step_s(0.01, 0.006, 20) - 0.13).abs() < 1e-12);
    assert!(flow_step_s(0.01, 0.006, 10) < flow_step_s(0.01, 0.006, 20));
}

/// #1158: a first chunk is handed to the output as it is made only when the rate predicts no silence over the
/// objective, at the rate and at `PESSIMISM` times the step times.
#[test]
fn frame_streaming_fits_a_rate_faster_than_playback_and_not_a_slower_one() {
    let pieces = three_pieces();
    let objectives = Objectives::DEFAULT;
    // Five times faster than playback: nothing is ever late.
    let fast = round_rate(0.02);
    assert_eq!(frame_stream_gap_s(&pieces, &fast, 4), 0.0);
    assert!(frame_stream_fits(&pieces, &fast, 4, &objectives));
    // A fifth slower than playback: 39 steps each fall 20 ms behind in the first chunk, and the later chunks, which
    // nothing holds for, come later still.
    let slow = round_rate(0.12);
    assert!(frame_stream_gap_s(&pieces, &slow, 4) > 0.78);
    assert!(!frame_stream_fits(&pieces, &slow, 4, &objectives));
    // Just ahead of playback at the rate, behind at the slower one a plan is also scored at: not picked.
    let fragile = round_rate(0.09);
    assert_eq!(frame_stream_gap_s(&pieces[..1], &fragile, 4), 0.0);
    assert!(!frame_stream_fits(&pieces[..1], &fragile, 4, &objectives));
    // A decoder that shares the processor counts against each step.
    let decoding = StreamRate {
        decode_s_per_audio_s: 0.9,
        ..fast
    };
    assert!(!frame_stream_fits(&pieces, &decoding, 4, &objectives));
    // A wider objective takes what a narrower one refuses; no rate fits nothing.
    let patient = Objectives {
        max_gap_s: 60.0,
        ..objectives
    };
    assert!(frame_stream_fits(&pieces, &slow, 4, &patient));
    assert!(!frame_stream_fits(&pieces, &StreamRate::UNKNOWN, 4, &patient));
    // Qwen3-TTS on the phone its rate was fitted on: a step costs more than the 80 ms it plays, so by chunk.
    assert!(!frame_stream_fits(&pieces, &BATCH_STREAM_RATE, 4, &objectives));
}

#[test]
fn losing_a_rate_or_batching_retracts_live_holds_and_restoring_both_recovers_them() {
    let mut opts = live_opts();
    let mut profile = LIVE_HOLDS;
    let plan = |o: &Options, p: &Profile| o.chunk_profile_for(p, PlanningMode::Playback);
    let original = plan(&opts, &profile);
    assert!(original.hold_clause_s > 0.0 && original.hold_sentence_s > 0.0);
    let unit = opts.render.stream_unit.clone();
    for (known, batch) in [(false, true), (true, false), (false, false)] {
        profile.stream_rate = if known { LIVE.stream_rate } else { StreamRate::UNKNOWN };
        opts.render.stream_unit = if batch { unit.clone() } else { "frame_all".into() };
        let fallback = plan(&opts, &profile);
        assert_eq!(fallback.stream_rate, StreamRate::UNKNOWN);
        assert_eq!((fallback.hold_clause_s, fallback.hold_sentence_s), (0.0, 0.0));
    }
    opts.render.stream_unit = unit;
    profile.stream_rate = LIVE.stream_rate;
    assert_eq!(plan(&opts, &profile), original);
}
