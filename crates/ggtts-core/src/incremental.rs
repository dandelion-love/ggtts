//! Incremental raw rendering from a document source.
//!
//! The ceiling callback is consulted when new work is admitted and may read
//! playback feedback. Already-issued chunks are never changed.

use crate::engine::{Engine, EngineError, Stop};
use crate::pipeline::{
    gap_samples, render_chunk, render_plan_with_offset, BoundaryStreamEvent, Judge, Observers, Output, RenderError,
    RenderOptions, SeedSource,
};
use crate::planning::PlanningChoice;

/// Summary of the successfully delivered stream.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct IncrementalReport {
    pub chunks: usize,
    pub samples: usize,
    pub sample_rate: u32,
}

/// Render in reading order, requesting a ceiling before each chunk is admitted.
/// The sink receives raw PCM and exact chunk boundaries.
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
    let auto_batch = if opts.scheduler == "auto"
        && obs.events.level() == 0
        && obs.hooks.is_empty()
        && obs.codes.is_none()
        && obs.units.is_none()
        && obs.layer_stats.is_none()
        && opts.steer.is_none()
    {
        engine.split().is_some_and(|split| {
            split.generator.auto_batches() && split.generator.batch_rows() > 1 && split.decoder.contract().sendable
        })
    } else {
        false
    };
    if opts.scheduler == "batched" || auto_batch {
        return render_batched_incremental(engine, text, planning_profile, seeds, judge, opts, obs, next_plan, sink);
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
    crate::pipeline::check_contract(engine, opts)?;
    crate::pipeline::begin_read(engine, opts.read_language.as_deref())?;
    let profile = *engine.profile();
    let mut planner = crate::rolling_text::RollingText::new(*planning_profile, text);
    planner.set_cancel(obs.cancel.cloned());
    let mut report = IncrementalReport {
        chunks: 0,
        samples: 0,
        sample_rate: 0,
    };
    while planner.has_more() {
        if obs.cancel.is_some_and(|signal| signal.is_cancelled()) {
            return Err(RenderError::Stopped);
        }
        let choice = next_plan(planner.paragraph_index());
        let chunk = planner
            .next(choice.ceiling, choice.opening_ceiling)
            .map_err(|message| {
                if obs.cancel.is_some_and(|signal| signal.is_cancelled()) {
                    RenderError::Stopped
                } else {
                    RenderError::Engine(EngineError(message.into()))
                }
            })?
            .expect("has_more and next see the same source");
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
        let end_of_input = !planner.has_more();
        if obs.cancel.is_some_and(|signal| signal.is_cancelled()) {
            return Err(RenderError::Stopped);
        }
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
        let speech_end = report.samples + kept.samples.len();
        let not_spoken = kept.kept().judgement.verdict == Some(crate::audio::Verdict::Silent);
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
            speech_end,
            end,
            sentence_end: boundary.sentence_end,
            paragraph_end: boundary.paragraph_end,
            end_of_input,
            not_spoken,
        })
        .map_err(RenderError::Sink)?;
        report.samples = end;
        report.chunks += 1;
    }
    if obs.cancel.is_some_and(|signal| signal.is_cancelled()) {
        return Err(RenderError::Stopped);
    }
    if report.chunks == 0 {
        return Err(RenderError::Empty);
    }
    Ok(report)
}

// Experimental: schedule bounded windows across paragraphs. Internal queues
// use local indices while requests, seeds and output keep document identities.
struct OffsetSeeds<'a> {
    inner: &'a dyn SeedSource,
    offset: usize,
}
impl SeedSource for OffsetSeeds<'_> {
    fn seed(&self, chunk: usize, text: &str, draw: u32) -> u64 {
        self.inner.seed(self.offset + chunk, text, draw)
    }
}

