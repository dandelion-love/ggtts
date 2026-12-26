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

/// The option a file role is given by when it has none of its own: `load.file`, as `ROLE=PATH`.
pub const FILE_OPTION: &str = "file";

/// One file an engine is loaded from: its role in the engine's own terms, and the option that names it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FileRole {
    /// The role, as the engine calls the file: what a released model's file table, a load's record of its files
    /// and `load.file` name it by (`talker`, `codec`, `vae`).
    pub name: &'static str,
    /// The option of the load section that names it: `model`, `codec` and `voice` are the three every front end
    /// has, and the three a positional load call gives in that order; `codec_litert` is Qwen3-TTS's; [`FILE_OPTION`]
    /// is a role with no option of its own, given as `load.file` `ROLE=PATH`.
    pub option: &'static str,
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
    /// The engine whose measured device profiles (`load.profile`) it takes: itself, or the engine it stands in
    /// for. `None` for an engine no device has been measured with: it runs the plain plan on its own defaults.
    pub device_profiles: Option<&'static str>,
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
    /// The role named `name`.
    pub fn role(&self, name: &str) -> Option<&'static FileRole> {
        self.roles.iter().find(|r| r.name == name)
    }

    /// The role the option `option` of the load section names (`model`, `codec`, `voice`, `codec_litert`).
    pub fn role_of_option(&self, option: &str) -> Option<&'static FileRole> {
        self.roles.iter().find(|r| r.option == option && option != FILE_OPTION)
    }

    /// The engine's roles as a refusal lists them: each by its name, with `(optional)` after one a load may leave
    /// out. `none` for an engine loaded from no file.
    pub fn roles_listed(&self) -> String {
        if self.roles.is_empty() {
            return "none".into();
        }
        let each: Vec<String> = self
            .roles
            .iter()
            .map(|r| match r.required {
                true => r.name.to_string(),
                false => format!("{} (optional)", r.name),
            })
            .collect();
        each.join(", ")
    }

    /// The refusal of a load that lacks the file of the required role `role`: one wording on every front end, naming
    /// the role, the option that gives it and the engine's roles. `None` for a role the engine does not require.
    pub fn needs(&self, role: &str) -> Option<String> {
        let r = self.roles.iter().find(|r| r.name == role && r.required)?;
        let flag = match r.option {
            FILE_OPTION => format!("--file {}=PATH", r.name),
            option => format!("--{}", option.replace('_', "-")),
        };
        Some(format!(
            "the {} engine needs its {} file ({flag}), {}; its files are: {}",
            self.name,
            r.name,
            r.what,
            self.roles_listed()
        ))
    }

    /// The files a load gives, by role, in the row's order. `by_option` is each file option of the load section
    /// with its path (`model`, `codec`, `voice`, `codec_litert`); `by_role` is `load.file`'s `ROLE=PATH` entries.
    /// Refuses an entry that is not `ROLE=PATH`, a role the engine does not have ([`Self::unknown_role`]), a role
    /// that has an option of its own, and a role given twice. A file given by one of the three positional options that the engine has no role for is
    /// listed last under its option's name, as it was before rows named their roles: the engine does not read it.
    pub fn files_given(
        &self,
        by_option: &[(&str, Option<&std::path::Path>)],
        by_role: &[String],
    ) -> Result<Vec<(String, std::path::PathBuf)>, String> {
        let mut keyed: Vec<(&FileRole, &str)> = Vec::new();
        for entry in by_role {
            let (role, path) = entry
                .split_once('=')
                .filter(|(r, p)| !r.trim().is_empty() && !p.is_empty())
                .ok_or_else(|| format!("{entry:?} is not ROLE=PATH"))?;
            let role = role.trim();
            let known = self.role(role).ok_or_else(|| self.unknown_role(role))?;
            if known.option != FILE_OPTION {
                return Err(format!(
                    "the {} file is given by load.{}, not by load.{FILE_OPTION}",
                    known.name, known.option
                ));
            }
            if keyed.iter().any(|(r, _)| r.name == known.name) {
                return Err(format!("the {} file is given twice", known.name));
            }
            keyed.push((known, path));
        }
        let option = |name: &str| by_option.iter().find(|(o, _)| *o == name).and_then(|(_, p)| *p);
        let mut files = Vec::new();
        for r in self.roles {
            let own = option(r.option).filter(|_| r.option != FILE_OPTION);
            let by_key = keyed.iter().find(|(k, _)| k.name == r.name).map(|(_, p)| *p);
            if let Some(p) = own
                .map(std::path::Path::to_path_buf)
                .or(by_key.map(std::path::PathBuf::from))
            {
                files.push((r.name.to_string(), p));
            }
        }
        for (name, path) in by_option {
            if let (None, Some(p)) = (self.role_of_option(name), path) {
                files.push((name.to_string(), p.to_path_buf()));
            }
        }
        Ok(files)
    }

    /// The refusal of a file given under a role the engine does not have, naming the role and the engine's roles.
    pub fn unknown_role(&self, role: &str) -> String {
        format!(
            "the {} engine has no file role {role:?}; its files are: {}",
            self.name,
            self.roles_listed()
        )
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
        // A reference is cloned in context: the clip's codes with its transcript, at the codec's rate.
        reference: Some(crate::capabilities::Reference {
            transcript: "required",
            sample_rate: Some(24000),
        }),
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

/// The flow VoxCPM solves with: 2 to 100 solver steps for each patch, and a guidance scale from 1 to 10, where 1
/// is the solve without guidance. Ten steps at scale 2 when a load names neither; a loaded model states its own
/// scale.
pub const VOXCPM_FLOW: crate::capabilities::FlowRange = crate::capabilities::FlowRange {
    steps: (2, 100),
    guidance: (1.0, 10.0),
    default_steps: 10,
    default_guidance: 2.0,
};

/// VoxCPM 1.5 and VoxCPM2: a flow's steps and guidance, the temperature of its starting noise, and a cap on a
/// draw's length. Its decoder decodes block by block with carried state, on ggml or, for VoxCPM2 in a build with
/// LiteRT, on LiteRT from the decoder's export (`load.codec_litert`).
fn voxcpm() -> Capabilities {
    Capabilities {
        // VoxCPM2 takes a voice description; a loaded VoxCPM 1.5, or a load that continues a clip, says it does not.
        instruction: true,
        devices: vec!["cpu", "cuda"],
        keys: vec![
            "sampler.temperature",
            "length_cap",
            "codec_runtime",
            "decoder_threads",
            "threadpool",
        ],
        codec_runtimes: vec!["ggml", "litert-cpu", "litert-gpu", "litert-gpu-fp16"],
        flow: Some(VOXCPM_FLOW),
        carried_blocks: true,
        // VoxCPM2 clones from a clip alone or continues a clip with its transcript; VoxCPM 1.5 only continues
        // one. The two read a clip at different rates, so a loaded engine states its own.
        reference: Some(crate::capabilities::Reference {
            transcript: "optional",
            sample_rate: None,
        }),
        ..Capabilities::none("voxcpm")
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

/// The stand-in for an engine of continuous latents: it caps a draw's length, in frames or in seconds of audio, and
/// takes a language.
fn fake_latent() -> Capabilities {
    Capabilities {
        keys: vec!["language", "length_cap"],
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
                name: "talker",
                option: "model",
                required: true,
                what: "the talker GGUF",
            },
            FileRole {
                name: "codec",
                option: "codec",
                required: true,
                what: "the codec GGUF",
            },
            FileRole {
                name: "voice",
                option: "voice",
                required: false,
                what: "a reference voice to clone",
            },
            FileRole {
                name: "codec_litert",
                option: "codec_litert",
                required: false,
                what: "the codec decoder exported to LiteRT",
            },
        ],
        device_profiles: Some("qwen3-tts"),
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
                option: "model",
                required: true,
                what: "the LM GGUF",
            },
            FileRole {
                name: "codec",
                option: "codec",
                required: true,
                what: "the S3Gen GGUF that ggtts-kitten-convert --s3gen writes",
            },
            FileRole {
                name: "voice",
                option: "voice",
                required: true,
                what: "a reference voice JSON that ggtts-kitten prepare writes",
            },
        ],
        device_profiles: None,
        capabilities: kitten_tts_2,
        profile: &KITTEN_TTS_2_PROFILE,
        variants: &[],
        qualifiers: &[],
    },
    // VoxCPM 1.5 and VoxCPM2 are one family: one file holds the language models, the flow head and the VAE, and
    // says which version it is. Its halves are split: the decoder runs on another thread, draws batch, and, the
    // decoder being causal, it streams by frame.
    EngineRow {
        name: "voxcpm",
        scripted: false,
        roles: &[
            FileRole {
                name: "model",
                option: "model",
                required: true,
                what: "the VoxCPM GGUF, which holds the language models, the flow head and the VAE",
            },
            // The model file's own decoder is the default. A second file is for a model file whose decoder
            // weights were quantized with the rest: the decoder is then read from this one.
            FileRole {
                name: "vae",
                option: "codec",
                required: false,
                what: "a VoxCPM GGUF of the same version, whose audio decoder is used in place of the model file's",
            },
            FileRole {
                name: "voice",
                option: "voice",
                required: false,
                what: "a clip of a voice to clone (WAV or FLAC), or a record naming a clip and its transcript",
            },
            FileRole {
                name: "codec_litert",
                option: "codec_litert",
                required: false,
                what: "VoxCPM2's audio decoder exported to LiteRT (scripts/litert/voxcpm_vae_export.py)",
            },
            FileRole {
                name: "flow_litert",
                option: FILE_OPTION,
                required: false,
                what: "VoxCPM2's flow head exported to LiteRT (scripts/litert/voxcpm_flow_export.py)",
            },
        ],
        device_profiles: None,
        capabilities: voxcpm,
        profile: &VOXCPM_PROFILE,
        variants: &[
            ("render.scheduler", &["overlapped", "batched"]),
            ("render.stream_unit", &["frame", "frame_all"]),
            ("load.cpu_threadpool", &["persistent"]),
        ],
        qualifiers: &[(
            "instruction",
            "'s VoxCPM2 checkpoints, with no voice or a reference voice",
        )],
    },
    // The token fake renders on the Qwen3-TTS profile, joined: the default of every variant option.
    EngineRow {
        name: "fake",
        scripted: true,
        roles: &[],
        // The stand-in for Qwen3-TTS takes its device profiles, so a front end's profile handling runs without a
        // model.
        device_profiles: Some("qwen3-tts"),
        capabilities: fake,
        profile: &QWEN3_TTS_PROFILE,
        variants: &[],
        qualifiers: &[],
    },
    // The latent fake (`ggtts_fake::latent`): split halves on the same profile. It reads no file, and names the
    // roles an engine of latents is loaded from, so a load by role runs without a model: two files a positional
    // load gives, and a third with no option of its own. No device has measured it, so it has no device profile.
    EngineRow {
        name: "fake-latent",
        scripted: true,
        roles: &[
            FileRole {
                name: "model",
                option: "model",
                required: false,
                what: "the language model and flow head",
            },
            FileRole {
                name: "vae",
                option: "codec",
                required: false,
                what: "the decoder from latents to audio",
            },
            FileRole {
                name: "vae_encoder",
                option: FILE_OPTION,
                required: false,
                what: "the encoder a cloned voice is read with",
            },
        ],
        device_profiles: None,
        capabilities: fake_latent,
        profile: &QWEN3_TTS_PROFILE,
        variants: SPLIT,
        qualifiers: &[],
    },
];

