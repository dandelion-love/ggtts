//! The options value: every option a front end takes, defined once, as data.
//!
//! [`Options`] holds them in sections ([`Load`], [`Render`], [`Observe`], [`Output`], [`Book`]) behind a
//! [`version`](Options::version). [`TABLE`] has one [`Descriptor`] per option: its name, section, phase, type, default,
//! every spelling (flag, environment variable, and each binding's parameter) and one line of help. The schema
//! (`schemas/ggtts-options-1.schema.json`) is generated from the table ([`schema`]) and checked against the committed
//! file, and the parsers ([`Options::from_args`], [`Options::from_json`], [`Options::from_env`]) read the table, so a
//! spelling the table does not have is refused rather than guessed.
//!
//! Each value the parsers set is marked with where it came from ([`Source`]). A value from a flag or a document is a
//! request for this render; a value that comes only from the environment is ambient, and an engine without that
//! option ignores it with one warning and lists it in the record ([`Options::apply_engine_rule`]). A flag or document
//! value always wins over the environment ([`Options::layer`]).
//!
//! [`Options::render_options`] turns the render section into the pipeline's [`RenderOptions`], and [`record`] writes
//! the provenance record; [`reported`] is the part of it every report carries. `ggtts-render` reads its command line
//! and environment through this module, and `ggtts-book` its command line. `docs/options.md` describes the sections,
//! the phases, the seed keys and the environment rule.

use std::collections::BTreeMap;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};

use crate::capabilities::Capabilities;
use crate::engine::EngineInfo;
use crate::pipeline::RenderOptions;
use crate::profile::Profile;
use crate::steer::{SteerFile, Steering};
use crate::variants::{
    Variant, DEFAULT_SCHEDULER, DEFAULT_STREAM_UNIT, SCHEDULERS, SCHEDULER_NAMES, STREAM_UNITS, STREAM_UNIT_NAMES,
};

/// The options value's format version, written as `version` in every document.
pub const VERSION: u32 = 1;

/// The schema's `$id`.
pub const SCHEMA_ID: &str = "https://github.com/dandelion-love/ggtts/schemas/ggtts-options-1.schema.json";

/// The seed `--text` renders at when no `seed` is given.
pub const DEFAULT_SEED: u64 = 20260905;

/// When an option is fixed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Phase {
    /// Fixed when the engine is opened.
    Load,
    /// Chosen per render.
    Render,
}

impl Phase {
    pub fn name(self) -> &'static str {
        match self {
            Phase::Load => "load",
            Phase::Render => "render",
        }
    }
}

/// A section of the options value, as its document key names it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Section {
    Load,
    Render,
    Observe,
    Output,
    Book,
}

impl Section {
    pub const ALL: [Section; 5] = [
        Section::Load,
        Section::Render,
        Section::Observe,
        Section::Output,
        Section::Book,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Section::Load => "load",
            Section::Render => "render",
            Section::Observe => "observe",
            Section::Output => "output",
            Section::Book => "book",
        }
    }

    fn by_name(name: &str) -> Option<Section> {
        Section::ALL.into_iter().find(|s| s.name() == name)
    }
}

/// An option's type, with the values it allows.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Kind {
    /// `true` or `false`; a flag spelling takes no value and sets `true`.
    Bool,
    /// A whole number in `[min, max]`.
    Int { min: i64, max: i64 },
    /// A whole number from 0 to `u64::MAX`.
    Seed,
    /// A finite number, at least `min` when given.
    Number { min: Option<f64> },
    /// A string; `nonempty` refuses one that is empty or only spaces.
    Text { nonempty: bool },
    /// A file or directory path: a non-empty string.
    Path,
    /// One of the listed strings.
    Choice(&'static [&'static str]),
    /// A list of strings; a flag spelling may be repeated, each adding one.
    Texts,
    /// A list of layer indices, none twice and at least one; a flag spelling takes `23,24,25`.
    Layers,
    /// A list of finite numbers, at least one; a flag spelling takes `7.9,9.8,10.6`.
    Numbers,
}

/// One option: one row of the table.
#[derive(Debug, Clone, Copy)]
pub struct Descriptor {
    /// The document key within its section. Unique across the table.
    pub name: &'static str,
    pub section: Section,
    pub phase: Phase,
    pub kind: Kind,
    /// The value in `Options::default()`, as JSON text. `null` is unset: the help says what unset means.
    pub default: &'static str,
    /// Command-line spellings.
    pub flags: &'static [&'static str],
    /// The environment variable, when there is one. Environment values are ambient ([`Source::Environment`]).
    pub env: Option<&'static str>,
    /// The Python binding's argument (`ggtts.load` or a render method).
    pub python: &'static [&'static str],
    /// The C ABI's argument or `ggtts_settings` field.
    pub c: &'static [&'static str],
    /// The Kotlin binding's parameter (`Ggtts.load` or a render method).
    pub kotlin: &'static [&'static str],
    /// Another option of the same section that must be given with this one.
    pub requires: Option<&'static str>,
    /// The capability key an engine must declare to take this option ([`crate::capabilities::KEYS`]); `None` for
    /// an option every engine takes, or one whose values an engine lists (a device, a scheduler). An engine without
    /// the key refuses the option under its schema key.
    pub needs: Option<&'static str>,
    /// A variant option's values, each with the identity class it claims against the default
    /// ([`crate::variants`]); `None` for an option that is not a variant. The schema writes them as
    /// `x-ggtts-identity`.
    pub variants: Option<&'static [Variant]>,
    pub help: &'static str,
}

impl Descriptor {
    /// The schema name: `section.name`, as a [`Refusal`] and the record name it.
    pub fn key(&self) -> String {
        format!("{}.{}", self.section.name(), self.name)
    }

    /// The default as a JSON value.
    pub fn default_value(&self) -> Value {
        serde_json::from_str(self.default).expect("a table default is JSON")
    }
}

const NONE: &[&str] = &[];

/// The languages `load.language` takes: the reference CLI's `-l` short names (`src/main.cpp:679-689`), then `yue`
/// (Cantonese) and `cmn` (Mandarin), which a model answers only when it says it speaks them ([`crate::languages`]).
pub const LANGUAGES: &[&str] = &[
    "auto", "en", "ru", "zh", "ja", "ko", "de", "fr", "es", "it", "pt", "yue", "cmn",
];

/// `load.profile`'s values (#830): `auto` picks one from the platform; each other names a device profile, whose files
/// and settings `ggtts_models::profiles` holds and `ggtts_load::profile` applies.
pub const PROFILES: &[&str] = &["auto", "android-gpu", "android-cpu", "desktop-cuda", "desktop-cpu"];

/// The runtimes `load.codec_runtime` names; an engine runs those [`Capabilities::codec_runtimes`] lists.
pub const CODEC_RUNTIMES: &[&str] = &["ggml", "litert-cpu", "litert-gpu", "litert-gpu-fp16"];

/// The engine settings of a load, by schema key: the sampler settings, thread settings, frame cap, language and
/// codec runtime. Each names the capability key it needs ([`Descriptor::needs`]), and an engine without that key
/// refuses it. [`Load::sampling`] records the ones given.
pub const SAMPLER: [&str; 20] = [
    "load.temperature",
    "load.top_k",
    "load.top_p",
    "load.repetition_penalty",
    "load.subtalker_temperature",
    "load.subtalker_top_k",
    "load.subtalker_top_p",
    "load.subtalker_speculate",
    "load.subtalker_draft_offsets",
    "load.subtalker_draft_tree",
    "load.subtalker_threads",
    "load.decoder_threads",
    "load.cpu_threadpool",
    "load.max_frames",
    "load.max_audio_s",
    "load.flow_steps",
    "load.flow_guidance",
    "load.language",
    "load.codec_runtime",
    "load.codec_litert",
];

/// `render.batch_decode`'s values (#977).
pub const BATCH_DECODES: &[&str] = &["auto", "whole", "carried"];

const fn row(name: &'static str, section: Section, phase: Phase, kind: Kind, default: &'static str) -> Descriptor {
    Descriptor {
        name,
        section,
        phase,
        kind,
        default,
        flags: NONE,
        env: None,
        python: NONE,
        c: NONE,
        kotlin: NONE,
        requires: None,
        needs: None,
        variants: None,
        help: "",
    }
}

const fn path() -> Kind {
    Kind::Path
}

const fn text() -> Kind {
    Kind::Text { nonempty: false }
}

const fn named() -> Kind {
    Kind::Text { nonempty: true }
}

const fn seconds() -> Kind {
    Kind::Number { min: Some(0.0) }
}

use Phase::{Load as L, Render as R};
use Section::{Book as SB, Load as SL, Observe as SO, Output as SU, Render as SR};

