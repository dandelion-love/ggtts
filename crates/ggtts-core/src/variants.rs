//! Render variants: the values of an option that change how a render is computed, each with the identity class it
//! claims against the default.
//!
//! An optimization (a scheduler, a component implementation, a thread split, a weight format) enters the options table
//! as a variant option: a [`Kind::Choice`](crate::options::Kind::Choice) row whose
//! [`variants`](crate::options::Descriptor::variants) list every value it takes with its [`Identity`]. The published
//! values are in the table and the schema (`x-ggtts-identity`). A value compiled only under the test-only `plant`
//! feature ([`planted`]) is selectable as data in a build that has it, and never appears in the table or the schema.
//!
//! An engine runs the values its [`Capabilities::schedulers`](crate::capabilities::Capabilities::schedulers) list;
//! any other is refused under the option's key before anything is drawn.

/// What a variant claims against the default, in the words `EngineInfo.parity` reports
/// (`docs/render-pipeline.md`, "Where each #599 story plugs in").
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Identity {
    /// Tokens and PCM byte-equal to the default.
    Exact,
    /// Different draws, the same distribution.
    Distribution,
    /// The numerics change; compared by SNR against the default and held for a listening check.
    Unmeasured,
}

impl Identity {
    pub fn name(self) -> &'static str {
        match self {
            Identity::Exact => "exact",
            Identity::Distribution => "distribution",
            Identity::Unmeasured => "unmeasured",
        }
    }
}

/// One value of a variant option.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Variant {
    /// The value, as the option takes it.
    pub name: &'static str,
    pub identity: Identity,
    /// Which engines run it: `None` for every engine; `Some(key)`, its option's key, for the engines whose registry
    /// row lists it under that option ([`crate::engines::EngineRow::variants`]).
    pub engines: Option<&'static str>,
}

impl Variant {
    /// Whether the engine family `family` runs it.
    pub fn runs_on(&self, family: &str) -> bool {
        self.engines
            .is_none_or(|key| crate::engines::runs_variant(family, key, self.name))
    }
}

/// The published values of `render.scheduler`: what the options table and its schema list.
///
/// `overlapped` (#595) decodes chunk k on a worker thread while chunk k+1's first draw generates, with the judge,
/// observers, hooks and keep on the calling thread: the same tokens and samples as `sequential`. It runs on an engine
/// whose generator and decoder are separate halves, so only qwen3-tts.
///
/// `auto` (#800), the default, runs `overlapped` where it runs and `sequential` elsewhere, so on every engine: the
/// same tokens and samples either way.
///
/// `batched` (#814) draws the first chunk alone and the rest in batches through the engine's batched pass (#353), each
/// decoded on a worker thread: the same distribution as `sequential`, not the same tokens. `auto` runs it only for an
/// engine whose device profile asks for it (the Android profiles, #885), where the read can batch.
pub const SCHEDULERS: &[Variant] = &[
    Variant {
        name: "auto",
        identity: Identity::Exact,
        engines: None,
    },
    Variant {
        name: "sequential",
        identity: Identity::Exact,
        engines: None,
    },
    Variant {
        name: "overlapped",
        identity: Identity::Exact,
        engines: Some("render.scheduler"),
    },
    Variant {
        name: "batched",
        identity: Identity::Distribution,
        engines: Some("render.scheduler"),
    },
];

/// The published values of `load.subtalker_speculate` (#628): how many codes a speculative code-predictor pass covers,
/// `1` being off (the default predictor, bit for bit) and the rest drawn from the same distribution with other codes.
pub const SPECULATE: &[Variant] = &[
    Variant {
        name: "1",
        identity: Identity::Exact,
        engines: None,
    },
    Variant {
        name: "2",
        identity: Identity::Distribution,
        engines: Some("load.subtalker_speculate"),
    },
    Variant {
        name: "4",
        identity: Identity::Distribution,
        engines: Some("load.subtalker_speculate"),
    },
    Variant {
        name: "8",
        identity: Identity::Distribution,
        engines: Some("load.subtalker_speculate"),
    },
];

