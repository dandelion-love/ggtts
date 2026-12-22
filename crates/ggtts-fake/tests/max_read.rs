//! A capped read (`render.max_read_s`, #1325) ends at the cap through every scheduler, on the latent fake: its audio
//! is the uncapped read's first `cap` seconds, the chunk that reaches the cap is its last record, and a stream of it
//! hands on exactly that audio and ends there.

use ggtts_core::engine::Engine;
use ggtts_core::hooks::Hooks;
use ggtts_core::pipeline::{
    plan_story, render_plan, DurationJudge, Observers, Output, Read, RenderOptions, StorySeeds, StreamMode, StreamPiece,
};
use ggtts_core::trace::NullEvents;
use ggtts_fake::latent::{LatentFake, SAMPLE_RATE};

/// Where a streamed read's pieces go.
type Sink<'a> = dyn FnMut(StreamPiece<'_>) -> Result<(), String> + 'a;

const SCHEDULERS: [(&str, usize); 4] = [("sequential", 1), ("overlapped", 1), ("batched", 3), ("auto", 3)];

fn story() -> Vec<String> {
    vec![
        "今日天氣好好，我哋一齊去公園散步啦。".into(),
        "公園入面有好多人，有啲喺度跑步，有啲喺度打太極。".into(),
        "行咗一陣，我哋坐低飲杯茶，傾吓偈，再去睇吓個湖。".into(),
        "湖邊有好多雀仔，飛嚟飛去，好似喺度唱歌咁。".into(),
    ]
}

fn opts(engine: &LatentFake, scheduler: &str, cap: Option<f64>) -> RenderOptions {
    let mut o = RenderOptions::for_profile(engine.profile());
    o.scheduler = scheduler.into();
    o.level = false;
    o.max_read_s = cap;
    o
}

fn render(engine: &mut LatentFake, scheduler: &str, cap: Option<f64>, sink: Option<&mut Sink<'_>>) -> Read {
    let o = &opts(engine, scheduler, cap);
    let chunks = plan_story(engine.profile(), &story()).unwrap();
    let seeds = StorySeeds {
        story_id: "max-read",
        salt: "",
    };
    let (mut events, mut hooks) = (NullEvents, Hooks::new());
    let obs = &mut Observers::new(&mut events, &mut hooks);
    let output = match sink {
        Some(sink) => Output::Stream {
            sink,
            level: StreamMode::Raw,
        },
        None => Output::Whole,
    };
    render_plan(engine, &chunks, &seeds, &mut DurationJudge, o, obs, output).unwrap()
}

#[test]
fn a_capped_read_ends_at_the_cap_through_every_scheduler() {
    for (scheduler, rows) in SCHEDULERS {
        let mut e = LatentFake::new(rows);
        let full = render(&mut e, scheduler, None, None);
        let full_calls = e.generator.calls.len();
        assert!(full.chunks.len() > 2, "{scheduler}");
        // A cap inside the second chunk's audio.
        let (start, end) = full.chunks[1].span;
        let at = (start + end) / 2;
        let cap = at as f64 / f64::from(SAMPLE_RATE);
        let want = (cap * f64::from(SAMPLE_RATE)).round() as usize;

        let mut e = LatentFake::new(rows);
        let mut streamed = Vec::new();
        let mut sink = |p: StreamPiece<'_>| {
            streamed.extend_from_slice(p.samples);
            Ok(())
        };
        let read = render(&mut e, scheduler, Some(cap), Some(&mut sink));
        assert_eq!(read.samples.len(), want, "{scheduler}: the read ends at the cap");
        assert_eq!(
            read.samples[..],
            full.samples[..want],
            "{scheduler}: and is the uncapped read's start"
        );
        assert_eq!(
            read.chunks.len(),
            2,
            "{scheduler}: the chunk that reaches the cap is the last"
        );
        assert_eq!(read.chunks[1].span.1, want, "{scheduler}");
        assert_eq!(
            streamed, read.samples,
            "{scheduler}: the stream hands on exactly the read"
        );
        if scheduler == "sequential" {
            assert_eq!(e.generator.calls.len(), 2, "no chunk after the cap is drawn");
        }
        assert!(e.generator.calls.len() <= full_calls, "{scheduler}");
    }
}

/// A cap that falls in the gap after a chunk ends the read there, in silence; a cap past the read changes nothing.
#[test]
fn a_cap_in_a_gap_or_past_the_end() {
    let mut e = LatentFake::new(1);
    let full = render(&mut e, "sequential", None, None);
    let gap_end = full.chunks[1].span.0;
    let in_gap = (full.chunks[0].span.1 + gap_end) / 2;
    assert!(in_gap > full.chunks[0].span.1, "the plan has a gap after chunk 0");
    let mut e = LatentFake::new(1);
    let read = render(&mut e, "sequential", Some(in_gap as f64 / f64::from(SAMPLE_RATE)), None);
    assert_eq!(read.chunks.len(), 1);
    assert_eq!(read.samples.len(), in_gap);
    assert!(read.samples[full.chunks[0].span.1..].iter().all(|x| *x == 0.0));

    let mut e = LatentFake::new(1);
    let past = full.samples.len() as f64 / f64::from(SAMPLE_RATE) + 5.0;
    let read = render(&mut e, "sequential", Some(past), None);
    assert_eq!(read.samples, full.samples);
    assert_eq!(read.chunks, full.chunks);
}
