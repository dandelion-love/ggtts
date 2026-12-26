//! #1391 AC6: one loaded engine reads one text in one language and the next in another (`render.read_language`), through
//! every way into a render. On the latent engine, whose languages each draw their own frames, a read in a language is
//! the read of an engine loaded in it, and a read that gives none is in the load's own language, whatever was read
//! before it and however that ended.

use ggtts_core::audio::{Judgement, Verdict};
use ggtts_core::cancel::{CancelOutcome, CancelSignal};
use ggtts_core::capabilities::Capabilities;
use ggtts_core::engine::{
    ChunkRequest, DecodeContract, DecodeRequest, Engine, EngineError, EngineInfo, Generated, Pcm, Split, UnitFormat,
};
use ggtts_core::hooks::Hooks;
use ggtts_core::incremental::render_incremental;
use ggtts_core::options::LANGUAGES;
use ggtts_core::pipeline::{
    exact, plan_story, render_chunk, render_kept_plan, render_plan, BoundaryStreamEvent, DurationJudge, Judge,
    Observers, Output, RenderError, RenderOptions, StorySeeds, StreamEvidencePiece, StreamMode, StreamPiece,
};
use ggtts_core::planning::PlanningChoice;
use ggtts_core::profile::Profile;
use ggtts_core::trace::{self, emit_header, Header, NullEvents, Recorder};
use ggtts_fake::latent::LatentFake;
use ggtts_fake::{listed_language, FakeEngine};

const PARAS: [&str; 3] = [
    "今日天氣好好，我哋去公園。",
    "公園入面有好多人喺度跑步。",
    "行咗一陣，我哋坐低飲杯茶。",
];

/// How a front end asks for a read, and what it takes from it.
#[derive(Clone, Copy, Debug)]
enum Out {
    Whole,
    Stream(StreamMode),
    Boundaries,
    Evidence,
}

