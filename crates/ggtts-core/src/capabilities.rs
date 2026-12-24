//! What an engine supports, and the one refusal for an option it does not.
//!
//! An engine declares its [`Capabilities`] ([`Engine::capabilities`](crate::engine::Engine::capabilities)): whether
//! it takes a style instruction, applies steering, has named speakers, the devices it runs on, the values it exports
//! to tensor hooks and whether it emits step events. [`Capabilities::of`] gives the same by engine name, for a check
//! before anything is loaded.
//!
//! [`options::check`](crate::options::check) checks an options value against them before a front end loads or
//! renders, and [`Capabilities::check_render`] checks the pipeline's options and hooks before
//! [`render_plan`](crate::pipeline::render_plan) draws anything. Both refuse with [`Capabilities::refusal`]: one
//! message per option, under the option's schema key, that every front end shows as it is. The engines' own
//! per-request refusals stay, as a second line of defence.

use crate::hooks::Wants;
use crate::options::Refusal;
use crate::pipeline::RenderOptions;

/// Every capability key an option may need ([`crate::options::Descriptor::needs`]), each with the words a refusal
/// uses for what the engine lacks. An engine declares the keys it has; no check or message names an engine.
pub const KEYS: &[(&str, &str)] = &[
    ("instruction", "a style instruction"),
    ("steering", "steering"),
    ("speakers", "a speaker"),
    ("full_head", "the whole output head"),
    ("sampler.tokens", "the token sampling settings"),
    ("sampler.temperature", "the sampling temperature"),
    ("sampler.subtalker", "the sub-talker settings"),
    ("language", "the language"),
    ("length_cap", "the cap on a draw's length"),
    ("codec_runtime", "the codec runtime settings"),
    ("decoder_threads", "the decoder's thread count"),
    ("threadpool", "the CPU threadpool setting"),
    ("flow", "the flow solver settings"),
];

/// The capability keys of the engine settings a load records as its sampling ([`crate::options::SAMPLER`]).
pub const SETTINGS_KEYS: &[&str] = &[
    "sampler.tokens",
    "sampler.temperature",
    "sampler.subtalker",
    "language",
    "length_cap",
    "codec_runtime",
    "decoder_threads",
    "threadpool",
    "flow",
];

/// What a flow-matching engine solves with: the steps and guidance scales it takes (both ends included) and the
/// model's own, used when the option is unset.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FlowRange {
    pub steps: (u32, u32),
    pub guidance: (f64, f64),
    pub default_steps: u32,
    pub default_guidance: f64,
}

impl FlowRange {
    pub fn takes_steps(&self, n: i32) -> bool {
        u32::try_from(n).is_ok_and(|n| (self.steps.0..=self.steps.1).contains(&n))
    }

    pub fn takes_guidance(&self, g: f64) -> bool {
        g >= self.guidance.0 && g <= self.guidance.1
    }
}

/// The settings keys of the engines that sample codec tokens with a talker and a sub-talker and decode them with a
/// codec.
pub const TOKEN_SAMPLER_KEYS: &[&str] = &[
    "sampler.tokens",
    "sampler.temperature",
    "sampler.subtalker",
    "language",
    "length_cap",
    "codec_runtime",
    "decoder_threads",
    "threadpool",
];

/// What an engine clones a voice from: a recorded clip (`load.voice`), and what must come with it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Reference {
    /// Whether the clip's transcript must come with it: `required`, or `optional` where the engine also clones
    /// from a clip alone.
    pub transcript: &'static str,
    /// The sample rate the engine reads a clip at, which a recorder should record at and a clip at another rate
    /// is brought to. `None` where it depends on the model and none is loaded.
    pub sample_rate: Option<u32>,
}