#[allow(clippy::too_many_arguments)]
fn render_batched_incremental(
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
    // Per-chunk observation currently exposes the scheduler's local indices.
    if obs.events.level() > 0
        || !obs.hooks.is_empty()
        || obs.codes.is_some()
        || obs.units.is_some()
        || obs.layer_stats.is_some()
    {
        return Err(RenderError::Refused(crate::options::Refusal::new(
            "observe",
            "batched incremental rendering does not support per-chunk observers",
        )));
    }
    engine
        .capabilities()
        .check_render(opts, obs.hooks.wants())
        .map_err(RenderError::Refused)?;
    crate::pipeline::check_contract(engine, opts)?;
    crate::pipeline::begin_read(engine, opts.read_language.as_deref())?;
    let profile = *engine.profile();
    let mut planner = crate::rolling_text::RollingText::new(*planning_profile, text);
    planner.set_cancel(obs.cancel.cloned());
    let mut report = IncrementalReport {
        chunks: 0,
        samples: 0,
        sample_rate: 0,
    };
    let rows = engine.split().map(|split| split.generator.batch_rows()).unwrap_or(1);
    if rows < 2 {
        return Err(RenderError::Refused(crate::options::Refusal::new(
            "render.scheduler",
            "batched incremental rendering needs a split, batch-capable engine",
        )));
    }
    // One opening draw plus one batch; choices are frozen only on admission.
    let window_limit = rows.saturating_mul(rows);
    let mut scheduler = crate::pipeline::RollingBatched::default();
    while planner.has_more() {
        if obs.cancel.is_some_and(|signal| signal.is_cancelled()) {
            return Err(RenderError::Stopped);
        }
        let mut chunks = Vec::new();
        while chunks.len() < window_limit && planner.has_more() {
            if obs.cancel.is_some_and(|signal| signal.is_cancelled()) {
                return Err(RenderError::Stopped);
            }
            let choice = next_plan(planner.paragraph_index());
            let chunk = planner
                .next(choice.ceiling, choice.opening_ceiling)
                .map_err(|message| {
                    if obs.cancel.is_some_and(|signal| signal.is_cancelled()) {
                        RenderError::Stopped
                    } else {
                        RenderError::Engine(EngineError(message.into()))
                    }
                })?
                .expect("has_more and next see the same source");
            chunks.push(chunk);
        }
        let last_paragraph = !planner.has_more();
        if obs.cancel.is_some_and(|signal| signal.is_cancelled()) {
            return Err(RenderError::Stopped);
        }
        let count = chunks.len();
        let base_chunk = report.chunks;
        let base_sample = report.samples;
        let local_seeds = OffsetSeeds {
            inner: seeds,
            offset: base_chunk,
        };
        let mut extra_gap = 0usize;
        let mut stopped_in_gap = false;
        let cancel = obs.cancel;
        let mut rate = report.sample_rate;
        let mut output = |event: BoundaryStreamEvent<'_>| -> Result<(), String> {
            match event {
                BoundaryStreamEvent::Pcm {
                    chunk,
                    text,
                    start,
                    samples,
                    sample_rate,
                    provisional,
                } => {
                    if sample_rate == 0 || (rate != 0 && rate != sample_rate) {
                        return Err("incremental stream requires one nonzero sample rate".into());
                    }
                    rate = sample_rate;
                    sink(BoundaryStreamEvent::Pcm {
                        chunk: base_chunk + chunk,
                        text,
                        start: base_sample.checked_add(start).ok_or("stream sample offset overflow")?,
                        samples,
                        sample_rate,
                        provisional,
                    })
                }
                BoundaryStreamEvent::ChunkComplete {
                    chunk,
                    text,
                    speech_end,
                    end,
                    sentence_end,
                    paragraph_end,
                    end_of_input,
                    not_spoken,
                } => {
                    if end_of_input && !last_paragraph {
                        let last = &chunks[chunk];
                        extra_gap = gap_samples(&profile, &last.punct, last.last_in_para, rate);
                        if extra_gap > 0 {
                            let silence = vec![0.0; extra_gap];
                            sink(BoundaryStreamEvent::Pcm {
                                chunk: base_chunk + chunk,
                                text,
                                start: base_sample.checked_add(end).ok_or("stream sample offset overflow")?,
                                samples: &silence,
                                sample_rate: rate,
                                provisional: false,
                            })?;
                            if cancel.is_some_and(|signal| signal.is_cancelled()) {
                                stopped_in_gap = true;
                                return Err("stopped during paragraph gap".into());
                            }
                        }
                    }
                    sink(BoundaryStreamEvent::ChunkComplete {
                        chunk: base_chunk + chunk,
                        text,
                        speech_end: base_sample
                            .checked_add(speech_end)
                            .ok_or("stream sample offset overflow")?,
                        end: base_sample
                            .checked_add(end)
                            .and_then(|n| n.checked_add(extra_gap))
                            .ok_or("stream sample offset overflow")?,
                        sentence_end,
                        paragraph_end,
                        end_of_input: end_of_input && last_paragraph,
                        not_spoken,
                    })
                }
            }
        };
        let result = render_plan_with_offset(
            &mut scheduler,
            engine,
            &chunks,
            &local_seeds,
            judge,
            opts,
            obs,
            Output::StreamBoundaries { sink: &mut output },
            base_chunk,
        );
        if stopped_in_gap {
            return Err(RenderError::Stopped);
        }
        let read = result?;
        report.chunks = base_chunk
            .checked_add(count)
            .ok_or_else(|| RenderError::Engine(EngineError("chunk index overflow".into())))?;
        report.samples = base_sample
            .checked_add(read.samples.len())
            .and_then(|n| n.checked_add(extra_gap))
            .ok_or_else(|| RenderError::Engine(EngineError("stream sample offset overflow".into())))?;
        report.sample_rate = rate;
    }
    if obs.cancel.is_some_and(|signal| signal.is_cancelled()) {
        return Err(RenderError::Stopped);
    }
    if report.chunks == 0 {
        return Err(RenderError::Empty);
    }
    Ok(report)
}
