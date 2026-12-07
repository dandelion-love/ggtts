//! Incremental, sequential raw rendering from a paragraph source.
//!
//! The ceiling callback is consulted only when new paragraph work is needed,
//! and may read playback feedback owned by the caller. No already-issued chunk
//! is changed. This path does not collect the complete read in memory.

use crate::engine::{Engine, EngineError, Stop};
use crate::pipeline::{
    gap_samples, render_chunk, BoundaryStreamEvent, Judge, Observers, RenderError, RenderOptions, SeedSource,
};
use crate::planning::{PlanningChoice, StoryPlanner};

/// Summary of the successfully delivered stream.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct IncrementalReport {
    pub chunks: usize,
    pub samples: usize,
    pub sample_rate: u32,
}

/// Render in reading order, requesting a ceiling immediately before each
/// paragraph is planned. The sink receives raw PCM and exact chunk boundaries.
/// Only chunk delivery is supported here; frame delivery requires provisional
/// identity and cannot use `render_chunk`. A later invalid paragraph may fail
/// after prior audio was delivered.
#[allow(clippy::too_many_arguments)]
pub fn render_incremental(
    engine: &mut dyn Engine,
    text: &str,
    planning_profile: &crate::profile::Profile,
    seeds: &dyn SeedSource,
    judge: &mut dyn Judge,
    opts: &RenderOptions,
    obs: &mut Observers<'_>,
    next_plan: &mut dyn FnMut(usize) -> PlanningChoice,
    sink: &mut dyn FnMut(BoundaryStreamEvent<'_>) -> Result<(), String>,
) -> Result<IncrementalReport, RenderError> {
    if opts.frame_streams() {
        return Err(RenderError::Refused(crate::options::Refusal::new(
            "render.stream_unit",
            "incremental rendering currently requires chunk delivery",
        )));
    }
    if !matches!(opts.scheduler.as_str(), "auto" | "sequential") {
        return Err(RenderError::Refused(crate::options::Refusal::new(
            "render.scheduler",
            "incremental rendering currently runs sequentially",
        )));
    }
    engine
        .capabilities()
        .check_render(opts, obs.hooks.wants())
        .map_err(RenderError::Refused)?;
    let profile = *engine.profile();
    let mut planner = StoryPlanner::new(*planning_profile, text);
    let mut report = IncrementalReport {
        chunks: 0,
        samples: 0,
        sample_rate: 0,
    };
    let mut paragraph = 0;
    while planner.has_more() {
        if obs.cancel.is_some_and(|signal| signal.is_cancelled()) {
            return Err(RenderError::Stopped);
        }
        let choice = next_plan(paragraph);
        let chunks = planner
            .next_paragraph_with_opening(choice.ceiling, choice.opening_ceiling.unwrap_or(0))
            .map_err(|message| RenderError::Engine(EngineError(message.into())))?
            .expect("has_more and next_paragraph see the same source");
        let last_paragraph = !planner.has_more();
        let count = chunks.len();
        for (index, chunk) in chunks.iter().enumerate() {
            let kept = render_chunk(engine, &chunk.text, report.chunks, seeds, judge, opts, obs)?;
            if obs.cancel.is_some_and(|signal| signal.is_cancelled()) {
                return Err(RenderError::Stopped);
            }
            if kept.kept().stop == Stop::Abort {
                return Err(RenderError::Engine(EngineError(
                    "aborted draw cannot provide a complete stream".into(),
                )));
            }
            if kept.sample_rate == 0 || (report.sample_rate != 0 && report.sample_rate != kept.sample_rate) {
                return Err(RenderError::Engine(EngineError(
                    "incremental stream requires one nonzero sample rate".into(),
                )));
            }
            report.sample_rate = kept.sample_rate;
            let end_of_input = last_paragraph && index + 1 == count;
            let gap = if end_of_input {
                0
            } else {
                gap_samples(&profile, &chunk.punct, chunk.last_in_para, kept.sample_rate)
            };
            let end = report
                .samples
                .checked_add(kept.samples.len())
                .and_then(|n| n.checked_add(gap))
                .ok_or_else(|| RenderError::Engine(EngineError("stream sample offset overflow".into())))?;
            let mut samples = kept.samples;
            samples.resize(samples.len() + gap, 0.0);
            sink(BoundaryStreamEvent::Pcm {
                chunk: report.chunks,
                text: &chunk.text,
                start: report.samples,
                samples: &samples,
                sample_rate: kept.sample_rate,
                provisional: false,
            })
            .map_err(RenderError::Sink)?;
            if obs.cancel.is_some_and(|signal| signal.is_cancelled()) {
                return Err(RenderError::Stopped);
            }
            let boundary = chunk.boundary(&profile);
            sink(BoundaryStreamEvent::ChunkComplete {
                chunk: report.chunks,
                text: &chunk.text,
                end,
                sentence_end: boundary.sentence_end,
                paragraph_end: boundary.paragraph_end,
                end_of_input,
            })
            .map_err(RenderError::Sink)?;
            report.samples = end;
            report.chunks += 1;
        }
        paragraph += 1;
    }
    if report.chunks == 0 {
        return Err(RenderError::Empty);
    }
    Ok(report)
}
