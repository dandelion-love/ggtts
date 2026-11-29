//! Wall-clock timers at the frame-level components' boundaries (#610): the talker prefill, each talker step, each
//! code-predictor call and, inside the default predictor, its prefill.
//!
//! They read `std::time::Instant` and nothing else: no draw, no tensor, no branch the generation takes depends on
//! them. Building with the `untimed` feature compiles them out, so a render with and without them can be compared;
//! [`ENABLED`] says which build this is, and an untimed build reports no times at all rather than zeros.

/// Whether this build carries the component timers (`untimed` is off).
pub const ENABLED: bool = !cfg!(feature = "untimed");

/// One chunk's totals per component. Every field is a sum over the chunk's frames.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ComponentTimes {
    /// The talker's prompt prefill, once per chunk.
    pub talker_prefill_ns: u128,
    /// [`TalkerStep::step`](crate::talker::TalkerStep::step) calls: one per spoken frame, after its code-predictor
    /// call, feeding that frame in for the next frame's logits (where the stop is sampled). So it equals
    /// `code_predictor_calls`, except at the frame cap, where the last frame is not stepped.
    pub talker_step_ns: u128,
    pub talker_steps: u64,
    /// [`CodePredictor::predict`](crate::talker::CodePredictor::predict) calls, one per spoken frame, measured at the
    /// interface: whatever the predictor in use does, prefill and steps alike.
    pub code_predictor_ns: u128,
    pub code_predictor_calls: u64,
    /// The default predictor's prefill graph, inside `code_predictor_ns`; `None` when a predictor in use did not
    /// report it (a replacement that never runs the default's prefill).
    pub code_predictor_prefill_ns: Option<u128>,
}

impl ComponentTimes {
    /// The code predictor's steps after its prefill, when the prefill was reported.
    pub fn code_predictor_steps_ns(&self) -> Option<u128> {
        self.code_predictor_prefill_ns
            .map(|p| self.code_predictor_ns.saturating_sub(p))
    }
}

/// A started timer. In an untimed build it holds nothing and reads 0, and nothing reports what it read. Only the
/// talker (feature `ggml`) starts one.
#[derive(Debug, Clone, Copy)]
#[cfg_attr(not(feature = "ggml"), allow(dead_code))]
pub(crate) struct Stopwatch {
    #[cfg(not(feature = "untimed"))]
    start: std::time::Instant,
}

#[cfg_attr(not(feature = "ggml"), allow(dead_code))]
impl Stopwatch {
    #[inline]
    pub(crate) fn start() -> Self {
        Self {
            #[cfg(not(feature = "untimed"))]
            start: std::time::Instant::now(),
        }
    }

    #[inline]
    pub(crate) fn ns(&self) -> u128 {
        #[cfg(not(feature = "untimed"))]
        {
            self.start.elapsed().as_nanos()
        }
        #[cfg(feature = "untimed")]
        {
            0
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steps_are_the_predictor_total_less_its_prefill_and_unknown_without_it() {
        let mut t = ComponentTimes {
            code_predictor_ns: 10,
            code_predictor_prefill_ns: Some(4),
            ..Default::default()
        };
        assert_eq!(t.code_predictor_steps_ns(), Some(6));
        t.code_predictor_prefill_ns = None;
        assert_eq!(t.code_predictor_steps_ns(), None);
    }

    #[test]
    fn a_stopwatch_reads_the_time_that_passed_unless_the_build_is_untimed() {
        let w = Stopwatch::start();
        std::thread::sleep(std::time::Duration::from_millis(2));
        if ENABLED {
            assert!(w.ns() >= 2_000_000, "{} ns", w.ns());
        } else {
            assert_eq!(w.ns(), 0);
        }
    }
}
