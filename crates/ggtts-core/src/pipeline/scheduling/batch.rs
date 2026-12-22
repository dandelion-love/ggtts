//! Batched generation and ordered delivery of decoded work.

use super::super::{
    draw_shift, finish_chunk, generate_draw, judge_draw, ChunkDraws, ChunkGenerator, ChunkRequest, DecodeTime,
    EngineError, Generated, GeneratedDraw, Halves, Judge, Keep, Observers, Pcm, PlannedChunk, Profile, RenderError,
    RenderOptions, Scheduler, SeedSource, StageTimings, Stop, Units, UnitsRef, Work,
};

/// `render.scheduler` `batched` (#814): the plan's first chunk drawn alone, so first audio waits for one chunk, then
/// the rest in batches of up to the engine's [`ChunkGenerator::batch_rows`] through
/// [`ChunkGenerator::generate_batch`] (#353), with every chunk decoded on a worker thread as soon as it is drawn.
///
/// Chunks are judged and kept in chunk order, on the calling thread, as their decodes come back: during the next
/// batch's generation (between its steps) as well as after it, so a kept chunk is heard while the next batch draws.
/// A chunk the judge rejects is redrawn alone, with its next draw's seed, as [`crate::pipeline::Sequential`] redraws it; the chunks
/// after it wait for it. A lone chunk at the end of the plan is drawn alone, never padded into a batch.
///
/// A batched draw has the distribution of a one-row draw at the same seed, not its exact tokens: a row of a batched
/// matrix product is summed in another order. So `auto` picks it only for an engine whose device profile asks for it
/// ([`crate::pipeline::Auto::batches`], #885), on devices where its codes were measured equal to the one-row draw's.
///
/// It refuses, before anything is drawn: an engine that does not batch or does not split, a decoder that may not run
/// on another thread, a trace, hooks, steering or layer statistics (a batch emits no per-chunk events yet, #813), and
/// every chunk streamed by frame. A first chunk streamed by frame is drawn as [`crate::pipeline::Sequential`] draws it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Batched;

impl Scheduler for Batched {
    fn name(&self) -> &'static str {
        "batched"
    }

    fn run<'o>(&mut self, work: &mut Work<'_, 'o>, keep: &mut Keep<'_, 'o>) -> Result<(), RenderError> {
        batched(work, keep, 1)
    }
}

fn batch_refusal(why: &str) -> RenderError {
    RenderError::Refused(crate::options::Refusal::new(
        "render.scheduler",
        format!("batched {why}; render with overlapped or sequential"),
    ))
}

/// Why `work` cannot run [`Batched`], or `None` when it can.
pub(super) fn batch_refused(work: &mut Work<'_, '_>) -> Option<RenderError> {
    if work.obs.layer_stats.is_some() {
        return Some(batch_refusal("cannot collect layer statistics"));
    }
    if work.obs.events.level() > 0 {
        return Some(batch_refusal(
            "cannot trace yet: a batch emits no per-chunk events (#813)",
        ));
    }
    if !work.obs.hooks.is_empty() {
        return Some(batch_refusal("cannot run hooks on a batched pass"));
    }
    if work.opts.steer.is_some() {
        return Some(batch_refusal("cannot steer a batched pass"));
    }
    if work.opts.all_frame_streams() {
        return Some(batch_refusal("cannot stream every chunk by frame"));
    }
    let Halves::Split(split) = &mut work.halves else {
        return Some(batch_refusal(
            "needs an engine whose generator and decoder run apart, and this one does not split",
        ));
    };
    if split.generator.batch_rows() < 2 {
        return Some(batch_refusal(&format!(
            "needs an engine that draws several chunks in one pass, and the {} engine draws one",
            split.generator.family()
        )));
    }
    if !split.decoder.contract().sendable {
        return Some(batch_refusal(
            "needs a decoder that may run on another thread, and this engine's may not",
        ));
    }
    None
}

