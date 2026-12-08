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
    /// ([`crate::engine::ChunkGenerator::auto_batches`], from the device profile), the plan has at least three chunks, so at least one
    /// pass draws two or more together, and nothing in the read refuses `batched`. A read that
    /// cannot batch runs as it did before: overlapped where it can, else sequential.
    pub fn batches(work: &mut Work<'_, '_>) -> bool {
        let asks = match &work.halves {
            Halves::Split(split) => split.generator.auto_batches() && split.generator.batch_rows() > 1,
            Halves::Joined(_) => false,
        };
        asks && work.len() >= 3 && batch_refused(work).is_none()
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
            "batched" => batched(work, keep, true),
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
        let result = batched(work, keep, !self.started);
        if result.is_ok() {
            self.started = true;
        }
        result
    }
}