/// A way into a render: every public one, through each scheduler, stream unit and batched decode.
#[derive(Clone, Copy, Debug)]
enum Way {
    /// `render_plan`: the scheduler, the stream unit, the batched decode and the output.
    Plan(&'static str, &'static str, &'static str, Out),
    /// One chunk at an exact seed.
    OneChunk,
    /// `render_kept_plan`, as a resumable export keeps each chunk.
    Kept(&'static str),
    /// `render_chunk` once a chunk, as a book renders.
    Chunks,
    /// `render_incremental`, planning as it goes.
    Incremental(&'static str),
}

fn ways() -> Vec<Way> {
    let raw = Out::Stream(StreamMode::Raw);
    let levelled = Out::Stream(StreamMode::Levelled { hold_s: 1.0 });
    let mut ways = vec![Way::OneChunk, Way::Chunks];
    for scheduler in ["sequential", "overlapped", "batched", "auto"] {
        for out in [Out::Whole, raw, levelled, Out::Boundaries, Out::Evidence] {
            ways.push(Way::Plan(scheduler, "chunk", "auto", out));
        }
    }
    ways.push(Way::Plan("batched", "chunk", "whole", Out::Whole));
    ways.push(Way::Plan("batched", "chunk", "carried", raw));
    for (scheduler, unit) in [
        ("sequential", "frame"),
        ("overlapped", "frame"),
        ("auto", "frame"),
        ("sequential", "frame_all"),
        ("auto", "auto"),
    ] {
        ways.push(Way::Plan(scheduler, unit, "auto", raw));
    }
    ways.push(Way::Plan("sequential", "frame_all", "auto", Out::Boundaries));
    ways.extend(["sequential", "overlapped", "auto"].map(Way::Kept));
    ways.extend(["sequential", "batched", "auto"].map(Way::Incremental));
    ways
}

/// What stops a read before its end.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Stops {
    Never,
    /// The sink refuses its first piece.
    AtTheFirstPiece,
    /// The cancel signal is raised as the first piece is handed over.
    Cancelled,
}

/// The duration judge, but the first draw of one chunk is rejected, so every read of the story holds a redraw.
#[derive(Default)]
struct RejectOneDraw(bool);

impl Judge for RejectOneDraw {
    fn judge(&mut self, profile: &Profile, samples: &[f32], sample_rate: u32, text: &str) -> Judgement {
        let judged = DurationJudge.judge(profile, samples, sample_rate, text);
        if text == PARAS[1] && !std::mem::replace(&mut self.0, true) {
            return Judgement {
                verdict: Some(Verdict::Silent),
                ..judged
            };
        }
        judged
    }
}

/// Everything a front end hears of one read, in the language asked for.
fn hear_until(e: &mut dyn Engine, way: Way, language: Option<&str>, stops: Stops) -> Result<Vec<f32>, RenderError> {
    let profile = *e.profile();
    let mut opts = RenderOptions::for_profile(&profile);
    opts.read_language = language.map(String::from);
    opts.redraw = 1;
    let seeds = StorySeeds {
        story_id: "read-language",
        salt: "",
    };
    let signal = CancelSignal::new();
    let (mut events, mut hooks) = (NullEvents, Hooks::new());
    let mut obs = Observers::new(&mut events, &mut hooks);
    if stops == Stops::Cancelled {
        obs = obs.with_cancel(&signal);
    }
    let judge = &mut RejectOneDraw::default();
    let paragraphs: Vec<String> = PARAS.iter().map(|p| p.to_string()).collect();
    let chunks = plan_story(&profile, &paragraphs).unwrap();
    let mut heard: Vec<f32> = Vec::new();
    let mut hear = |samples: &[f32]| match stops {
        Stops::Never => {
            heard.extend_from_slice(samples);
            Ok(())
        }
        Stops::AtTheFirstPiece => Err("enough".to_string()),
        Stops::Cancelled => {
            signal.cancel();
            Ok(())
        }
    };
    match way {
        Way::Plan(scheduler, unit, decode, out) => {
            opts.scheduler = scheduler.into();
            opts.stream_unit = unit.into();
            opts.batch_decode = decode.into();
            let mut plain = |p: StreamPiece<'_>| hear(p.samples);
            let read = match out {
                Out::Whole => render_plan(e, &chunks, &seeds, judge, &opts, &mut obs, Output::Whole),
                Out::Stream(level) => {
                    let output = Output::Stream {
                        sink: &mut plain,
                        level,
                    };
                    render_plan(e, &chunks, &seeds, judge, &opts, &mut obs, output)
                }
                Out::Boundaries => {
                    let mut sink = |b: BoundaryStreamEvent<'_>| match b {
                        BoundaryStreamEvent::Pcm { samples, .. } => hear(samples),
                        BoundaryStreamEvent::ChunkComplete { .. } => Ok(()),
                    };
                    let output = Output::StreamBoundaries { sink: &mut sink };
                    render_plan(e, &chunks, &seeds, judge, &opts, &mut obs, output)
                }
                Out::Evidence => {
                    let mut sink = |p: StreamEvidencePiece<'_>| hear(p.samples);
                    let output = Output::StreamEvidence {
                        sink: &mut sink,
                        level: StreamMode::Raw,
                    };
                    render_plan(e, &chunks, &seeds, judge, &opts, &mut obs, output)
                }
            }?;
            heard.extend(read.samples);
        }
        Way::OneChunk => {
            exact::options(&mut opts);
            let chunks = exact::chunks(PARAS[0]).unwrap();
            let read = render_plan(e, &chunks, &exact::seeds(3), judge, &opts, &mut obs, Output::Whole)?;
            heard.extend(read.samples);
        }
        Way::Kept(scheduler) => {
            opts.scheduler = scheduler.into();
            render_kept_plan(e, &chunks, &seeds, judge, &opts, &mut obs, &mut |_, kept| {
                hear(&kept.samples)
            })?;
        }
        Way::Chunks => {
            for (i, chunk) in chunks.iter().enumerate() {
                let kept = render_chunk(e, &chunk.text, i, &seeds, judge, &opts, &mut obs)?;
                hear(&kept.samples).map_err(RenderError::Sink)?;
            }
        }
        Way::Incremental(scheduler) => {
            opts.scheduler = scheduler.into();
            let mut planned = false;
            let mut choose = |_| {
                planned = true;
                PlanningChoice {
                    ceiling: profile.story_ceiling,
                    opening_ceiling: None,
                }
            };
            let mut sink = |b: BoundaryStreamEvent<'_>| match b {
                BoundaryStreamEvent::Pcm { samples, .. } => hear(samples),
                BoundaryStreamEvent::ChunkComplete { .. } => Ok(()),
            };
            let text = PARAS.join("\n");
            let read = render_incremental(
                e,
                &text,
                &profile,
                &seeds,
                judge,
                &opts,
                &mut obs,
                &mut choose,
                &mut sink,
            );
            if matches!(read, Err(RenderError::Refused(_))) {
                assert!(!planned, "{way:?}: a refused read took its text in first");
            }
            read?;
        }
    }
    assert!(!heard.is_empty(), "{way:?}: nothing was heard");
    Ok(heard)
}