/// What one engine supports beyond rendering text.
#[derive(Debug, Clone, PartialEq)]
pub struct Capabilities {
    /// The engine's family name, as [`EngineInfo::family`](crate::engine::EngineInfo::family).
    pub family: String,
    /// Takes a non-empty style instruction.
    pub instruction: bool,
    /// Why this engine or checkpoint takes no instruction, when it can say more than its family name: a Qwen3-TTS
    /// checkpoint names its type and hidden size. Read only when `instruction` is false.
    pub no_instruction_why: Option<String>,
    /// Applies steering vectors.
    pub steering: bool,
    /// Has named speakers to choose from.
    pub speakers: bool,
    /// The devices it runs on, by their option value.
    pub devices: Vec<&'static str>,
    /// The values it exports to tensor hooks.
    pub hooks: Wants,
    /// Emits a `step` event per frame into a trace.
    pub step_events: bool,
    /// Can compute its whole output head instead of a measured subset of it (`load.kitten_full_head`).
    pub full_head: bool,
    /// The flow it solves with, on an engine that makes audio by a flow-matching solve: the `flow` capability key,
    /// with the range `load.flow_steps` and `load.flow_guidance` are held to.
    pub flow: Option<FlowRange>,
    /// What it clones a voice from, on an engine that takes a reference clip.
    pub reference: Option<Reference>,
    /// Clones a chunk's voice from audio handed with its request
    /// ([`ChunkRequest::reference`](crate::engine::ChunkRequest::reference)), not only from a voice fixed at load.
    /// Said by the loaded engine: VoxCPM2 with no voice can, and VoxCPM 1.5 or a voiced load cannot, so by engine name
    /// before a load it is false. `render.anchor` anchors a read only where it is true.
    pub chunk_reference: bool,
    /// The capability keys it declares beyond the fields above ([`KEYS`]): which groups of engine settings it
    /// takes. [`has`](Self::has) answers for these and for the fields.
    pub keys: Vec<&'static str>,
    /// The `render.scheduler` values it runs ([`crate::variants::schedulers_for`]): every engine runs the default.
    pub schedulers: Vec<&'static str>,
    /// The `render.stream_unit` values it runs ([`crate::variants::stream_units_for`]): every engine runs `chunk`.
    pub stream_units: Vec<&'static str>,
    /// The `load.codec_runtime` values it runs ([`crate::options::CODEC_RUNTIMES`]): every engine's own decoder,
    /// `ggml`, and on Qwen3-TTS `litert-cpu`, `litert-gpu` and `litert-gpu-fp16` where LiteRT is built ([`compiled_codec_runtimes`](Self::compiled_codec_runtimes)).
    pub codec_runtimes: Vec<&'static str>,
    /// Its decoder decodes block by block with carried state, so `render.batch_decode` may be `carried`
    /// where the loaded decoder's contract has carried state
    /// ([`DecodeContract::carried_state`](crate::engine::DecodeContract::carried_state)).
    pub carried_blocks: bool,
}

impl Capabilities {
    /// Restrict a loaded engine to backends compiled into its binary. This is
    /// not a probe that a device is installed or currently available.
    pub fn compiled_devices(mut self, cuda_compiled: bool) -> Self {
        if !cuda_compiled {
            self.devices.retain(|device| *device != "cuda");
        }
        self
    }

    /// Restrict a loaded engine to the codec runtimes compiled into its binary: the LiteRT runtimes (`litert-cpu`,
    /// `litert-gpu`, `litert-gpu-fp16`) only where LiteRT is built. Not a probe that LiteRT's libraries or a GPU are present: a build with it still refuses
    /// at load where they are not.
    pub fn compiled_codec_runtimes(mut self, litert_compiled: bool) -> Self {
        if !litert_compiled {
            self.codec_runtimes.retain(|r| *r == "ggml");
        }
        self
    }
    /// An engine with nothing optional: no instruction, steering or speakers, the CPU only, nothing exported to hooks
    /// and no step events. What [`Engine::capabilities`](crate::engine::Engine::capabilities) says by default.
    pub fn none(family: &str) -> Self {
        Self {
            family: family.to_string(),
            instruction: false,
            no_instruction_why: None,
            steering: false,
            speakers: false,
            devices: vec!["cpu"],
            hooks: Wants::NONE,
            step_events: false,
            full_head: false,
            flow: None,
            reference: None,
            chunk_reference: false,
            keys: Vec::new(),
            schedulers: crate::variants::schedulers_for(family),
            stream_units: crate::variants::stream_units_for(family),
            codec_runtimes: vec!["ggml"],
            carried_blocks: false,
        }
    }

    /// Whether the engine declares the capability `key` ([`KEYS`]): a field of this value, or one of its
    /// [`keys`](Self::keys). An unknown key is one no engine has.
    pub fn has(&self, key: &str) -> bool {
        match key {
            "instruction" => self.instruction,
            "steering" => self.steering,
            "speakers" => self.speakers,
            "full_head" => self.full_head,
            "flow" => self.flow.is_some(),
            other => self.keys.contains(&other),
        }
    }

    /// Every key this engine declares, in [`KEYS`] order, then any it declares that [`KEYS`] does not list.
    pub fn declared(&self) -> Vec<&str> {
        let mut out: Vec<&str> = KEYS.iter().map(|(k, _)| *k).filter(|k| self.has(k)).collect();
        out.extend(self.keys.iter().filter(|k| !KEYS.iter().any(|(known, _)| known == *k)));
        out
    }

    /// The keys this engine declares that nothing handles: not in [`KEYS`], or needed by no option. A registered
    /// engine has none.
    pub fn unhandled(&self) -> Vec<&str> {
        self.declared()
            .into_iter()
            .filter(|k| {
                !KEYS.iter().any(|(known, _)| known == k) || !crate::options::TABLE.iter().any(|d| d.needs == Some(*k))
            })
            .collect()
    }

