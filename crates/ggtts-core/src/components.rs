//! Frame-level component times (#610): what each part of an engine took inside generation, with its call count.
//!
//! An engine declares the components it has by name ([`crate::engine::Engine::component_names`]) and reports each
//! one's time and calls. `ggtts-timing/3` writes them as that list. The fixed fields of [`ComponentTimings`] are the
//! four components of a talker with a code predictor, which `ggtts-timing/2` has a field for each of; an engine with
//! other parts reports them in [`ComponentTimings::named`].
//!
//! An engine measures them at its own component interfaces and hands them over per draw; the core only sums them
//! and reports them. An engine without a component, or a build with its timers compiled out, reports `None` for it,
//! and a report writes that as `null`, never 0. The boundaries are in `docs/timing-and-logging.md`.

use serde_json::{json, Value};

/// The components `ggtts-timing/2` has fields for, by the names `ggtts-timing/3` and the trace give them: the parts
/// of a talker with a code predictor.
pub const TALKER_COMPONENTS: &[&str] = &[
    "talker_prefill",
    "talker_step",
    "code_predictor",
    "code_predictor_prefill",
];

/// One named component's time and calls over a draw, for a component [`ComponentTimings`] has no field for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NamedTiming {
    pub name: &'static str,
    pub ns: u128,
    pub calls: u64,
}

/// The most named components one engine reports.
pub const MAX_NAMED: usize = 8;

/// No named component.
pub const NO_NAMED: [Option<NamedTiming>; MAX_NAMED] = [None; MAX_NAMED];

/// Whether `ggtts-timing/2` can hold an engine's components: it has a field for each one the engine declares.
pub fn fits_timing_2(declared: &[&str]) -> bool {
    declared.iter().all(|name| TALKER_COMPONENTS.contains(name))
}

/// Maximum number of padded rows supported by the batch timer.
pub const MAX_TIMED_BATCH_ROWS: usize = 16;

/// Elapsed time and pass counts at one live-row occupancy.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct BatchComponentTimings {
    pub talker_step_ns: u128,
    pub talker_steps: u64,
    pub code_predictor_ns: u128,
    pub code_predictor_calls: u64,
}

impl BatchComponentTimings {
    fn plus(self, other: Self) -> Self {
        Self {
            talker_step_ns: self.talker_step_ns + other.talker_step_ns,
            talker_steps: self.talker_steps + other.talker_steps,
            code_predictor_ns: self.code_predictor_ns + other.code_predictor_ns,
            code_predictor_calls: self.code_predictor_calls + other.code_predictor_calls,
        }
    }
}

/// One draw's component times, or their sum over several draws. Every field is `None` where it was not measured.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ComponentTimings {
    /// The talker's prompt prefill, once per draw.
    pub talker_prefill_ns: Option<u128>,
    /// Talker graph time and pass count. A batch graph counts once across all rows.
    pub talker_step_ns: Option<u128>,
    pub talker_steps: Option<u64>,
    /// Predictor time (prefill and steps together) and pass count. A batch graph counts once across all rows.
    pub code_predictor_ns: Option<u128>,
    pub code_predictor_calls: Option<u64>,
    /// The code predictor's prefill, inside `code_predictor_ns`, where the predictor in use reports it.
    pub code_predictor_prefill_ns: Option<u128>,
    /// Batch frame passes indexed by live rows minus one. Scalar draws contribute only to the top-level totals.
    pub batch_by_live_rows: Option<[BatchComponentTimings; MAX_TIMED_BATCH_ROWS]>,
    /// The engine's other components, by name: what an engine whose parts are not a talker and a code predictor
    /// reports. Unused slots are `None`.
    pub named: [Option<NamedTiming>; MAX_NAMED],
}

