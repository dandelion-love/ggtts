//! Scheduling chooses when planned work is generated and decoded.
//!
//! It does not own text segmentation, codec implementation or playback buffering.
//! Every implementation uses the shared work/keep contract and must deliver in order.

use super::{Halves, Keep, RenderError, Scheduler, Work};

mod batch;
mod overlap;
pub use batch::Batched;
use batch::{batch_refused, batched};
use overlap::overlapped;
pub use overlap::Overlapped;

/// Today's loop: chunk k is generated, decoded, judged, trimmed and kept before chunk k+1 is generated.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Sequential;

impl Scheduler for Sequential {
    fn name(&self) -> &'static str {
        "sequential"
    }

    fn run<'o>(&mut self, work: &mut Work<'_, 'o>, keep: &mut Keep<'_, 'o>) -> Result<(), RenderError> {
        in_order(work, keep)
    }
}

/// Automatic scheduler selection: use [`Batched`] when the engine profile asks
/// and the request supports it, otherwise [`Overlapped`] when available, and
/// [`Sequential`] as the fallback. The selected scheduler is recorded; batching
/// may have a different identity class from a single-row draw.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Auto;

impl Auto {
    /// Whether `work` runs [`Batched`] under this scheduler (#885): the engine asks for it
    /// ([`crate::engine::ChunkGenerator::auto_batches`], from the device profile), the plan has at least two chunks, so
    /// a pass draws two or more together, and nothing in the read refuses `batched`. A read that cannot batch runs as it
    /// did before: overlapped where it can, else sequential. Two chunks are enough (#971): one row of generation is
    /// slower than real time on a phone, so a short read split at its clause mark and drawn as one pass of two rows
    /// finishes sooner than either schedule of one row.
    pub fn batches(work: &mut Work<'_, '_>) -> bool {
        Self::batch_rows(work) > 1 && work.len() >= 2 && batch_refused(work).is_none()
    }

    /// The rows the engine batches under `auto`: 0 when its device profile does not ask for batching.
    fn batch_rows(work: &Work<'_, '_>) -> usize {
        match &work.halves {
            Halves::Split(split) if split.generator.auto_batches() => split.generator.batch_rows(),
            _ => 0,
        }
    }

    /// How many of `auto`'s batched read's first chunks are drawn alone before the rest (#971): the first, only when the
    /// plan is longer than one pass, where a short opener heard early is worth a pass of one row. A plan one pass holds
    /// is drawn in that pass, and its first chunk is heard when its row stops.
    ///
    /// A live read (#672: the output streams to a sink) with `render.live_plan` on, whose engine profile declares a
    /// [`StreamRate`](crate::planning::StreamRate) chooses instead from the predicted playback: none, one or up to
    /// [`MAX_ALONE`](crate::planning::MAX_ALONE) chunks drawn alone, one after another, whichever
    /// [`playback_alone`](crate::planning::playback_alone) predicts serves the listener best. A read that streams its
    /// first chunk by frame, and a whole read, keep the rule above. Either way each chunk's draws, seeds and codes are
    /// the ones its plan gives; only when each chunk's row starts changes.
    pub fn alone(work: &Work<'_, '_>) -> usize {
        match work.opening {
            Some((_, alone)) => alone,
            None => usize::from(work.len() > Self::batch_rows(work)),
        }
    }

    /// A live read's opening, as [`alone`](Self::alone) draws it: the rows it batches on and how many first chunks
    /// [`playback_alone`](crate::planning::playback_alone) draws alone. Computed once per read, into the work the
    /// scheduler runs and the holds are planned from (#1003); `None` where the rule above applies instead.
    pub fn live_opening(work: &Work<'_, '_>) -> Option<(usize, usize)> {
        let rows = Self::batch_rows(work);
        let rate = work.profile.stream_rate;
        if work.live && work.opts.live_plan && rate.is_known() && !work.opts.frame_streams() {
            let pieces = crate::planning::Piece::of_plan(&work.profile, work.chunks);
            return Some((
                rows,
                crate::planning::playback_alone(&pieces, &rate, rows, &work.opts.objectives),
            ));
        }
        None
    }

    /// Whether `work` runs overlapped under this scheduler.
    pub fn overlaps(work: &mut Work<'_, '_>) -> bool {
        work.obs.layer_stats.is_none()
            && !work.opts.all_frame_streams()
            && match &mut work.halves {
                Halves::Split(split) => split.decoder.sendable().is_some(),
                Halves::Joined(_) => false,
            }
    }
}

impl Scheduler for Auto {
    fn name(&self) -> &'static str {
        "auto"
    }

    fn resolve(&self, work: &mut Work<'_, '_>) -> &'static str {
        if Self::batches(work) {
            "batched"
        } else if Self::overlaps(work) {
            "overlapped"
        } else {
            "sequential"
        }
    }

    /// Runs the scheduler [`resolve`](Scheduler::resolve) names, so the name a record carries and the scheduler that
    /// runs come from one decision (#899).
    fn run<'o>(&mut self, work: &mut Work<'_, 'o>, keep: &mut Keep<'_, 'o>) -> Result<(), RenderError> {
        match self.resolve(work) {
            "batched" => {
                let alone = Self::alone(work);
                batched(work, keep, alone)
            }
            "overlapped" => overlapped(work, keep, false),
            _ => in_order(work, keep),
        }
    }
}

/// Every chunk in plan order, each kept before the next is drawn.
fn in_order<'o>(work: &mut Work<'_, 'o>, keep: &mut Keep<'_, 'o>) -> Result<(), RenderError> {
    for i in 0..work.len() {
        let kept = work.render_chunk(i)?;
        keep(work.observers(), i, kept)?;
    }
    Ok(())
}

/// The planted `render.scheduler` variant (`plant` builds only, [`crate::variants::planted::SHIFTED_DRAWS`]): today's
/// order, with every draw taken from the seed of the draw after it ([`draw_shift`]).
#[cfg(feature = "plant")]
struct ShiftedDraws;

#[cfg(feature = "plant")]
impl Scheduler for ShiftedDraws {
    fn name(&self) -> &'static str {
        crate::variants::planted::SHIFTED_DRAWS.name
    }

    fn run<'o>(&mut self, work: &mut Work<'_, 'o>, keep: &mut Keep<'_, 'o>) -> Result<(), RenderError> {
        in_order(work, keep)
    }
}

/// The scheduler a `render.scheduler` value names, published or planted; `None` for a name that is none.
pub fn scheduler_named(name: &str) -> Option<Box<dyn Scheduler>> {
    match name {
        "auto" => Some(Box::new(Auto)),
        "sequential" => Some(Box::new(Sequential)),
        "overlapped" => Some(Box::new(Overlapped::default())),
        "batched" => Some(Box::new(Batched)),
        #[cfg(feature = "plant")]
        n if n == crate::variants::planted::OVERLAP_NEXT_PCM.name => Some(Box::new(Overlapped { next_pcm: true })),
        #[cfg(feature = "plant")]
        n if n == crate::variants::planted::SHIFTED_DRAWS.name => Some(Box::new(ShiftedDraws)),
        _ => None,
    }
}

/// Experimental scheduler state for consecutive bounded plans.
#[derive(Default)]
pub(crate) struct RollingBatched {
    started: bool,
}
impl Scheduler for RollingBatched {
    fn name(&self) -> &'static str {
        "batched"
    }
    fn run<'o>(&mut self, work: &mut Work<'_, 'o>, keep: &mut Keep<'_, 'o>) -> Result<(), RenderError> {
        let result = batched(work, keep, usize::from(!self.started));
        if result.is_ok() {
            self.started = true;
        }
        result
    }
}