    /// The capabilities of the engine named `name`, before it is loaded; `None` for a name that is no engine. A
    /// loaded engine may say less: a Qwen3-TTS checkpoint that takes no instruction says so when it is opened.
    pub fn of(name: &str) -> Option<Self> {
        crate::engines::row(name).map(|r| (r.capabilities)())
    }

    /// The refusal of the option `key` (its schema name) on this engine, given as `value` where the message names
    /// it. The one wording every front end shows.
    pub fn refusal(&self, key: &str, value: Option<&str>) -> Refusal {
        let family = &self.family;
        // The engines that declare the option's capability key, read from the registry.
        let needs = crate::options::needs(key).unwrap_or("");
        let engines = crate::engines::declaring(needs);
        let what = KEYS
            .iter()
            .find(|(k, _)| *k == needs)
            .map_or("that setting", |(_, w)| *w);
        let message = match key {
            "render.instruction" => match &self.no_instruction_why {
                Some(why) => why.clone(),
                None => format!("the {family} engine takes no style instruction, which is only supported by {engines}"),
            },
            "render.steer" => {
                format!("the {family} engine cannot apply steering, which is only supported by {engines}")
            }
            "load.speaker" => format!("a speaker is only supported by {engines}, not {family}"),
            "load.kitten_full_head" => {
                format!("the whole output head is only supported by {engines}; the {family} engine has no such head")
            }
            _ if !needs.is_empty() && engines == crate::engines::NO_ENGINE => {
                format!("the {family} engine does not take {what} ({engines} does)")
            }
            _ if !needs.is_empty() => {
                format!("the {family} engine does not take {what} (supported only by {engines})")
            }
            "load.device" => format!(
                "the {family} engine runs on {}, not {}",
                self.devices.join(" or "),
                value.unwrap_or("that device")
            ),
            "hooks" => format!(
                "the {family} engine exports {} to tensor hooks, and a hook wants {}",
                exported(self.hooks),
                value.unwrap_or("more")
            ),
            "render.scheduler" => match value.filter(|v| crate::variants::scheduler(v).is_some()) {
                Some(v) => format!(
                    "the {family} engine cannot run the {v} scheduler; it runs {}",
                    self.schedulers.join(" or ")
                ),
                None => format!(
                    "{} is not a scheduler; the {family} engine runs {}",
                    value.unwrap_or("that"),
                    self.schedulers.join(" or ")
                ),
            },
            "render.stream_unit" => match value.filter(|v| crate::variants::stream_unit(v).is_some()) {
                Some(v) => format!(
                    "the {family} engine cannot stream by {v}: frame-level streaming needs a decoder that decodes \
                     frames as they are generated, and its decoder takes a whole chunk at once; it streams by {}",
                    self.stream_units.join(" or ")
                ),
                None => format!(
                    "{} is not a stream unit; the {family} engine streams by {}",
                    value.unwrap_or("that"),
                    self.stream_units.join(" or ")
                ),
            },
            "render.batch_decode" => format!(
                "the {family} engine cannot decode batched chunks in carried-state blocks: {}",
                crate::engine::NO_CARRIED_BLOCKS
            ),
            other => format!("the {family} engine has no {other}"),
        };
        Refusal {
            key: key.to_string(),
            message,
        }
    }

    /// Refuses a non-empty `instruction` this engine does not take. An empty one is no instruction.
    pub fn check_instruction(&self, instruction: Option<&str>) -> Result<(), Refusal> {
        match instruction.filter(|i| !i.is_empty()) {
            Some(_) if !self.instruction => Err(self.refusal("render.instruction", None)),
            _ => Ok(()),
        }
    }

    /// Refuses a `render.scheduler` value this engine does not run: one it cannot run, or no scheduler at all.
    pub fn check_scheduler(&self, scheduler: &str) -> Result<(), Refusal> {
        if self.schedulers.contains(&scheduler) {
            Ok(())
        } else {
            Err(self.refusal("render.scheduler", Some(scheduler)))
        }
    }

    /// Refuses a `render.stream_unit` value this engine does not run, or one that is no stream unit.
    pub fn check_stream_unit(&self, unit: &str) -> Result<(), Refusal> {
        if self.stream_units.contains(&unit) {
            Ok(())
        } else {
            Err(self.refusal("render.stream_unit", Some(unit)))
        }
    }