/// One component as `ggtts-timing/3` lists it: a time or a call count that was not measured is `None`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Component {
    pub name: &'static str,
    pub ns: Option<u128>,
    pub calls: Option<u64>,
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
            batch_by_live_rows: self
                .batch_by_live_rows
                .map(|_| [BatchComponentTimings::default(); MAX_TIMED_BATCH_ROWS]),
            named: self
                .named
                .map(|slot| slot.map(|t| NamedTiming { ns: 0, calls: 0, ..t })),
        }
    }

    /// The times of an engine that reports named components only.
    pub fn of_named(list: &[NamedTiming]) -> Self {
        assert!(list.len() <= MAX_NAMED, "at most {MAX_NAMED} named components");
        let mut named = NO_NAMED;
        for (slot, t) in named.iter_mut().zip(list) {
            *slot = Some(*t);
        }
        Self {
            named,
            ..Self::default()
        }
    }

    /// Every component measured, by name: the talker's and the code predictor's where measured, then the named
    /// ones. The talker's prefill and the predictor's prefill have a time and no call count of their own.
    pub fn components(&self) -> Vec<Component> {
        let mut out = Vec::new();
        if let Some(ns) = self.talker_prefill_ns {
            out.push(Component {
                name: "talker_prefill",
                ns: Some(ns),
                calls: None,
            });
        }
        if self.talker_step_ns.is_some() || self.talker_steps.is_some() {
            out.push(Component {
                name: "talker_step",
                ns: self.talker_step_ns,
                calls: self.talker_steps,
            });
        }
        if self.code_predictor_ns.is_some() || self.code_predictor_calls.is_some() {
            out.push(Component {
                name: "code_predictor",
                ns: self.code_predictor_ns,
                calls: self.code_predictor_calls,
            });
        }
        if let Some(ns) = self.code_predictor_prefill_ns {
            out.push(Component {
                name: "code_predictor_prefill",
                ns: Some(ns),
                calls: None,
            });
        }
        out.extend(self.named.iter().flatten().map(|t| Component {
            name: t.name,
            ns: Some(t.ns),
            calls: Some(t.calls),
        }));
        out
    }

    /// The `components` list and the `component_batches` of `ggtts-timing/3`: one entry for each component the
    /// engine declares, in its order, with `null` for a time or count that was not measured, then any measured
    /// component it did not declare. An engine that declares none writes an empty list.
    pub fn report_named(c: Option<&Self>, declared: &[&'static str]) -> (Value, Value) {
        let c = c.copied().unwrap_or_default();
        let measured = c.components();
        let entry = |name: &str, m: Option<&Component>| {
            json!({
                "name": name,
                "ns": m.and_then(|m| m.ns).map(|n| n as u64),
                "calls": m.and_then(|m| m.calls),
            })
        };
        let mut list: Vec<Value> = declared
            .iter()
            .map(|name| entry(name, measured.iter().find(|m| m.name == *name)))
            .collect();
        list.extend(
            measured
                .iter()
                .filter(|m| !declared.contains(&m.name))
                .map(|m| entry(m.name, Some(m))),
        );
        let batches = c.batch_by_live_rows.map(|bins| {
            let last_occupied = bins
                .iter()
                .rposition(|b| b.talker_steps != 0 || b.code_predictor_calls != 0)
                .map_or(0, |i| i + 1);
            bins[..last_occupied.max(4)]
                .iter()
                .enumerate()
                .map(|(i, b)| {
                    json!({
                        "live_rows": i + 1,
                        "components": [
                            {"name": "talker_step", "ns": b.talker_step_ns as u64, "calls": b.talker_steps},
                            {"name": "code_predictor", "ns": b.code_predictor_ns as u64, "calls": b.code_predictor_calls},
                        ],
                    })
                })
                .collect::<Vec<_>>()
        });
        (Value::Array(list), json!(batches))
    }

    /// The sum of two draws' times. Missing scalar totals propagate. The histogram only covers batch passes.
    pub fn plus(&self, o: &Self) -> Self {
        Self {
            talker_prefill_ns: both(self.talker_prefill_ns, o.talker_prefill_ns),
            talker_step_ns: both(self.talker_step_ns, o.talker_step_ns),
            talker_steps: both(self.talker_steps, o.talker_steps),
            code_predictor_ns: both(self.code_predictor_ns, o.code_predictor_ns),
            code_predictor_calls: both(self.code_predictor_calls, o.code_predictor_calls),
            code_predictor_prefill_ns: both(self.code_predictor_prefill_ns, o.code_predictor_prefill_ns),
            batch_by_live_rows: match (self.batch_by_live_rows, o.batch_by_live_rows) {
                (Some(a), Some(b)) => Some(std::array::from_fn(|i| a[i].plus(b[i]))),
                (a, b) => a.or(b),
            },
            // A named component one draw lacks is unknown in the sum, like a field.
            named: self.named.map(|slot| {
                let a = slot?;
                let b = o.named.iter().flatten().find(|b| b.name == a.name)?;
                Some(NamedTiming {
                    name: a.name,
                    ns: a.ns + b.ns,
                    calls: a.calls + b.calls,
                })
            }),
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
        let batch_by_live_rows = c.batch_by_live_rows.map(|bins| {
            let last_occupied = bins
                .iter()
                .rposition(|b| b.talker_steps != 0 || b.code_predictor_calls != 0)
                .map_or(0, |i| i + 1);
            bins[..last_occupied.max(4)]
                .iter()
                .enumerate()
                .map(|(i, b)| {
                    json!({
                        "live_rows": i + 1,
                        "talker_step_ns": b.talker_step_ns as u64,
                        "talker_steps": b.talker_steps,
                        "code_predictor_ns": b.code_predictor_ns as u64,
                        "code_predictor_calls": b.code_predictor_calls,
                    })
                })
                .collect::<Vec<_>>()
        });
        json!({
            "talker_prefill_ns": ns(c.talker_prefill_ns),
            "talker_step_ns": ns(c.talker_step_ns),
            "talker_steps": c.talker_steps,
            "code_predictor_ns": ns(c.code_predictor_ns),
            "code_predictor_calls": c.code_predictor_calls,
            "code_predictor_prefill_ns": ns(c.code_predictor_prefill_ns),
            "batch_by_live_rows": batch_by_live_rows,
        })
    }

    /// Per-live-row work counts for diagnostics that divide by frames rather than graph passes.
    pub fn live_row_calls(&self) -> (Option<u64>, Option<u64>) {
        let (extra_steps, extra_predictions) = self.batch_by_live_rows.as_ref().into_iter().flatten().enumerate().fold(
            (0, 0),
            |(steps, predictions), (extra_rows, bin)| {
                let extra_rows = extra_rows as u64;
                (
                    steps + extra_rows * bin.talker_steps,
                    predictions + extra_rows * bin.code_predictor_calls,
                )
            },
        );
        (
            self.talker_steps.map(|count| count + extra_steps),
            self.code_predictor_calls.map(|count| count + extra_predictions),
        )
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
        out.extend(self.named.iter().flatten().map(|t| (t.name, ms(t.ns), t.calls)));
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The same measured values in both timing versions: `/3` lists the talker's parts under their names with the
    /// values `/2` holds in its fields.
    #[test]
    fn a_talker_reports_the_same_values_in_both_versions() {
        let c = full(10);
        let v2 = ComponentTimings::report(Some(&c));
        let (v3, batches) = ComponentTimings::report_named(Some(&c), TALKER_COMPONENTS);
        assert!(fits_timing_2(TALKER_COMPONENTS) && fits_timing_2(&[]));
        assert!(!fits_timing_2(&["lm_step", "flow_solve"]));
        assert_eq!(
            v3,
            json!([
                {"name": "talker_prefill", "ns": v2["talker_prefill_ns"], "calls": null},
                {"name": "talker_step", "ns": v2["talker_step_ns"], "calls": v2["talker_steps"]},
                {"name": "code_predictor", "ns": v2["code_predictor_ns"], "calls": v2["code_predictor_calls"]},
                {"name": "code_predictor_prefill", "ns": v2["code_predictor_prefill_ns"], "calls": null},
            ])
        );
        assert_eq!(v3[1], json!({"name": "talker_step", "ns": 20, "calls": 3}));
        assert!(batches.is_null());
        // Declared and not measured: listed, null. Nothing declared: an empty list.
        let (unmeasured, _) = ComponentTimings::report_named(None, TALKER_COMPONENTS);
        assert_eq!(
            unmeasured[0],
            json!({"name": "talker_prefill", "ns": null, "calls": null})
        );
        assert_eq!(unmeasured.as_array().unwrap().len(), 4);
        assert_eq!(ComponentTimings::report_named(None, &[]).0, json!([]));
    }

    /// An engine with other parts reports them by name: they sum over draws, zero like fields, and reach the trace.
    #[test]
    fn named_components_sum_and_are_listed_in_the_declared_order() {
        let draw = |n: u128| {
            ComponentTimings::of_named(&[
                NamedTiming {
                    name: "lm_step",
                    ns: n,
                    calls: 4,
                },
                NamedTiming {
                    name: "flow_solve",
                    ns: 3 * n,
                    calls: 40,
                },
            ])
        };
        let mut t = None;
        ComponentTimings::accumulate(&mut t, Some(draw(1_000_000)));
        ComponentTimings::accumulate(&mut t, Some(draw(2_000_000)));
        let t = t.unwrap();
        let (list, _) = ComponentTimings::report_named(Some(&t), &["flow_solve", "lm_step"]);
        assert_eq!(
            list,
            json!([
                {"name": "flow_solve", "ns": 9_000_000, "calls": 80},
                {"name": "lm_step", "ns": 3_000_000, "calls": 8},
            ])
        );
        assert_eq!(t.trace_stages(), vec![("lm_step", 3, 8), ("flow_solve", 9, 80)]);
        let zero = t.zeroed();
        assert_eq!(
            zero.named[0],
            Some(NamedTiming {
                name: "lm_step",
                ns: 0,
                calls: 0
            })
        );
        assert_eq!(t.plus(&zero).named, t.named);
        // A part one draw lacks is unknown in the sum, never a smaller total.
        let partial = ComponentTimings::of_named(&[NamedTiming {
            name: "lm_step",
            ns: 1,
            calls: 1,
        }]);
        let sum = t.plus(&partial);
        assert_eq!(sum.named[0].unwrap().calls, 9);
        assert_eq!(sum.named[1], None);
        // The talker's fields are untouched by an engine that has none of them.
        assert_eq!(ComponentTimings::report(Some(&t))["talker_steps"], Value::Null);
    }

    fn full(n: u128) -> ComponentTimings {
        ComponentTimings {
            talker_prefill_ns: Some(n),
            talker_step_ns: Some(2 * n),
            talker_steps: Some(3),
            code_predictor_ns: Some(4 * n),
            code_predictor_calls: Some(4),
            code_predictor_prefill_ns: Some(n),
            batch_by_live_rows: None,
            named: NO_NAMED,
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
        assert_eq!(o.len(), 7);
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