fn hear(e: &mut dyn Engine, way: Way, language: Option<&str>) -> Vec<f32> {
    hear_until(e, way, language, Stops::Never).unwrap_or_else(|r| panic!("{way:?} in {language:?}: {r}"))
}

/// The latent engine loaded in a language.
fn loaded(language: Option<&str>) -> LatentFake {
    LatentFake::new(3).carried().language(listed_language(language))
}

/// Whether one loaded engine reads each of `languages` through `way` as an engine loaded in it does, and goes back to
/// its own language when a read gives none. `load` is the engine under test; what it should say is [`loaded`]'s.
fn reads_each_language(
    way: Way,
    languages: &[&str],
    load: &dyn Fn(Option<&str>) -> Box<dyn Engine>,
) -> Result<(), String> {
    let fresh: Vec<(&str, Vec<f32>)> = languages
        .iter()
        .map(|l| (*l, hear(&mut loaded(Some(l)), way, None)))
        .collect();
    for (i, (a, x)) in fresh.iter().enumerate() {
        for (b, y) in &fresh[..i] {
            assert!(x != y, "{way:?}: {a} and {b} sound alike, so this shows nothing");
        }
    }
    let of = |l: &str| &fresh.iter().find(|(f, _)| *f == l).unwrap().1;
    // An unset load is in zh, and one that names a language is in that one.
    for (load_language, own) in [(None, "zh"), (Some("cmn"), "cmn")] {
        let mut e = load(load_language);
        let mut say = |asked: Option<&str>, want: &str, after: &str| {
            if hear(e.as_mut(), way, asked) == *of(want) {
                return Ok(());
            }
            Err(format!(
                "{way:?}: loaded in {own}, a read in {asked:?} after {after} is not in {want}"
            ))
        };
        for l in languages {
            say(Some(l), l, "one in the load's")?;
            say(None, own, &format!("one in {l}"))?;
        }
        // And from one language straight to the next.
        say(Some("yue"), "yue", "one in the load's")?;
        say(Some("cmn"), "cmn", "one in yue")?;
        say(Some("yue"), "yue", "one in cmn")?;
    }
    Ok(())
}

/// The languages every way is read in. Every value of the option is read in through [`Way::Chunks`].
const FEW: [&str; 4] = ["auto", "zh", "yue", "cmn"];

#[test]
fn a_loaded_engine_reads_each_language_as_a_load_in_it_would() {
    for way in ways() {
        reads_each_language(way, &FEW, &|l| Box::new(loaded(l))).unwrap();
    }
    reads_each_language(Way::Chunks, LANGUAGES, &|l| Box::new(loaded(l))).unwrap();
    // Each read of the story draws one chunk twice, so a redraw is in the read's language too. A stream of every chunk
    // by frame has handed the first draw on before it is judged, so it keeps it.
    for way in ways() {
        let mut e = loaded(None);
        hear(&mut e, way, Some("cmn"));
        let draws = e.generator.calls.iter().filter(|(text, _)| text == PARAS[1]).count();
        let want = match way {
            Way::OneChunk => 0,
            Way::Plan(_, "frame_all", ..) => 1,
            _ => 2,
        };
        assert_eq!(draws, want, "{way:?}");
    }
}

