//! Frame-level component times (#610): what an engine's talker prefill, talker steps, code predictor and the
//! predictor's own prefill took inside generation, each with its call count.
//!
//! An engine measures them at its own component interfaces and hands them over per draw; the core only sums them
//! and reports them. An engine without a component, or a build with its timers compiled out, reports `None` for it,
//! and a report writes that as `null`, never 0. The boundaries are in `docs/timing-and-logging.md`.

use serde_json::{json, Value};

/// One draw's component times, or their sum over several draws. Every field is `None` where it was not measured.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ComponentTimings {
    /// The talker's prompt prefill, once per draw.
    pub talker_prefill_ns: Option<u128>,
    /// Every talker step (one per spoken frame, which yields the next frame's logits; one fewer at the frame cap)
    /// and how many there were.
    pub talker_step_ns: Option<u128>,
    pub talker_steps: Option<u64>,
    /// Every code-predictor call (one per spoken frame, prefill and steps together) and how many there were.
    pub code_predictor_ns: Option<u128>,
    pub code_predictor_calls: Option<u64>,
    /// The code predictor's prefill, inside `code_predictor_ns`, where the predictor in use reports it.
    pub code_predictor_prefill_ns: Option<u128>,
}

/// `a + b`, where a value missing from either draw makes the sum missing: a total over some draws only would
/// read as a smaller time, not as an unknown one.
fn both<T: std::ops::Add<Output = T>>(a: Option<T>, b: Option<T>) -> Option<T> {
    Some(a? + b?)
}

impl ComponentTimings {
    /// The same fields measured, each zero: the times of a draw whose pass another draw's times already hold (a
    /// batched row after the first, #814), so a sum over the pass's draws stays measured.
    pub fn zeroed(&self) -> Self {
        Self {
            talker_prefill_ns: self.talker_prefill_ns.map(|_| 0),
            talker_step_ns: self.talker_step_ns.map(|_| 0),
            talker_steps: self.talker_steps.map(|_| 0),
            code_predictor_ns: self.code_predictor_ns.map(|_| 0),
            code_predictor_calls: self.code_predictor_calls.map(|_| 0),
            code_predictor_prefill_ns: self.code_predictor_prefill_ns.map(|_| 0),
        }
    }

    /// The sum of two draws' times, field by field. A field either draw lacks is `None` in the sum.
    pub fn plus(&self, o: &Self) -> Self {
        Self {
            talker_prefill_ns: both(self.talker_prefill_ns, o.talker_prefill_ns),
            talker_step_ns: both(self.talker_step_ns, o.talker_step_ns),
            talker_steps: both(self.talker_steps, o.talker_steps),
            code_predictor_ns: both(self.code_predictor_ns, o.code_predictor_ns),
            code_predictor_calls: both(self.code_predictor_calls, o.code_predictor_calls),
            code_predictor_prefill_ns: both(self.code_predictor_prefill_ns, o.code_predictor_prefill_ns),
        }
    }

    /// Adds one draw's times to a running total that may not have started (`None` before the first draw), and
    /// leaves the total `None` when the draw reported nothing at all.
    pub fn accumulate(total: &mut Option<Self>, draw: Option<Self>) {
        *total = match (total.take(), draw) {
            (Some(t), Some(d)) => Some(t.plus(&d)),
            (None, Some(d)) => Some(d),
            (Some(_), None) => Some(Self::default()),
            (None, None) => None,
        };
    }

    /// The `components` object of `ggtts-timing/2`: every field present, `null` where not measured. `None` (an
    /// engine that measured nothing) writes every field `null`.
    pub fn report(c: Option<&Self>) -> Value {
        let c = c.copied().unwrap_or_default();
        let ns = |v: Option<u128>| v.map(|n| n as u64);
        json!({
            "talker_prefill_ns": ns(c.talker_prefill_ns),
            "talker_step_ns": ns(c.talker_step_ns),
            "talker_steps": c.talker_steps,
            "code_predictor_ns": ns(c.code_predictor_ns),
            "code_predictor_calls": c.code_predictor_calls,
            "code_predictor_prefill_ns": ns(c.code_predictor_prefill_ns),
        })
    }

    /// The trace's component `timing` lines for one draw: `(stage, ms, calls)`, only for what was measured.
    pub fn trace_stages(&self) -> Vec<(&'static str, u64, u64)> {
        let ms = |ns: u128| (ns / 1_000_000) as u64;
        let mut out = Vec::new();
        if let Some(ns) = self.talker_prefill_ns {
            out.push(("talker_prefill", ms(ns), 1));
        }
        if let (Some(ns), Some(n)) = (self.talker_step_ns, self.talker_steps) {
            out.push(("talker_step", ms(ns), n));
        }
        if let (Some(ns), Some(n)) = (self.code_predictor_ns, self.code_predictor_calls) {
            out.push(("code_predictor", ms(ns), n));
            if let Some(p) = self.code_predictor_prefill_ns {
                out.push(("code_predictor_prefill", ms(p), n));
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn full(n: u128) -> ComponentTimings {
        ComponentTimings {
            talker_prefill_ns: Some(n),
            talker_step_ns: Some(2 * n),
            talker_steps: Some(3),
            code_predictor_ns: Some(4 * n),
            code_predictor_calls: Some(4),
            code_predictor_prefill_ns: Some(n),
        }
    }

    #[test]
    fn draws_sum_and_a_field_one_draw_lacks_is_unknown_not_smaller() {
        let mut t = None;
        ComponentTimings::accumulate(&mut t, Some(full(10)));
        ComponentTimings::accumulate(&mut t, Some(full(5)));
        assert_eq!(t.unwrap().code_predictor_ns, Some(60));
        assert_eq!(t.unwrap().talker_steps, Some(6));
        let partial = ComponentTimings {
            code_predictor_prefill_ns: None,
            ..full(1)
        };
        ComponentTimings::accumulate(&mut t, Some(partial));
        assert_eq!(t.unwrap().code_predictor_prefill_ns, None);
        assert_eq!(t.unwrap().code_predictor_ns, Some(64));
        ComponentTimings::accumulate(&mut t, None);
        assert_eq!(
            t,
            Some(ComponentTimings::default()),
            "a draw that reported nothing makes every total unknown"
        );
    }

    #[test]
    fn an_engine_without_components_reports_nulls_never_zeros() {
        let mut t = None;
        ComponentTimings::accumulate(&mut t, None);
        assert_eq!(t, None);
        let v = ComponentTimings::report(t.as_ref());
        let o = v.as_object().unwrap();
        assert_eq!(o.len(), 6);
        assert!(o.values().all(Value::is_null), "{v}");
        assert!(ComponentTimings::default().trace_stages().is_empty());
    }

    #[test]
    fn the_report_and_the_trace_carry_what_was_measured() {
        let v = ComponentTimings::report(Some(&full(2_000_000)));
        assert_eq!(v["code_predictor_ns"], 8_000_000);
        assert_eq!(v["code_predictor_calls"], 4);
        let stages = full(2_000_000).trace_stages();
        assert_eq!(
            stages,
            vec![
                ("talker_prefill", 2, 1),
                ("talker_step", 4, 3),
                ("code_predictor", 8, 4),
                ("code_predictor_prefill", 2, 4)
            ]
        );
    }
}