/// What [`settle`] stopped at.
enum Settled {
    /// Every waiting chunk is kept.
    Empty,
    /// The front chunk's decode is not back yet.
    Pending,
    /// The front chunk was rejected and has draws left: redraw it with draw `.1`, then keep settling.
    Redraw(usize, u32, Box<ChunkDraws>),
}

/// A chunk drawn and sent to the decoder, waiting to be judged and kept.
struct Waiting {
    index: usize,
    draw: GeneratedDraw,
    acc: ChunkDraws,
    // Early batch rows are emitted before batch generation's totals exist.
    // Their decode and judge times are carried to the last row of that batch.
    defer_timing: bool,
    batch_last: bool,
}

/// One draw's decode as the worker hands it back: its codes, its samples and the decode's wall time.
type DecodeResult = (Units, Result<Pcm, EngineError>, DecodeTime);

/// A decode tagged with the (chunk, draw) it belongs to.
type TaggedDecode = ((u32, u32), Units, Result<Pcm, EngineError>, DecodeTime);

/// Work for the decode worker: a whole draw's codes, or (`render.batch_decode` `carried`, #977) one block of a
/// batched draw's frames as they are generated, at its frame position.
enum Job {
    /// The units of a draw, and its seed.
    Decode((u32, u32), Units, u64),
    Block((u32, u32), Units, usize),
}

/// One draw's carried decode on the worker (#977): its state between blocks, the samples so far, the frames they
/// cover (and the codes, so the draw's final codes can be checked to begin with them), and the time spent.
#[derive(Default)]
struct Carry {
    state: crate::engine::CarriedState,
    samples: Vec<f32>,
    frames: usize,
    sent: Units,
    spent: std::time::Duration,
    first_block: Option<std::time::Instant>,
    failed: bool,
}

impl Carry {
    /// Decode `units` (a draw's frames from `self.frames` on) block by block, `block` frames each.
    fn blocks(
        &mut self,
        decoder: &mut (dyn crate::engine::ChunkDecoder + Send),
        units: &Units,
        block: usize,
    ) -> Result<(), EngineError> {
        let (n, block) = (units.n_frames(), block.max(1));
        for at in (0..n).step_by(block) {
            let part = units.slice(at..at + block);
            let samples = decoder.carried_block(&mut self.state, &part, self.frames)?;
            self.samples.extend(samples);
            self.frames += part.n_frames();
            self.sent.push(part.as_ref())?;
        }
        Ok(())
    }

    /// The draw's samples: its blocks so far, then the rest of `units` (the whole draw's), block by block. `None`
    /// when the blocks failed or the units do not begin with them: the caller then decodes the draw whole.
    fn finish(
        mut self,
        decoder: &mut (dyn crate::engine::ChunkDecoder + Send),
        units: &Units,
        block: usize,
        sample_rate: u32,
    ) -> Option<Pcm> {
        if self.failed {
            return None;
        }
        let rest = units.rest_after(&self.sent)?;
        self.blocks(decoder, &rest, block).ok()?;
        Some(Pcm {
            samples: self.samples,
            sample_rate,
        })
    }
}

/// Decodes back from the worker, by (chunk, draw), until the chunk they belong to is judged.
type Decoded = std::collections::HashMap<(u32, u32), DecodeResult>;

/// The decode of draw `draw` of `chunk`: from `got` if it is already back, else from `results`, waiting for it when
/// `block`. `None` when not back and not blocking.
fn decode_of(
    chunk: u32,
    draw: u32,
    got: &mut Decoded,
    results: &std::sync::mpsc::Receiver<TaggedDecode>,
    block: bool,
) -> Result<Option<DecodeResult>, RenderError> {
    loop {
        if let Some(r) = got.remove(&(chunk, draw)) {
            return Ok(Some(r));
        }
        let next = if block {
            results.recv().map_err(|_| batch_lost())?
        } else {
            match results.try_recv() {
                Ok(r) => r,
                Err(std::sync::mpsc::TryRecvError::Empty) => return Ok(None),
                Err(std::sync::mpsc::TryRecvError::Disconnected) => return Err(batch_lost()),
            }
        };
        let (key, codes, pcm, elapsed) = next;
        got.insert(key, (codes, pcm, elapsed));
    }
}

