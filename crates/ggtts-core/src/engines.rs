//! The engine registry: every engine ggtts knows, one row each.
//!
//! A row holds what is true of an engine before it is loaded: its name, whether it needs model files, the file roles
//! it takes, its capabilities, the story profile it plans with, and the values of each variant option it runs beyond
//! the ones every engine runs. The loader, `ggtts-render`, `ggtts-book`, the capability lookup
//! ([`Capabilities::of`]), the variants ([`crate::variants`]) and the options table's `load.engine` row read it, and
//! the schema states it (`x-ggtts-engines`), so a binding's app reads it too.
//!
//! Adding an engine is adding its row here, and the arm that opens it in `ggtts_load::load`. It lives in the core,
//! not in the loader, because the capability lookup, the variants and the options table are the core's and must
//! read it; the core cannot depend on a crate that depends on the engines.

use crate::capabilities::Capabilities;
use crate::hooks::Wants;
use crate::profile::Profile;

/// One file an engine is loaded from, by the option that names it (`load.<name>`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FileRole {
    /// `model`, `codec` or `voice`.
    pub name: &'static str,
    /// Whether the engine cannot load without it.
    pub required: bool,
    /// What the file is, for a refusal that asks for it.
    pub what: &'static str,
}

/// One engine.
#[derive(Debug, Clone, Copy)]
pub struct EngineRow {
    /// The name `load.engine` takes, and the engine's family.
    pub name: &'static str,
    /// A scripted engine needs no model files and no compute backend: a test engine.
    pub scripted: bool,
    /// The files it is loaded from, in the order the positional load calls give them.
    pub roles: &'static [FileRole],
    /// Its capabilities before it is loaded. A loaded engine may say less.
    pub capabilities: fn() -> Capabilities,
    /// The profile it plans a story with.
    pub profile: &'static Profile,
    /// The values it runs of each variant option, beyond those every engine runs: `(option key, values)`.
    pub variants: &'static [(&'static str, &'static [&'static str])],
    /// What narrows a capability key on this engine, for a refusal that says who has it: `(key, words after the
    /// engine's name)`, such as the checkpoints that take a style instruction.
    pub qualifiers: &'static [(&'static str, &'static str)],
}

impl EngineRow {
    /// The refusal of a load that lacks the file of the required role `role`: one wording on every front end.
    /// `None` for a role the engine does not require.
    pub fn needs(&self, role: &str) -> Option<String> {
        let r = self.roles.iter().find(|r| r.name == role && r.required)?;
        Some(format!("the {} engine needs --{}, {}", self.name, r.name, r.what))
    }

    /// The first required file a load lacks, as its refusal ([`Self::needs`]). `given` says whether a role's file
    /// was named.
    pub fn first_missing(&self, given: impl Fn(&str) -> bool) -> Option<String> {
        self.roles
            .iter()
            .filter(|r| r.required && !given(r.name))
            .find_map(|r| self.needs(r.name))
    }
}

const BOTH: Wants = Wants {
    p_stop: true,
    logits: true,
};

fn qwen3_tts() -> Capabilities {
    Capabilities {
        instruction: true,
        steering: true,
        speakers: true,
        devices: vec!["cpu", "cuda"],
        hooks: BOTH,
        step_events: true,
        keys: crate::capabilities::TOKEN_SAMPLER_KEYS.to_vec(),
        codec_runtimes: vec!["ggml", "litert-cpu", "litert-gpu", "litert-gpu-fp16"],
        carried_blocks: true,
        ..Capabilities::none("qwen3-tts")
    }
}

fn kitten_tts_2() -> Capabilities {
    Capabilities {
        devices: vec!["cpu", "cuda"],
        full_head: true,
        ..Capabilities::none("kitten-tts-2")
    }
}

fn fake() -> Capabilities {
    Capabilities {
        hooks: BOTH,
        step_events: true,
        ..Capabilities::none("fake")
    }
}

