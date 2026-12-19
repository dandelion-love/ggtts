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

/// What one engine supports beyond rendering text.
#[derive(Debug, Clone, PartialEq, Eq)]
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
    /// Takes the Qwen3-TTS sampler settings, frame cap and language ([`crate::options::SAMPLER`]).
    pub sampler: bool,
    /// The `render.scheduler` values it runs ([`crate::variants::schedulers_for`]): every engine runs the default.
    pub schedulers: Vec<&'static str>,
    /// The `render.stream_unit` values it runs ([`crate::variants::stream_units_for`]): every engine runs `chunk`.
    pub stream_units: Vec<&'static str>,
    /// The `load.codec_runtime` values it runs ([`crate::options::CODEC_RUNTIMES`]): every engine's own decoder,
    /// `ggml`, and on Qwen3-TTS `litert-cpu`, `litert-gpu` and `litert-gpu-fp16` where LiteRT is built ([`compiled_codec_runtimes`](Self::compiled_codec_runtimes)).
    pub codec_runtimes: Vec<&'static str>,
    /// Its decoder decodes block by block with carried state, so `render.batch_decode` may be `carried`
    /// ([`ChunkDecoder::carried_block_frames`](crate::engine::ChunkDecoder::carried_block_frames)).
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
            sampler: false,
            schedulers: crate::variants::schedulers_for(family),
            stream_units: crate::variants::stream_units_for(family),
            codec_runtimes: vec!["ggml"],
            carried_blocks: family == "qwen3-tts",
        }
    }

    /// The capabilities of the engine named `name`, before it is loaded; `None` for a name that is no engine. A
    /// loaded engine may say less: a Qwen3-TTS checkpoint that takes no instruction says so when it is opened.
    pub fn of(name: &str) -> Option<Self> {
        let both = Wants {
            p_stop: true,
            logits: true,
        };
        match name {
            "qwen3-tts" => Some(Self {
                instruction: true,
                steering: true,
                speakers: true,
                devices: vec!["cpu", "cuda"],
                hooks: both,
                step_events: true,
                sampler: true,
                codec_runtimes: vec!["ggml", "litert-cpu", "litert-gpu", "litert-gpu-fp16"],
                ..Self::none(name)
            }),
            "kitten-tts-2" => Some(Self {
                devices: vec!["cpu", "cuda"],
                full_head: true,
                ..Self::none(name)
            }),
            "fake" => Some(Self {
                hooks: both,
                step_events: true,
                ..Self::none(name)
            }),
            // The latent fake (`ggtts_fake::latent`): split halves, so every scheduler and stream unit.
            "fake-latent" => Some(Self {
                schedulers: crate::variants::SCHEDULERS.iter().map(|v| v.name).collect(),
                stream_units: crate::variants::STREAM_UNITS.iter().map(|v| v.name).collect(),
                ..Self::none(name)
            }),
            _ => None,
        }
    }

    /// The refusal of the option `key` (its schema name) on this engine, given as `value` where the message names
    /// it. The one wording every front end shows.
    pub fn refusal(&self, key: &str, value: Option<&str>) -> Refusal {
        let family = &self.family;
        let message = match key {
            "render.instruction" => match &self.no_instruction_why {
                Some(why) => why.clone(),
                None => format!(
                    "the {family} engine takes no style instruction, which is only supported by the qwen3-tts \
                     engine's custom_voice (1.7B) and voice_design checkpoints"
                ),
            },
            "render.steer" => {
                format!("the {family} engine cannot apply steering, which is only supported by the qwen3-tts engine")
            }
            "load.speaker" => format!("a speaker is only supported by the qwen3-tts engine, not {family}"),
            "load.kitten_full_head" => {
                format!("the whole output head is a kitten-tts-2 engine option; the {family} engine has no such head")
            }
            k if crate::options::SAMPLER.contains(&k) => format!(
                "the sampler settings, the frame cap and the language are qwen3-tts engine settings; the {family} \
                 engine takes none"
            ),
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
                    "the {family} engine cannot stream by {v}: frame-level streaming needs a codec decoder that \
                     decodes frames as they are generated, which only the qwen3-tts engine has; it streams by {}",
                    self.stream_units.join(" or ")
                ),
                None => format!(
                    "{} is not a stream unit; the {family} engine streams by {}",
                    value.unwrap_or("that"),
                    self.stream_units.join(" or ")
                ),
            },
            "render.batch_decode" => format!(
                "the {family} engine cannot decode batched chunks in carried-state blocks: that needs a codec decoder \
                 with carried-state blocks, which only the qwen3-tts engine has; it decodes whole or auto"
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
        sampler,
        schedulers,
        stream_units,
        codec_runtimes,
        // What the pipeline asks before a carried batch decode, not a statement key: the statement's keys are a
        // contract with the front ends, and `load.codec_runtime` already says which decoder was loaded.
        carried_blocks: _,
    } = engine.capabilities();
    serde_json::json!({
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
        "sampler": sampler,
        "schedulers": schedulers,
        "stream_units": stream_units,
        "codec_runtimes": codec_runtimes,
        // The backend the loaded engine runs on, the codec runtime that loaded included (`ggml-cpu+litert-gpu-fp16`),
        // so a front end can say which decoder an unnamed load.codec_runtime picked (#800).
        "backend": engine.info().backend,
    })
}

fn exported(w: Wants) -> &'static str {
    match (w.p_stop, w.logits) {
        (true, true) => "p_stop and logits",
        (true, false) => "only p_stop",
        (false, true) => "only logits",
        (false, false) => "nothing",
    }
}