    /// Refuses what a render asks of this engine that it does not support: a scheduler it does not run, a non-empty
    /// instruction, steering, and a hook value it does not export. [`render_plan`](crate::pipeline::render_plan) and
    /// [`render_chunk`](crate::pipeline::render_chunk) call it before anything is drawn.
    pub fn check_render(&self, opts: &RenderOptions, wants: Wants) -> Result<(), Refusal> {
        self.check_scheduler(&opts.scheduler)?;
        self.check_stream_unit(&opts.stream_unit)?;
        // `carried` names a decoder's carried-state blocks (#977); an engine without them decodes whole.
        if opts.batch_decode == "carried" && !self.carried_blocks {
            return Err(self.refusal("render.batch_decode", Some("carried")));
        }
        self.check_instruction(opts.instruction.as_deref())?;
        if opts.steer.is_some() && !self.steering {
            return Err(self.refusal("render.steer", None));
        }
        let missing: Vec<&str> = [
            (wants.p_stop && !self.hooks.p_stop, "p_stop"),
            (wants.logits && !self.hooks.logits, "logits"),
        ]
        .into_iter()
        .filter_map(|(lacking, name)| lacking.then_some(name))
        .collect();
        if !missing.is_empty() {
            return Err(self.refusal("hooks", Some(&missing.join(" and "))));
        }
        Ok(())
    }
}

/// The format of [`statement`]: its `format` field.
pub const STATEMENT_FORMAT: &str = "ggtts-capabilities/1";

/// A loaded engine's capability statement, the JSON a binding reads ([`Engine::capabilities`] and
/// [`Engine::speakers`]): every field of [`Capabilities`] by its own name, with `hooks` as `{"p_stop", "logits"}`, and
/// `speaker_names`, the speakers the loaded model has (empty for an engine with none), and `backend`, what it runs on
/// ([`EngineInfo::backend`](crate::engine::EngineInfo::backend)). One function, so every front
/// end that states an engine's capabilities says the same.
///
/// [`Engine::capabilities`]: crate::engine::Engine::capabilities
/// [`Engine::speakers`]: crate::engine::Engine::speakers
pub fn statement(engine: &dyn crate::engine::Engine) -> serde_json::Value {
    // Destructured whole, so a field added to `Capabilities` fails to compile here until the statement carries it.
    let Capabilities {
        family,
        instruction,
        no_instruction_why,
        steering,
        speakers,
        devices,
        hooks,
        step_events,
        full_head,
        flow,
        reference,
        chunk_reference,
        keys,
        schedulers,
        stream_units,
        codec_runtimes,
        // What the pipeline asks before a carried batch decode, not a statement key: the statement's keys are a
        // contract with the front ends, and `load.codec_runtime` already says which decoder was loaded.
        carried_blocks: _,
    } = engine.capabilities();
    let mut statement = serde_json::json!({
        "format": STATEMENT_FORMAT,
        "cancellable": engine.supports_cancellation(),
        "family": family,
        "instruction": instruction,
        "no_instruction_why": no_instruction_why,
        "steering": steering,
        "speakers": speakers,
        "speaker_names": engine.speakers(),
        "devices": devices,
        "hooks": {"p_stop": hooks.p_stop, "logits": hooks.logits},
        "step_events": step_events,
        "full_head": full_head,
        // Whether it takes the token sampler's settings; `keys` says which groups of settings it takes.
        "sampler": keys.contains(&"sampler.tokens"),
        "keys": keys,
        // A flow engine's solver range: `load.flow_steps` and `load.flow_guidance` outside it are refused.
        "flow": flow.map(|f| serde_json::json!({
            "steps": [f.steps.0, f.steps.1],
            "guidance": [f.guidance.0, f.guidance.1],
            "default_steps": f.default_steps,
            "default_guidance": f.default_guidance,
        })),
        // What a voice is cloned from: a front end records at `sample_rate`, and asks for the transcript where
        // it is `required`. `null` on an engine that takes no reference clip.
        "reference": reference.map(|r| serde_json::json!({
            "transcript": r.transcript,
            "sample_rate": r.sample_rate,
        })),
        // Whether a chunk can be cloned from audio handed with its request, as a read's first chunk anchors the rest.
        "chunk_reference": chunk_reference,
        "schedulers": schedulers,
        "stream_units": stream_units,
        "codec_runtimes": codec_runtimes,
        // The backend the loaded engine runs on, the codec runtime that loaded included (`ggml-cpu+litert-gpu-fp16`),
        // so a front end can say which decoder an unnamed load.codec_runtime picked (#800).
        "backend": engine.info().backend,
    });
    // What `load.language` and `render.read_language` can name on the loaded model: `languages`, one entry a row; `languages_missing`, the values
    // it refuses, each with the refusal's reason; `languages_unchecked`, the values it may answer once the file has been
    // compared with a release; and `languages_defect`, what is wrong with a language table that is not used.
    if let Some(keys) = statement.as_object_mut() {
        keys.extend(engine.languages().json());
    }
    statement
}

fn exported(w: Wants) -> &'static str {
    match (w.p_stop, w.logits) {
        (true, true) => "p_stop and logits",
        (true, false) => "only p_stop",
        (false, true) => "only logits",
        (false, false) => "nothing",
    }
}
