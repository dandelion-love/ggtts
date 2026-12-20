//! The engine's halves and the chunk scheduler on the fake engine: `render_plan` runs through `Sequential` by
//! default and gives the read `render_plan_with` gives with `Sequential` named; a scheduler `render_plan_with` is
//! handed is the one that runs; an engine that does not split is driven whole, and one that does is driven through its
//! own halves, with the same read either way.

mod common;

use std::cell::RefCell;
use std::rc::Rc;

use ggtts_core::cancel::{CancelOutcome, CancelSignal};
use ggtts_core::engine::{
    ChunkDecoder, ChunkGenerator, ChunkRequest, Engine, EngineError, EngineInfo, Generated, Halves, Pcm, Split,
};
use ggtts_core::hooks::Hooks;
use ggtts_core::pipeline::{
    render_plan, render_plan_with, DurationJudge, Keep, Observers, Output, Read, RenderError, Scheduler, Sequential,
    StorySeeds, Work,
};
use ggtts_core::profile::Profile;
use ggtts_core::trace::{Events, NullEvents};
use ggtts_fake::FakeEngine;

fn bits(s: &[f32]) -> Vec<u32> {
    s.iter().map(|x| x.to_bits()).collect()
}

fn same_read(a: &Read, b: &Read, what: &str) {
    assert_eq!(bits(&a.samples), bits(&b.samples), "{what}: samples");
    assert_eq!(a.sample_rate, b.sample_rate, "{what}: rate");
    assert_eq!(a.chunks, b.chunks, "{what}: chunk records");
    assert_eq!(a.gain, b.gain, "{what}: gain");
    assert_eq!(a.frames_generated, b.frames_generated, "{what}: frames");
}

/// Render `case` on `engine` through `scheduler`, or through `render_plan`'s default when it is `None`.
fn render(case: &common::Case, engine: &mut dyn Engine, scheduler: Option<&mut dyn Scheduler>) -> Read {
    let fake = case.engine();
    let (chunks, opts) = (case.chunks(&fake), case.opts(&fake));
    let seeds = StorySeeds {
        story_id: &case.story_id,
        salt: &opts.seed_salt,
    };
    let (mut events, mut hooks) = (NullEvents, Hooks::new());
    let obs = &mut Observers::new(&mut events, &mut hooks);
    match scheduler {
        Some(s) => render_plan_with(
            s,
            engine,
            &chunks,
            &seeds,
            &mut DurationJudge,
            &opts,
            obs,
            Output::Whole,
        ),
        None => render_plan(engine, &chunks, &seeds, &mut DurationJudge, &opts, obs, Output::Whole),
    }
    .unwrap()
}

/// AC2: the default scheduler is `Sequential`, and a render through it named explicitly is the default render, for
/// every recorded case.
#[test]
fn the_default_scheduler_is_sequential_and_renders_the_same_plan() {
    assert_eq!(Sequential.name(), "sequential");
    assert_eq!(
        <Sequential as Default>::default(),
        Sequential,
        "Sequential is the Default scheduler"
    );
    for case in common::cases() {
        let default = render(&case, &mut case.engine(), None);
        let named = render(&case, &mut case.engine(), Some(&mut Sequential));
        same_read(&default, &named, &case.id);
        assert!(!default.samples.is_empty(), "{}: the case renders audio", case.id);
    }
}

/// Counts the chunks a scheduler ran, so a test can tell it was the one used.
struct Counting {
    inner: Sequential,
    chunks: usize,
    split: Option<bool>,
}

impl Scheduler for Counting {
    fn name(&self) -> &'static str {
        "counting"
    }
    fn run<'o>(&mut self, work: &mut Work<'_, 'o>, keep: &mut Keep<'_, 'o>) -> Result<(), RenderError> {
        self.chunks = work.len();
        self.split = Some(work.is_split());
        self.inner.run(work, keep)
    }
}

/// `render_plan_with` runs the scheduler it is given, over every chunk of the plan.
#[test]
fn render_plan_with_runs_the_scheduler_it_is_given() {
    let case = &common::cases()[0];
    let mut counting = Counting {
        inner: Sequential,
        chunks: 0,
        split: None,
    };
    let read = render(case, &mut case.engine(), Some(&mut counting));
    assert_eq!(counting.chunks, read.chunks.len());
    assert!(counting.chunks > 0);
    assert_eq!(
        counting.split,
        Some(false),
        "the fake engine does not split, so it is driven whole"
    );
}

/// The fake engine as an engine that hands out its halves as two separate fields. The fake decodes only codes it has
/// just generated, so both halves reach one fake through a shared cell; the halves themselves are disjoint borrows,
/// as Qwen3-TTS's are.
struct Halved {
    whole: FakeEngine,
    generator: FakeGenerator,
    decoder: FakeDecoder,
}