/// What `load.engine` takes: `auto`, then every registered engine ([`REGISTRY`], checked by a test). A constant
/// because the options table is one.
pub const ENGINE_CHOICES: &[&str] = &["auto", "qwen3-tts", "kitten-tts-2", "voxcpm", "fake", "fake-latent"];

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
    let roles: serde_json::Map<String, serde_json::Value> = REGISTRY
        .iter()
        .map(|r| {
            let each: Vec<serde_json::Value> = r
                .roles
                .iter()
                .map(|f| serde_json::json!({"name": f.name, "option": f.option, "required": f.required}))
                .collect();
            (r.name.to_string(), each.into())
        })
        .collect();
    serde_json::json!({
        "model": model_engines(),
        "scripted": REGISTRY.iter().filter(|r| r.scripted).map(|r| r.name).collect::<Vec<_>>(),
        "files": roles,
        "device_profiles": REGISTRY
            .iter()
            .map(|r| (r.name.to_string(), serde_json::Value::from(r.device_profiles)))
            .collect::<serde_json::Map<String, serde_json::Value>>(),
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
    redraw_on: None,
    edge_s: 0.12,
    top_db: 40.0,
    runaway_spc: 0.60,
    silent_spc: 0.07,
    silence_floor: None,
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
    redraw_on: None,
    edge_s: 0.12,
    top_db: 40.0,
    runaway_spc: 0.60,
    silent_spc: 0.01,
    silence_floor: None,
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

/// A draft profile for VoxCPM 1.5 and VoxCPM2: no story protocol has been recorded for this family. Where each
/// number comes from is in `crates/ggtts-voxcpm/DESIGN.md` ("The draft story profile").
///
/// * The ceilings are those of Qwen3-TTS (45 and 26 code points). The model reads much longer text, but a chunk is
///   heard only once its first patch is decoded and a draw is judged whole, so a longer chunk waits longer and
///   loses more to one bad draw; nothing here has measured a longer one.
/// * The split marks, sentence ends and pauses are the Chinese and the Latin ones, since the model speaks both.
/// * The judge bars are those of Qwen3-TTS: a draw is a runaway past 0.60 s of speech a character and silent under
///   0.07. The 44 first draws measured (six texts and an eight-chunk story, both models) ran from 0.150 to 0.387,
///   the English one included, since the judge counts a third of the Latin letters.
pub const VOXCPM_PROFILE: Profile = Profile {
    name: "draft/voxcpm",
    protocol: "draft",
    story_ceiling: 45,
    passage_ceiling: 26,
    min_chunk_chars: 4,
    split_marks: &['，', '。', '、', '；', '：', '！', '？', '.', '!', '?', ';', ':'],
    unmarked_joiner: '，',
    split_at_sentence_end: false,
    sentence_end_marks: &['。', '！', '？', '.', '!', '?'],
    first_chunk_ceiling: 0,
    balance_rows: 0,
    balance_opening: 0,
    stream_rate: crate::planning::StreamRate::UNKNOWN,
    redraw: 2,
    redraw_on: Some(&[crate::audio::Verdict::Silent]),
    edge_s: 0.12,
    top_db: 40.0,
    runaway_spc: 0.60,
    silent_spc: 0.07,
    silence_floor: Some(crate::audio::SilenceFloor { dbfs: -60.0, spc: 0.01 }),
    pauses: &[
        ("，", 0.20),
        ("、", 0.16),
        ("：", 0.30),
        ("；", 0.32),
        ("。", 0.48),
        ("！", 0.48),
        ("？", 0.50),
        (".", 0.48),
        ("!", 0.48),
        ("?", 0.50),
    ],
    default_pause_s: 0.18,
    para_extra_s: 0.45,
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
    fn a_model_engine_requires_a_file_and_a_scripted_one_none() {
        for r in REGISTRY {
            assert_eq!(r.roles.iter().any(|f| f.required), !r.scripted, "{}", r.name);
        }
    }

    /// A positional load call gives three files in the order model, codec, voice: each row's first roles take those
    /// options in that order (an engine with no codec goes from its model to its voice), a role beyond them has its
    /// own option or none, and no option or name is used twice.
    #[test]
    fn the_roles_of_a_row_follow_the_positional_order() {
        let positional = ["model", "codec", "voice"];
        for r in REGISTRY {
            let mut seen = Vec::new();
            let mut last = None;
            for (i, f) in r.roles.iter().enumerate() {
                match positional.iter().position(|p| *p == f.option) {
                    Some(p) => {
                        assert!(
                            p >= i && last.is_none_or(|l| p > l),
                            "{}: {} is given by --{} out of the positional order",
                            r.name,
                            f.name,
                            f.option
                        );
                        last = Some(p);
                    }
                    None => assert!(
                        i >= 2 || last.is_some(),
                        "{}: {} has no positional option",
                        r.name,
                        f.name
                    ),
                }
                assert!(!seen.contains(&f.name), "{}: {} twice", r.name, f.name);
                seen.push(f.name);
                if f.option != FILE_OPTION {
                    assert_eq!(r.role_of_option(f.option), Some(f), "{}: --{} twice", r.name, f.option);
                    // An option that names a file is a path option of the load section.
                    let d = crate::options::TABLE
                        .iter()
                        .find(|d| d.key() == format!("load.{}", f.option))
                        .unwrap_or_else(|| panic!("{}: no option load.{}", r.name, f.option));
                    assert!(matches!(d.kind, crate::options::Kind::Path), "{}", f.option);
                }
            }
            assert_eq!(r.role_of_option(FILE_OPTION), None);
        }
        let names = |n: &str| row(n).unwrap().roles.iter().map(|f| f.name).collect::<Vec<_>>();
        assert_eq!(names("qwen3-tts"), ["talker", "codec", "voice", "codec_litert"]);
        assert_eq!(names("kitten-tts-2"), ["model", "codec", "voice"]);
        assert_eq!(names("fake-latent"), ["model", "vae", "vae_encoder"]);
        // VoxCPM's model file holds its decoder; a second file for the decoder is optional, and so are its voice and
        // the decoder's LiteRT export.
        assert_eq!(
            names("voxcpm"),
            ["model", "vae", "voice", "codec_litert", "flow_litert"]
        );
        let voxcpm = row("voxcpm").unwrap();
        let vae = voxcpm.role_of_option("codec").unwrap();
        assert!(vae.name == "vae" && !vae.required);
        let voice = voxcpm.role_of_option("voice").unwrap();
        assert!(voice.name == "voice" && !voice.required);
        assert_eq!(voxcpm.first_missing(|role| role == "model"), None);
        let given = voxcpm
            .files_given(
                &[
                    ("model", Some(std::path::Path::new("m.gguf"))),
                    ("codec", None),
                    ("voice", Some(std::path::Path::new("me.wav"))),
                ],
                &[],
            )
            .unwrap();
        assert_eq!(
            given,
            [
                ("model".to_string(), std::path::PathBuf::from("m.gguf")),
                ("voice".to_string(), std::path::PathBuf::from("me.wav"))
            ]
        );
        assert!(names("fake").is_empty());
    }

    #[test]
    fn a_missing_required_file_is_refused_by_its_role_with_the_engines_roles() {
        let kitten = row("kitten-tts-2").unwrap();
        assert_eq!(
            kitten.first_missing(|role| role != "voice").unwrap(),
            "the kitten-tts-2 engine needs its voice file (--voice), a reference voice JSON that ggtts-kitten \
             prepare writes; its files are: model, codec, voice"
        );
        assert_eq!(kitten.first_missing(|_| true), None);
        let qwen = row("qwen3-tts").unwrap();
        assert_eq!(
            qwen.first_missing(|role| role != "talker").unwrap(),
            "the qwen3-tts engine needs its talker file (--model), the talker GGUF; its files are: talker, codec, \
             voice (optional), codec_litert (optional)"
        );
        // The voice and the LiteRT export are optional on Qwen3-TTS, and a scripted engine requires nothing.
        assert_eq!(qwen.first_missing(|role| role == "talker" || role == "codec"), None);
        assert_eq!(row("fake").unwrap().first_missing(|_| false), None);
        assert_eq!(row("fake-latent").unwrap().first_missing(|_| false), None);
    }

    #[test]
    fn a_role_the_engine_does_not_have_is_refused_with_the_roles_it_has() {
        assert_eq!(
            row("fake-latent").unwrap().unknown_role("talker"),
            "the fake-latent engine has no file role \"talker\"; its files are: model (optional), vae (optional), \
             vae_encoder (optional)"
        );
        assert_eq!(
            row("fake").unwrap().unknown_role("model"),
            "the fake engine has no file role \"model\"; its files are: none"
        );
    }

    /// An engine takes its own device profiles, the profiles of the engine it stands in for, or none.
    #[test]
    fn a_row_names_a_registered_engine_for_its_device_profiles() {
        for r in REGISTRY {
            if let Some(of) = r.device_profiles {
                assert!(row(of).is_some_and(|o| o.device_profiles == Some(of)), "{}", r.name);
            }
        }
        let with: Vec<&str> = REGISTRY
            .iter()
            .filter(|r| r.device_profiles.is_some())
            .map(|r| r.name)
            .collect();
        assert_eq!(with, ["qwen3-tts", "fake"]);
    }

    #[test]
    fn an_unknown_name_is_refused_with_the_registered_engines() {
        assert_eq!(
            unknown("nope"),
            "unknown engine \"nope\": expected qwen3-tts, kitten-tts-2, voxcpm, fake or fake-latent"
        );
    }
}