/// The flow the latent test engine stands in with: 1 to 50 solver steps and a guidance scale from 0 to 10, and 10
/// steps at scale 2 when a load names neither.
pub const FAKE_LATENT_FLOW: crate::capabilities::FlowRange = crate::capabilities::FlowRange {
    steps: (1, 50),
    guidance: (0.0, 10.0),
    default_steps: 10,
    default_guidance: 2.0,
};

/// The stand-in for an engine of continuous latents: it caps a draw's length, in frames or in seconds of audio.
fn fake_latent() -> Capabilities {
    Capabilities {
        keys: vec!["length_cap"],
        flow: Some(FAKE_LATENT_FLOW),
        ..Capabilities::none("fake-latent")
    }
}

/// The values a split engine runs beyond the default: decode on another thread, batched draws, frame streaming.
const SPLIT: &[(&str, &[&str])] = &[
    ("render.scheduler", &["overlapped", "batched"]),
    ("render.stream_unit", &["frame", "frame_all"]),
];

#[cfg(not(feature = "plant"))]
const QWEN3_TTS_SCHEDULERS: &[&str] = &["overlapped", "batched"];
/// With the planted schedulers a `plant` build can select ([`crate::variants::planted`]).
#[cfg(feature = "plant")]
const QWEN3_TTS_SCHEDULERS: &[&str] = &["overlapped", "batched", "plant-shifted-draws", "plant-overlap-next-pcm"];

/// Every engine, in the order front ends list them: the model engines, then the scripted ones.
pub const REGISTRY: &[EngineRow] = &[
    EngineRow {
        name: "qwen3-tts",
        scripted: false,
        roles: &[
            FileRole {
                name: "model",
                required: true,
                what: "the talker GGUF",
            },
            FileRole {
                name: "codec",
                required: true,
                what: "the codec GGUF",
            },
            FileRole {
                name: "voice",
                required: false,
                what: "a reference voice to clone",
            },
        ],
        capabilities: qwen3_tts,
        profile: &QWEN3_TTS_PROFILE,
        variants: &[
            ("render.scheduler", QWEN3_TTS_SCHEDULERS),
            ("render.stream_unit", &["frame", "frame_all"]),
            ("load.subtalker_speculate", &["2", "4", "8"]),
            ("load.cpu_threadpool", &["persistent"]),
        ],
        qualifiers: &[("instruction", "'s custom_voice (1.7B) and voice_design checkpoints")],
    },
    EngineRow {
        name: "kitten-tts-2",
        scripted: false,
        roles: &[
            FileRole {
                name: "model",
                required: true,
                what: "the LM GGUF",
            },
            FileRole {
                name: "codec",
                required: true,
                what: "the S3Gen GGUF that ggtts-kitten-convert --s3gen writes",
            },
            FileRole {
                name: "voice",
                required: true,
                what: "a reference voice JSON that ggtts-kitten prepare writes",
            },
        ],
        capabilities: kitten_tts_2,
        profile: &KITTEN_TTS_2_PROFILE,
        variants: &[],
        qualifiers: &[],
    },
    // The token fake renders on the Qwen3-TTS profile, joined: the default of every variant option.
    EngineRow {
        name: "fake",
        scripted: true,
        roles: &[],
        capabilities: fake,
        profile: &QWEN3_TTS_PROFILE,
        variants: &[],
        qualifiers: &[],
    },
    // The latent fake (`ggtts_fake::latent`): split halves on the same profile.
    EngineRow {
        name: "fake-latent",
        scripted: true,
        roles: &[],
        capabilities: fake_latent,
        profile: &QWEN3_TTS_PROFILE,
        variants: SPLIT,
        qualifiers: &[],
    },
];

/// What `load.engine` takes: `auto`, then every registered engine ([`REGISTRY`], checked by a test). A constant
/// because the options table is one.
pub const ENGINE_CHOICES: &[&str] = &["auto", "qwen3-tts", "kitten-tts-2", "fake", "fake-latent"];

/// What [`declaring`] answers when no model engine declares a key.
pub const NO_ENGINE: &str = "no engine in this build";