/// Every option, one row each. The schema, the parsers and the record read this table.
pub const TABLE: &[Descriptor] = &[
    // ── load ──
    Descriptor {
        flags: &["--engine"],
        python: &["engine"],
        c: &["engine"],
        kotlin: &["engine"],
        help: "The engine: auto picks it from the model's architecture, and is qwen3-tts with no model.",
        ..row(
            "engine",
            SL,
            L,
            Kind::Choice(crate::engines::ENGINE_CHOICES),
            "\"auto\"",
        )
    },
    Descriptor {
        flags: &["--model"],
        python: &["model"],
        c: &["model"],
        kotlin: &["model"],
        help: "The model GGUF (Qwen3-TTS: the talker; Kitten-TTS 2: the LM), or a released model's name (ggtts-render --models lists them); unset is the engine's pinned default.",
        ..row("model", SL, L, path(), "null")
    },
    Descriptor {
        flags: &["--codec"],
        python: &["codec"],
        c: &["codec"],
        kotlin: &["codec"],
        help: "The codec GGUF (Kitten-TTS 2: the S3Gen GGUF); unset is the engine's pinned default.",
        ..row("codec", SL, L, path(), "null")
    },
    Descriptor {
        flags: &["--voice"],
        python: &["voice"],
        c: &["voice"],
        kotlin: &["voice"],
        help: "A reference voice, for an engine that clones one (Kitten-TTS 2).",
        ..row("voice", SL, L, path(), "null")
    },
    Descriptor {
        flags: &["--speaker"],
        python: &["speaker"],
        c: &["speaker"],
        kotlin: &["speaker"],
        help: "A named Qwen3-TTS speaker; unset is the model's default speaker.",
        needs: Some("speakers"),
        ..row("speaker", SL, L, named(), "null")
    },
    Descriptor {
        flags: &["--device"],
        python: &["device"],
        c: &["device"],
        help: "cpu or cuda; unset is cpu.",
        ..row("device", SL, L, Kind::Choice(&["cpu", "cuda"]), "null")
    },
    Descriptor {
        flags: &["--threads", "-j"],
        python: &["threads"],
        c: &["threads"],
        kotlin: &["threads"],
        help: "CPU threads asked for, capped at the CPUs this process may use; unset is load.profile's: 4 on Android \
               and with CUDA, and on a desktop CPU its performance cores, at most 8.",
        ..row(
            "threads",
            SL,
            L,
            Kind::Int {
                min: 1,
                max: i32::MAX as i64,
            },
            "null",
        )
    },
    Descriptor {
        flags: &["--profile"],
        help: "The device profile (#830): the files and speed-only settings that are fastest on a kind of device. \
               auto (unset) picks android-gpu on an Android build with LiteRT, android-cpu on other Android builds, \
               desktop-cuda when load.device is cuda in a CUDA build, and desktop-cpu otherwise; a named profile is \
               used as named. An option given explicitly always wins over the profile's value for it. The timing \
               report records the profile and the platform facts it was picked from.",
        ..row("profile", SL, L, Kind::Choice(PROFILES), "null")
    },
    Descriptor {
        flags: &["--offline"],
        python: &["offline"],
        c: &["allow_download"],
        kotlin: &["allowDownload"],
        help: "Never download a default model file. The C ABI and Kotlin spell it negated, as allow_download.",
        ..row("offline", SL, L, Kind::Bool, "false")
    },
    Descriptor {
        env: Some("GGTTS_CACHE_DIR"),
        c: &["cache_dir"],
        kotlin: &["cacheDir"],
        help: "The root of the default model files' cache; unset is the platform's per-user cache.",
        ..row("cache_dir", SL, L, path(), "null")
    },
    Descriptor {
        flags: &["--kitten-full-head"],
        env: Some("GGTTS_KITTEN_FULL_HEAD"),
        help: "Kitten-TTS 2 only: compute the whole output head, not only the rows a step can sample at the default \
               sampler settings. A diagnostic; the bindings' engine reads GGTTS_KITTEN_FULL_HEAD=1 itself.",
        needs: Some("full_head"),
        ..row("kitten_full_head", SL, L, Kind::Bool, "false")
    },
    Descriptor {
        flags: &["--temperature"],
        help: "The sampling temperature. Qwen3-TTS: the talker's, above 0 (greedy decoding does not terminate on this \
               model); unset is 0.9, the reference CLI's. VoxCPM: what the noise each patch starts from is multiplied \
               by; unset is 1.",
        needs: Some("sampler.temperature"),
        ..row("temperature", SL, L, Kind::Number { min: None }, "null")
    },
    Descriptor {
        flags: &["--top-k"],
        help: "Qwen3-TTS only: the talker's top-k, 0 for off; 1 is greedy decoding, refused since it does not \
               terminate on this model; unset is 50, the reference CLI's.",
        needs: Some("sampler.tokens"),
        ..row(
            "top_k",
            SL,
            L,
            Kind::Int {
                min: 0,
                max: i32::MAX as i64,
            },
            "null",
        )
    },
    Descriptor {
        flags: &["--top-p"],
        help: "Qwen3-TTS only: the talker's top-p; 0 and 1.0 are off; unset is 1.0, the reference CLI's.",
        needs: Some("sampler.tokens"),
        ..row("top_p", SL, L, Kind::Number { min: Some(0.0) }, "null")
    },
    Descriptor {
        flags: &["--repetition-penalty"],
        help: "Qwen3-TTS only: the talker's repetition penalty on codebook 0, above 0; unset is 1.05, the reference \
               CLI's.",
        needs: Some("sampler.tokens"),
        ..row("repetition_penalty", SL, L, Kind::Number { min: None }, "null")
    },
    Descriptor {
        flags: &["--subtalker-temperature"],
        help: "Qwen3-TTS only: the sub-talker's (code predictor's) temperature, above 0 (greedy decoding of the \
               sub-talker does not terminate on this model); unset is the talker's, as in the reference CLI.",
        needs: Some("sampler.subtalker"),
        ..row("subtalker_temperature", SL, L, Kind::Number { min: None }, "null")
    },
    Descriptor {
        flags: &["--subtalker-top-k"],
        help: "Qwen3-TTS only: the sub-talker's top-k, 0 for off; 1 is greedy decoding, refused since it does not \
               terminate; unset is the talker's.",
        needs: Some("sampler.subtalker"),
        ..row(
            "subtalker_top_k",
            SL,
            L,
            Kind::Int {
                min: 0,
                max: i32::MAX as i64,
            },
            "null",
        )
    },
    Descriptor {
        flags: &["--subtalker-top-p"],
        help: "Qwen3-TTS only: the sub-talker's top-p; 0 and 1.0 are off; unset is the talker's.",
        needs: Some("sampler.subtalker"),
        ..row("subtalker_top_p", SL, L, Kind::Number { min: Some(0.0) }, "null")
    },
    Descriptor {
        flags: &["--subtalker-speculate"],
        variants: Some(crate::variants::SPECULATE),
        help: "Qwen3-TTS only, CPU only until a CUDA run is recorded: speculative codebooks (#628). The code predictor drafts the next codebooks with the later \
               depths' heads and checks K of them in one pass, accepting by rejection sampling, so a frame's codes \
               come from the same distribution in fewer passes. 1 is off; unset is off. With K above 1 the same seed \
               gives different codes from the same distribution (identity class distribution).",
        needs: Some("sampler.subtalker"),
        ..row(
            "subtalker_speculate",
            SL,
            L,
            Kind::Choice(crate::variants::SPECULATE_NAMES),
            "null"
        )
    },
    Descriptor {
        flags: &["--subtalker-threads"],
        help: "Qwen3-TTS only: CPU threads for the code predictor, at most load.threads; unset is 2 on Android and load.threads elsewhere. Its \
               step is about 190 small nodes, so on a phone a few threads beat four, where each node's barrier \
               across cores of different speeds costs more than the work (#585); on Android's persistent pool two \
               beat one (#984). Applies to the default predictor; the talker step and the decoder keep load.threads.",
        needs: Some("sampler.subtalker"),
        ..row(
            "subtalker_threads",
            SL,
            L,
            Kind::Int {
                min: 1,
                max: i32::MAX as i64,
            },
            "null",
        )
    },
    Descriptor {
        flags: &["--decoder-threads"],
        help: "CPU threads for the decoder (Qwen3-TTS's codec decoder, VoxCPM's VAE decoder); unset is load.threads. \
               Given or not, the generator's and the decoder's threads together are capped at the CPUs this process \
               may use, since under the overlapped scheduler they run at once (#595). The decoded samples do not \
               depend on the count.",
        needs: Some("decoder_threads"),
        ..row(
            "decoder_threads",
            SL,
            L,
            Kind::Int {
                min: 1,
                max: i32::MAX as i64,
            },
            "null",
        )
    },
    Descriptor {
        flags: &["--cpu-threadpool"],
        variants: Some(crate::variants::CPU_THREADPOOLS),
        help: "CPU workers for Qwen3-TTS and VoxCPM. per_compute creates a pool per graph. persistent reuses one pool per CPU backend. VoxCPM requires CPU for persistent. Its native ggml workers sleep between graphs on Android. OpenMP builds manage their own workers. Only Qwen3-TTS on Android defaults to persistent. Other loads default to per_compute (identity class exact).",
        needs: Some("threadpool"),
        ..row(
            "cpu_threadpool",
            SL,
            L,
            Kind::Choice(crate::variants::CPU_THREADPOOL_NAMES),
            "null",
        )
    },
    Descriptor {
        flags: &["--subtalker-draft-offsets"],
        help: "Qwen3-TTS only: trained offsets for the speculative codebooks' drafter (#685), a safetensors file of \
               draft.{j}.{d}.down and draft.{j}.{d}.up tensors made for this talker. Each draft's hidden row is moved \
               by its offset before the later depth's head, so more drafts are accepted; the verifier is unchanged, \
               so the codes keep their distribution. Needs load.subtalker_speculate above 1; unset drafts from the \
               rows unchanged.",
        needs: Some("sampler.subtalker"),
        ..row("subtalker_draft_offsets", SL, L, Kind::Path, "null")
    },
    Descriptor {
        flags: &["--subtalker-draft-tree"],
        help: "Qwen3-TTS only: a tree of drafted codebooks to verify per code-predictor pass, a JSON file (draft_tree                measure writes one per node budget) checked in one pass whose mask lets a node see only its ancestors.                {\"nodes\": [[0], [1], [0, 0], ...]} (#724): candidate-rank paths, each code drawn with the default's                own uniform and the walk descending while the code drawn is a drafted child, so the codes are the                default predictor's (identity class exact). {\"branching\": [4, 1, 1]} (#728): that many children                sampled from the drafter per node at each depth, accepted by multi-round speculative sampling against                the residual, so the codes are drawn from the default's distribution (identity class distribution).                Needs load.subtalker_speculate above 1; it replaces the chain of K drafts.",
        needs: Some("sampler.subtalker"),
        ..row("subtalker_draft_tree", SL, L, Kind::Path, "null")
    },
    Descriptor {
        flags: &["--max-frames"],
        help: "The frame cap of one chunk, in the engine's own frames. Qwen3-TTS: 12.5 frames a second; unset is 1200, \
               as ggtts has always rendered. VoxCPM: 25 latent frames a second, capped at the last whole patch of \
               four; unset is six patches for each text token and ten more.",
        needs: Some("length_cap"),
        ..row(
            "max_frames",
            SL,
            L,
            Kind::Int {
                min: 1,
                max: i32::MAX as i64,
            },
            "null",
        )
    },
    Descriptor {
        flags: &["--max-audio-s"],
        help: "The cap on one chunk's draw in seconds of audio, above 0, on any engine that caps a draw's length: the \
               engine stops the draw at the last whole frame within it. Unset is the engine's own cap. Refused with \
               load.max_frames, which caps the same draw in frames.",
        needs: Some("length_cap"),
        ..row("max_audio_s", SL, L, Kind::Number { min: Some(0.0) }, "null")
    },
    Descriptor {
        flags: &["--flow-steps"],
        help: "On an engine that makes audio by a flow-matching solve: the solver steps of one generation step, within \
               the range the engine declares. Fewer steps are faster and coarser. Unset is the model's own count.",
        needs: Some("flow"),
        ..row("flow_steps", SL, L, Kind::Int { min: 1, max: 1000 }, "null")
    },
    Descriptor {
        flags: &["--flow-guidance"],
        help: "On an engine that makes audio by a flow-matching solve: the guidance scale of the solve, within the \
               range the engine declares; the low end of that range turns guidance off, which halves the solver's \
               work (1 on VoxCPM). Unset is the model's own scale.",
        needs: Some("flow"),
        ..row("flow_guidance", SL, L, Kind::Number { min: Some(0.0) }, "null")
    },
    Descriptor {
        flags: &["--language"],
        help: "Qwen3-TTS only: the language the talker is prompted with; auto prompts with none, and unset is zh, the \
               Chinese the model was trained on. The model file's own table says which languages it has. yue \
               (Cantonese) and cmn (Mandarin) are refused by a model that does not say it speaks them; a loaded \
               model lists its languages.",
        needs: Some("language"),
        ..row("language", SL, L, Kind::Choice(LANGUAGES), "null")
    },
    Descriptor {
        flags: &["--codec-runtime"],
        help: "Qwen3-TTS only: the runtime the codec decoder runs on. Unset, it is the fastest that loads (#800): \
               with load.codec_litert given, litert-gpu-fp16, then litert-gpu, then ggml (litert-cpu only when named, \
               #818); without it, ggml. On Android builds with LiteRT, the default model's codec brings its LiteRT \
               export as load.codec_litert when none is given (#818). A runtime named here is used or refused at load, never swapped for another. ggml is \
               ggtts's own decoder; \
               litert-cpu is Google's LiteRT on the CPU (#583) and litert-gpu LiteRT on the GPU at fp32 precision \
               (#758), both from the file load.codec_litert names, in builds that include LiteRT (capabilities list \
               them). litert-gpu needs LiteRT's GPU accelerator library beside its runtime and a decoder file \
               exported with the GPU fixes (#747); it is refused at load without either, never run on the CPU alone. \
               The CPU runs only the ops the GPU delegate cannot (the codebook lookup and weight dequantize). \
               litert-gpu-fp16 is the same GPU decode at fp16 precision (#759), the first an unset runtime tries: about \
               2.2x faster than fp32 with about half the GPU memory, measurably different from fp32 on the spectrum, \
               and heard as no different for the earlier whole-window decoder in a blind A/B listen (6 of 6 pairs; one voice, one phone GPU). The stateful decoder has an informal one-clip listen only.",
        needs: Some("codec_runtime"),
        ..row("codec_runtime", SL, L, Kind::Choice(CODEC_RUNTIMES), "null")
    },
    Descriptor {
        flags: &["--codec-litert"],
        help: "A LiteRT decoder file. Qwen3-TTS: the codec decoder; whole-window signatures t<N> decode up to N \
               frames, an optional stateful signature b<N> carries context between blocks, including for longer \
               chunks, and without one a chunk too long for the file falls back to the ggml codec. VoxCPM2: the \
               audio decoder's stateful export (scripts/litert/voxcpm_vae_export.py, signatures b<N>), held at load \
               to the ggml decoder on three fixed blocks. \
               Unset, Android builds with LiteRT take the default model's export when \
               the codec is the release's (#818); elsewhere none. Decodes on the fastest LiteRT runtime that loads when load.codec_runtime is unset, \
               or on the one it names (litert-cpu, litert-gpu or litert-gpu-fp16); load.codec still names the codec \
               GGUF, whose configuration it reports. LiteRT keeps the decoder's packed weights in litert/ under \
               load.cache_dir's root (written on the first load, mapped after), which lowers peak memory.",
        needs: Some("codec_runtime"),
        ..row("codec_litert", SL, L, Kind::Path, "null")
    },
    Descriptor {
        flags: &["--file"],
        help: "A model file by its role, ROLE=PATH; repeatable. For a file role of the engine that no option of its \
               own names: load.model, load.codec and load.voice give an engine's first three roles in order, and a \
               further one is given here. A role the engine does not have is refused, naming the engine's roles, \
               and so is a role given twice.",
        ..row("file", SL, L, Kind::Texts, "[]")
    },
    // ── render ──
    Descriptor {
        flags: &["--text", "-t"],
        python: &["text"],
        c: &["text"],
        kotlin: &["text"],
        help: "The text to render, one paragraph per line.",
        ..row("text", SR, R, named(), "null")
    },
    Descriptor {
        flags: &["--story"],
        help: "A story file to render: a title line, then one paragraph per line.",
        ..row("story", SR, R, path(), "null")
    },
    Descriptor {
        flags: &["--seed"],
        help: "The sampler seed of a one-chunk plan only (ggtts-render --text); unset is 20260905.",
        ..row("seed", SR, R, Kind::Seed, "null")
    },
    Descriptor {
        flags: &["--seed-salt"],
        python: &["seed"],
        c: &["seed"],
        kotlin: &["seed"],
        help: "The story seed derivation's salt, appended to every chunk's seed key; what each binding's seed is.",
        ..row("seed_salt", SR, R, text(), "null")
    },
    Descriptor {
        flags: &["--instruction"],
        python: &["instruction"],
        c: &["instruction"],
        kotlin: &["instruction"],
        help: "A style instruction for every chunk; empty is none. The bindings take it at load, as every render's.",
        needs: Some("instruction"),
        ..row("instruction", SR, R, text(), "null")
    },
    Descriptor {
        flags: &["--steer"],
        help: "A steering file (safetensors, one F32 vector per talker layer): a path, or an https:// URL or hf://owner/repo[@rev]/path downloaded once into the cache (#sha256=<hex> pins it).",
        needs: Some("steering"),
        ..row("steer", SR, R, path(), "null")
    },
    Descriptor {
        flags: &["--steer-scale"],
        requires: Some("steer"),
        help: "Multiplies every steering vector; unset is 1.0.",
        ..row("steer_scale", SR, R, Kind::Number { min: None }, "null")
    },
    Descriptor {
        flags: &["--steer-layers"],
        requires: Some("steer"),
        help: "The layers of the steering file to apply; unset is every layer in it.",
        ..row("steer_layers", SR, R, Kind::Layers, "null")
    },
    Descriptor {
        flags: &["--steer-scales"],
        requires: Some("steer_layers"),
        help: "One scale per layer of --steer-layers, in its order: layer L is pushed by its scale times the file's \
               vector there. For a file of unit-length directions, the push lengths. Not with --steer-scale.",
        ..row("steer_scales", SR, R, Kind::Numbers, "null")
    },
    Descriptor {
        flags: &["--redraw"],
        help: "Redraws allowed for a chunk the judge rejects; unset is the engine profile's.",
        ..row(
            "redraw",
            SR,
            R,
            Kind::Int {
                min: 0,
                max: u32::MAX as i64,
            },
            "null",
        )
    },
    Descriptor {
        flags: &["--judge"],
        help: "An ASR that reads each draw back; a draw that lost or repeated a run of its text is redrawn: \
               asr-qwen,model=DIR[,device=cpu|cuda][,min_run=N]. Needs --redraw. Unset: the duration judge alone.",
        ..row("judge", SR, R, named(), "null")
    },
    Descriptor {
        flags: &["--edge-s"],
        help: "Seconds of silence kept at each edge of a chunk; unset is the engine profile's.",
        ..row("edge_s", SR, R, seconds(), "null")
    },
    Descriptor {
        flags: &["--chunk-ceiling"],
        help: "The story path's chunk ceiling, in code points (at least 1); unset is the model's profile.",
        ..row(
            "chunk_ceiling",
            SR,
            R,
            Kind::Int {
                min: 1,
                max: u32::MAX as i64,
            },
            "null",
        )
    },
    Descriptor {
        flags: &["--first-chunk-ceiling"],
        help: "A story's first chunk closes at the last clause mark within this many code points, so the first audio \
               comes early; 0 leaves it to the chunk ceiling. Unset is the model's profile.",
        ..row(
            "first_chunk_ceiling",
            SR,
            R,
            Kind::Int {
                min: 0,
                max: u32::MAX as i64,
            },
            "null",
        )
    },
    Descriptor {
        flags: &["--split-at-sentence-end", "--no-split-at-sentence-end"],
        help: "Every sentence end (one of the model profile's sentence-end marks) closes its chunk; \
               --no-split-at-sentence-end merges sentences up to the ceiling. Unset is the model's profile.",
        ..row("split_at_sentence_end", SR, R, Kind::Bool, "null")
    },
    Descriptor {
        flags: &["--live-plan", "--no-live-plan"],
        help: "Plan a read heard as it is made (a sink, --stream) against the engine's cost model: pieces sized so \
               queued audio covers the predicted wait for the next, its first chunks drawn alone where that is \
               predicted to help (#672). Unset is on (#1003): on a Galaxy Z Fold5 it left far less silence than the \
               balanced plan from 60 characters up, at about the same first audio below. --no-live-plan keeps the \
               balanced plan, as a file does. A read written whole ignores it.",
        ..row("live_plan", SR, R, Kind::Bool, "null")
    },
    Descriptor {
        flags: &["--pause-holds", "--no-pause-holds"],
        help: "With the live plan, silence the read cannot avoid is held at the clause and sentence marks between \
               its chunks, up to the model profile's cap at each (about 0.4 s at a comma, 0.8 s at a full stop), \
               and what the marks cannot absorb is held before first audio, rather than left as a gap mid-read; the \
               holds are planned again as each piece arrives (#1003). It also changes the chunk plan, not only the \
               silence: the live plan chooses its chunks knowing a mark may hold, so with holds it may cut the read \
               differently. Unset is on with the live plan; a read written whole never holds.",
        ..row("pause_holds", SR, R, Kind::Bool, "null")
    },
    Descriptor {
        flags: &["--anchor", "--no-anchor"],
        help: "On an engine with no speaker that clones a chunk from audio given with it (VoxCPM2 with no voice), the \
               first chunk at least 1 s long sets the voice and every later chunk is cloned from its first 10 s, so \
               the read keeps one narrator. Chunks up to that one are drawn in order before any is drawn ahead. \
               Unset is on; it does nothing on an engine with speakers or a voice given at load.",
        ..row("anchor", SR, R, Kind::Bool, "null")
    },
    Descriptor {
        flags: &["--anchor-clip"],
        help: "A clip (WAV or FLAC) every chunk is cloned from as the read's voice anchor, so the read keeps a narrator \
               an earlier read chose (one written with --anchor-out); no new anchor is set. It does nothing where the \
               read does not anchor (see --anchor).",
        ..row("anchor_clip", SR, R, path(), "null")
    },
    Descriptor {
        flags: &["--anchor-out"],
        help: "A new file the read's voice anchor is written to, as 32-bit float WAV holding its samples exactly, the \
               moment a chunk sets it and before that chunk is handed on. Nothing is written when the anchor was \
               given (--anchor-clip) or none was set.",
        ..row("anchor_out", SR, R, path(), "null")
    },
    Descriptor {
        flags: &["--max-read-s"],
        help: "The longest the read's audio may be, in seconds: the chunk that reaches it is cut there and is the \
               read's last, and no later chunk is drawn. For a short preview of a voice through a loaded model; \
               load.max_audio_s caps one chunk's draw instead and is fixed at load. Streams by chunk. Unset reads \
               the whole text.",
        ..row("max_read_s", SR, R, seconds(), "null")
    },
    Descriptor {
        flags: &["--read-language"],
        help: "The language this read is prompted with, while the model stays loaded. It takes the values of \
               load.language and wins over it for this read; unset is the language of the load. A language the model \
               does not have is refused before anything is drawn. A read does not compare the model file with a \
               release, as a load does, so yue on a file given by path may need load.language yue.",
        needs: Some("language"),
        ..row("read_language", SR, R, Kind::Choice(LANGUAGES), "null")
    },
    Descriptor {
        flags: &["--max-gap-s"],
        help: "The live plan's first objective (#1003): the longest silence mid-read a plan may leave, in seconds, \
               both at the predicted rate and with steps 1.4 times as long. Holds at marks within their caps are not \
               silence, nor is the wait before first audio. If no plan qualifies, those with the shortest longest \
               gap at the slower rate stay, ranked on that gap only (the gap at the predicted rate is not \
               compared). Unset is the model profile's (0.8 s). A read written whole ignores it.",
        ..row("max_gap_s", SR, R, seconds(), "null")
    },
    Descriptor {
        flags: &["--max-first-audio-s"],
        help: "The live plan's start ceiling (#1003): plans predicted to start later than this many seconds are \
               dropped before RTF is compared, unless that drops them all, when the earliest is taken. It keeps the \
               lowest-RTF plan from pushing first audio out without bound. Unset is the model profile's (10 s). A \
               read written whole ignores it.",
        ..row("max_first_audio_s", SR, R, seconds(), "null")
    },
    Descriptor {
        flags: &["--rtf-tie"],
        help: "The live plan's third objective, after no long gap and the start ceiling (#1003): the lowest \
               predicted RTF, where plans within this fraction of the lowest count as a tie, broken by the earliest \
               first audio. Unset is the model profile's (0.05, 5%). A read written whole ignores it.",
        ..row("rtf_tie", SR, R, seconds(), "null")
    },
    Descriptor {
        help: "Collect wall-clock stage durations; also on whenever observe.timing_report is given.",
        ..row("measure_timings", SR, R, Kind::Bool, "false")
    },
    Descriptor {
        flags: &["--scheduler"],
        variants: Some(SCHEDULERS),
        help: "How the plan's chunks are run through the engine: sequential generates, decodes and keeps chunk k \
               before chunk k+1; overlapped (qwen3-tts) decodes chunk k on its own thread while chunk k+1 generates, \
               with the same audio; auto, the default (#800), runs overlapped where it runs and sequential where it \
               would refuse (an engine that does not split, layer statistics, every chunk streamed by frame); \
               batched (qwen3-tts, #814) draws chunk 1 alone and the rest in batches through one pass while the \
               earlier ones decode, with the same distribution but not the same tokens; auto runs it only under a \
               device profile that asks for it (the Android profiles, #885), on a read of three or more chunks \
               it can batch. A variant: the record names the one that ran, with its identity class.",
        ..row("scheduler", SR, R, Kind::Choice(SCHEDULER_NAMES), "\"auto\"")
    },
    Descriptor {
        flags: &["--stream-unit"],
        variants: Some(STREAM_UNITS),
        help: "What the output is handed at a time. chunk: each kept chunk, judged and trimmed. frame (qwen3-tts \
               only): the first chunk as its frames are decoded, by the carried-state frame decoder (by the exact prefix \
               decoder where the codec decoder carries no state, as LiteRT's), so on a raw stream, or \
               a levelled one whose hold is short, first audio comes after about a second of frames instead of after the \
               whole first chunk (a levelled stream first writes when its hold is full, so its default 5 s hold gains \
               nothing on a short first chunk); that chunk is drawn once (heard before it is judged, so never redrawn) and \
               not trimmed, and later chunks stream by chunk. frame_all (qwen3-tts only) streams every chunk by frame: \
               it requires sequential scheduling and raw PCM, draws once without trimming or redraw, and its frames are \
               provisional until the chunk completes. Neither frame mode supports the legacy evidence stream. A variant: the \
               record names the one that ran, with its identity class.",
        ..row("stream_unit", SR, R, Kind::Choice(STREAM_UNIT_NAMES), "\"chunk\"")
    },
    Descriptor {
        flags: &["--batch-decode"],
        help: "How the batched scheduler decodes a batch's chunks (#977). whole: each chunk at once when it stops, as \
               every render did before. carried (qwen3-tts on LiteRT): each chunk block by block as its frames are \
               generated, through the decoder's carried-state signature, so the decode runs beside generation instead \
               of after it. The codes are the same; on the default LiteRT decoder file the samples are too, since its \
               whole decode of a long chunk is the same carried stream. auto, unset: carried where the decoder has a \
               carried-state signature, else whole. Other schedulers decode whole.",
        ..row("batch_decode", SR, R, Kind::Choice(BATCH_DECODES), "null")
    },
    // ── observe ──
    Descriptor {
        flags: &["--trace"],
        help: "Where the trace (ggtts-trace/3 JSON lines) goes.",
        ..row("trace", SO, R, path(), "null")
    },
    Descriptor {
        flags: &["--trace-level"],
        requires: Some("trace"),
        help: "1 or 2 (2 adds every codebook); unset is 1.",
        ..row("trace_level", SO, R, Kind::Int { min: 1, max: 2 }, "null")
    },
    Descriptor {
        flags: &["--codes"],
        help: "Where every chunk's kept codec tokens go (ggtts-codes/1 JSON lines: frames x codebooks, as the \
               decoder reads them). Writing them changes no sample.",
        ..row("codes", SO, R, path(), "null")
    },
    Descriptor {
        flags: &["--feedback-page"],
        help: "Create an offline feedback page and provenance companion from this render; requires --out.",
        ..row("feedback_page", SO, R, path(), "null")
    },
    Descriptor {
        flags: &["--layer-stats"],
        requires: Some("layer_stats_layers"),
        help: "Write selected talker layer statistics to a new artifact; requires --out, --trace and --codes.",
        ..row("layer_stats", SO, R, path(), "null")
    },
    Descriptor {
        flags: &["--layer-stats-layers"],
        requires: Some("layer_stats"),
        help: "Zero-based talker layers to capture, comma-separated.",
        ..row("layer_stats_layers", SO, R, Kind::Layers, "null")
    },
    Descriptor {
        flags: &["--timing-report"],
        help: "A new file for the stage timing report.",
        ..row("timing_report", SO, R, path(), "null")
    },
    Descriptor {
        flags: &["--timing-version"],
        requires: Some("timing_report"),
        help: "The timing report's format version: 2 (components as the fields of a talker and a code predictor) or 3 \
               (components as the list the engine declares). Unset is 2 where it can hold the engine's components, \
               else 3.",
        ..row("timing_version", SO, R, Kind::Int { min: 2, max: 3 }, "null")
    },
    Descriptor {
        flags: &["--duration-report"],
        help: "A new file for the per-chunk duration report.",
        ..row("duration_report", SO, R, path(), "null")
    },
    Descriptor {
        flags: &["--log-level"],
        env: Some("GGTTS_LOG_LEVEL"),
        help: "error, warn, info, debug or trace; unset is info.",
        ..row(
            "log_level",
            SO,
            R,
            Kind::Choice(&["error", "warn", "info", "debug", "trace"]),
            "null",
        )
    },
    Descriptor {
        flags: &["--log-format"],
        env: Some("GGTTS_LOG_FORMAT"),
        help: "text or json; unset is text.",
        ..row("log_format", SO, R, Kind::Choice(&["text", "json"]), "null")
    },
    Descriptor {
        flags: &["--instruments"],
        help: "An instruments file (YAML); a flag always overrides it.",
        ..row("instruments", SO, R, path(), "null")
    },
    Descriptor {
        flags: &["--instrument"],
        help: "An instrument to run on the finished render, NAME[,KEY=VALUE]...; repeatable.",
        ..row("instrument", SO, R, Kind::Texts, "[]")
    },
    Descriptor {
        flags: &["--require"],
        help: "An instrument that must be ok for exit 0; repeatable.",
        ..row("require", SO, R, Kind::Texts, "[]")
    },
    Descriptor {
        flags: &["--on-instrument-error"],
        help: "continue or abort (skip the rest); unset is continue.",
        ..row(
            "on_instrument_error",
            SO,
            R,
            Kind::Choice(&["continue", "abort"]),
            "null",
        )
    },
    Descriptor {
        flags: &["--instrument-timeout"],
        help: "Seconds each instrument may run; unset is the instrument's own.",
        ..row("instrument_timeout", SO, R, seconds(), "null")
    },
    Descriptor {
        flags: &["--instrument-device"],
        help: "cpu, cuda or auto, for an instrument that runs a model; unset is auto.",
        ..row(
            "instrument_device",
            SO,
            R,
            Kind::Choice(&["cpu", "cuda", "auto"]),
            "null",
        )
    },
    Descriptor {
        flags: &["--report"],
        help: "The instruments' report directory; unset is the output's name with .report.",
        ..row("report", SO, R, path(), "null")
    },
    Descriptor {
        flags: &["--run"],
        help: "The run's identity in every envelope; unset is the output's name and the time.",
        ..row("run", SO, R, named(), "null")
    },
    // ── output ──
    Descriptor {
        flags: &["--out", "-o"],
        help: "The FLAC to write.",
        ..row("out", SU, R, path(), "null")
    },
    Descriptor {
        flags: &["--stream"],
        help: "Stream the audio as it is produced, to a file or - for stdout.",
        ..row("stream", SU, R, named(), "null")
    },
    Descriptor {
        flags: &["--stream-format"],
        requires: Some("stream"),
        help: "wav (plays as it arrives) or s16le after a one-line header (raw is s16le too); unset is wav.",
        ..row("stream_format", SU, R, Kind::Choice(&["wav", "s16le", "raw"]), "null")
    },
    Descriptor {
        flags: &["--stream-raw"],
        requires: Some("stream"),
        help: "Stream the pieces before the level step, bit-exact to the batch read.",
        ..row("stream_raw", SU, R, Kind::Bool, "false")
    },
    Descriptor {
        flags: &["--stream-level-seconds"],
        requires: Some("stream"),
        help: "Seconds of audio that set the levelled stream's gain; 0 is the first chunk alone; unset is 5.",
        ..row("stream_level_seconds", SU, R, seconds(), "null")
    },
    Descriptor {
        help: "Adaptive playback gate maximum wait in milliseconds; 0 or unset disables it. Unsupported sinks refuse it.",
        ..row("adaptive_buffer_ms", SU, R, Kind::Int { min: 0, max: 20000 }, "null")
    },
    Descriptor {
        help: "Playback sink prebuffer target in milliseconds; 0 or unset disables buffering. Sinks without this policy refuse it.",
        ..row("playback_prebuffer_ms", SU, R, Kind::Int { min: 0, max: 20000 }, "null")
    },
    // ── book ──
    Descriptor {
        flags: &["--seed-root"],
        help: "The book's seed root: every chunk's seed is derived from it and the chunk's place in the book.",
        ..row("seed_root", SB, R, text(), "null")
    },
    Descriptor {
        flags: &["--include-skippable"],
        help: "Render the parts a reader may skip (front and back matter) as well.",
        ..row("include_skippable", SB, R, Kind::Bool, "false")
    },
];