fn batch_lost() -> RenderError {
    RenderError::Engine(EngineError("the batched decoder thread stopped".into()))
}

/// Judge and keep the waiting chunks in order while their decodes are back (waiting for each when `block`), until one
/// is rejected with draws left or one is not back.
#[allow(clippy::too_many_arguments)]
fn settle<'o>(
    waiting: &mut std::collections::VecDeque<Waiting>,
    got: &mut Decoded,
    results: &std::sync::mpsc::Receiver<TaggedDecode>,
    deferred: &mut StageTimings,
    block: bool,
    chunks: &[PlannedChunk],
    profile: &Profile,
    opts: &RenderOptions,
    judge: &mut dyn Judge,
    obs: &mut Observers<'o>,
    keep: &mut Keep<'_, 'o>,
) -> Result<Settled, RenderError> {
    loop {
        let Some(front) = waiting.front() else {
            return Ok(Settled::Empty);
        };
        let Some((codes, pcm, elapsed)) = decode_of(front.draw.chunk, front.draw.draw, got, results, block)? else {
            return Ok(Settled::Pending);
        };
        let Waiting {
            index,
            mut draw,
            mut acc,
            defer_timing,
            batch_last,
        } = waiting.pop_front().expect("the front was there");
        let deferred_timing = if batch_last { *deferred } else { StageTimings::default() };
        draw.generated.units = codes;
        draw.decoded(elapsed, obs, &mut acc)?;
        let k = draw.draw;
        if judge_draw(
            draw,
            pcm?,
            &mut acc,
            profile,
            &chunks[index].text,
            judge,
            opts.redraw,
            obs,
        )? {
            let mut kept = finish_chunk(acc, index, profile, opts, obs, false)?;
            if let Some(t) = kept.timings.as_mut() {
                t.decode_ns += deferred_timing.decode_ns;
                t.judge_ns += deferred_timing.judge_ns;
            }
            if batch_last {
                *deferred = StageTimings::default();
            }
            if defer_timing {
                if let Some(t) = kept.timings.take() {
                    deferred.decode_ns += t.decode_ns;
                    deferred.judge_ns += t.judge_ns;
                }
            }
            keep(obs, index, kept)?;
        } else {
            return Ok(Settled::Redraw(index, k + 1, Box::new(acc)));
        }
    }
}