/// The published values of `render.stream_unit` (#626): what a render hands its output at a time. `chunk` (the
/// default) hands each kept chunk, judged and trimmed. `frame` hands the plan's first chunk as its frames are decoded,
/// through the engine's carried-state frame decoder, drawn once and untrimmed, and every later chunk as `chunk` does
/// (contract C6 in `docs/render-pipeline.md`). Its first chunk's samples are the carried decoder's, which are not
/// bit-identical to the batch decode, so its class is unmeasured. `frame_all` opts every chunk into the same
/// untrimmed, no-redraw frame path; it requires ordered sequential scheduling and raw streaming.
///
/// `auto` (#1158) leaves the choice between `chunk` and `frame` to the planner, on every engine: `frame` only for a
/// read handed to a raw stream as it is made, on an engine and decoder that stream by frame, when the engine's cost
/// model predicts no silence over the read's objective (`planning::frame_stream_fits`); `chunk` everywhere else. It
/// may run `frame`, so its class is `frame`'s.
pub const STREAM_UNITS: &[Variant] = &[
    Variant {
        name: "chunk",
        identity: Identity::Exact,
        engines: None,
    },
    Variant {
        name: "frame",
        identity: Identity::Unmeasured,
        engines: Some("render.stream_unit"),
    },
    Variant {
        name: "frame_all",
        identity: Identity::Unmeasured,
        engines: Some("render.stream_unit"),
    },
    Variant {
        name: AUTO_STREAM_UNIT,
        identity: Identity::Unmeasured,
        engines: None,
    },
];

/// `render.stream_unit`'s values by name, as its table row lists them.
pub const STREAM_UNIT_NAMES: &[&str] = &["chunk", "frame", "frame_all", AUTO_STREAM_UNIT];

/// The stream unit that leaves `chunk` or `frame` to the planner.
pub const AUTO_STREAM_UNIT: &str = "auto";

/// The stream unit every render runs when none is named.
pub const DEFAULT_STREAM_UNIT: &str = "chunk";

/// The `render.stream_unit` value named `name`.
pub fn stream_unit(name: &str) -> Option<&'static Variant> {
    STREAM_UNITS.iter().find(|v| v.name == name)
}

/// The values of `render.stream_unit` the engine family `family` runs.
pub fn stream_units_for(family: &str) -> Vec<&'static str> {
    STREAM_UNITS
        .iter()
        .filter(|v| v.runs_on(family))
        .map(|v| v.name)
        .collect()
}

/// The published values of `load.cpu_threadpool` (#593): what the CPU threads of a graph compute are. `per_compute`
/// (the default) is ggml's own behaviour, a disposable pool started and joined for every compute, sixteen a frame.
/// `persistent` keeps one pool per CPU backend for the engine's lifetime and runs every compute on it. The thread
/// count and its pool change speed only, never the codes or samples, so both are exact. Qwen3-TTS only: Kitten keeps
/// ggml's default.
pub const CPU_THREADPOOLS: &[Variant] = &[
    Variant {
        name: "per_compute",
        identity: Identity::Exact,
        engines: None,
    },
    Variant {
        name: "persistent",
        identity: Identity::Exact,
        engines: Some("load.cpu_threadpool"),
    },
];

/// `load.cpu_threadpool`'s values by name, as its table row lists them.
pub const CPU_THREADPOOL_NAMES: &[&str] = &["per_compute", "persistent"];

/// The threadpool every load runs when none is named.
pub const DEFAULT_CPU_THREADPOOL: &str = "per_compute";

/// `load.subtalker_speculate`'s values by name, as its table row lists them.
pub const SPECULATE_NAMES: &[&str] = &["1", "2", "4", "8"];

/// `render.scheduler`'s published values by name, as its table row's [`Kind::Choice`](crate::options::Kind::Choice)
/// lists them. A test holds the two lists together.
pub const SCHEDULER_NAMES: &[&str] = &["auto", "sequential", "overlapped", "batched"];

/// The scheduler every render runs when none is named.
pub const DEFAULT_SCHEDULER: &str = "auto";

/// The scheduler `auto` runs (#800): `overlapped` on an engine family that runs it, unless layer statistics are
/// collected or every chunk streams by frame, where it would refuse; `sequential` otherwise. Records name this, the
/// scheduler that ran, rather than `auto`.
pub fn auto_scheduler(family: &str, layer_stats: bool, all_frame_streams: bool) -> &'static str {
    let overlaps = scheduler("overlapped").is_some_and(|v| v.runs_on(family)) && !layer_stats && !all_frame_streams;
    if overlaps {
        "overlapped"
    } else {
        "sequential"
    }
}