/// The row named `key` (`section.name`).
pub fn descriptor(key: &str) -> Option<&'static Descriptor> {
    let (section, name) = key.split_once('.')?;
    TABLE.iter().find(|d| d.section.name() == section && d.name == name)
}

fn by_flag(flag: &str) -> Option<&'static Descriptor> {
    TABLE.iter().find(|d| d.flags.contains(&flag))
}

/// One command-line argument as the flag parser reads it: the flag as given, its row (`None` for a spelling the table
/// does not have), and its value as given (`None` for a boolean, for a flag the table does not have, and for a value
/// missing at the end).
#[derive(Debug, Clone, Copy)]
pub struct Arg<'a> {
    pub flag: &'a str,
    pub row: Option<&'static Descriptor>,
    pub value: Option<&'a str>,
}

/// A boolean row whose default is unset (`null`) has three states, so its row may list a negative spelling,
/// `--no-<flag>`, which sets it `false`. Returns the row for such a spelling.
fn by_negated_flag(flag: &str) -> Option<&'static Descriptor> {
    flag.strip_prefix("--no-")?;
    by_flag(flag).filter(|d| d.kind == Kind::Bool && d.default == "null")
}

/// The arguments as [`Options::from_args`] walks them, checking nothing: a row's flag takes the next argument as its
/// value unless the row is a boolean, and a flag the table does not have takes none. A three-state boolean's negative
/// spelling ([`by_negated_flag`]) reads with the value `false`. A front end reads it to find what
/// a refused command line asked for (the log format to report the refusal in, the value it refused), never to accept
/// a flag.
pub fn walk_args(args: &[String]) -> Vec<Arg<'_>> {
    let mut out = Vec::new();
    let mut it = args.iter();
    while let Some(flag) = it.next() {
        if let Some(d) = by_negated_flag(flag) {
            out.push(Arg {
                flag,
                row: Some(d),
                value: Some("false"),
            });
            continue;
        }
        let row = by_flag(flag);
        let value = match row {
            Some(d) if d.kind != Kind::Bool => it.next().map(String::as_str),
            _ => None,
        };
        out.push(Arg { flag, row, value });
    }
    out
}