struct FakeGenerator(Rc<RefCell<FakeEngine>>);
struct FakeDecoder(Rc<RefCell<FakeEngine>>);

impl ChunkGenerator for FakeGenerator {
    fn family(&self) -> &str {
        "fake"
    }
    fn generate(&mut self, req: &ChunkRequest<'_>) -> Result<Generated, EngineError> {
        self.0.borrow_mut().generate(req)
    }
    fn supports_cancellation(&self) -> bool {
        self.0.borrow().supports_cancellation()
    }
    fn generate_cancellable(
        &mut self,
        req: &ChunkRequest<'_>,
        signal: &CancelSignal,
    ) -> Result<CancelOutcome<Generated>, EngineError> {
        self.0.borrow_mut().generate_cancellable(req, signal)
    }
    fn generate_traced(&mut self, req: &ChunkRequest<'_>, events: &mut dyn Events) -> Result<Generated, EngineError> {
        self.0.borrow_mut().generate_traced(req, events)
    }
    fn generate_hooked(
        &mut self,
        req: &ChunkRequest<'_>,
        events: &mut dyn Events,
        hooks: &mut Hooks,
    ) -> Result<Generated, EngineError> {
        self.0.borrow_mut().generate_hooked(req, events, hooks)
    }
}

impl ChunkDecoder for FakeDecoder {
    fn decode(&mut self, req: &ggtts_core::engine::DecodeRequest<'_>) -> Result<Pcm, EngineError> {
        self.0.borrow_mut().decode(req)
    }
}

/// Every whole-engine method fails, so a render that reached one instead of the halves would be caught.
impl Engine for Halved {
    fn info(&self) -> &EngineInfo {
        self.whole.info()
    }
    fn profile(&self) -> &Profile {
        self.whole.profile()
    }
    fn capabilities(&self) -> ggtts_core::capabilities::Capabilities {
        self.whole.capabilities()
    }
    fn generate(&mut self, _req: &ChunkRequest<'_>) -> Result<Generated, EngineError> {
        Err(EngineError(
            "generate on the whole engine, not its generator half".into(),
        ))
    }
    fn generate_hooked(
        &mut self,
        _req: &ChunkRequest<'_>,
        _events: &mut dyn Events,
        _hooks: &mut Hooks,
    ) -> Result<Generated, EngineError> {
        Err(EngineError(
            "generate_hooked on the whole engine, not its generator half".into(),
        ))
    }
    fn decode(&mut self, _codes: &ggtts_core::engine::DecodeRequest<'_>) -> Result<Pcm, EngineError> {
        Err(EngineError("decode on the whole engine, not its decoder half".into()))
    }
    fn split(&mut self) -> Option<Split<'_>> {
        Some(Split {
            generator: &mut self.generator,
            decoder: &mut self.decoder,
        })
    }
}

/// An engine that splits is driven through its own halves, and the read is the read of the same engine driven whole.
#[test]
fn a_split_engine_renders_through_its_halves_as_the_whole_engine_does() {
    for case in common::cases() {
        let whole = render(&case, &mut case.engine(), None);
        let shared = Rc::new(RefCell::new(case.engine()));
        let mut halved = Halved {
            whole: case.engine(),
            generator: FakeGenerator(shared.clone()),
            decoder: FakeDecoder(shared),
        };
        assert!(Halves::of(&mut halved).is_split());
        let mut counting = Counting {
            inner: Sequential,
            chunks: 0,
            split: None,
        };
        let split = render(&case, &mut halved, Some(&mut counting));
        assert_eq!(counting.split, Some(true), "{}: driven through its halves", case.id);
        same_read(&whole, &split, &case.id);
    }
}

/// An engine that does not split is joined: its halves are its own generate and decode, call for call.
#[test]
fn an_engine_that_does_not_split_is_its_own_halves() {
    let case = &common::cases()[0];
    let mut engine = case.engine();
    let mut reference = case.engine();
    let chunks = case.chunks(&engine);
    let req = ChunkRequest {
        text: &chunks[0].text,
        seed: 7,
        chunk: 0,
        draw: 0,
        instruction: None,
        steer: None,
        reference: None,
    };
    let want = reference.generate(&req).unwrap();
    let want_pcm = reference
        .decode(&ggtts_core::engine::DecodeRequest::new(&want.units, 0))
        .unwrap();
    let mut halves = Halves::of(&mut engine);
    assert!(!halves.is_split());
    assert_eq!(halves.generator().family(), "fake");
    let got = halves.generator().generate(&req).unwrap();
    assert_eq!(got, want);
    let pcm = halves
        .decoder()
        .decode(&ggtts_core::engine::DecodeRequest::new(&got.units, 0))
        .unwrap();
    assert_eq!(bits(&pcm.samples), bits(&want_pcm.samples));
    assert_eq!(pcm.sample_rate, want_pcm.sample_rate);
}