/// Who has the capability `key`, as a refusal says it: each model engine that declares it, with what narrows it
/// there ([`EngineRow::qualifiers`]). Scripted test engines are left out.
pub fn declaring(key: &str) -> String {
    let who: Vec<String> = REGISTRY
        .iter()
        .filter(|r| !r.scripted && (r.capabilities)().has(key))
        .map(|r| {
            let narrowed = r.qualifiers.iter().find(|(k, _)| *k == key).map_or("", |(_, w)| *w);
            format!("the {} engine{narrowed}", r.name)
        })
        .collect();
    match who.len() {
        0 => NO_ENGINE.to_string(),
        _ => who.join(" and "),
    }
}
/// The row of the engine named `name`.
pub fn row(name: &str) -> Option<&'static EngineRow> {
    REGISTRY.iter().find(|r| r.name == name)
}

/// Every registered engine's name, in registry order.
pub fn names() -> Vec<&'static str> {
    REGISTRY.iter().map(|r| r.name).collect()
}

/// The engines loaded from model files, in registry order: what a build with engines offers a user.
pub fn model_engines() -> Vec<&'static str> {
    REGISTRY.iter().filter(|r| !r.scripted).map(|r| r.name).collect()
}

/// Whether `name` is a registered scripted engine.
pub fn is_scripted(name: &str) -> bool {
    row(name).is_some_and(|r| r.scripted)
}

/// Whether the engine `family` runs `value` of the variant option `key` beyond what every engine runs.
pub fn runs_variant(family: &str, key: &str, value: &str) -> bool {
    row(family).is_some_and(|r| {
        r.variants
            .iter()
            .any(|(k, values)| *k == key && values.contains(&value))
    })
}

/// `a, b or c`.
fn listed(names: &[&str]) -> String {
    match names {
        [] => String::new(),
        [one] => (*one).to_string(),
        [rest @ .., last] => format!("{} or {last}", rest.join(", ")),
    }
}

/// The one refusal of a name that is no registered engine: it lists the registered engines.
pub fn unknown(name: &str) -> String {
    format!("unknown engine {name:?}: expected {}", listed(&names()))
}

/// The registry as the options schema states it under `load.engine` (`x-ggtts-engines`): the model engines and the
/// scripted ones, each in registry order.
pub fn statement() -> serde_json::Value {
    serde_json::json!({
        "model": model_engines(),
        "scripted": REGISTRY.iter().filter(|r| r.scripted).map(|r| r.name).collect::<Vec<_>>(),
    })
}

/// `story-v1/qwen3-tts`: the story path's numbers for Qwen3-TTS (render spec sections 1 to 7).
///
/// Every number is part of the protocol. Changing one is a new protocol version, with a changed set of pipeline
/// cases.
pub const QWEN3_TTS_PROFILE: Profile = Profile {
    name: "story-v1/qwen3-tts",
    protocol: "story-v1",
    story_ceiling: 45,
    passage_ceiling: 26,
    min_chunk_chars: 4,
    // ASCII punctuation, quotes and `……` are not split points.
    split_marks: &['，', '。', '、', '；', '：', '！', '？'],
    unmarked_joiner: '，',
    // The 1.7B merges whole sentences up to the ceiling, as it always has.
    split_at_sentence_end: false,
    sentence_end_marks: &['。', '！', '？'],
    first_chunk_ceiling: 0,
    balance_rows: 0,
    balance_opening: 0,
    stream_rate: crate::planning::StreamRate::UNKNOWN,
    // Zero: every chunk is its first draw, defects and all.
    redraw: 0,
    edge_s: 0.12,
    top_db: 40.0,
    runaway_spc: 0.60,
    silent_spc: 0.07,
    pauses: &[
        ("，", 0.20),
        ("、", 0.16),
        ("：", 0.30),
        ("；", 0.32),
        ("。", 0.48),
        ("！", 0.48),
        ("？", 0.50),
    ],
    default_pause_s: 0.18,
    para_extra_s: 0.45,
    // Set with the stream rate where the voice batches ([`BATCH_HOLDS`]).
    hold_clause_s: 0.0,
    hold_sentence_s: 0.0,
    objectives: crate::planning::Objectives::DEFAULT,
    target_rms_db: -20.0,
    level_floor: 1e-3,
    clip: 0.999,
};

