//! #610 AC1: the frame-level component times an engine's generator half reports reach the render's timings and the
//! trace, per draw, and an engine that reports none reads as unknown, never as zero.

mod common;

use std::cell::RefCell;
use std::rc::Rc;

use ggtts_core::components::ComponentTimings;
use ggtts_core::engine::{
    ChunkDecoder, ChunkGenerator, ChunkRequest, Engine, EngineError, EngineInfo, Generated, Pcm, Split,
};
use ggtts_core::hooks::Hooks;
use ggtts_core::pipeline::{render_plan, DurationJudge, Observers, Output, Read, StorySeeds};
use ggtts_core::profile::Profile;
use ggtts_core::trace::{Events, JsonlEvents};
use ggtts_fake::FakeEngine;

/// What the test generator says each draw's generation took.
const DRAW: ComponentTimings = ComponentTimings {
    talker_prefill_ns: Some(1_000_000),
    talker_step_ns: Some(6_000_000),
    talker_steps: Some(3),
    code_predictor_ns: Some(8_000_000),
    code_predictor_calls: Some(4),
    code_predictor_prefill_ns: Some(2_000_000),
    batch_by_live_rows: None,
    named: ggtts_core::components::NO_NAMED,
};

/// A fake generator that reports [`DRAW`] for every generation, on top of a large stale total left from before the
/// render: a pipeline that did not discard it would report it.
struct Timed {
    fake: Rc<RefCell<FakeEngine>>,
    pending: Option<ComponentTimings>,
}

impl ChunkGenerator for Timed {
    fn family(&self) -> &str {
        "fake"
    }
    fn generate(&mut self, req: &ChunkRequest<'_>) -> Result<Generated, EngineError> {
        ComponentTimings::accumulate(&mut self.pending, Some(DRAW));
        self.fake.borrow_mut().generate(req)
    }
    fn generate_hooked(
        &mut self,
        req: &ChunkRequest<'_>,
        events: &mut dyn Events,
        hooks: &mut Hooks,
    ) -> Result<Generated, EngineError> {
        ComponentTimings::accumulate(&mut self.pending, Some(DRAW));
        self.fake.borrow_mut().generate_hooked(req, events, hooks)
    }
    fn take_component_times(&mut self) -> Option<ComponentTimings> {
        self.pending.take()
    }
}

struct Decoder(Rc<RefCell<FakeEngine>>);

impl ChunkDecoder for Decoder {
    fn decode(&mut self, req: &ggtts_core::engine::DecodeRequest<'_>) -> Result<Pcm, EngineError> {
        self.0.borrow_mut().decode(req)
    }
}

struct Halved {
    whole: FakeEngine,
    generator: Timed,
    decoder: Decoder,
}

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
        Err(EngineError("generate on the whole engine".into()))
    }
    fn decode(&mut self, _codes: &ggtts_core::engine::DecodeRequest<'_>) -> Result<Pcm, EngineError> {
        Err(EngineError("decode on the whole engine".into()))
    }
    fn split(&mut self) -> Option<Split<'_>> {
        Some(Split {
            generator: &mut self.generator,
            decoder: &mut self.decoder,
        })
    }
}

/// Render `case` on `engine` with timings measured and a level-1 trace; the read and the trace's lines.
fn render(case: &common::Case, engine: &mut dyn Engine) -> (Read, Vec<serde_json::Map<String, serde_json::Value>>) {
    let fake = case.engine();
    let chunks = case.chunks(&fake);
    let mut opts = case.opts(&fake);
    opts.measure_timings = true;
    let seeds = StorySeeds {
        story_id: &case.story_id,
        salt: &opts.seed_salt,
    };
    let mut events = JsonlEvents::new(Vec::new(), 1);
    let mut hooks = Hooks::new();
    let read = {
        let obs = &mut Observers::new(&mut events, &mut hooks);
        render_plan(engine, &chunks, &seeds, &mut DurationJudge, &opts, obs, Output::Whole).unwrap()
    };
    let bytes = events.finish().unwrap();
    let text = String::from_utf8(bytes).unwrap();
    // No header was written, so parse the lines as they are.
    let lines = text
        .lines()
        .map(|l| {
            serde_json::from_str::<serde_json::Value>(l)
                .unwrap()
                .as_object()
                .unwrap()
                .clone()
        })
        .collect();
    (read, lines)
}

#[test]
fn a_generator_s_component_times_reach_the_timings_and_the_trace_per_draw() {
    for case in common::cases() {
        let shared = Rc::new(RefCell::new(case.engine()));
        let stale = ComponentTimings {
            code_predictor_ns: Some(u128::from(u64::MAX)),
            ..DRAW
        };
        let mut engine = Halved {
            whole: case.engine(),
            generator: Timed {
                fake: shared.clone(),
                pending: Some(stale),
            },
            decoder: Decoder(shared),
        };
        let (read, lines) = render(&case, &mut engine);
        let draws = lines.iter().filter(|l| l["ev"] == "chunk_begin").count() as u64;
        assert!(draws > 0, "{}", case.id);
        let got = read.timings.expect("timings were measured").components;
        let want = ComponentTimings {
            talker_prefill_ns: Some(u128::from(draws) * 1_000_000),
            talker_step_ns: Some(u128::from(draws) * 6_000_000),
            talker_steps: Some(draws * 3),
            code_predictor_ns: Some(u128::from(draws) * 8_000_000),
            code_predictor_calls: Some(draws * 4),
            code_predictor_prefill_ns: Some(u128::from(draws) * 2_000_000),
            batch_by_live_rows: None,
            named: ggtts_core::components::NO_NAMED,
        };
        assert_eq!(
            got,
            Some(want),
            "{}: the sum over every draw, and nothing from before",
            case.id
        );
        let component: Vec<_> = lines
            .iter()
            .filter(|l| l["ev"] == "timing" && l.contains_key("calls"))
            .collect();
        assert_eq!(
            component.len() as u64,
            4 * draws,
            "{}: four component lines per draw",
            case.id
        );
        let steps = component.iter().find(|l| l["stage"] == "talker_step").unwrap();
        assert_eq!((steps["ms"].as_u64(), steps["calls"].as_u64()), (Some(6), Some(3)));
    }
}

#[test]
fn an_engine_without_components_reports_none_and_writes_no_component_line() {
    let case = &common::cases()[0];
    let (read, lines) = render(case, &mut case.engine());
    let components = read.timings.expect("timings were measured").components;
    assert_eq!(components, None);
    let report = ComponentTimings::report(components.as_ref());
    assert!(report.as_object().unwrap().values().all(|v| v.is_null()), "{report}");
    assert!(!lines.iter().any(|l| l.contains_key("calls")));
}