fn in_section(section: Section, name: &str) -> Option<&'static Descriptor> {
    TABLE.iter().find(|d| d.section == section && d.name == name)
}

// ── the value ──

fn is_false(b: &bool) -> bool {
    !*b
}

/// The load section: what opens an engine. `ggtts_load::Request` is this type.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Load {
    pub engine: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model: Option<PathBuf>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub codec: Option<PathBuf>,
    /// A reference voice, for an engine that clones one (kitten-tts-2).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub voice: Option<PathBuf>,
    /// A named speaker in a Qwen3-TTS talker.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub speaker: Option<String>,
    /// `cpu` (the default) or `cuda`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub device: Option<String>,
    /// CPU threads; the profile's when not given (`ggtts_load::profile`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub threads: Option<i32>,
    /// The device profile, one of [`PROFILES`]; `auto` when not given. Resolution replaces `auto` with the profile it
    /// picked.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub profile: Option<String>,
    /// Never download a default file.
    #[serde(skip_serializing_if = "is_false")]
    pub offline: bool,
    /// The root of the default model files' cache; the per-user cache when not given.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cache_dir: Option<PathBuf>,
    /// Kitten-TTS 2 computes its whole output head (`GGTTS_KITTEN_FULL_HEAD`).
    #[serde(skip_serializing_if = "is_false")]
    pub kitten_full_head: bool,
    /// Qwen3-TTS's talker temperature; 0.9 when not given.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub temperature: Option<f64>,
    /// Qwen3-TTS's talker top-k (0 is off); 50 when not given.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub top_k: Option<i32>,
    /// Qwen3-TTS's talker top-p; 1.0 when not given.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub top_p: Option<f64>,
    /// Qwen3-TTS's repetition penalty on codebook 0; 1.05 when not given.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub repetition_penalty: Option<f64>,
    /// Qwen3-TTS's sub-talker temperature; the talker's when not given.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub subtalker_temperature: Option<f64>,
    /// Qwen3-TTS's sub-talker top-k; the talker's when not given.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub subtalker_top_k: Option<i32>,
    /// Qwen3-TTS's sub-talker top-p; the talker's when not given.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub subtalker_top_p: Option<f64>,
    /// Qwen3-TTS's speculative codebooks: codes per verify pass, one of [`crate::variants::SPECULATE_NAMES`]; off
    /// when not given.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub subtalker_speculate: Option<String>,
    /// Qwen3-TTS's trained drafter offsets for the speculative codebooks (#685); none when not given.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub subtalker_draft_offsets: Option<PathBuf>,
    /// Qwen3-TTS's tree of drafted codebooks per verify pass (#724); a chain when not given.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub subtalker_draft_tree: Option<PathBuf>,
    /// Qwen3-TTS's code-predictor CPU threads (#585); `threads` when not given.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub subtalker_threads: Option<i32>,
    /// Qwen3-TTS's codec decoder CPU threads (#595); `threads` when not given.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub decoder_threads: Option<i32>,
    /// CPU worker lifetime for Qwen3-TTS and VoxCPM. See [`crate::variants::CPU_THREADPOOL_NAMES`].
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cpu_threadpool: Option<String>,
    /// Qwen3-TTS's frame cap per chunk; 1200 when not given.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_frames: Option<i32>,
    /// The cap on one chunk's draw in seconds of audio ([`frame_cap`]); the engine's own cap when not given.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_audio_s: Option<f64>,
    /// The solver steps of a flow-matching engine's generation step; the model's own when not given.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub flow_steps: Option<i32>,
    /// The guidance scale of a flow-matching engine's solve; the model's own when not given.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub flow_guidance: Option<f64>,
    /// Qwen3-TTS's prompt language ([`LANGUAGES`]); `zh`, the Chinese the model was trained on, when not given.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub language: Option<String>,
    /// The decoder's runtime ([`CODEC_RUNTIMES`]): Qwen3-TTS's codec decoder, VoxCPM's audio decoder.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub codec_runtime: Option<String>,
    /// The decoder as a LiteRT file, for a LiteRT `codec_runtime`: Qwen3-TTS's codec decoder, VoxCPM2's audio decoder.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub codec_litert: Option<PathBuf>,
    /// Model files by role, each `ROLE=PATH`: a role of the engine that no option of its own names.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub file: Vec<String>,
}

impl Load {
    /// The files this load gives, by the roles of the engine `row` ([`crate::engines::EngineRow::files_given`]):
    /// each file option's path under the role it names, and each `load.file` entry. Refused under `load.file`.
    pub fn files_given(&self, row: &crate::engines::EngineRow) -> Result<Vec<(String, PathBuf)>, Refusal> {
        row.files_given(
            &[
                ("model", self.model.as_deref()),
                ("codec", self.codec.as_deref()),
                ("voice", self.voice.as_deref()),
                ("codec_litert", self.codec_litert.as_deref()),
            ],
            &self.file,
        )
        .map_err(|m| Refusal::new("load.file", m))
    }

    /// Names `path` as the file of the option `option` (`model`, `codec`, `voice`, `codec_litert`): how a resolved
    /// file reaches the option its role is given by. Nothing for another name.
    pub fn set_file(&mut self, option: &str, path: PathBuf) {
        match option {
            "model" => self.model = Some(path),
            "codec" => self.codec = Some(path),
            "voice" => self.voice = Some(path),
            "codec_litert" => self.codec_litert = Some(path),
            _ => {}
        }
    }

    /// The sampler settings, frame cap and language given, by their name in the section, as JSON: what
    /// [`record`] writes as `sampling`. Empty when none is given.
    pub fn sampling(&self) -> Map<String, Value> {
        let mut m = Map::new();
        let mut put = |k: &str, v: Option<Value>| {
            if let Some(v) = v {
                m.insert(k.to_string(), v);
            }
        };
        put("temperature", self.temperature.map(Value::from));
        put("top_k", self.top_k.map(Value::from));
        put("top_p", self.top_p.map(Value::from));
        put("repetition_penalty", self.repetition_penalty.map(Value::from));
        put("subtalker_temperature", self.subtalker_temperature.map(Value::from));
        put("subtalker_top_k", self.subtalker_top_k.map(Value::from));
        put("subtalker_top_p", self.subtalker_top_p.map(Value::from));
        put("subtalker_speculate", self.subtalker_speculate.clone().map(Value::from));
        put(
            "subtalker_draft_offsets",
            self.subtalker_draft_offsets
                .as_ref()
                .map(|p| Value::from(p.display().to_string())),
        );
        put(
            "subtalker_draft_tree",
            self.subtalker_draft_tree
                .as_ref()
                .map(|p| Value::from(p.display().to_string())),
        );
        put("subtalker_threads", self.subtalker_threads.map(Value::from));
        put("decoder_threads", self.decoder_threads.map(Value::from));
        put("cpu_threadpool", self.cpu_threadpool.clone().map(Value::from));
        put("max_frames", self.max_frames.map(Value::from));
        put("max_audio_s", self.max_audio_s.map(Value::from));
        put("flow_steps", self.flow_steps.map(Value::from));
        put("flow_guidance", self.flow_guidance.map(Value::from));
        put("language", self.language.clone().map(Value::from));
        put("codec_runtime", self.codec_runtime.clone().map(Value::from));
        put(
            "codec_litert",
            self.codec_litert.as_ref().map(|p| Value::from(p.display().to_string())),
        );
        m
    }
}

impl Default for Load {
    fn default() -> Self {
        Self {
            engine: "auto".into(),
            model: None,
            codec: None,
            voice: None,
            speaker: None,
            device: None,
            threads: None,
            profile: None,
            offline: false,
            cache_dir: None,
            kitten_full_head: false,
            temperature: None,
            top_k: None,
            top_p: None,
            repetition_penalty: None,
            subtalker_temperature: None,
            subtalker_top_k: None,
            subtalker_top_p: None,
            subtalker_speculate: None,
            subtalker_draft_offsets: None,
            subtalker_draft_tree: None,
            subtalker_threads: None,
            decoder_threads: None,
            cpu_threadpool: None,
            max_frames: None,
            max_audio_s: None,
            flow_steps: None,
            flow_guidance: None,
            language: None,
            codec_runtime: None,
            codec_litert: None,
            file: Vec::new(),
        }
    }
}