/// The test-only planted values of `render.scheduler`, compiled only under the `plant` feature: never in the table or
/// the schema.
#[cfg(feature = "plant")]
pub mod planted {
    use super::{Identity, Variant};

    /// Draws each chunk from the seed of the draw after the one the plan names (draw 1 for a first draw), in plan
    /// order: different tokens at the same seed, from the same distribution. Declared for the qwen3-tts engine only,
    /// so another engine refuses it, which is what the refusal checks need.
    pub const SHIFTED_DRAWS: Variant = Variant {
        name: "plant-shifted-draws",
        identity: Identity::Distribution,
        engines: Some("render.scheduler"),
    };

    /// `overlapped` with chunk k judged and kept on chunk k+1's first draw's samples, where there is a chunk k+1: the
    /// fault an overlap that mixes up its in-flight chunks would make. The exactness check must see it.
    pub const OVERLAP_NEXT_PCM: Variant = Variant {
        name: "plant-overlap-next-pcm",
        identity: Identity::Exact,
        engines: Some("render.scheduler"),
    };

    pub const SCHEDULERS: &[Variant] = &[SHIFTED_DRAWS, OVERLAP_NEXT_PCM];
}

/// Every value of `render.scheduler` this build can select: the published ones, then any planted.
pub fn schedulers() -> impl Iterator<Item = &'static Variant> {
    let planted: &'static [Variant] = {
        #[cfg(feature = "plant")]
        {
            planted::SCHEDULERS
        }
        #[cfg(not(feature = "plant"))]
        {
            &[]
        }
    };
    SCHEDULERS.iter().chain(planted)
}

/// The `render.scheduler` value named `name`, published or planted.
pub fn scheduler(name: &str) -> Option<&'static Variant> {
    schedulers().find(|v| v.name == name)
}

/// The values of `render.scheduler` the engine family `family` runs, in [`schedulers`] order.
pub fn schedulers_for(family: &str) -> Vec<&'static str> {
    schedulers().filter(|v| v.runs_on(family)).map(|v| v.name).collect()
}

/// A value of the variant option `key` that only a `plant` build has: the parsers accept it there as data.
pub(crate) fn is_planted(key: &str, value: &str) -> bool {
    key == "render.scheduler" && !SCHEDULER_NAMES.contains(&value) && scheduler(value).is_some()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_published_names_are_the_published_variants() {
        let names: Vec<&str> = SCHEDULERS.iter().map(|v| v.name).collect();
        assert_eq!(names, SCHEDULER_NAMES);
        assert_eq!(scheduler(DEFAULT_SCHEDULER).map(|v| v.identity), Some(Identity::Exact));
    }

    #[test]
    fn the_threadpool_names_are_its_variants_and_all_exact() {
        let names: Vec<&str> = CPU_THREADPOOLS.iter().map(|v| v.name).collect();
        assert_eq!(names, CPU_THREADPOOL_NAMES);
        assert!(CPU_THREADPOOLS.iter().all(|v| v.identity == Identity::Exact));
        assert!(CPU_THREADPOOL_NAMES.contains(&DEFAULT_CPU_THREADPOOL));
    }

    #[test]
    fn every_engine_runs_the_default() {
        for family in crate::engines::names() {
            assert!(schedulers_for(family).contains(&DEFAULT_SCHEDULER), "{family}");
        }
    }

    #[cfg(feature = "plant")]
    #[test]
    fn the_planted_variant_is_qwen3_tts_only_and_claims_distribution() {
        let v = scheduler("plant-shifted-draws").unwrap();
        assert_eq!(v.identity, Identity::Distribution);
        assert!(schedulers_for("qwen3-tts").contains(&v.name));
        assert!(!schedulers_for("fake").contains(&v.name));
        assert!(!schedulers_for("kitten-tts-2").contains(&v.name));
        assert!(is_planted("render.scheduler", v.name));
        assert!(!is_planted("render.scheduler", "sequential"));
    }
}