// ── #609: the scheduler as data ──

/// The fake engine's description, with every draw a panic: a render that reaches one has drawn.
struct Undrawable(FakeEngine);

impl Engine for Undrawable {
    fn info(&self) -> &EngineInfo {
        self.0.info()
    }
    fn profile(&self) -> &Profile {
        self.0.profile()
    }
    fn capabilities(&self) -> ggtts_core::capabilities::Capabilities {
        self.0.capabilities()
    }
    fn generate(&mut self, _req: &ChunkRequest<'_>) -> Result<Generated, EngineError> {
        panic!("drew: generate")
    }
    fn generate_hooked(
        &mut self,
        _req: &ChunkRequest<'_>,
        _events: &mut dyn Events,
        _hooks: &mut Hooks,
    ) -> Result<Generated, EngineError> {
        panic!("drew: generate_hooked")
    }
    fn decode(&mut self, _codes: &ggtts_core::engine::DecodeRequest<'_>) -> Result<Pcm, EngineError> {
        panic!("drew: decode")
    }
}

/// `render_plan` runs the scheduler `RenderOptions::scheduler` names, and refuses one it has no scheduler for, or one
/// the engine does not run, under `render.scheduler` before anything is drawn. So does `render_chunk`, a book's step.
#[test]
fn a_scheduler_named_by_the_options_runs_and_an_unknown_one_is_refused_before_any_draw() {
    use ggtts_core::pipeline::{render_chunk, scheduler_named};
    assert_eq!(scheduler_named("sequential").unwrap().name(), "sequential");
    assert!(scheduler_named("no-such-scheduler").is_none());
    let case = &common::cases()[0];
    let fake = case.engine();
    let chunks = case.chunks(&fake);
    let mut opts = case.opts(&fake);
    assert_eq!(opts.scheduler, "auto", "the default (#800)");
    assert_eq!(scheduler_named("auto").unwrap().name(), "auto");
    let mut names = vec!["no-such-scheduler"];
    // A plant build also has a variant the fake engine does not run.
    names.extend(
        ggtts_core::variants::schedulers()
            .map(|v| v.name)
            .filter(|n| !matches!(*n, "sequential" | "auto")),
    );
    for name in names {
        opts.scheduler = name.to_string();
        let seeds = StorySeeds {
            story_id: &case.story_id,
            salt: &opts.seed_salt,
        };
        let (mut events, mut hooks) = (NullEvents, Hooks::new());
        let obs = &mut Observers::new(&mut events, &mut hooks);
        let mut engine = Undrawable(case.engine());
        let e = render_plan(
            &mut engine,
            &chunks,
            &seeds,
            &mut DurationJudge,
            &opts,
            obs,
            Output::Whole,
        )
        .unwrap_err();
        match e {
            RenderError::Refused(r) => {
                assert_eq!(r.key, "render.scheduler", "{name}");
                assert!(r.message.contains(name), "{name}: {}", r.message);
            }
            other => panic!("{name}: {other:?}"),
        }
        let e = render_chunk(&mut engine, &chunks[0].text, 0, &seeds, &mut DurationJudge, &opts, obs).unwrap_err();
        assert!(
            matches!(&e, RenderError::Refused(r) if r.key == "render.scheduler"),
            "{name}: render_chunk: {e:?}"
        );
    }
}

/// The capability rule, each way: every engine runs the default; a value no scheduler has is refused under
/// `render.scheduler` in the one wording; in a plant build, the qwen3-tts-only plant runs on qwen3-tts and is refused
/// on the others, by name.
#[test]
fn the_engines_state_the_schedulers_they_run() {
    use ggtts_core::capabilities::Capabilities;
    for family in ["qwen3-tts", "kitten-tts-2", "fake"] {
        let caps = Capabilities::of(family).unwrap();
        assert!(caps.check_scheduler("sequential").is_ok(), "{family}");
        let r = caps.check_scheduler("no-such-scheduler").unwrap_err();
        assert_eq!(r.key, "render.scheduler");
        assert_eq!(
            r.message,
            format!(
                "no-such-scheduler is not a scheduler; the {family} engine runs {}",
                caps.schedulers.join(" or ")
            )
        );
    }
    if let Some(plant) = ggtts_core::variants::scheduler("plant-shifted-draws") {
        assert!(Capabilities::of("qwen3-tts")
            .unwrap()
            .check_scheduler(plant.name)
            .is_ok());
        for family in ["kitten-tts-2", "fake"] {
            let r = Capabilities::of(family)
                .unwrap()
                .check_scheduler(plant.name)
                .unwrap_err();
            assert_eq!(
                r.message,
                format!("the {family} engine cannot run the plant-shifted-draws scheduler; it runs auto or sequential")
            );
        }
    }
}