/// The render section: what one render is asked to do.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Render {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub story: Option<PathBuf>,
    /// The sampler seed of a one-chunk plan only.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub seed: Option<u64>,
    /// The story seed derivation's salt.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub seed_salt: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub instruction: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub steer: Option<PathBuf>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub steer_scale: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub steer_layers: Option<Vec<u32>>,
    /// One scale per layer of [`steer_layers`](Self::steer_layers); not with [`steer_scale`](Self::steer_scale).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub steer_scales: Option<Vec<f64>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub redraw: Option<u32>,
    /// The ASR judge's spec (`ggtts_instruments::judge`); unset is the duration judge alone.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub judge: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub edge_s: Option<f64>,
    /// The story chunk ceiling; unset is the model's profile ([`Options::chunk_profile`]).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub chunk_ceiling: Option<u32>,
    /// Whether every sentence end closes its chunk; unset is the model's profile ([`Options::chunk_profile`]).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub split_at_sentence_end: Option<bool>,
    /// The story's first chunk ceiling (#863); unset is the model's profile ([`Options::chunk_profile`]).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub first_chunk_ceiling: Option<u32>,
    /// Whether a read heard as it is made is planned against the engine's cost model (#672); unset is on (#1003),
    /// off is the balanced plan ([`Options::chunk_profile_for`], [`Render::live_plan_on`]).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub live_plan: Option<bool>,
    /// Whether a live plan holds unavoidable silence at the marks between its chunks (#1003); unset is on with the
    /// live plan ([`Options::chunk_profile_for`]).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pause_holds: Option<bool>,
    /// Whether a read anchors its voice on its first chunk long enough ([`crate::pipeline::RenderOptions::anchor`]);
    /// unset is on.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub anchor: Option<bool>,
    /// A clip given as the read's voice anchor ([`crate::pipeline::RenderOptions::anchor_clip`]), read by
    /// [`Options::render_options`].
    #[serde(skip_serializing_if = "Option::is_none")]
    pub anchor_clip: Option<PathBuf>,
    /// A new file for the anchor the read sets ([`crate::pipeline::RenderOptions::anchor_out`]).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub anchor_out: Option<PathBuf>,
    /// The longest gap mid-read a live plan may leave (#1003); unset is the profile's
    /// [`Objectives::max_gap_s`](crate::planning::Objectives::max_gap_s).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_gap_s: Option<f64>,
    /// The longest a read's audio may be ([`crate::pipeline::RenderOptions::max_read_s`]); unset reads it all.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_read_s: Option<f64>,
    /// The language of this read ([`crate::pipeline::RenderOptions::read_language`]); unset is the load's.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub read_language: Option<String>,
    /// A live plan's start ceiling (#1003); unset is the profile's
    /// [`Objectives::max_first_audio_s`](crate::planning::Objectives::max_first_audio_s).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_first_audio_s: Option<f64>,
    /// A live plan's RTF tie, as a fraction (#1003); unset is the profile's
    /// [`Objectives::rtf_tie`](crate::planning::Objectives::rtf_tie).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rtf_tie: Option<f64>,
    #[serde(skip_serializing_if = "is_false")]
    pub measure_timings: bool,
    /// The scheduler variant ([`crate::variants`]); [`DEFAULT_SCHEDULER`] when not given. Always written, as
    /// `load.engine` is: a document says which scheduler it renders with.
    pub scheduler: String,
    /// The stream unit variant ([`crate::variants::STREAM_UNITS`]); [`DEFAULT_STREAM_UNIT`] when not given. Always
    /// written, as the scheduler is.
    pub stream_unit: String,
    /// How the batched scheduler decodes ([`BATCH_DECODES`], #977); unset is `auto`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub batch_decode: Option<String>,
    /// The steering read from [`steer`](Self::steer) by [`Options::read_steering`]; never in a document.
    #[serde(skip)]
    pub steering: Option<Steering>,
}

impl Render {
    /// Whether the live plan is on: `render.live_plan` unset or true (#1003).
    pub fn live_plan_on(&self) -> bool {
        self.live_plan != Some(false)
    }

    /// `base` with the objectives these options set over it (`render.max_gap_s`, `render.max_first_audio_s`,
    /// `render.rtf_tie`, #1003).
    pub fn objectives(&self, base: crate::planning::Objectives) -> crate::planning::Objectives {
        crate::planning::Objectives {
            max_gap_s: self.max_gap_s.unwrap_or(base.max_gap_s),
            max_first_audio_s: self.max_first_audio_s.unwrap_or(base.max_first_audio_s),
            rtf_tie: self.rtf_tie.unwrap_or(base.rtf_tie),
        }
    }
}

impl Default for Render {
    fn default() -> Self {
        Self {
            text: None,
            story: None,
            seed: None,
            seed_salt: None,
            instruction: None,
            steer: None,
            steer_scale: None,
            steer_layers: None,
            steer_scales: None,
            redraw: None,
            judge: None,
            edge_s: None,
            chunk_ceiling: None,
            split_at_sentence_end: None,
            first_chunk_ceiling: None,
            live_plan: None,
            pause_holds: None,
            anchor: None,
            anchor_clip: None,
            anchor_out: None,
            max_gap_s: None,
            max_read_s: None,
            read_language: None,
            max_first_audio_s: None,
            rtf_tie: None,
            measure_timings: false,
            scheduler: DEFAULT_SCHEDULER.into(),
            stream_unit: DEFAULT_STREAM_UNIT.into(),
            batch_decode: None,
            steering: None,
        }
    }
}

/// The observe section: what watches a render (trace, reports, logging, instruments).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Observe {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub trace: Option<PathBuf>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub trace_level: Option<u8>,
    /// Where each chunk's kept codec tokens go (`ggtts-codes/1`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub codes: Option<PathBuf>,
    /// Offline feedback page destination.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub feedback_page: Option<PathBuf>,
    /// Destination for the same-render layer statistics artifact.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub layer_stats: Option<PathBuf>,
    /// Zero-based layers to capture.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub layer_stats_layers: Option<Vec<u32>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub timing_report: Option<PathBuf>,
    /// The timing report's format version; unset is the newest the engine's components need.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub timing_version: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub duration_report: Option<PathBuf>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub log_level: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub log_format: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub instruments: Option<PathBuf>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub instrument: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub require: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub on_instrument_error: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub instrument_timeout: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub instrument_device: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub report: Option<PathBuf>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub run: Option<String>,
}

/// The output section: where the audio goes, and in what form.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Output {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub out: Option<PathBuf>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stream: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stream_format: Option<String>,
    #[serde(skip_serializing_if = "is_false")]
    pub stream_raw: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stream_level_seconds: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub adaptive_buffer_ms: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub playback_prebuffer_ms: Option<u32>,
}

/// The book section: what only a book render takes.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Book {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub seed_root: Option<String>,
    #[serde(skip_serializing_if = "is_false")]
    pub include_skippable: bool,
}

/// Where a value came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    Flag,
    Document,
    Environment,
}

/// An environment value an engine without the option ignored.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ignored {
    /// The option's schema name.
    pub key: String,
    /// The environment variable it came from.
    pub variable: String,
}

/// Where each value came from, and what was ignored. Provenance, not value: two options values with the same values
/// are equal wherever their values came from.
#[derive(Debug, Clone, Default)]
pub struct Marks {
    /// By schema name. A value with no mark is the default.
    pub sources: BTreeMap<String, Source>,
    pub ignored: Vec<Ignored>,
}

impl PartialEq for Marks {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

/// Every option a front end takes.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Options {
    pub version: u32,
    pub load: Load,
    pub render: Render,
    pub observe: Observe,
    pub output: Output,
    pub book: Book,
    #[serde(skip)]
    pub marks: Marks,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            version: VERSION,
            load: Load::default(),
            render: Render::default(),
            observe: Observe::default(),
            output: Output::default(),
            book: Book::default(),
            marks: Marks::default(),
        }
    }
}

/// Why options were refused: the option by its schema name (`section.name`; a flag as given for an unknown flag;
/// `$` for a document that is not a JSON object), and what is wrong.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refusal {
    pub key: String,
    pub message: String,
}

impl Refusal {
    pub(crate) fn new(key: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            key: key.into(),
            message: message.into(),
        }
    }
}

impl std::fmt::Display for Refusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.key, self.message)
    }
}

impl std::error::Error for Refusal {}

// ── checking values ──

fn describe(kind: Kind) -> String {
    match kind {
        Kind::Bool => "true or false".into(),
        Kind::Int { min, max } => format!("a whole number from {min} to {max}"),
        Kind::Seed => "a whole number from 0 to 18446744073709551615".into(),
        Kind::Number { min: Some(m) } => format!("a finite number, at least {m}"),
        Kind::Number { min: None } => "a finite number".into(),
        Kind::Text { nonempty: true } => "a string that is not empty".into(),
        Kind::Text { nonempty: false } => "a string".into(),
        Kind::Path => "a path: a string that is not empty".into(),
        Kind::Choice(list) => format!("one of {}", list.join(", ")),
        Kind::Texts => "a list of strings".into(),
        Kind::Layers => "a list of layer indices, at least one and none twice".into(),
        Kind::Numbers => "a list of finite numbers, at least one".into(),
    }
}

fn check_value(d: &Descriptor, v: &Value) -> Result<(), Refusal> {
    let ok = match d.kind {
        Kind::Bool => v.is_boolean(),
        Kind::Int { min, max } => v.as_i64().is_some_and(|n| (min..=max).contains(&n)),
        Kind::Seed => v.as_u64().is_some(),
        Kind::Number { min } => v.as_f64().is_some_and(|x| x.is_finite() && min.is_none_or(|m| x >= m)),
        Kind::Text { nonempty } => v.as_str().is_some_and(|s| !nonempty || !s.trim().is_empty()),
        Kind::Path => v.as_str().is_some_and(|s| !s.is_empty()),
        // A planted variant (`plant` builds only) is a value too, though the table never lists it.
        Kind::Choice(list) => v
            .as_str()
            .is_some_and(|s| list.contains(&s) || crate::variants::is_planted(&d.key(), s)),
        Kind::Texts => v.as_array().is_some_and(|a| a.iter().all(Value::is_string)),
        Kind::Layers => v.as_array().is_some_and(|a| {
            let layers: Vec<u64> = a.iter().filter_map(Value::as_u64).collect();
            !a.is_empty()
                && layers.len() == a.len()
                && layers.iter().all(|&l| l <= u64::from(u32::MAX))
                && layers.iter().enumerate().all(|(i, l)| !layers[..i].contains(l))
        }),
        Kind::Numbers => v
            .as_array()
            .is_some_and(|a| !a.is_empty() && a.iter().all(|x| x.as_f64().is_some_and(f64::is_finite))),
    };
    if ok {
        Ok(())
    } else {
        Err(Refusal::new(d.key(), format!("must be {}, not {v}", describe(d.kind))))
    }
}

/// A flag or environment string as the option's JSON value.
fn from_text(d: &Descriptor, s: &str) -> Result<Value, Refusal> {
    let bad = || Refusal::new(d.key(), format!("must be {}, not {s:?}", describe(d.kind)));
    let v = match d.kind {
        Kind::Bool => match s {
            "true" | "1" => Value::Bool(true),
            "false" | "0" => Value::Bool(false),
            _ => return Err(bad()),
        },
        Kind::Int { .. } => s.parse::<i64>().map_err(|_| bad())?.into(),
        Kind::Seed => s.parse::<u64>().map_err(|_| bad())?.into(),
        // A NaN or an infinity has no JSON form and becomes null, which `check_value` below refuses by name.
        Kind::Number { .. } => s.parse::<f64>().map_err(|_| bad())?.into(),
        Kind::Text { .. } | Kind::Path | Kind::Choice(_) | Kind::Texts => Value::String(s.into()),
        Kind::Layers => crate::steer::parse_layers(s)
            .map_err(|e| Refusal::new(d.key(), e.0))?
            .into(),
        // A NaN or an infinity in the list becomes null, which `check_value` refuses by name.
        Kind::Numbers => s
            .split(',')
            .map(|p| p.trim().parse::<f64>().map(Value::from).map_err(|_| bad()))
            .collect::<Result<Vec<Value>, _>>()?
            .into(),
    };
    if d.kind == Kind::Texts {
        check_value(d, &json!([v]))?;
    } else {
        check_value(d, &v)?;
    }
    Ok(v)
}

