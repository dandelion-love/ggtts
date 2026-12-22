//! Overlap generation with decoding while preserving plan order.

use super::super::{
    finish_chunk, generate_draw, judge_draw, ChunkDraws, DecodeTime, EngineError, GeneratedDraw, Halves, Keep,
    Observers, Pcm, RenderError, Scheduler, Units, Work,
};

/// `overlapped` (#595): chunk k's draw is decoded on a worker thread while the calling thread generates chunk k+1's
/// first draw. Everything else stays on the calling thread, in the order [`crate::pipeline::Sequential`] runs it: each chunk's draws
/// are judged in order, a rejected draw is redrawn before the chunk is kept, the observers, hooks and trace see every
/// draw, and `keep` gets the chunks in plan order. Every draw's seed comes from the plan, so the tokens and samples are
/// [`crate::pipeline::Sequential`]'s; only which thread decodes, and when, changes.
///
/// Its contracts (`docs/render-pipeline.md`): chunk k's piece is handed out before chunk k+2 generates, and a failing
/// sink stops the render there; chunk k+1's first draw, already generated, is discarded unheard. A first chunk that
/// streams by frame is drawn as [`crate::pipeline::Sequential`] draws it, and the overlap starts at chunk 1. It needs an engine whose
/// generator and decoder are separate halves with a decoder that may run on another thread
/// ([`crate::engine::ChunkDecoder::sendable`]), and refuses layer statistics, which close each draw in the order it is generated.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Overlapped {
    /// The planted fault ([`crate::variants::planted::OVERLAP_NEXT_PCM`]): judge and keep chunk k on chunk k+1's first
    /// draw's samples.
    pub(super) next_pcm: bool,
}

impl Scheduler for Overlapped {
    fn name(&self) -> &'static str {
        #[cfg(feature = "plant")]
        if self.next_pcm {
            return crate::variants::planted::OVERLAP_NEXT_PCM.name;
        }
        "overlapped"
    }

    fn run<'o>(&mut self, work: &mut Work<'_, 'o>, keep: &mut Keep<'_, 'o>) -> Result<(), RenderError> {
        overlapped(work, keep, self.next_pcm)
    }
}

fn overlap_refusal(why: &str) -> RenderError {
    RenderError::Refused(crate::options::Refusal::new(
        "render.scheduler",
        format!("overlapped {why}; render with sequential"),
    ))
}