/// [`Batched`]'s loop.
pub(super) fn batched<'o>(
    work: &mut Work<'_, 'o>,
    keep: &mut Keep<'_, 'o>,
    start_alone: usize,
) -> Result<(), RenderError> {
    if let Some(refusal) = batch_refused(work) {
        return Err(refusal);
    }
    let n = work.len();
    let mut first = 0;
    if work.opts.frame_streams() {
        // Heard as it is generated, the first chunk has nothing to batch with: draw it as sequential does.
        let kept = work.render_chunk(0)?;
        keep(work.observers(), 0, kept)?;
        first = 1;
    }
    // A read that anchors its voice draws the chunks up to the one that sets it as sequential does, so no chunk is
    // generated ahead of the voice it is cloned from; the batches start after it.
    let first = work.open_anchor(first, keep)?;
    if first >= n {
        return Ok(());
    }
    let Work {
        halves,
        profile,
        chunks,
        index_offset,
        seeds,
        judge,
        opts,
        obs,
        stop_on_abort,
        batches,
        batch_decode,
        anchor,
        ..
    } = work;
    let reference = super::super::reference_of(anchor);
    let (profile, chunks, seeds, opts, stop_on_abort, index_offset) =
        (&*profile, *chunks, *seeds, *opts, *stop_on_abort, *index_offset);
    let Halves::Split(split) = halves else {
        unreachable!("checked by batch_refused")
    };
    let generator = &mut *split.generator;
    let rows = generator.batch_rows();
    let refills = generator.batch_refills();
    let Some(decoder) = split.decoder.sendable() else {
        return Err(RenderError::Engine(EngineError(crate::engine::NOT_SENDABLE.into())));
    };
    let judge = &mut **judge;
    let cancel = obs.cancel;
    std::thread::scope(|scope| -> Result<(), RenderError> {
        // Every drawn chunk's codes go to the worker at once, tagged with (chunk, draw); each comes back with its
        // samples and the decode's wall time, in the order sent.
        let (jobs, inbox) = std::sync::mpsc::channel::<Job>();
        let (done, results) = std::sync::mpsc::channel::<TaggedDecode>();
        // `render.batch_decode` `carried` (and `auto` where the decoder can, #977): each batched draw's frames go to
        // the worker in blocks as they are generated, so its decode runs beside generation.
        let contract = decoder.contract();
        let carried = match opts.batch_decode.as_str() {
            "whole" => None,
            _ => contract
                .carried_state
                .then_some((contract.block_frames, contract.sample_rate)),
        };
        if opts.batch_decode == "carried" && carried.is_none() {
            return Err(RenderError::Refused(crate::options::Refusal::new(
                "render.batch_decode",
                crate::engine::NO_CARRIED_BLOCKS,
            )));
        }
        // The record names the decode that ran, `auto` resolved (#977).
        *batch_decode = Some(if carried.is_some() { "carried" } else { "whole" });
        let block = carried.map_or(0, |(frames, _)| frames.max(1));
        scope.spawn(move || {
            let mut open: std::collections::HashMap<(u32, u32), Carry> = std::collections::HashMap::new();
            for job in inbox {
                match job {
                    Job::Block(key, codes, pos) => {
                        let c = open.entry(key).or_default();
                        // A block at position 0 starts the draw afresh: a carry left by an abandoned batch of the
                        // same key is dropped rather than failing the new one.
                        if pos == 0 {
                            *c = Carry::default();
                        }
                        if c.failed || pos != c.frames {
                            c.failed = true;
                            continue;
                        }
                        let start = std::time::Instant::now();
                        if opts.measure_timings {
                            c.first_block.get_or_insert(start);
                        }
                        if c.blocks(&mut *decoder, &codes, block).is_err() {
                            c.failed = true;
                        }
                        c.spent += start.elapsed();
                    }
                    Job::Decode(key, codes, seed) => {
                        let start = std::time::Instant::now();
                        let whole = crate::engine::DecodeRequest::new(&codes, seed);
                        let (pcm, first_block, spent) = match (carried, open.remove(&key)) {
                            // A draw that sent no blocks (a lone chunk, an opener or a redraw) is decoded whole.
                            (Some(_), None) => (decoder.decode(&whole), None, std::time::Duration::ZERO),
                            (Some((_, rate)), Some(carry)) => {
                                let spent = carry.spent;
                                let first_block = carry.first_block;
                                match carry.finish(&mut *decoder, &codes, block, rate) {
                                    Some(pcm) => (Ok(pcm), first_block, spent),
                                    None => (decoder.decode(&whole), first_block, spent),
                                }
                            }
                            (None, _) => (decoder.decode(&whole), None, std::time::Duration::ZERO),
                        };
                        if done
                            .send((key, codes, pcm, DecodeTime::finish(start, first_block, spent)))
                            .is_err()
                        {
                            break;
                        }
                    }
                }
            }
        });
        let send = |draw: &mut GeneratedDraw| -> Result<(), RenderError> {
            let codes = std::mem::take(&mut draw.generated.units);
            jobs.send(Job::Decode((draw.chunk, draw.draw), codes, draw.seed))
                .map_err(|_| batch_lost())
        };
        let mut waiting: std::collections::VecDeque<Waiting> = std::collections::VecDeque::new();
        let mut got: Decoded = Decoded::new();
        let mut deferred = StageTimings::default();
        // A chunk drawn alone: its first draw, or a redraw `k` with the draws recorded so far.
        let alone = |generator: &mut dyn ChunkGenerator,
                     i: usize,
                     k: u32,
                     mut acc: ChunkDraws,
                     obs: &mut Observers<'o>|
         -> Result<Waiting, RenderError> {
            let (mut draw, _) = generate_draw(
                generator,
                None,
                &chunks[i].text,
                i,
                k,
                seeds,
                opts,
                obs,
                stop_on_abort,
                &mut acc,
                Some(
                    index_offset
                        .checked_add(i)
                        .ok_or_else(|| EngineError("chunk index overflow".into()))?,
                ),
                reference,
            )?;
            send(&mut draw)?;
            Ok(Waiting {
                index: i,
                draw,
                acc,
                defer_timing: false,
                batch_last: false,
            })
        };
        // The first `start_alone` chunks are drawn alone, one after another (#672): the opener with nothing to keep
        // while it is drawn, each later one as a pass of one row, so the chunks before it are kept between its steps
        // and play while it is drawn.
        let mut next = first;
        if start_alone > 0 {
            let first_draw = alone(&mut *generator, first, 0, ChunkDraws::new(opts), obs)?;
            waiting.push_back(first_draw);
            next += 1;
        }
        loop {
            // Draw the next batch while the waiting chunks decode, settling them between its steps.
            let mut stalled: Option<(usize, u32, ChunkDraws)> = None;
            if next < n {
                // An engine that refills a stopped chunk's row takes every chunk left at once (#811).
                let leading = next - first < start_alone;
                let take = if leading {
                    1
                } else if refills {
                    n - next
                } else {
                    rows.min(n - next)
                };
                if take == 1 && !leading {
                    let w = alone(&mut *generator, next, 0, ChunkDraws::new(opts), obs)?;
                    waiting.push_back(w);
                } else {
                    // The callback reports rows as they stop. Decode them immediately,
                    // then enqueue contiguous finished rows in plan order between steps.
                    // The last row stays until return so batch timing can be attributed
                    // once even if every earlier row has already been delivered.
                    let mut sent_early = vec![false; take];
                    let row_ends = opts.measure_timings.then(|| std::cell::RefCell::new(vec![None; take]));
                    let completed = std::cell::RefCell::new(
                        (0..take)
                            .map(|_| None)
                            .collect::<Vec<Option<crate::engine::Generated>>>(),
                    );
                    let mut enqueued = 0usize;
                    let drawn = {
                        let mut on_row_end = |r: usize, generated: &Generated| {
                            if let Some(row_ends) = &row_ends {
                                if let Some(end) = row_ends.borrow_mut().get_mut(r) {
                                    end.get_or_insert_with(std::time::Instant::now);
                                }
                            }
                            if r < take
                                && !sent_early[r]
                                && jobs
                                    .send(Job::Decode(
                                        ((next + r) as u32, 0),
                                        generated.units.clone(),
                                        seeds.seed(next + r, &chunks[next + r].text, draw_shift(opts)),
                                    ))
                                    .is_ok()
                            {
                                sent_early[r] = true;
                                if r + 1 < take {
                                    completed.borrow_mut()[r] = Some(generated.clone());
                                }
                            }
                        };
                        let mut failed: Option<RenderError> = None;
                        // Each row's frames not yet sent as a block, and the frame its next block starts at (#977).
                        let mut pending: Vec<(Units, usize)> =
                            vec![(Units::empty(), 0); if block > 0 { take } else { 0 }];
                        let mut on_step = |i: usize, frame: UnitsRef<'_>| {
                            if let Some((buf, pos)) = pending.get_mut(i) {
                                // A step may carry several frames, so a buffer can pass a block's size: send whole
                                // blocks and keep the rest. A frame the buffer refuses ends this row's blocks; its
                                // draw is then decoded whole.
                                if buf.push(frame).is_ok() {
                                    while buf.n_frames() >= block {
                                        let rest = buf.slice(block..buf.n_frames());
                                        let units = if rest.n_frames() == 0 {
                                            std::mem::take(buf)
                                        } else {
                                            std::mem::replace(buf, rest).slice(0..block)
                                        };
                                        let at = *pos;
                                        *pos += block;
                                        let _ = jobs.send(Job::Block(((next + i) as u32, 0), units, at));
                                    }
                                }
                            }
                            if failed.is_some() || stalled.is_some() {
                                return;
                            }
                            while enqueued + 1 < take {
                                let Some(mut generated) = completed.borrow_mut()[enqueued].take() else {
                                    break;
                                };
                                let index = next + enqueued;
                                generated.units = Units::empty();
                                waiting.push_back(Waiting {
                                    index,
                                    draw: GeneratedDraw {
                                        chunk: index as u32,
                                        draw: 0,
                                        seed: seeds.seed(index, &chunks[index].text, draw_shift(opts)),
                                        t0: None,
                                        generated,
                                        row_completion: row_ends.as_ref().and_then(|ends| ends.borrow()[enqueued]),
                                    },
                                    acc: {
                                        let mut acc = ChunkDraws::new(opts);
                                        acc.shared_generate_timing = true;
                                        acc
                                    },
                                    defer_timing: true,
                                    batch_last: false,
                                });
                                enqueued += 1;
                            }
                            match settle(
                                &mut waiting,
                                &mut got,
                                &results,
                                &mut deferred,
                                false,
                                chunks,
                                profile,
                                opts,
                                &mut *judge,
                                obs,
                                &mut *keep,
                            ) {
                                Ok(Settled::Redraw(i, k, acc)) => stalled = Some((i, k, *acc)),
                                Ok(_) => {}
                                Err(e) => failed = Some(e),
                            }
                        };
                        let drawn = batch_draws(
                            &mut *generator,
                            next..next + take,
                            chunks,
                            seeds,
                            opts,
                            cancel,
                            index_offset,
                            reference,
                            &mut on_step,
                            &mut on_row_end,
                        );
                        if let Some(e) = failed {
                            return Err(e);
                        }
                        drawn?
                    };
                    if stop_on_abort && drawn.iter().any(|(d, _)| d.generated.stop == Stop::Abort) {
                        return Err(EngineError("aborted draw cannot provide complete stream evidence".into()).into());
                    }
                    // The batch's generation and component totals are known only now.
                    // Attribute them to its last row; earlier emitted rows defer their
                    // decoder and judge totals until that row is kept.
                    let mut batch_times = StageTimings::default();
                    for (_, acc) in &drawn {
                        if let Some(t) = acc.timings {
                            batch_times.generate_ns += t.generate_ns;
                            crate::components::ComponentTimings::accumulate(&mut batch_times.components, t.components);
                        }
                    }
                    for (r, (mut draw, mut acc)) in drawn.into_iter().enumerate() {
                        if r < enqueued {
                            continue;
                        }
                        if let Some(t) = acc.timings.as_mut() {
                            t.generate_ns = 0;
                            t.components = None;
                            if r + 1 == take {
                                t.generate_ns = batch_times.generate_ns;
                                t.components = batch_times.components;
                            }
                        }
                        draw.row_completion = row_ends.as_ref().and_then(|ends| ends.borrow()[r]);
                        if sent_early[r] {
                            draw.generated.units = Units::empty();
                        } else {
                            send(&mut draw)?;
                        }
                        waiting.push_back(Waiting {
                            index: next + r,
                            draw,
                            acc,
                            defer_timing: r + 1 < take,
                            batch_last: r + 1 == take,
                        });
                    }
                    batches.push((next..next + take).collect());
                }
                next += take;
            }
            if cancel.is_some_and(|signal| signal.is_cancelled()) {
                return Err(RenderError::Stopped);
            }
            // A chunk rejected between steps is redrawn now, ahead of everything waiting behind it.
            if let Some((i, k, acc)) = stalled.take() {
                let mut w = alone(&mut *generator, i, k, acc, obs)?;
                w.batch_last = true;
                waiting.push_front(w);
            }
            // With the plan drawn, wait for every decode; otherwise keep what is back and draw the next batch.
            let block = next >= n;
            while let Settled::Redraw(i, k, acc) = settle(
                &mut waiting,
                &mut got,
                &results,
                &mut deferred,
                block,
                chunks,
                profile,
                opts,
                &mut *judge,
                obs,
                &mut *keep,
            )? {
                let mut w = alone(&mut *generator, i, k, *acc, obs)?;
                w.batch_last = true;
                waiting.push_front(w);
            }
            if next >= n && waiting.is_empty() {
                return Ok(());
            }
        }
    })
}