/// Checks a whole document and returns the keys it gives. `render_only` refuses a load-phase key.
fn check_document(doc: &Value, render_only: bool) -> Result<Vec<String>, Refusal> {
    let top = doc
        .as_object()
        .ok_or_else(|| Refusal::new("$", "an options document is a JSON object"))?;
    let mut given = Vec::new();
    for (k, v) in top {
        if k == "version" {
            if v.as_u64() != Some(u64::from(VERSION)) {
                return Err(Refusal::new("version", format!("must be {VERSION}, not {v}")));
            }
            continue;
        }
        let section = Section::by_name(k).ok_or_else(|| Refusal::new(k.clone(), "is not an options section"))?;
        let entries = v
            .as_object()
            .ok_or_else(|| Refusal::new(k.clone(), format!("must be an object, not {v}")))?;
        for (name, value) in entries {
            let key = format!("{k}.{name}");
            let d = in_section(section, name).ok_or_else(|| Refusal::new(key.clone(), "is not an option"))?;
            if render_only && d.phase == Phase::Load {
                return Err(Refusal::new(
                    key,
                    "is a load option, fixed when the engine is opened: give it when loading, not per render",
                ));
            }
            check_value(d, value)?;
            given.push(key);
        }
    }
    check_requires(top)?;
    Ok(given)
}

fn check_requires(top: &Map<String, Value>) -> Result<(), Refusal> {
    for d in TABLE {
        let Some(needed) = d.requires else { continue };
        let section = top.get(d.section.name()).and_then(Value::as_object);
        if section.is_some_and(|s| s.contains_key(d.name) && !s.contains_key(needed)) {
            return Err(Refusal::new(d.key(), format!("needs {}.{needed}", d.section.name())));
        }
    }
    Ok(())
}

impl Options {
    /// The value as a document. Unset options are absent: `false` booleans, empty lists and `None`.
    pub fn to_json(&self) -> Value {
        serde_json::to_value(self).expect("the options value serializes")
    }

    fn from_checked(doc: Value, keys: Vec<String>, source: Source) -> Result<Self, Refusal> {
        let mut o: Options = serde_json::from_value(doc).map_err(|e| Refusal::new("$", e.to_string()))?;
        o.marks.sources = keys.into_iter().map(|k| (k, source)).collect();
        Ok(o)
    }

    /// Reads a whole options document (every section). Refuses JSON that is not an object, an unknown section or key,
    /// a value of the wrong type or out of range, a wrong `version`, and an option given without the one it requires.
    pub fn from_json(text: &str) -> Result<Self, Refusal> {
        Self::from_value(serde_json::from_str(text).map_err(|e| Refusal::new("$", format!("not JSON: {e}")))?)
    }

    /// [`from_json`](Self::from_json) for a parsed document.
    pub fn from_value(doc: Value) -> Result<Self, Refusal> {
        let keys = check_document(&doc, false)?;
        Self::from_checked(doc, keys, Source::Document)
    }

    /// Reads a render document: the options of one render on an engine already loaded. As
    /// [`from_json`](Self::from_json), and a load-phase option (`load.device`) is refused too.
    pub fn from_render_json(text: &str) -> Result<Self, Refusal> {
        let doc: Value = serde_json::from_str(text).map_err(|e| Refusal::new("$", format!("not JSON: {e}")))?;
        let keys = check_document(&doc, true)?;
        Self::from_checked(doc, keys, Source::Document)
    }

    /// Reads command-line arguments (without the program name) by the table's flag spellings. A flag the table does not
    /// have is refused under its own spelling. A list flag may be repeated; any other given twice keeps the last.
    pub fn from_args(args: &[String]) -> Result<Self, Refusal> {
        let mut doc = Map::new();
        for Arg { flag, row, value } in walk_args(args) {
            let d = row.ok_or_else(|| Refusal::new(flag, "is not an option"))?;
            let value = if d.kind == Kind::Bool {
                Value::Bool(value != Some("false"))
            } else {
                let text = value.ok_or_else(|| Refusal::new(d.key(), format!("{flag} needs a value")))?;
                from_text(d, text)?
            };
            let section = doc
                .entry(d.section.name())
                .or_insert_with(|| Value::Object(Map::new()))
                .as_object_mut()
                .expect("a section is an object");
            if d.kind == Kind::Texts {
                let list = section.entry(d.name).or_insert_with(|| json!([]));
                list.as_array_mut().expect("a list").push(value);
            } else {
                section.insert(d.name.into(), value);
            }
        }
        let doc = Value::Object(doc);
        let keys = check_document(&doc, false)?;
        Self::from_checked(doc, keys, Source::Flag)
    }

    /// Reads the options the table gives an environment spelling, through `var` (an empty value is unset).
    pub fn from_env(var: &dyn Fn(&str) -> Option<String>) -> Result<Self, Refusal> {
        let mut doc = Map::new();
        for d in TABLE {
            let Some(name) = d.env else { continue };
            let Some(text) = var(name).filter(|v| !v.is_empty()) else {
                continue;
            };
            let value = from_text(d, &text).map_err(|r| Refusal::new(r.key, format!("{name}: {}", r.message)))?;
            let value = if d.kind == Kind::Texts { json!([value]) } else { value };
            doc.entry(d.section.name())
                .or_insert_with(|| Value::Object(Map::new()))
                .as_object_mut()
                .expect("a section is an object")
                .insert(d.name.into(), value);
        }
        let doc = Value::Object(doc);
        let keys = check_document(&doc, false)?;
        Self::from_checked(doc, keys, Source::Environment)
    }

    /// [`from_env`](Self::from_env) on this process's environment.
    pub fn from_process_env() -> Result<Self, Refusal> {
        Self::from_env(&|name| std::env::var(name).ok())
    }

    /// `over` laid on this value: every value `over` marks replaces this one's, with its mark. So
    /// `Options::from_env(..)?.layer(Options::from_args(..)?)` is the environment with every flag winning over it.
    pub fn layer(self, over: Options) -> Result<Self, Refusal> {
        let mut base = self.to_json();
        let top = over.to_json();
        let mut marks = self.marks;
        for (key, source) in &over.marks.sources {
            let (section, name) = key.split_once('.').expect("a mark is section.name");
            let value = top[section].get(name).cloned();
            let entries = base[section].as_object_mut().expect("a section is an object");
            match value {
                Some(v) => entries.insert(name.into(), v),
                None => entries.remove(name),
            };
            marks.sources.insert(key.clone(), *source);
        }
        marks.ignored.extend(over.marks.ignored);
        check_requires(base.as_object().expect("an object"))?;
        let mut o: Options = serde_json::from_value(base).map_err(|e| Refusal::new("$", e.to_string()))?;
        o.marks = marks;
        o.render.steering = over.render.steering.or(self.render.steering);
        Ok(o)
    }

    /// Applies the rule for an option the engine lacks, to every value given: `has(key)` says whether the engine named
    /// `engine` has the option. A value from a flag or a document is a request for this render, and is refused. A
    /// value only from the environment is ambient: it is reset to the default, `warn` gets one line naming the
    /// variable, and the record lists it under `ignored`.
    pub fn apply_engine_rule(
        &mut self,
        engine: &str,
        has: &dyn Fn(&str) -> bool,
        warn: &mut dyn FnMut(&str),
    ) -> Result<(), Refusal> {
        let lacking: Vec<(String, Source)> = self
            .marks
            .sources
            .iter()
            .filter(|(k, _)| !has(k))
            .map(|(k, s)| (k.clone(), *s))
            .collect();
        if let Some((key, _)) = lacking.iter().find(|(_, s)| *s != Source::Environment) {
            return Err(Refusal::new(
                key.clone(),
                format!("the {engine} engine has no such option"),
            ));
        }
        if lacking.is_empty() {
            return Ok(());
        }
        let mut doc = self.to_json();
        for (key, _) in &lacking {
            let d = descriptor(key).expect("a mark names a row");
            let variable = d.env.expect("an environment value has a variable");
            doc[d.section.name()]
                .as_object_mut()
                .expect("a section is an object")
                .remove(d.name);
            warn(&format!(
                "ggtts: {variable} is set, and the {engine} engine has no {key}: ignored"
            ));
            self.marks.sources.remove(key);
            self.marks.ignored.push(Ignored {
                key: key.clone(),
                variable: variable.into(),
            });
        }
        let mut o: Options = serde_json::from_value(doc).map_err(|e| Refusal::new("$", e.to_string()))?;
        o.marks = std::mem::take(&mut self.marks);
        o.render.steering = self.render.steering.take();
        *self = o;
        Ok(())
    }

    /// Reads the steering file the render section names, with its layers and scale, into
    /// [`Render::steering`]. Nothing to do without one.
    pub fn read_steering(&mut self) -> Result<(), Refusal> {
        let Some(path) = &self.render.steer else {
            self.render.steering = None;
            return Ok(());
        };
        let r = &self.render;
        if let Some(scales) = &r.steer_scales {
            // Refused before the file is read: these need no file to be wrong.
            if r.steer_scale.is_some() {
                return Err(Refusal::new(
                    "render.steer_scales",
                    "render.steer_scale and render.steer_scales are both given: one scale for every layer, or one \
                     per layer, never both",
                ));
            }
            let Some(layers) = &r.steer_layers else {
                return Err(Refusal::new(
                    "render.steer_scales",
                    "needs render.steer_layers: one scale per layer, in its order",
                ));
            };
            if layers.len() != scales.len() {
                return Err(Refusal::new(
                    "render.steer_scales",
                    format!(
                        "{} scales for the {} layers of render.steer_layers: give one per layer",
                        scales.len(),
                        layers.len()
                    ),
                ));
            }
        }
        let file = SteerFile::read(path).map_err(|e| Refusal::new("render.steer", e.0))?;
        let r = &self.render;
        let steering = match (&r.steer_scales, &r.steer_layers) {
            (Some(scales), Some(layers)) => file
                .select_scaled(layers, scales)
                .map_err(|e| Refusal::new("render.steer_scales", e.0))?,
            _ => file
                .select(r.steer_layers.as_deref(), r.steer_scale.unwrap_or(1.0))
                .map_err(|e| Refusal::new("render.steer", e.0))?,
        };
        self.render.steering = Some(steering);
        Ok(())
    }

    /// The chunking a story is planned with: `base` (the loaded model's profile) with `render.chunk_ceiling` as its
    /// story ceiling, `render.split_at_sentence_end` as its sentence-end rule and `render.first_chunk_ceiling` as its
    /// first chunk's ceiling, where given. Every front end that
    /// plans a story plans with this, so the two options mean the same on each.
    ///
    /// A plan balanced for the batch ([`Profile::balance_rows`], #971) is kept only where the read can batch: it is
    /// turned off by an explicit `render.chunk_ceiling`, a `render.scheduler` other than `auto` or `batched`, steering,
    /// a trace, layer statistics or `render.stream_unit` `frame_all`, each of which runs the read one chunk at a time.
    ///
    /// This is the plan of a read nobody hears as it is made (a file, a book export): the engine's
    /// [`stream_rate`](Profile::stream_rate) is cleared, so the read keeps the full-speed balanced plan. A read
    /// someone hears live plans with [`chunk_profile_for`](Self::chunk_profile_for) and
    /// [`PlanningMode::Playback`](crate::planning::PlanningMode::Playback).
    pub fn chunk_profile(&self, base: &Profile) -> Profile {
        self.chunk_profile_for(base, crate::planning::PlanningMode::Offline)
    }

    /// Whether a read with these options is heard as it is made (#672): [`PlanningMode::Playback`] when the front end
    /// hands its pieces to a sink as they are kept (`sink`: the app's reader, the Android TTS service, a binding's
    /// stream) or the options stream it (`output.stream`, the CLI's `--stream`); [`PlanningMode::Offline`] when the
    /// read is only returned or written whole (`output.out` alone, a book export). The goal comes from the path the
    /// read takes, so no option names it.
    ///
    /// [`PlanningMode::Playback`]: crate::planning::PlanningMode::Playback
    /// [`PlanningMode::Offline`]: crate::planning::PlanningMode::Offline
    pub fn planning_mode(&self, sink: bool) -> crate::planning::PlanningMode {
        if sink || self.output.stream.is_some() {
            crate::planning::PlanningMode::Playback
        } else {
            crate::planning::PlanningMode::Offline
        }
    }

    /// [`chunk_profile`](Self::chunk_profile) for a read in `mode`. Under
    /// [`Playback`](crate::planning::PlanningMode::Playback) with `render.live_plan` on, the engine's
    /// [`stream_rate`](Profile::stream_rate) is kept where the read can batch, an explicit `render.chunk_ceiling` included (as the most a chunk may hold), so
    /// the read is planned with
    /// [`playback_plan`](crate::planning::playback_plan): pieces sized so the audio already queued covers the predicted
    /// wait for the next one, split only at real clause marks. Under
    /// [`Offline`](crate::planning::PlanningMode::Offline), with `render.live_plan` set false, and wherever
    /// the read cannot batch, it is cleared, so the read keeps the balanced plan.
    pub fn chunk_profile_for(&self, base: &Profile, mode: crate::planning::PlanningMode) -> Profile {
        let mut p = *base;
        if let Some(c) = self.render.chunk_ceiling {
            p.story_ceiling = c as usize;
        }
        let batching = matches!(self.render.scheduler.as_str(), "auto" | "batched")
            && self.render.steer.is_none()
            && self.observe.trace.is_none()
            && self.observe.layer_stats.is_none()
            && self.render.stream_unit != "frame_all";
        // A read someone hears as it is made is planned against the engine's cost model (#672) when
        // `render.live_plan` asks, with a chunk ceiling set or not: the ceiling is then the most a chunk may hold, not
        // the size every chunk takes. On unless set false (#1003): on a Galaxy Z Fold5 it left far less silence than
        // the balanced plan from 60 characters up.
        let live = self.render.live_plan_on()
            && batching
            && mode == crate::planning::PlanningMode::Playback
            && p.stream_rate.is_known();
        let balanced = batching && self.render.chunk_ceiling.is_none();
        if !(balanced || live) {
            p.balance_rows = 0;
        }
        if !live {
            p.stream_rate = crate::planning::StreamRate::UNKNOWN;
        }
        // Holds are the live plan's (#1003): a read written whole, or one that asks for none, holds nothing.
        if !live || self.render.pause_holds == Some(false) {
            p.hold_clause_s = 0.0;
            p.hold_sentence_s = 0.0;
        }
        p.objectives = self.render.objectives(p.objectives);
        if let Some(s) = self.render.split_at_sentence_end {
            p.split_at_sentence_end = s;
        }
        if let Some(f) = self.render.first_chunk_ceiling {
            p.first_chunk_ceiling = f as usize;
        }
        p
    }