/// [`Overlapped`]'s loop.
pub(super) fn overlapped<'o>(
    work: &mut Work<'_, 'o>,
    keep: &mut Keep<'_, 'o>,
    next_pcm: bool,
) -> Result<(), RenderError> {
    if work.obs.layer_stats.is_some() {
        return Err(overlap_refusal(
            "cannot collect layer statistics, which close each draw in the order it is generated",
        ));
    }
    if !work.is_split() {
        return Err(overlap_refusal(
            "needs an engine whose generator and decoder run apart, and this one does not split",
        ));
    }
    // Checked before any draw, a frame-streamed first chunk included, so a refusal keeps nothing.
    if let Halves::Split(split) = &mut work.halves {
        if !split.decoder.contract().sendable {
            return Err(overlap_refusal(
                "needs a decoder that may run on another thread, and this engine's may not",
            ));
        }
    }
    let n = work.len();
    let mut first = 0;
    if work.opts.frame_streams() {
        // Heard as it is generated, the first chunk has nothing to overlap with: draw it as sequential does.
        let kept = work.render_chunk(0)?;
        keep(work.observers(), 0, kept)?;
        first = 1;
    }
    // A read that anchors its voice draws the chunks up to the one that sets it as sequential does, so no chunk is
    // generated ahead of the voice it is cloned from; the overlap starts after it.
    let first = work.open_anchor(first, keep)?;
    if first >= n {
        return Ok(());
    }
    let Work {
        halves,
        profile,
        chunks,
        seeds,
        judge,
        opts,
        obs,
        stop_on_abort,
        anchor,
        ..
    } = work;
    let (profile, seeds, opts, stop_on_abort) = (&*profile, *seeds, *opts, *stop_on_abort);
    let reference = super::super::reference_of(anchor);
    let Halves::Split(split) = halves else {
        unreachable!("checked above")
    };
    let generator = &mut *split.generator;
    let Some(decoder) = split.decoder.sendable() else {
        return Err(RenderError::Engine(EngineError(crate::engine::NOT_SENDABLE.into())));
    };
    let redraws = opts.redraw;
    std::thread::scope(|scope| -> Result<(), RenderError> {
        // One draw's codes in flight at a time; each comes back with its samples and the decode's wall time.
        let (jobs, inbox) = std::sync::mpsc::channel::<(Units, u64)>();
        let (done, results) = std::sync::mpsc::channel::<(Units, Result<Pcm, EngineError>, DecodeTime)>();
        scope.spawn(move || {
            for (codes, seed) in inbox {
                let start = std::time::Instant::now();
                let pcm = decoder.decode(&crate::engine::DecodeRequest::new(&codes, seed));
                if done
                    .send((codes, pcm, DecodeTime::finish(start, None, std::time::Duration::ZERO)))
                    .is_err()
                {
                    break;
                }
            }
        });
        let lost = || RenderError::Engine(EngineError("the overlapped decoder thread stopped".into()));
        // Send a draw's codes to the worker, and take them back with its samples.
        let send = |draw: &mut GeneratedDraw| -> Result<(), RenderError> {
            let codes = std::mem::take(&mut draw.generated.units);
            jobs.send((codes, draw.seed)).map_err(|_| lost())
        };
        let receive = |draw: &mut GeneratedDraw| -> Result<(Pcm, DecodeTime), RenderError> {
            let (codes, pcm, elapsed) = results.recv().map_err(|_| lost())?;
            draw.generated.units = codes;
            Ok((pcm?, elapsed))
        };
        let mut gen = |i: usize, k: u32, acc: &mut ChunkDraws, obs: &mut Observers<'o>| {
            generate_draw(
                &mut *generator,
                None,
                &chunks[i].text,
                i,
                k,
                seeds,
                opts,
                obs,
                stop_on_abort,
                acc,
                None,
                reference,
            )
            .map(|(draw, _)| draw)
        };
        let mut acc = ChunkDraws::new(opts);
        let mut pending = Some(gen(first, 0, &mut acc, obs)?);
        let mut ahead: Option<(GeneratedDraw, ChunkDraws)> = None;
        for i in first..n {
            let text = &chunks[i].text;
            loop {
                let mut draw = pending.take().expect("a generated draw for every chunk");
                send(&mut draw)?;
                // While the worker decodes chunk i, generate chunk i+1's first draw, once.
                if ahead.is_none() && i + 1 < n {
                    let mut next_acc = ChunkDraws::new(opts);
                    let next = gen(i + 1, 0, &mut next_acc, obs)?;
                    ahead = Some((next, next_acc));
                }
                let (mut pcm, elapsed) = receive(&mut draw)?;
                draw.decoded(elapsed, obs, &mut acc)?;
                if next_pcm {
                    if let Some((next, _)) = ahead.as_mut() {
                        send(next)?;
                        pcm = receive(next)?.0;
                    }
                }
                let k = draw.draw;
                if judge_draw(draw, pcm, &mut acc, profile, text, &mut **judge, redraws, obs)? {
                    break;
                }
                pending = Some(gen(i, k + 1, &mut acc, obs)?);
            }
            let kept = finish_chunk(
                std::mem::replace(&mut acc, ChunkDraws::new(opts)),
                i,
                profile,
                opts,
                obs,
                false,
            )?;
            keep(obs, i, kept)?;
            if let Some((next, next_acc)) = ahead.take() {
                pending = Some(next);
                acc = next_acc;
            }
        }
        Ok(())
    })
}