/// The first draws of the chunks `range`, drawn in one batched pass ([`ChunkGenerator::generate_batch`]) with
/// `on_step` called after each of its steps and `on_row_end` as each row stops. The pass's wall time is shared evenly
/// between the chunks' `generate` stages and its component times go to the first chunk's, the others' zero, so the
/// totals are the pass's.
#[allow(clippy::too_many_arguments)]
fn batch_draws(
    generator: &mut dyn ChunkGenerator,
    range: std::ops::Range<usize>,
    chunks: &[PlannedChunk],
    seeds: &dyn SeedSource,
    opts: &RenderOptions,
    cancel: Option<&crate::cancel::CancelSignal>,
    index_offset: usize,
    reference: Option<crate::engine::ChunkReference<'_>>,
    on_step: &mut dyn FnMut(usize, UnitsRef<'_>),
    on_row_end: &mut dyn FnMut(usize, &Generated),
) -> Result<Vec<(GeneratedDraw, ChunkDraws)>, RenderError> {
    let reqs: Vec<ChunkRequest<'_>> = range
        .clone()
        .map(|i| {
            let global = index_offset
                .checked_add(i)
                .ok_or_else(|| EngineError("chunk index overflow".into()))?;
            Ok(ChunkRequest {
                text: &chunks[i].text,
                seed: seeds.seed(i, &chunks[i].text, draw_shift(opts)),
                chunk: u32::try_from(global)
                    .map_err(|_| EngineError("chunk index exceeds engine request range".into()))?,
                draw: 0,
                instruction: opts.instruction.as_deref(),
                steer: None,
                reference,
            })
        })
        .collect::<Result<_, EngineError>>()?;
    generator.take_component_times();
    let start = std::time::Instant::now();
    let generated = match generator.generate_batch(&reqs, cancel, on_step, on_row_end)? {
        crate::cancel::CancelOutcome::Completed(g) => g,
        crate::cancel::CancelOutcome::Stopped => return Err(RenderError::Stopped),
        crate::cancel::CancelOutcome::Unsupported => return Err(RenderError::CancelUnsupported),
    };
    let elapsed = start.elapsed();
    if generated.len() != reqs.len() {
        return Err(EngineError(format!(
            "a batch of {} chunks returned {} results",
            reqs.len(),
            generated.len()
        ))
        .into());
    }
    let components = generator.take_component_times();
    let share = elapsed.as_nanos() / reqs.len() as u128;
    let mut out = Vec::with_capacity(reqs.len());
    for (j, (req, generated)) in reqs.iter().zip(generated).enumerate() {
        let mut acc = ChunkDraws::new(opts);
        acc.shared_generate_timing = true;
        if let Some(t) = acc.timings.as_mut() {
            t.generate_ns += share;
            let share = if j == 0 {
                components
            } else {
                components.map(|c| c.zeroed())
            };
            crate::components::ComponentTimings::accumulate(&mut t.components, share);
        }
        out.push((
            GeneratedDraw {
                chunk: u32::try_from(range.start + j)
                    .map_err(|_| EngineError("local chunk index exceeds range".into()))?,
                draw: 0,
                seed: req.seed,
                t0: None,
                generated,
                row_completion: None,
            },
            acc,
        ));
    }
    Ok(out)
}