    /// The pipeline's options from the render section, with `profile`'s defaults where the section leaves them unset
    /// (as [`RenderOptions::for_profile`]). Timings are measured when the section asks or a timing report is wanted.
    /// Refuses a steering file not yet read ([`read_steering`](Self::read_steering)).
    pub fn render_options(&self, profile: &Profile) -> Result<RenderOptions, Refusal> {
        let r = &self.render;
        if r.steer.is_some() && r.steering.is_none() {
            return Err(Refusal::new(
                "render.steer",
                "the steering file has not been read: call Options::read_steering first",
            ));
        }
        let mut o = RenderOptions::for_profile(profile);
        if let Some(n) = r.redraw {
            o.redraw = n;
            o.redraw_on = None;
        }
        if let Some(salt) = &r.seed_salt {
            o.seed_salt.clone_from(salt);
        }
        if let Some(edge) = r.edge_s {
            o.edge_s = edge;
        }
        o.measure_timings = r.measure_timings || self.observe.timing_report.is_some();
        o.instruction.clone_from(&r.instruction);
        o.steer.clone_from(&r.steering);
        o.scheduler.clone_from(&r.scheduler);
        o.stream_unit.clone_from(&r.stream_unit);
        o.batch_decode = r.batch_decode.clone().unwrap_or_else(|| "auto".into());
        o.live_plan = r.live_plan_on();
        o.pause_holds = r.live_plan_on() && r.pause_holds != Some(false);
        o.anchor = r.anchor != Some(false);
        if let Some(path) = &r.anchor_clip {
            let (samples, sample_rate) =
                crate::clip::read_wav(path).map_err(|e| Refusal::new("render.anchor_clip", e))?;
            if samples.is_empty() || sample_rate == 0 {
                return Err(Refusal::new(
                    "render.anchor_clip",
                    format!("{}: an empty clip", path.display()),
                ));
            }
            o.anchor_clip = Some(std::sync::Arc::new(crate::pipeline::Anchor { samples, sample_rate }));
        }
        if let Some(path) = &r.anchor_out {
            if path.exists() {
                return Err(Refusal::new(
                    "render.anchor_out",
                    format!("{} exists: give a new file", path.display()),
                ));
            }
            o.anchor_out = Some(path.clone());
        }
        if let Some(cap) = r.max_read_s {
            if cap <= 0.0 {
                return Err(Refusal::new("render.max_read_s", "must be more than 0 seconds"));
            }
            o.max_read_s = Some(cap);
        }
        o.read_language.clone_from(&r.read_language);
        o.objectives = r.objectives(o.objectives);
        Ok(o)
    }
}

/// An options value an engine has been checked against ([`check`]): the value to render with, and the warning line
/// for each environment value the engine has no use for, which the value lists in its record as ignored.
#[derive(Debug, Clone)]
pub struct Checked {
    pub options: Options,
    pub warnings: Vec<String>,
}

/// The options of `o` the engine `caps` describes does not support, by schema key, in table order: a non-empty
/// instruction, steering, a language for the read, a speaker, and a device it does not run on.
fn lacking(o: &Options, caps: &Capabilities) -> Vec<&'static str> {
    let mut out = Vec::new();
    // An option's capability key comes from its row, and the engine says whether it has it.
    let has = |key: &str| needs(key).is_none_or(|k| caps.has(k));
    if o.load.speaker.is_some() && !has("load.speaker") {
        out.push("load.speaker");
    }
    if o.load.device.as_deref().is_some_and(|d| !caps.devices.contains(&d)) {
        out.push("load.device");
    }
    if o.render.instruction.as_deref().is_some_and(|i| !i.is_empty()) && !has("render.instruction") {
        out.push("render.instruction");
    }
    if o.render.steer.is_some() && !has("render.steer") {
        out.push("render.steer");
    }
    if o.render.read_language.is_some() && !has("render.read_language") {
        out.push("render.read_language");
    }
    if o.load.kitten_full_head && !has("load.kitten_full_head") {
        out.push("load.kitten_full_head");
    }
    if o.load
        .codec_runtime
        .as_deref()
        .is_some_and(|r| !caps.codec_runtimes.contains(&r))
        && has("load.codec_runtime")
    {
        out.push("load.codec_runtime");
    }
    let given = o.load.sampling();
    out.extend(
        SAMPLER
            .iter()
            .filter(|k| given.contains_key(&k["load.".len()..]) && !has(k)),
    );
    if !caps.schedulers.contains(&o.render.scheduler.as_str()) {
        out.push("render.scheduler");
    }
    if !caps.stream_units.contains(&o.render.stream_unit.as_str()) {
        out.push("render.stream_unit");
    }
    // `carried` names a decoder's carried-state blocks (#977); an engine without them decodes whole.
    if o.render.batch_decode.as_deref() == Some("carried") && !caps.carried_blocks {
        out.push("render.batch_decode");
    }
    out
}

/// The frame cap of one draw that a load asks for, on an engine that makes `frames_per_s` frames a second:
/// `max_frames` as given, else the last whole frame within `max_audio_s` (at least one frame); `None` when neither
/// is given, for the engine's own cap. [`check`] refuses a load that gives both.
pub fn frame_cap(max_frames: Option<i32>, max_audio_s: Option<f64>, frames_per_s: f64) -> Option<usize> {
    match (max_frames, max_audio_s) {
        (Some(n), _) => Some(n.max(1) as usize),
        (None, Some(s)) => Some(((s * frames_per_s).floor() as usize).max(1)),
        (None, None) => None,
    }
}

/// The capability key the option `key` (its schema name) needs, from its row; `None` for a key that is no row or
/// a row that needs none.
pub fn needs(key: &str) -> Option<&'static str> {
    descriptor(key).and_then(|d| d.needs)
}

/// The sampler setting of `o` an engine that takes it (it has the setting's capability key) still will not run,
/// refused under its key:
/// a temperature at or below zero, or a top-k of 1 (greedy decoding, which does not terminate on Qwen3-TTS, talker or
/// sub-talker),
/// and a repetition penalty at or below zero, which the sampler divides by.
fn sampler_refusal(o: &Options, caps: &Capabilities) -> Option<Refusal> {
    let l = &o.load;
    let family = &caps.family;
    let greedy = |key: &str, what: &str, t: f64| {
        Refusal::new(
            key,
            format!(
                "{t} refused: it must be above 0, since greedy decoding {what}does not terminate on the {family} \
                 engine"
            ),
        )
    };
    // A check applies where the engine takes the setting; elsewhere the setting itself is refused.
    let takes = |key: &str| needs(key).is_some_and(|k| caps.has(k));
    // Greedy decoding is a token sampler's failure: an engine with a temperature and no token sampler may take 0.
    let tokens = caps.has("sampler.tokens");
    if let Some(t) = l
        .temperature
        .filter(|t| *t <= 0.0 && tokens && takes("load.temperature"))
    {
        return Some(greedy("load.temperature", "", t));
    }
    if let Some(t) = l
        .subtalker_temperature
        .filter(|t| *t <= 0.0 && takes("load.subtalker_temperature"))
    {
        return Some(greedy("load.subtalker_temperature", "of the sub-talker ", t));
    }
    // Top-k 1 keeps only the most likely token: greedy decoding, whatever the temperature.
    let top_one = |key: &str, what: &str| {
        Refusal::new(
            key,
            format!(
                "1 refused: it keeps only the most likely token, which is greedy decoding, and greedy decoding {what}\
                 does not terminate on the {family} engine"
            ),
        )
    };
    if l.top_k == Some(1) && takes("load.top_k") {
        return Some(top_one("load.top_k", ""));
    }
    if l.subtalker_top_k == Some(1) && takes("load.subtalker_top_k") {
        return Some(top_one("load.subtalker_top_k", "of the sub-talker "));
    }
    if let Some(p) = l
        .repetition_penalty
        .filter(|p| *p <= 0.0 && takes("load.repetition_penalty"))
    {
        return Some(Refusal::new(
            "load.repetition_penalty",
            format!("{p} refused: it must be above 0, since the sampler divides by it"),
        ));
    }
    // One draw has one cap: in frames or in seconds of audio.
    if takes("load.max_audio_s") {
        if let Some(s) = l.max_audio_s {
            if s <= 0.0 {
                return Some(Refusal::new(
                    "load.max_audio_s",
                    format!("{s} refused: it must be above 0, the seconds of audio one draw may make"),
                ));
            }
            if l.max_frames.is_some() {
                return Some(Refusal::new(
                    "load.max_audio_s",
                    "refused with load.max_frames: each caps one draw's length, in seconds of audio or in frames; \
                     give one",
                ));
            }
        }
    }
    // A flow engine declares the steps and guidance it solves with; a value outside them is refused under its key.
    if let Some(range) = caps.flow.filter(|_| takes("load.flow_steps")) {
        if let Some(n) = l.flow_steps.filter(|n| !range.takes_steps(*n)) {
            return Some(Refusal::new(
                "load.flow_steps",
                format!(
                    "{n} refused: the {family} engine solves its flow in {} to {} steps",
                    range.steps.0, range.steps.1
                ),
            ));
        }
        if let Some(g) = l.flow_guidance.filter(|g| !range.takes_guidance(*g)) {
            return Some(Refusal::new(
                "load.flow_guidance",
                format!(
                    "{g} refused: the {family} engine takes a guidance scale from {} to {}",
                    range.guidance.0, range.guidance.1
                ),
            ));
        }
    }
    if !takes("load.codec_runtime") && !takes("load.subtalker_speculate") {
        return None;
    }
    // Unset, the engine picks the fastest runtime that loads (#800), so only a named one is checked against the file.
    let runtime = l.codec_runtime.as_deref().unwrap_or("auto");
    // A LiteRT file is the decoder's (`load.codec_litert`) or another part's, given by a `load.file` role whose name
    // ends in `_litert` (VoxCPM2's `flow_litert`): the runtime names where each part with a file runs.
    let other_part = l
        .file
        .iter()
        .any(|e| e.split_once('=').is_some_and(|(role, _)| role.ends_with("_litert")));
    if runtime.starts_with("litert-") && l.codec_litert.is_none() && !other_part {
        return Some(Refusal::new(
            "load.codec_runtime",
            format!(
                "{runtime} needs load.codec_litert, the codec decoder exported to LiteRT, or another part's LiteRT \
                 file (load.file flow_litert=PATH on VoxCPM2)"
            ),
        ));
    }
    if runtime == "ggml" && l.codec_litert.is_some() {
        return Some(Refusal::new(
            "load.codec_litert",
            "refused with load.codec_runtime ggml: the file is what a LiteRT decoder runs, and ggml decodes \
             without it. Leave load.codec_runtime unset for the fastest LiteRT runtime that loads, or name one \
             (litert-cpu, litert-gpu or litert-gpu-fp16)",
        ));
    }
    // A draft tree replaces the speculative predictor's chain (#724): without speculation it would do nothing.
    if l.subtalker_draft_tree.is_some() && l.subtalker_speculate.as_deref().unwrap_or("1") == "1" {
        return Some(Refusal::new(
            "load.subtalker_draft_tree",
            "refused without load.subtalker_speculate above 1: the tree is what the speculative code predictor \
             verifies per pass, and it is off",
        ));
    }
    // Drafter offsets only change what the speculative predictor drafts (#685): without it they would do nothing.
    if l.subtalker_draft_offsets.is_some() && l.subtalker_speculate.as_deref().unwrap_or("1") == "1" {
        return Some(Refusal::new(
            "load.subtalker_draft_offsets",
            "refused without load.subtalker_speculate above 1: the offsets move what the speculative code predictor \
             drafts, and it is off",
        ));
    }
    // Speculative codebooks are measured on CPU only (#628): refused on CUDA until a CUDA run is recorded.
    if let Some(k) = l.subtalker_speculate.as_deref().filter(|k| *k != "1") {
        if l.device.as_deref() == Some("cuda") {
            return Some(Refusal::new(
                "load.subtalker_speculate",
                format!(
                    "{k} refused on cuda: speculative codebooks are measured on CPU only, so the {family} engine \
                     runs them only with --device cpu until a CUDA run is recorded"
                ),
            ));
        }
    }
    None
}

