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
    /// The engine families that run it; `None` for every engine.
    pub engines: Option<&'static [&'static str]>,
}

impl Variant {
    /// Whether the engine family `family` runs it.
    pub fn runs_on(&self, family: &str) -> bool {
        self.engines.is_none_or(|e| e.contains(&family))
    }
}

/// The published values of `render.scheduler`: what the options table and its schema list.
pub const SCHEDULERS: &[Variant] = &[Variant {
    name: "sequential",
    identity: Identity::Exact,
    engines: None,
}];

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
        engines: Some(&["qwen3-tts"]),
    },
    Variant {
        name: "4",
        identity: Identity::Distribution,
        engines: Some(&["qwen3-tts"]),
    },
    Variant {
        name: "8",
        identity: Identity::Distribution,
        engines: Some(&["qwen3-tts"]),
    },
];

/// The published values of `render.stream_unit` (#626): what a render hands its output at a time. `chunk` (the
/// default) hands each kept chunk, judged and trimmed. `frame` hands the plan's first chunk as its frames are decoded,
/// through the engine's carried-state frame decoder, drawn once and untrimmed, and every later chunk as `chunk` does
/// (contract C6 in `docs/render-pipeline.md`). Its first chunk's samples are the carried decoder's, which are not
/// bit-identical to the batch decode, so its class is unmeasured. `frame_all` opts every chunk into the same
/// untrimmed, no-redraw frame path; it requires ordered sequential scheduling and raw streaming.
pub const STREAM_UNITS: &[Variant] = &[
    Variant {
        name: "chunk",
        identity: Identity::Exact,
        engines: None,
    },
    Variant {
        name: "frame",
        identity: Identity::Unmeasured,
        engines: Some(&["qwen3-tts"]),
    },
    Variant {
        name: "frame_all",
        identity: Identity::Unmeasured,
        engines: Some(&["qwen3-tts"]),
    },
];

/// `render.stream_unit`'s values by name, as its table row lists them.
pub const STREAM_UNIT_NAMES: &[&str] = &["chunk", "frame", "frame_all"];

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

/// `load.subtalker_speculate`'s values by name, as its table row lists them.
pub const SPECULATE_NAMES: &[&str] = &["1", "2", "4", "8"];

/// `render.scheduler`'s published values by name, as its table row's [`Kind::Choice`](crate::options::Kind::Choice)
/// lists them. A test holds the two lists together.
pub const SCHEDULER_NAMES: &[&str] = &["sequential"];

/// The scheduler every render runs when none is named.
pub const DEFAULT_SCHEDULER: &str = "sequential";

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
        engines: Some(&["qwen3-tts"]),
    };

    pub const SCHEDULERS: &[Variant] = &[SHIFTED_DRAWS];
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

/// The values of `load.decoder_snake` (#596): how the Qwen3-TTS codec decoder builds its SnakeBeta activations. Both
/// are byte-identical to the reference on CPU; `fused` is a CPU op, so a cuda load refuses it.
pub const DECODER_SNAKES: &[Variant] = &[
    Variant {
        name: "nodes",
        identity: Identity::Exact,
        engines: Some(&["qwen3-tts"]),
    },
    Variant {
        name: "fused",
        identity: Identity::Exact,
        engines: Some(&["qwen3-tts"]),
    },
];

/// `load.decoder_snake`'s values by name, as its table row's [`Kind::Choice`](crate::options::Kind::Choice) lists
/// them. A test holds the two lists together.
pub const DECODER_SNAKE_NAMES: &[&str] = &["nodes", "fused"];

/// The decoder Snake a qwen3-tts engine builds when `load.decoder_snake` is not given.
pub const DEFAULT_DECODER_SNAKE: &str = "nodes";

/// The `load.decoder_snake` value named `name`.
pub fn decoder_snake(name: &str) -> Option<&'static Variant> {
    DECODER_SNAKES.iter().find(|v| v.name == name)
}

/// The values of `load.decoder_snake` the engine family `family` takes: none for an engine without the Qwen3-TTS
/// codec decoder, which then refuses the option under its key.
pub fn decoder_snakes_for(family: &str) -> Vec<&'static str> {
    DECODER_SNAKES
        .iter()
        .filter(|v| v.runs_on(family))
        .map(|v| v.name)
        .collect()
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
    fn the_decoder_snakes_are_qwen3_tts_only_and_exact() {
        let names: Vec<&str> = DECODER_SNAKES.iter().map(|v| v.name).collect();
        assert_eq!(names, DECODER_SNAKE_NAMES);
        assert!(DECODER_SNAKES.iter().all(|v| v.identity == Identity::Exact));
        assert_eq!(decoder_snakes_for("qwen3-tts"), ["nodes", "fused"]);
        assert!(decoder_snakes_for("fake").is_empty());
        assert!(decoder_snakes_for("kitten-tts-2").is_empty());
        assert!(decoder_snake(DEFAULT_DECODER_SNAKE).is_some());
    }

    #[test]
    fn every_engine_runs_the_default() {
        for family in ["qwen3-tts", "kitten-tts-2", "fake"] {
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