/// A provisional profile. The story ceiling is 80 code points, cut at Chinese clause punctuation: rendering long
/// Cantonese prose from the published TQ1_0 GGUF on the CUDA release, 80-character chunks kept the error rate of
/// 45-character ones (0 runaway or silent first draws at 45, 80 and 130), and 130 did not (chars-weighted CER
/// 0.09 at 45 and 80, 0.18 at 130). The passage ceiling keeps Kitten's own `generation.chunk_chars` (380),
/// which no measurement here has tested. No story protocol has been recorded for this family yet.
pub const KITTEN_TTS_2_PROFILE: Profile = Profile {
    name: "draft/kitten-tts-2",
    protocol: "draft",
    story_ceiling: 80,
    passage_ceiling: 380,
    min_chunk_chars: 1,
    split_marks: &['，', '。', '、', '；', '：', '！', '？', '.', '!', '?', ';', ':'],
    unmarked_joiner: ',',
    split_at_sentence_end: false,
    sentence_end_marks: &['。', '！', '？', '.', '!', '?'],
    first_chunk_ceiling: 0,
    balance_rows: 0,
    balance_opening: 0,
    stream_rate: crate::planning::StreamRate::UNKNOWN,
    redraw: 0,
    edge_s: 0.12,
    top_db: 40.0,
    runaway_spc: 0.60,
    silent_spc: 0.01,
    pauses: &[(".", 0.30), ("!", 0.30), ("?", 0.30)],
    default_pause_s: 0.2,
    para_extra_s: 0.4,
    hold_clause_s: 0.0,
    hold_sentence_s: 0.0,
    objectives: crate::planning::Objectives::DEFAULT,
    target_rms_db: -20.0,
    level_floor: 1e-3,
    clip: 0.999,
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_engine_choices_are_auto_and_the_registry() {
        let mut want = vec!["auto"];
        want.extend(names());
        assert_eq!(ENGINE_CHOICES, want);
    }

    #[test]
    fn names_are_unique_and_each_row_states_its_own_family() {
        let names = names();
        for (i, name) in names.iter().enumerate() {
            assert!(!names[..i].contains(name), "{name} is registered twice");
            assert_eq!((row(name).unwrap().capabilities)().family, *name);
        }
    }

    #[test]
    fn every_listed_variant_is_a_value_of_its_option() {
        for r in REGISTRY {
            for (key, values) in r.variants {
                let d = crate::options::descriptor(key).unwrap_or_else(|| panic!("{}: {key} is no option", r.name));
                let known: Vec<&str> = match key {
                    &"render.scheduler" => crate::variants::schedulers().map(|v| v.name).collect(),
                    _ => d.variants.expect("a variant option").iter().map(|v| v.name).collect(),
                };
                for value in *values {
                    assert!(known.contains(value), "{}: {key} has no value {value}", r.name);
                }
            }
        }
    }

    #[test]
    fn a_model_engine_has_file_roles_and_a_scripted_one_none() {
        for r in REGISTRY {
            assert_eq!(r.roles.is_empty(), r.scripted, "{}", r.name);
        }
        assert_eq!(model_engines(), ["qwen3-tts", "kitten-tts-2"]);
    }

    #[test]
    fn a_missing_required_file_is_refused_by_its_role() {
        let kitten = row("kitten-tts-2").unwrap();
        assert_eq!(
            kitten.first_missing(|role| role != "voice").unwrap(),
            "the kitten-tts-2 engine needs --voice, a reference voice JSON that ggtts-kitten prepare writes"
        );
        assert_eq!(kitten.first_missing(|_| true), None);
        // The voice is optional on Qwen3-TTS, and a scripted engine needs nothing.
        assert_eq!(row("qwen3-tts").unwrap().first_missing(|role| role != "voice"), None);
        assert_eq!(row("fake").unwrap().first_missing(|_| false), None);
    }

    #[test]
    fn an_unknown_name_is_refused_with_the_registered_engines() {
        assert_eq!(
            unknown("nope"),
            "unknown engine \"nope\": expected qwen3-tts, kitten-tts-2, fake or fake-latent"
        );
    }
}