/// Checks `options` against what an engine supports (`caps`), before anything is loaded or rendered. An option the
/// engine does not support is refused with [`Capabilities::refusal`], under its schema key, when it was asked for: by
/// a flag, in a document, or set by the caller. One that came only from the environment is ambient: it is reset, one
/// warning line names its variable, and the record lists it as ignored.
pub fn check(options: &Options, caps: &Capabilities) -> Result<Checked, Refusal> {
    let mut o = options.clone();
    let mut warnings = Vec::new();
    if let Some(r) = sampler_refusal(options, caps) {
        return Err(r);
    }
    // A file by role is checked against the engine's roles (`load.file`).
    if let Some(row) = crate::engines::row(&caps.family) {
        options.load.files_given(row)?;
    }
    for key in lacking(options, caps) {
        let d = descriptor(key).expect("a lacking key is a row");
        if o.marks.sources.get(key) != Some(&Source::Environment) {
            let value = match key {
                "load.device" => options.load.device.as_deref(),
                "load.codec_runtime" => options.load.codec_runtime.as_deref(),
                "render.scheduler" => Some(options.render.scheduler.as_str()),
                "render.stream_unit" => Some(options.render.stream_unit.as_str()),
                "render.batch_decode" => options.render.batch_decode.as_deref(),
                _ => None,
            };
            return Err(caps.refusal(key, value));
        }
        // Its variable; a row with no environment spelling cannot be marked so by the parsers, only by a caller.
        let variable = d.env.unwrap_or("the environment");
        let mut doc = o.to_json();
        doc[d.section.name()]
            .as_object_mut()
            .expect("a section is an object")
            .remove(d.name);
        let mut next: Options = serde_json::from_value(doc).map_err(|e| Refusal::new("$", e.to_string()))?;
        next.marks = std::mem::take(&mut o.marks);
        next.render.steering = o.render.steering.take();
        next.marks.sources.remove(key);
        next.marks.ignored.push(Ignored {
            key: key.to_string(),
            variable: variable.to_string(),
        });
        warnings.push(format!(
            "ggtts: {variable} is set, and the {} engine has no {key}: ignored",
            caps.family
        ));
        o = next;
    }
    Ok(Checked { options: o, warnings })
}

/// The provenance record of a render with `options` on the engine `info` describes: the engine, backend and parity;
/// the instruction (when not empty) and the steering record, as the trace header and every report write them; the
/// seed keys given; the language given for the read (`read_language`); the speaker given; `kitten_full_head` when it
/// is on; `sampling`, the Qwen3-TTS sampler settings, frame cap and language given ([`Load::sampling`]), when any is;
/// the device; the trace level (0 untraced); and the environment values the engine ignored. A steering file not yet
/// read is recorded by its path.
pub fn record(options: &Options, info: &EngineInfo) -> Value {
    let mut m = Map::new();
    m.insert("engine".into(), info.family.clone().into());
    m.insert("backend".into(), info.backend.clone().into());
    m.insert("parity".into(), info.parity.clone().into());
    let r = &options.render;
    if let Some(i) = r.instruction.as_ref().filter(|i| !i.is_empty()) {
        m.insert("instruction".into(), i.clone().into());
    }
    match (&r.steering, &r.steer) {
        (Some(s), _) => {
            m.insert("steer".into(), s.record());
        }
        (None, Some(path)) => {
            m.insert("steer".into(), json!({"file": path}));
        }
        (None, None) => {}
    }
    if let Some(seed) = r.seed {
        m.insert("seed".into(), seed.into());
    }
    if let Some(salt) = &r.seed_salt {
        m.insert("seed_salt".into(), salt.clone().into());
    }
    if let Some(root) = &options.book.seed_root {
        m.insert("seed_root".into(), root.clone().into());
    }
    if let Some(language) = &r.read_language {
        m.insert("read_language".into(), language.clone().into());
    }
    if let Some(speaker) = &options.load.speaker {
        m.insert("speaker".into(), speaker.clone().into());
    }
    if options.load.kitten_full_head {
        m.insert("kitten_full_head".into(), true.into());
    }
    let sampling = options.load.sampling();
    if !sampling.is_empty() {
        m.insert("sampling".into(), Value::Object(sampling));
    }
    m.insert(
        "device".into(),
        options.load.device.clone().unwrap_or_else(|| "cpu".into()).into(),
    );
    let level = if options.observe.trace.is_some() {
        options.observe.trace_level.unwrap_or(1)
    } else {
        0
    };
    m.insert("trace_level".into(), level.into());
    // `auto` is recorded as the scheduler it runs on this engine (#800).
    let scheduler = match options.render.scheduler.as_str() {
        "auto" => crate::variants::auto_scheduler(
            &info.family,
            options.observe.layer_stats.is_some(),
            options.render.stream_unit == "frame_all",
        ),
        named => named,
    };
    let identity = crate::variants::scheduler(scheduler).map(|v| v.identity.name());
    m.insert("scheduler".into(), json!({"name": scheduler, "identity": identity}));
    let unit = &options.render.stream_unit;
    let identity = crate::variants::stream_unit(unit).map(|v| v.identity.name());
    m.insert("stream_unit".into(), json!({"name": unit, "identity": identity}));
    if !options.marks.ignored.is_empty() {
        let ignored: Vec<Value> = options
            .marks
            .ignored
            .iter()
            .map(|i| json!({"key": i.key, "variable": i.variable}))
            .collect();
        m.insert("ignored".into(), ignored.into());
    }
    Value::Object(m)
}

/// Names `ran` as the scheduler in `record` once the pipeline has resolved it ([`Observers::on_start`], #899): when
/// `auto` picked a scheduler other than the one [`record`] predicted (it predicts without the chunk plan, so it cannot
/// see `batched`), the record names the one that runs, its identity, and `picked_by` `auto`. A named scheduler, or
/// `auto`'s predicted one, leaves the record as it was.
///
/// [`Observers::on_start`]: crate::pipeline::Observers::on_start
pub fn record_scheduler(record: &mut Value, ran: &str) {
    let Some(m) = record.as_object_mut() else {
        return;
    };
    let named = m.get("scheduler").and_then(|s| s.get("name")).and_then(Value::as_str);
    if named.is_some_and(|n| n != ran) {
        let identity = crate::variants::scheduler(ran).map(|v| v.identity.name());
        m.insert(
            "scheduler".into(),
            json!({"name": ran, "identity": identity, "picked_by": "auto"}),
        );
    }
}

/// The fields of a [`record`] that `ggtts-render`'s timing and duration reports and its trace header carry beside the
/// model files: what the render was asked to do differently. An instrument's inputs take only `instruction` and
/// `steer` of them.
pub const REPORTED: [&str; 7] = [
    "instruction",
    "steer",
    "read_language",
    "kitten_full_head",
    "sampling",
    "batches",
    "batch_decode",
];

/// Adds what the render did to `record`, once it has run: `batches`, the chunks each batched pass drew together
/// (`render.scheduler` `batched`, #814), when there was one, and `scheduler` as `batched` (`picked_by` `auto`) when
/// `auto` ran it (#885). The timing and duration reports then carry it with the
/// other [`REPORTED`] fields. A batched render has no trace (it refuses one), and instruments are not given it.
/// `batch_decode` is how the batched scheduler decoded (`whole` or `carried`, `auto` resolved, #977), when it ran.
pub fn record_ran(record: &mut Value, batches: &[Vec<usize>], batch_decode: Option<&str>) {
    if let (Some(m), Some(decode)) = (record.as_object_mut(), batch_decode) {
        m.insert("batch_decode".into(), decode.into());
    }
    if let (Some(m), false) = (record.as_object_mut(), batches.is_empty()) {
        m.insert("batches".into(), json!(batches));
        // `auto` ran `batched` for an engine whose device profile asks for it (#885): the record names the scheduler
        // that ran, with its identity, and says `auto` picked it.
        let ran_other = m
            .get("scheduler")
            .and_then(|s| s.get("name"))
            .is_some_and(|n| n != "batched");
        if ran_other {
            let identity = crate::variants::scheduler("batched").map(|v| v.identity.name());
            m.insert(
                "scheduler".into(),
                json!({"name": "batched", "identity": identity, "picked_by": "auto"}),
            );
        }
    }
}

/// The [`REPORTED`] fields of `record`, those it has. A report writes these, so it cannot disagree with the record.
pub fn reported(record: &Value) -> Map<String, Value> {
    REPORTED
        .iter()
        .filter_map(|k| record.get(*k).map(|v| ((*k).to_string(), v.clone())))
        .collect()
}

// ── the schema ──

fn kind_schema(kind: Kind) -> Map<String, Value> {
    let v = match kind {
        Kind::Bool => json!({"type": "boolean"}),
        Kind::Int { min, max } => json!({"type": "integer", "minimum": min, "maximum": max}),
        Kind::Seed => json!({"type": "integer", "minimum": 0, "maximum": u64::MAX}),
        Kind::Number { min: Some(m) } => json!({"type": "number", "minimum": m}),
        Kind::Number { min: None } => json!({"type": "number"}),
        Kind::Text { nonempty: true } => json!({"type": "string", "pattern": "\\S"}),
        Kind::Text { nonempty: false } => json!({"type": "string"}),
        Kind::Path => json!({"type": "string", "minLength": 1}),
        Kind::Choice(list) => json!({"enum": list}),
        Kind::Texts => json!({"type": "array", "items": {"type": "string"}}),
        Kind::Layers => json!({
            "type": "array",
            "items": {"type": "integer", "minimum": 0, "maximum": u32::MAX},
            "minItems": 1,
            "uniqueItems": true
        }),
        Kind::Numbers => json!({"type": "array", "items": {"type": "number"}, "minItems": 1}),
    };
    match v {
        Value::Object(m) => m,
        _ => unreachable!(),
    }
}

/// The JSON Schema of an options document, generated from [`TABLE`]. Each property carries its phase and spellings as
/// `x-ggtts-*` annotations. `schemas/ggtts-options-1.schema.json` is this, pretty-printed.
pub fn schema() -> Value {
    let mut sections = Map::new();
    for section in Section::ALL {
        let mut properties = Map::new();
        let mut dependent = Map::new();
        for d in TABLE.iter().filter(|d| d.section == section) {
            let mut p = kind_schema(d.kind);
            p.insert("description".into(), d.help.into());
            let default = d.default_value();
            if !default.is_null() {
                p.insert("default".into(), default);
            }
            p.insert("x-ggtts-phase".into(), d.phase.name().into());
            let spellings: Vec<(&str, &[&str])> = vec![
                ("x-ggtts-flags", d.flags),
                ("x-ggtts-python", d.python),
                ("x-ggtts-c", d.c),
                ("x-ggtts-kotlin", d.kotlin),
            ];
            for (k, list) in spellings {
                if !list.is_empty() {
                    p.insert(k.into(), json!(list));
                }
            }
            if let Some(env) = d.env {
                p.insert("x-ggtts-env".into(), env.into());
            }
            // The capability key an engine must declare to take the option.
            if let Some(key) = d.needs {
                p.insert("x-ggtts-needs".into(), key.into());
            }
            // Only the published values: a planted one is never in the table, so never here.
            if let Some(variants) = d.variants {
                let identity: Map<String, Value> = variants
                    .iter()
                    .map(|v| (v.name.to_string(), v.identity.name().into()))
                    .collect();
                p.insert("x-ggtts-identity".into(), Value::Object(identity));
            }
            // The registry, where the option that names an engine is described: a binding's app reads its engines here.
            if d.key() == "load.engine" {
                p.insert("x-ggtts-engines".into(), crate::engines::statement());
            }
            if let Some(needed) = d.requires {
                dependent.insert(d.name.into(), json!([needed]));
            }
            properties.insert(d.name.into(), Value::Object(p));
        }
        let mut s = Map::new();
        s.insert("type".into(), "object".into());
        s.insert("additionalProperties".into(), false.into());
        s.insert("properties".into(), Value::Object(properties));
        if !dependent.is_empty() {
            s.insert("dependentRequired".into(), Value::Object(dependent));
        }
        sections.insert(section.name().into(), Value::Object(s));
    }
    let mut properties = Map::new();
    properties.insert("version".into(), json!({"const": VERSION}));
    properties.extend(sections);
    json!({
        "$schema": "https://json-schema.org/draft/2020-12/schema",
        "$id": SCHEMA_ID,
        "title": "ggtts options, version 1",
        "description": "Every option a ggtts front end takes, in sections. Generated from ggtts_core::options::TABLE; docs/options.md describes it.",
        "type": "object",
        "additionalProperties": false,
        "properties": properties
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_unique_and_requires_name_a_row_of_the_same_section() {
        for (i, d) in TABLE.iter().enumerate() {
            assert!(TABLE[..i].iter().all(|e| e.name != d.name), "{} is named twice", d.name);
            assert!(!d.help.is_empty(), "{} has no help", d.key());
            if let Some(r) = d.requires {
                assert!(in_section(d.section, r).is_some(), "{} requires {r}", d.key());
            }
            for f in d.flags {
                assert_eq!(
                    TABLE.iter().filter(|e| e.flags.contains(f)).count(),
                    1,
                    "{f} is spelled twice"
                );
            }
            // Every default is a value the option allows, or unset.
            let v = d.default_value();
            let unset = v.is_null() || v == json!(false) || v == json!([]);
            assert!(unset || check_value(d, &v).is_ok(), "{}'s default {v}", d.key());
        }
    }

    #[test]
    fn every_load_section_row_is_load_phase_and_no_other_is() {
        for d in TABLE {
            assert_eq!(d.phase == Phase::Load, d.section == Section::Load, "{}", d.key());
        }
    }
}