/// A read that ends early leaves nothing of its language behind: stopped by its listener, cancelled, refused for its
/// language, or refused for something else.
#[test]
fn an_abandoned_read_does_not_choose_the_next_reads_language() {
    for way in ways() {
        for own in ["zh", "cmn"] {
            let (native, yue) = (
                hear(&mut loaded(Some(own)), way, None),
                hear(&mut loaded(Some("yue")), way, None),
            );
            let mut e = loaded(Some(own));
            for stops in [Stops::AtTheFirstPiece, Stops::Cancelled] {
                // A read handed back whole has no piece to stop at.
                let whole = matches!(way, Way::OneChunk | Way::Plan(_, _, _, Out::Whole));
                let ended = hear_until(&mut e, way, Some("en"), stops);
                match (whole, ended) {
                    (true, Ok(_)) | (false, Err(RenderError::Sink(_) | RenderError::Stopped)) => {}
                    (_, ended) => panic!("{way:?} {stops:?}: {ended:?}"),
                }
                assert!(hear(&mut e, way, None) == native, "{way:?}: after {stops:?}");
            }
            let refused = hear_until(&mut e, way, Some("klingon"), Stops::Never);
            assert!(matches!(refused, Err(RenderError::Refused(_))), "{way:?}");
            assert!(hear(&mut e, way, None) == native, "{way:?}: after a refused language");

            let mut opts = RenderOptions::for_profile(e.profile());
            opts.read_language = Some("en".into());
            opts.scheduler = "no-such-scheduler".into();
            let (mut events, mut hooks) = (NullEvents, Hooks::new());
            let obs = &mut Observers::new(&mut events, &mut hooks);
            let seeds = &exact::seeds(3);
            assert!(render_chunk(&mut e, PARAS[0], 0, seeds, &mut DurationJudge, &opts, obs).is_err());
            assert!(hear(&mut e, way, None) == native, "{way:?}: after another refusal");
            assert!(hear(&mut e, way, Some("yue")) == yue, "{way:?}: and the next language");
        }
    }
}

/// A refusal is the option's, comes before anything is drawn or planned, and leaves the engine as it was.
#[test]
fn a_refused_language_draws_nothing() {
    let mut without = 0;
    for way in ways() {
        let mut e = loaded(None);
        match hear_until(&mut e, way, Some("klingon"), Stops::Never) {
            Err(RenderError::Refused(r)) => {
                assert_eq!(
                    (r.key.as_str(), r.message.as_str()),
                    ("render.read_language", "unknown language: klingon"),
                    "{way:?}"
                );
            }
            other => panic!("{way:?}: {other:?}"),
        }
        assert!(
            e.generator.calls.is_empty(),
            "{way:?}: drew {:?}",
            e.generator.calls.len()
        );
        assert!(e.generator.batches.is_empty(), "{way:?}");

        // An engine that takes no language says so, by name, and still reads one that is not given.
        if hear_until(&mut FakeEngine::default(), way, None, Stops::Never).is_err() {
            continue; // The fake engine has no such way.
        }
        without += 1;
        let mut e = FakeEngine::default();
        match hear_until(&mut e, way, Some("cmn"), Stops::Never) {
            Err(RenderError::Refused(r)) => {
                assert_eq!(r.key, "render.read_language", "{way:?}");
                assert_eq!(
                    r.message, "the fake engine takes no language for a read, so it cannot read in cmn",
                    "{way:?}"
                );
            }
            other => panic!("{way:?}: {other:?}"),
        }
        assert!(e.calls.is_empty(), "{way:?}: drew before refusing");
        hear(&mut e, way, None);
    }
    assert!(
        without > 10,
        "only {without} ways were read on the engine with no language"
    );
}

/// Faults an engine's `read_in` could have.
#[derive(Clone, Copy, Debug)]
enum Fault {
    /// A read that gives no language is left in the last one's.
    IgnoresNone,
    /// A read that gives no language is in the option's default, not the load's.
    ForgetsTheLoad,
    /// The language asked for is dropped.
    DropsTheValue,
    /// `cmn` is taken for `zh`.
    TakesCmnForZh,
    /// `yue` and `cmn` change places.
    SwapsYueAndCmn,
}

struct Faulty(LatentFake, Fault);

impl Engine for Faulty {
    fn info(&self) -> &EngineInfo {
        self.0.info()
    }
    fn profile(&self) -> &Profile {
        self.0.profile()
    }
    fn unit_format(&self) -> Option<UnitFormat> {
        self.0.unit_format()
    }
    fn capabilities(&self) -> Capabilities {
        self.0.capabilities()
    }
    fn read_in(&mut self, language: Option<&str>) -> Result<(), String> {
        let language = match (self.1, language) {
            (Fault::IgnoresNone, None) => return Ok(()),
            (Fault::ForgetsTheLoad, None) => Some("zh"),
            (Fault::DropsTheValue, _) => None,
            (Fault::TakesCmnForZh, Some("cmn")) => Some("zh"),
            (Fault::SwapsYueAndCmn, Some("cmn")) => Some("yue"),
            (Fault::SwapsYueAndCmn, Some("yue")) => Some("cmn"),
            (_, as_asked) => as_asked,
        };
        self.0.read_in(language)
    }
    fn generate(&mut self, req: &ChunkRequest<'_>) -> Result<Generated, EngineError> {
        self.0.generate(req)
    }
    fn supports_cancellation(&self) -> bool {
        self.0.supports_cancellation()
    }
    fn generate_cancellable(
        &mut self,
        req: &ChunkRequest<'_>,
        signal: &CancelSignal,
    ) -> Result<CancelOutcome<Generated>, EngineError> {
        self.0.generate_cancellable(req, signal)
    }
    fn decode(&mut self, req: &DecodeRequest<'_>) -> Result<Pcm, EngineError> {
        self.0.decode(req)
    }
    fn decode_contract(&mut self) -> DecodeContract {
        self.0.decode_contract()
    }
    fn split(&mut self) -> Option<Split<'_>> {
        self.0.split()
    }
}

/// The check above fails on each planted fault, at the read that is wrong.
#[test]
fn an_engine_that_loses_a_reads_language_fails() {
    let ways = [
        Way::Chunks,
        Way::Plan("sequential", "chunk", "auto", Out::Whole),
        Way::Plan("batched", "chunk", "auto", Out::Whole),
        Way::Incremental("batched"),
    ];
    for way in ways {
        for (fault, wrong) in [
            (
                Fault::IgnoresNone,
                "loaded in zh, a read in None after one in auto is not in zh",
            ),
            (
                Fault::ForgetsTheLoad,
                "loaded in cmn, a read in None after one in auto is not in cmn",
            ),
            (
                Fault::DropsTheValue,
                "loaded in zh, a read in Some(\"auto\") after one in the load's is not in auto",
            ),
            (
                Fault::TakesCmnForZh,
                "loaded in zh, a read in Some(\"cmn\") after one in the load's is not in cmn",
            ),
            (
                Fault::SwapsYueAndCmn,
                "loaded in zh, a read in Some(\"yue\") after one in the load's is not in yue",
            ),
        ] {
            let e =
                reads_each_language(way, &FEW, &|l| Box::new(Faulty(loaded(l), fault))).expect_err("a planted fault");
            assert_eq!(e, format!("{way:?}: {wrong}"), "{fault:?}");
        }
    }
}

/// A trace of a read in another language than the load's replays in that language, with no mismatch. Replayed without
/// it, the same trace does not.
#[test]
fn a_trace_replays_in_the_language_of_its_read() {
    let mut e = loaded(None);
    let chunks = plan_story(e.profile(), &PARAS.map(String::from)).unwrap();
    let mut opts = RenderOptions::for_profile(e.profile());
    opts.scheduler = "sequential".into();
    opts.read_language = Some("cmn".into());
    let mut header = Header::for_engine(&e, 1);
    header.read_language.clone_from(&opts.read_language);
    let mut rec = Recorder::new(1);
    emit_header(&mut rec, &header);
    let seeds = StorySeeds {
        story_id: "read-language",
        salt: "",
    };
    let mut hooks = Hooks::new();
    let obs = &mut Observers::new(&mut rec, &mut hooks);
    render_plan(&mut e, &chunks, &seeds, &mut DurationJudge, &opts, obs, Output::Whole).unwrap();
    let mut lines = trace::parse(&rec.to_jsonl()).unwrap();
    assert_eq!(lines[0]["read_language"], "cmn");
    // On the engine that read it, on a fresh one, and on one that has read another language since.
    let mut since = loaded(None);
    hear(&mut since, Way::Chunks, Some("yue"));
    for e in [&mut e, &mut loaded(None), &mut since] {
        let report = trace::replay(e, &lines).unwrap();
        assert_eq!(report.mismatch, None);
        assert_eq!(report.draws, PARAS.len());
    }
    lines[0].remove("read_language");
    let report = trace::replay(&mut loaded(None), &lines).unwrap();
    assert!(
        report.mismatch.is_some(),
        "a trace in cmn replayed in the load's language"
    );
    // The replay of a language the engine does not have is refused with its reason.
    lines[0].insert("read_language".into(), "klingon".into());
    let e = trace::replay(&mut loaded(None), &lines).unwrap_err().to_string();
    assert_eq!(e, "render.read_language: unknown language: klingon");
}
