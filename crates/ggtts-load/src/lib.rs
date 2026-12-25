//! Load a ggtts engine by name, once, for a tool that renders many requests with it.
//!
//! [`resolve`] finds the model files: a path given is used as it is; a path not given is the engine's pinned default
//! (`ggtts_models`), taken from the per-user cache and downloaded first when missing (never when `offline`). With the
//! default talker and no speaker named, the default speaker is used. [`load`] then opens the engine from those files.
//! [`load_default`] does both with the real cache and HTTPS.
//!
//! The rules are `ggtts-render`'s (`resolve_models_with` and `load_engine` in `crates/ggtts-cli/src/bin/ggtts-render.rs`),
//! kept the same so a tool built on this crate loads exactly what `ggtts-render` would for the same flags.
//! The CLI shares the VoxCPM opener with this crate and keeps its own Qwen and Kitten loading paths.
//!
//! Without the `ggml` feature only the fake engine loads; `qwen3-tts` and `kitten-tts-2` are refused with a named
//! reason, and nothing is downloaded for a build that cannot render it.
//!
//! [`binding`] is the engine glue the bindings share: the C-ABI (`ggtts-ffi`, and Kotlin over it) and Python
//! (`ggtts-py`) load, refuse, render and guard against panics through it, with the codes and messages they give.

pub mod binding;
pub mod log;
pub mod profile;

use std::path::{Path, PathBuf};

use ggtts_core::engine::Engine;
use ggtts_models::{Cache, Defaults, Fetch, ModelFile};

/// The model engines this crate can load, by name: the registry's ([`ggtts_core::engines::model_engines`]). The
/// scripted engines load too, and need no files.
pub fn model_engines() -> Vec<&'static str> {
    ggtts_core::engines::model_engines()
}

/// The refusal for a model engine in a build without engines.
pub const NO_ENGINES: &str = "this build has no engines: rebuild with --features ggml";

fn unknown(engine: &str) -> String {
    ggtts_core::engines::unknown(engine)
}

/// Whether this build carries the model engines.
pub fn engines_built() -> bool {
    cfg!(feature = "ggml")
}

/// Whether this build carries the CUDA backend.
pub fn cuda_built() -> bool {
    cfg!(feature = "cuda")
}

/// What to load: the options value's load section ([`ggtts_core::options::Load`]), one type for every front end. The
/// paths are in the order an engine takes them: model (the talker or LM), codec, voice.
pub use ggtts_core::options::Load as Request;

/// A loaded engine and the files it was loaded from, for provenance.
pub struct Loaded {
    pub engine: Box<dyn Engine>,
    pub files: Vec<ModelFile>,
    /// The speaker it renders with, when the engine takes one.
    pub speaker: Option<String>,
}

/// The files `req` renders with. Fills `req`'s paths, and its speaker when the talker is the default one and none
/// was named. `cache` is called only when a default file is needed; `say` receives the download notices.
pub fn resolve(
    req: &mut Request,
    cache: &dyn Fn() -> Result<Cache, String>,
    fetch: &dyn Fetch,
    say: &mut dyn FnMut(&str),
) -> Result<Vec<ModelFile>, String> {
    let Some(row) = ggtts_core::engines::row(&req.engine) else {
        return Err(unknown(&req.engine));
    };
    let engine = req.engine.clone();
    if let Some(r) = profile::apply_for(&engine, req)? {
        if let Some(why) = &r.saved_ignored {
            say(&binding::saved_ignored_notice(r.profile, why));
        }
    }
    // A model named by release is that release's files, resolved like a default ([`ggtts_models::select`]).
    let named = ggtts_models::select(&req.engine, req.model.as_deref()).map_err(|m| format!("--model: {m}"))?;
    if named.is_some() {
        req.model = None;
    }
    // The paths given, each under its role in the engine's registry row.
    let by_role = req.files_given(row).map_err(|r| r.to_string())?;
    let Some(defaults) = named.or_else(|| ggtts_models::defaults_for(&req.engine)) else {
        if req.model.is_none() && !row.scripted {
            return Err(format!(
                "--model is required: the {} engine has no default model files",
                req.engine
            ));
        }
        return Ok(by_role
            .into_iter()
            .map(|(role, path)| ModelFile::given(&role, path))
            .collect());
    };
    // The path given for each of the release's files, by the file's role.
    let given = given_for(defaults, &by_role);
    check_language(defaults, &given, req.language.as_deref())?;
    // The default codec's LiteRT export (#818), before the default files, so a codec given as a path that is the
    // release's takes it too.
    let litert = default_codec_litert(
        defaults,
        req.codec.as_deref(),
        req.codec_litert.is_some(),
        req.codec_runtime.as_deref(),
        req.device.as_deref() == Some("cuda"),
        cache,
        req.offline,
        fetch,
        say,
    );
    if let Some(f) = &litert {
        req.codec_litert = Some(f.path.clone());
    }
    if given.iter().all(Option::is_some) {
        return Ok(defaults
            .files
            .iter()
            .zip(given)
            .filter_map(|(p, path)| path.map(|path| ModelFile::given(p.role, path)))
            .chain(litert)
            .collect());
    }
    // Nothing is fetched for a build that cannot render it.
    if !engines_built() {
        return Err(NO_ENGINES.into());
    }
    let mut files = ggtts_models::resolve(defaults, &given, &cache()?, req.offline, fetch, say)?;
    if req.model.is_none() && req.speaker.is_none() && req.voice.is_none() {
        req.speaker = defaults.default_speaker.map(str::to_string);
    }
    take_paths(row, req, &files);
    files.extend(litert);
    Ok(files)
}

/// The path a load gives for each file of `defaults`, in the release's order, by the file's role: what
/// [`ggtts_models::resolve`] takes. `by_role` is [`ggtts_core::options::Load::files_given`].
pub fn given_for(defaults: &Defaults, by_role: &[(String, PathBuf)]) -> Vec<Option<PathBuf>> {
    defaults
        .files
        .iter()
        .map(|p| {
            by_role
                .iter()
                .find(|(role, _)| role == p.role)
                .map(|(_, path)| path.clone())
        })
        .collect()
}

/// Refuses a `load.language` the release `defaults` does not have, from its catalogue entry, before any of its files is
/// fetched. `given` is [`given_for`]: a load that gives its own talker is checked against that file when it opens.
pub fn check_language(defaults: &Defaults, given: &[Option<PathBuf>], asked: Option<&str>) -> Result<(), String> {
    if own_talker(defaults, given) {
        return Ok(());
    }
    defaults.check_language(asked)
}

/// [`check_language`] for the read a front end loads the model for: refuses a `render.read_language` the release does
/// not have, under that option. A front end that keeps its engine for many reads has no read to check here: the loaded
/// model answers each one.
pub fn check_read_language(
    defaults: &Defaults,
    given: &[Option<PathBuf>],
    asked: Option<&str>,
) -> Result<(), ggtts_core::options::Refusal> {
    if own_talker(defaults, given) {
        return Ok(());
    }
    defaults
        .check_read_language(asked)
        .map_err(|message| ggtts_core::options::Refusal {
            key: "render.read_language".into(),
            message,
        })
}

fn own_talker(defaults: &Defaults, given: &[Option<PathBuf>]) -> bool {
    defaults
        .files
        .iter()
        .zip(given)
        .any(|(p, path)| p.role == "talker" && path.is_some())
}

/// Names each resolved file in `req`, under the option its role is given by in `row`: the talker a release
/// resolved becomes `load.model`, as though its path had been given. A file whose role has no option of its own
/// is left to the files list.
pub fn take_paths(row: &ggtts_core::engines::EngineRow, req: &mut Request, files: &[ModelFile]) {
    for f in files {
        if let Some(role) = row.role(&f.role) {
            req.set_file(role.option, f.path.clone());
        }
    }
}

/// Whether this build is for Android with LiteRT, where the default codec brings its LiteRT export (#818).
pub const ANDROID_LITERT: bool = cfg!(all(feature = "litert", target_os = "android"));

/// Whether this load is on Android with LiteRT, as the step asks it: [`ANDROID_LITERT`], or, in a build with `plant`
/// (tests only), forced on by its `plant` module, so the conformance test can see each front end take the step on a
/// desktop build.
pub fn android_litert() -> bool {
    #[cfg(feature = "plant")]
    if plant::forced() {
        return true;
    }
    ANDROID_LITERT
}

/// Whether this load's process can load an OpenCL driver (#853): not where
/// [`ggtts_qwen3_tts::opencl::android_without_opencl`] holds, which the engine reads too, so the step and the engine
/// agree, and a test that forces it missing ([`plant::force_opencl_missing`]) reaches both.
pub fn opencl_loadable() -> bool {
    !ggtts_qwen3_tts::opencl::android_without_opencl()
}

/// Test-only (#818): force [`android_litert`] on, for the calling thread or, through [`plant::ENV`] set to `1`, for a
/// process (a `ggtts-render` child), and record each load the step takes the LiteRT default for.
#[cfg(feature = "plant")]
#[doc(hidden)]
pub mod plant {
    use std::cell::{Cell, RefCell};
    use std::path::{Path, PathBuf};

    /// Set to `1` in a process's environment, forces [`super::android_litert`] on for that process.
    pub const ENV: &str = "GGTTS_PLANT_ANDROID_LITERT";

    thread_local! {
        static FORCE: Cell<bool> = const { Cell::new(false) };
        static TAKEN: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
        static RELEASE_CODEC: RefCell<Option<PathBuf>> = const { RefCell::new(None) };
    }

    /// Count the codec file at `path` as the release's for loads on this thread (`None` stops), as a descriptor whose
    /// bytes are the release codec's would be, without a real codec to hash.
    pub fn count_as_release_codec(path: Option<PathBuf>) {
        RELEASE_CODEC.with(|c| *c.borrow_mut() = path);
    }

    pub(crate) fn is_release_codec(path: &Path) -> bool {
        RELEASE_CODEC.with(|c| c.borrow().as_deref() == Some(path))
    }

    /// Force [`super::android_litert`] on (or back off) for loads on this thread.
    pub fn force_android_litert(on: bool) {
        FORCE.with(|f| f.set(on));
    }

    pub(crate) fn forced() -> bool {
        FORCE.with(Cell::get) || std::env::var(ENV).as_deref() == Ok("1")
    }

    /// Force [`super::opencl_loadable`] to `false` (or back) for loads on this thread (#853), as on a device whose
    /// app cannot load an OpenCL driver; the engine's unnamed runtime then skips LiteRT too.
    pub fn force_opencl_missing(on: bool) {
        ggtts_qwen3_tts::opencl::force_android_without_opencl(on);
    }

    pub(crate) fn took(engine: &str) {
        TAKEN.with(|t| t.borrow_mut().push(engine.to_string()));
    }

    /// The engines whose loads on this thread took the LiteRT default since the last call.
    pub fn taken() -> Vec<String> {
        TAKEN.with(|t| std::mem::take(&mut *t.borrow_mut()))
    }
}

/// The default codec's LiteRT export for a load, when [`ggtts_models::codec_litert_default`] says it takes one (#818),
/// from the cache or downloaded unless `offline`; `None` otherwise, or when it cannot be had (with a notice through
/// `say`), and the decoder is then ggml's. `codec` is the codec given as a path, if any: it counts as the release's
/// when its size and sha256 are the release codec's ([`ggtts_models::is_pinned_remembered`], hashed once per file), as the Android app's descriptors
/// are. The one step every front end (`ggtts-render`, the bindings, `ggtts-book`) calls, before the default files.
#[allow(clippy::too_many_arguments)]
pub fn default_codec_litert(
    defaults: &Defaults,
    codec: Option<&Path>,
    codec_litert_given: bool,
    codec_runtime: Option<&str>,
    cuda: bool,
    cache: &dyn Fn() -> Result<Cache, String>,
    offline: bool,
    fetch: &dyn Fetch,
    say: &mut dyn FnMut(&str),
) -> Option<ModelFile> {
    // No OpenCL driver (#853): LiteRT's GPU would run on OpenGL. An unnamed runtime decodes with ggml (the engine
    // skips LiteRT too, for an export given as a file) and says why; a named GPU runtime is kept, with a warning.
    // The runtime is matched first, so a load naming ggml or litert-cpu never probes for a driver.
    let unnamed = codec_runtime.is_none_or(|r| r == "auto");
    let gpu = codec_runtime.is_some_and(ggtts_qwen3_tts::opencl::is_gpu_runtime);
    if (unnamed || gpu) && android_litert() && defaults.codec_litert.is_some() && !cuda && !opencl_loadable() {
        if unnamed {
            say(ggtts_qwen3_tts::opencl::SKIPPED_NOTICE);
            return None;
        }
        say(ggtts_qwen3_tts::opencl::OPENGL_WARNING);
    }
    // The cheap conditions first, so a desktop load never hashes its codec.
    if !ggtts_models::codec_litert_default(
        defaults.codec_litert,
        codec_litert_given,
        codec_runtime,
        cuda,
        android_litert(),
    ) {
        return None;
    }
    if let Some(path) = codec {
        #[cfg(feature = "plant")]
        let planted = plant::is_release_codec(path);
        #[cfg(not(feature = "plant"))]
        let planted = false;
        let release = defaults.files.iter().find(|f| f.role == "codec");
        // Hashed once per file, not per load (#827): about 1 s for the 291 MB codec on a Tab S9.
        let memo = cache().ok().map(|c| c.root().to_path_buf());
        if !planted && !release.is_some_and(|pin| ggtts_models::is_pinned_remembered(path, pin, memo.as_deref())) {
            return None;
        }
    }
    #[cfg(feature = "plant")]
    plant::took(defaults.engine);
    let cache = match cache() {
        Ok(c) => c,
        Err(e) => {
            say(&format!("codec_litert: {e}; going on without it"));
            return None;
        }
    };
    let export = defaults.codec_litert?;
    ggtts_models::resolve_optional(export, &cache, offline, fetch, say)
}

/// Open the engine `req` names from its (resolved) paths.
pub fn load(req: &Request) -> Result<Box<dyn Engine>, String> {
    if let Some(engine) = ggtts_fake::scripted_with(&req.engine, &ggtts_fake::Settings::of(req)) {
        return Ok(engine);
    }
    if ggtts_core::engines::row(&req.engine).is_none() {
        return Err(unknown(&req.engine));
    }
    load_model_engine(req)
}

#[cfg(feature = "ggml")]
fn load_model_engine(req: &Request) -> Result<Box<dyn Engine>, String> {
    let threads = req.threads.unwrap_or(4);
    let model = req.model.as_ref().ok_or("no model file: resolve the request first")?;
    // The files the engine's registry row requires, refused by role before anything is opened.
    let missing = ggtts_core::engines::row(&req.engine).and_then(|row| {
        let given = req.files_given(row).unwrap_or_default();
        row.first_missing(|role| given.iter().any(|(r, _)| r == role))
    });
    if let Some(missing) = missing {
        return Err(missing);
    }
    match req.engine.as_str() {
        "qwen3-tts" => {
            let codec = req.codec.as_ref().ok_or("no codec file")?;
            let device = req.device.as_deref().unwrap_or("cpu");
            let mut voice = ggtts_qwen3_tts::engine::Voice {
                device: ggtts_qwen3_tts::cpu::Device::parse(device)
                    .ok_or(format!("--device must be cpu or cuda, not {device}"))?,
                ..Default::default()
            };
            if let Some(speaker) = &req.speaker {
                voice.speaker.clone_from(speaker);
            }
            Tuning::of(req).apply(&mut voice);
            ggtts_qwen3_tts::engine::Qwen3Tts::load_with_reference(
                model,
                codec,
                threads,
                voice,
                None,
                req.voice.as_deref(),
            )
            .map(|e| Box::new(e) as Box<dyn Engine>)
            .map_err(|e| e.to_string())
        }
        "kitten-tts-2" => {
            let codec = req.codec.as_ref().ok_or("no codec file")?;
            let voice = req.voice.as_ref().ok_or("no voice file")?;
            let device = match req.device.as_deref().unwrap_or("cpu") {
                "cuda" => ggtts_kitten::backend::Device::Cuda,
                "cpu" => ggtts_kitten::backend::Device::Cpu,
                other => return Err(format!("--device must be cpu or cuda, not {other}")),
            };
            ggtts_kitten::engine::KittenEngine::open(model, codec, voice, threads as usize, device).map(|mut e| {
                e.full_head = req.kitten_full_head;
                Box::new(e) as Box<dyn Engine>
            })
        }
        "voxcpm" => load_voxcpm(req, model),
        // A registered model engine with no arm here: the registry and this loader disagree.
        other => Err(format!(
            "the {other} engine is registered and this loader cannot open it"
        )),
    }
}

/// The CLI may resolve the model separately from the other load options.
#[cfg(feature = "ggml")]
pub fn load_voxcpm(req: &Request, model: &Path) -> Result<Box<dyn Engine>, String> {
    let name = req.device.as_deref().unwrap_or("cpu");
    let device = binding::Device::from_name(name).ok_or_else(|| format!("--device must be cpu or cuda, not {name}"))?;
    let threads = req.threads.unwrap_or(4);
    Tuning::of(req)
        .open_voxcpm(model, req.codec.as_deref(), req.voice.as_deref(), threads, device)
        .map(|e| Box::new(e) as Box<dyn Engine>)
}

#[cfg(not(feature = "ggml"))]
fn load_model_engine(_req: &Request) -> Result<Box<dyn Engine>, String> {
    Err(NO_ENGINES.into())
}

/// Where LiteRT keeps packed CPU weights between loads, for every engine: `litert` under the cache root
/// ([`cache_root`]); none when there is no cache root.
pub fn litert_cache(cache_dir: Option<&std::path::Path>) -> Option<PathBuf> {
    cache_root(cache_dir).ok().map(|r| r.join("litert"))
}

/// The cache root: `cache_dir` when given, else the per-user cache (`GGTTS_CACHE_DIR`, else the platform's).
pub fn cache_root(cache_dir: Option<&std::path::Path>) -> Result<PathBuf, String> {
    match cache_dir {
        Some(dir) => Ok(dir.to_path_buf()),
        None => Cache::default_root(),
    }
}

/// A steering file named by URL (`render.steer` `https://...`, optionally `#sha256=<hex>`), swapped for its copy in
/// the cache: downloaded once into the options' cache (`load.cache_dir`, else the per-user cache), never when
/// `load.offline`, and checked against the pin when there is one ([`ggtts_models::Cache::fetch_url`]). A path is left
/// as it is. Every front end calls this before it reads the steering file, so the URL form is one option everywhere.
/// `say` gets the download and the file's sha256.
pub fn resolve_steer(
    o: &mut ggtts_core::options::Options,
    say: &mut dyn FnMut(&str),
) -> Result<(), ggtts_core::options::Refusal> {
    let cache_dir = o.load.cache_dir.clone();
    resolve_steer_with(
        o,
        &|| cache_root(cache_dir.as_deref()).map(Cache::new),
        &ggtts_models::Http::default(),
        say,
    )
}

/// [`resolve_steer`] with the cache and the fetcher passed in, for tests.
pub fn resolve_steer_with(
    o: &mut ggtts_core::options::Options,
    cache: &dyn Fn() -> Result<Cache, String>,
    fetch: &dyn Fetch,
    say: &mut dyn FnMut(&str),
) -> Result<(), ggtts_core::options::Refusal> {
    let refusal = |message: String| ggtts_core::options::Refusal {
        key: "render.steer".into(),
        message,
    };
    let Some(text) = o.render.steer.as_ref().map(|p| p.to_string_lossy().into_owned()) else {
        return Ok(());
    };
    let spec = match ggtts_models::UrlSpec::parse(&text) {
        None => return Ok(()),
        Some(parsed) => parsed.map_err(refusal)?,
    };
    let file = prefetch_steer_spec(&spec, o.load.offline, cache, fetch, say)?;
    o.render.steer = Some(file);
    Ok(())
}

/// Resolve and cache a steering URL independently of a model handle. This can
/// be used before a render so a resident offline model need not be reloaded.
/// Local paths are deliberately refused: this operation fetches URLs only.
pub fn prefetch_steer(
    text: &str,
    cache_dir: Option<&std::path::Path>,
    offline: bool,
    say: &mut dyn FnMut(&str),
) -> Result<PathBuf, ggtts_core::options::Refusal> {
    prefetch_steer_with(
        text,
        offline,
        &|| cache_root(cache_dir).map(Cache::new),
        &ggtts_models::Http::default(),
        say,
    )
}

/// Dependency-injected variant of [`prefetch_steer`].
pub fn prefetch_steer_with(
    text: &str,
    offline: bool,
    cache: &dyn Fn() -> Result<Cache, String>,
    fetch: &dyn Fetch,
    say: &mut dyn FnMut(&str),
) -> Result<PathBuf, ggtts_core::options::Refusal> {
    let refusal = |message: String| ggtts_core::options::Refusal {
        key: "render.steer".into(),
        message,
    };
    let spec = ggtts_models::UrlSpec::parse(text)
        .ok_or_else(|| refusal("Steering prefetch requires a URL.".into()))?
        .map_err(refusal)?;
    prefetch_steer_spec(&spec, offline, cache, fetch, say)
}

fn prefetch_steer_spec(
    spec: &ggtts_models::UrlSpec,
    offline: bool,
    cache: &dyn Fn() -> Result<Cache, String>,
    fetch: &dyn Fetch,
    say: &mut dyn FnMut(&str),
) -> Result<PathBuf, ggtts_core::options::Refusal> {
    let refusal = |message: String| ggtts_core::options::Refusal {
        key: "render.steer".into(),
        message,
    };
    let cache = cache().map_err(refusal)?;
    Ok(cache.fetch_url(spec, offline, fetch, say).map_err(refusal)?.path)
}

/// [`resolve`] with the request's cache (`cache_dir`, else the per-user cache) and HTTPS (notices to stderr), then [`load`].
pub fn load_default(mut req: Request) -> Result<Loaded, String> {
    let cache_dir = req.cache_dir.clone();
    let files = resolve(
        &mut req,
        &|| cache_root(cache_dir.as_deref()).map(Cache::new),
        &ggtts_models::Http::default(),
        // A download notice for the person running the command (ggtts-book), not a diagnostic.
        &mut |m| eprintln!("ggtts: {m}"), // allow-eprintln: a user-facing download notice
    )?;
    let engine = load(&req)?;
    Ok(Loaded {
        engine,
        files,
        speaker: req.speaker,
    })
}

/// The Qwen3-TTS sampler settings, frame cap and language of a load ([`ggtts_core::options::SAMPLER`]), each unset
/// when not given. Every front end hands the load section's values here, and [`Tuning::apply`] is the one place they
/// reach the engine's [`Voice`](ggtts_qwen3_tts::engine::Voice).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Tuning {
    pub temperature: Option<f64>,
    pub top_k: Option<i32>,
    pub top_p: Option<f64>,
    pub repetition_penalty: Option<f64>,
    pub subtalker_temperature: Option<f64>,
    pub subtalker_top_k: Option<i32>,
    pub subtalker_top_p: Option<f64>,
    /// Codes per speculative code-predictor pass; unset is off.
    pub subtalker_speculate: Option<usize>,
    /// Trained drafter offsets for the speculative codebooks; none drafts from the rows unchanged.
    pub subtalker_draft_offsets: Option<std::path::PathBuf>,
    /// A tree of drafted codebooks per verify pass; none verifies a chain.
    pub subtalker_draft_tree: Option<std::path::PathBuf>,
    /// CPU threads for the code predictor; unset is the load's threads.
    pub subtalker_threads: Option<i32>,
    /// CPU threads for the codec decoder; unset is the load's threads.
    pub decoder_threads: Option<i32>,
    /// Run every CPU compute on a persistent threadpool (`load.cpu_threadpool`: `persistent` true, `per_compute`
    /// false); unset keeps the engine's default (`DEFAULT_PERSISTENT_POOL`: on for Android, off elsewhere, #984).
    pub persistent_pool: Option<bool>,
    pub max_frames: Option<i32>,
    /// The cap on one draw in seconds of audio (`load.max_audio_s`); unset is the engine's own cap.
    pub max_audio_s: Option<f64>,
    /// A flow engine's solver steps (`load.flow_steps`); unset is the model's own.
    pub flow_steps: Option<i32>,
    /// A flow engine's guidance scale (`load.flow_guidance`); unset is the model's own.
    pub flow_guidance: Option<f64>,
    /// `load.language` as given: one of [`ggtts_core::options::LANGUAGES`], or any name the talker file declares. The
    /// options table refuses a value outside its list, and the engine one its file does not have.
    pub language: Option<String>,
    /// The codec decoder's runtime ([`ggtts_core::options::CODEC_RUNTIMES`]); unset is ggml.
    pub codec_runtime: Option<String>,
    /// The codec decoder exported to LiteRT, for a LiteRT `codec_runtime`.
    pub codec_litert: Option<std::path::PathBuf>,
    /// Model files by role, `ROLE=PATH` (`load.file`): a role of the engine with no option of its own.
    pub file: Vec<String>,
    /// Where LiteRT keeps the decoder's packed weights: `litert` under the cache root (`load.cache_dir`, else the
    /// per-user cache); none when there is no cache root.
    pub codec_litert_cache: Option<std::path::PathBuf>,
    /// The device profile (`load.profile`, #830); unset is `auto`. A binding's load resolves it in
    /// [`binding::open`], with [`profile::apply_for`] as every front end does.
    pub profile: Option<String>,
    /// `load.device` as the load gave it (`None`: not given). A binding's request always has a device, cpu by
    /// default; this tells an explicit `cpu` from that default, so a named profile never overrides it (#830).
    pub device: Option<String>,
    /// `load.cache_dir`, where the load reads the profile [`profile::configure`] saved (#830).
    pub cache_dir: Option<std::path::PathBuf>,
}

impl Tuning {
    /// Open either VoxCPM generation with the same solver and decoder settings on every front end.
    #[cfg(feature = "ggml")]
    fn open_voxcpm(
        &self,
        model: &Path,
        decoder: Option<&Path>,
        voice: Option<&Path>,
        threads: i32,
        device: binding::Device,
    ) -> Result<ggtts_voxcpm::engine::VoxCpm, String> {
        let settings = ggtts_voxcpm::engine::Settings {
            persistent_pool: self.persistent_pool.unwrap_or(false),
            flow_steps: self.flow_steps.and_then(|n| u32::try_from(n).ok()),
            flow_guidance: self.flow_guidance,
            temperature: self.temperature,
            max_frames: self.max_frames,
            max_audio_s: self.max_audio_s,
            decoder_threads: self.decoder_threads,
            device: match device {
                binding::Device::Cpu => ggtts_voxcpm::backend::Device::Cpu,
                binding::Device::Cuda => ggtts_voxcpm::backend::Device::Cuda,
            },
        };
        let runtime = ggtts_voxcpm::engine::DecoderChoice {
            runtime: self.codec_runtime.clone(),
            litert: self.codec_litert.clone(),
            flow_litert: ggtts_voxcpm::engine::role_file(&self.file, ggtts_voxcpm::engine::FLOW_LITERT_ROLE),
            litert_cache: self.codec_litert_cache.clone(),
        };
        ggtts_voxcpm::engine::VoxCpm::open_decoding(model, decoder, voice, threads as usize, settings, &runtime)
    }

    /// Whether the device profile this load resolved to asks `render.scheduler` `auto` to batch (#885,
    /// [`ggtts_models::profiles::Profile::auto_batches`]); `false` for no profile or one that does not.
    pub fn auto_batches(&self) -> bool {
        self.profile
            .as_deref()
            .and_then(ggtts_models::profiles::profile)
            .is_some_and(|p| p.auto_batches)
    }

    /// The settings `load` gives.
    pub fn of(load: &ggtts_core::options::Load) -> Self {
        Tuning {
            temperature: load.temperature,
            top_k: load.top_k,
            top_p: load.top_p,
            repetition_penalty: load.repetition_penalty,
            subtalker_temperature: load.subtalker_temperature,
            subtalker_top_k: load.subtalker_top_k,
            subtalker_top_p: load.subtalker_top_p,
            subtalker_speculate: load.subtalker_speculate.as_deref().and_then(|k| k.parse().ok()),
            subtalker_draft_offsets: load.subtalker_draft_offsets.clone(),
            subtalker_draft_tree: load.subtalker_draft_tree.clone(),
            subtalker_threads: load.subtalker_threads,
            decoder_threads: load.decoder_threads,
            persistent_pool: load.cpu_threadpool.as_deref().map(|p| p == "persistent"),
            max_frames: load.max_frames,
            max_audio_s: load.max_audio_s,
            flow_steps: load.flow_steps,
            flow_guidance: load.flow_guidance,
            language: load.language.clone(),
            codec_runtime: load.codec_runtime.clone(),
            codec_litert: load.codec_litert.clone(),
            file: load.file.clone(),
            codec_litert_cache: litert_cache(load.cache_dir.as_deref()),
            profile: load.profile.clone(),
            device: load.device.clone(),
            cache_dir: load.cache_dir.clone(),
        }
    }

    /// Writes the settings given into `voice`; the rest keep its defaults (the reference CLI's, 1200 frames, `zh`).
    #[cfg(feature = "ggml")]
    pub fn apply(&self, voice: &mut ggtts_qwen3_tts::engine::Voice) {
        let s = &mut voice.sampling;
        if let Some(t) = self.temperature {
            s.temperature = t as f32;
        }
        if let Some(k) = self.top_k {
            s.top_k = k;
        }
        if let Some(p) = self.top_p {
            s.top_p = p as f32;
        }
        if let Some(p) = self.repetition_penalty {
            s.repetition_penalty = p as f32;
        }
        s.subtalker_temperature = self.subtalker_temperature.map(|t| t as f32);
        s.subtalker_top_k = self.subtalker_top_k;
        s.subtalker_top_p = self.subtalker_top_p.map(|p| p as f32);
        if let Some(k) = self.subtalker_speculate {
            voice.speculate = k;
        }
        voice.draft_offsets = self.subtalker_draft_offsets.clone();
        voice.draft_tree = self.subtalker_draft_tree.clone();
        if let Some(n) = self.subtalker_threads {
            voice.cp_threads = Some(n);
        }
        if let Some(n) = self.decoder_threads {
            voice.decoder_threads = Some(n);
        }
        if let Some(p) = self.persistent_pool {
            voice.persistent_pool = p;
        }
        voice.auto_batches = self.auto_batches();
        // In frames as given, or the last whole frame within the seconds given, at the codec's 12.5 frames a second.
        if let Some(n) = ggtts_core::options::frame_cap(self.max_frames, self.max_audio_s, 12.5) {
            voice.max_frames = i32::try_from(n).unwrap_or(i32::MAX);
        }
        if let Some(l) = &self.language {
            voice.language.clone_from(l);
        }
        // What a released file speaks beyond its own table is in the catalogue, which the engine does not know.
        voice.release = Some(ggtts_qwen3_tts::engine::ReleaseLookup {
            identify: |path, cache_root, may_hash| {
                ggtts_models::identify(path, ggtts_models::RELEASES, cache_root, may_hash)
            },
            cache_root: cache_root(self.cache_dir.as_deref()).ok(),
        });
        if let Some(r) = &self.codec_runtime {
            voice.codec_runtime.clone_from(r);
        }
        voice.codec_litert = self.codec_litert.clone();
        voice.codec_litert_cache = self.codec_litert_cache.clone();
    }
}

#[cfg(all(test, feature = "ggml"))]
mod tuning_tests {
    use super::Tuning;
    use ggtts_core::options::Options;
    use ggtts_qwen3_tts::engine::Voice;

    fn voice(args: &[&str]) -> Voice {
        let args: Vec<String> = args.iter().map(|s| s.to_string()).collect();
        let o = Options::from_args(&args).unwrap();
        let mut v = Voice::default();
        Tuning::of(&o.load).apply(&mut v);
        v
    }

    /// Review of #351: the settings never touch the speaker (resolved before, from the load section and the default
    /// model, #332), the device or the trace.
    #[test]
    fn the_settings_leave_the_speaker_device_and_trace_alone() {
        let args: Vec<String> = ["--temperature", "0.7", "--language", "en", "--max-frames", "600"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        let o = Options::from_args(&args).unwrap();
        let mut v = Voice {
            speaker: "a_speaker".into(),
            ..Voice::default()
        };
        let before = (v.speaker.clone(), format!("{:?}", v.device), v.trace.clone());
        Tuning::of(&o.load).apply(&mut v);
        assert_eq!((v.speaker.clone(), format!("{:?}", v.device), v.trace.clone()), before);
    }

    /// #885: the resolved device profile decides whether `auto` batches; the engine's voice carries it.
    #[test]
    fn the_android_profiles_make_auto_batch() {
        for (profile, want) in [
            (None, false),
            (Some("auto"), false),
            (Some("android-gpu"), true),
            (Some("android-cpu"), true),
            (Some("desktop-cpu"), false),
            (Some("desktop-cuda"), false),
        ] {
            let load = ggtts_core::options::Load {
                profile: profile.map(String::from),
                ..Default::default()
            };
            let t = Tuning::of(&load);
            assert_eq!(t.auto_batches(), want, "{profile:?}");
            let mut v = ggtts_qwen3_tts::engine::Voice::default();
            t.apply(&mut v);
            assert_eq!(v.auto_batches, want, "{profile:?}: the voice");
        }
    }

    /// #782 AC1: with `load.subtalker_threads` unset, the code predictor keeps the engine's default threads.
    #[test]
    fn unset_subtalker_threads_keep_the_default() {
        assert_eq!(voice(&[]).cp_threads, ggtts_qwen3_tts::engine::DEFAULT_CP_THREADS);
        // The Android default (two threads on a persistent pool, #984), checked on any host: an unset setting must
        // not write it back to none.
        let o = Options::from_args(&[]).unwrap();
        let mut v = Voice {
            cp_threads: ggtts_qwen3_tts::engine::default_cp_threads(true),
            persistent_pool: true,
            ..Voice::default()
        };
        Tuning::of(&o.load).apply(&mut v);
        assert_eq!(v.cp_threads, Some(2), "unset keeps Android's two-thread default");
        assert!(v.persistent_pool, "unset keeps Android's persistent pool");
    }

    /// #782 AC2: a given `load.subtalker_threads` replaces the default, on Android too.
    #[test]
    fn given_subtalker_threads_override_the_default() {
        assert_eq!(voice(&["--subtalker-threads", "3"]).cp_threads, Some(3));
        let args: Vec<String> = ["--subtalker-threads", "3"].iter().map(|s| s.to_string()).collect();
        let o = Options::from_args(&args).unwrap();
        let mut v = Voice {
            cp_threads: ggtts_qwen3_tts::engine::default_cp_threads(true),
            ..Voice::default()
        };
        Tuning::of(&o.load).apply(&mut v);
        assert_eq!(v.cp_threads, Some(3));
    }

    /// #595 AC2: `load.decoder_threads` reaches the voice when given and stays unset (the load's threads) when not.
    #[test]
    fn decoder_threads_reach_the_voice_only_when_given() {
        assert_eq!(voice(&[]).decoder_threads, None);
        assert_eq!(voice(&["--decoder-threads", "6"]).decoder_threads, Some(6));
    }

    /// #595 AC2: zero or a negative count is refused by name.
    #[test]
    fn a_decoder_thread_count_below_one_is_refused_by_name() {
        for n in ["0", "-2"] {
            let args: Vec<String> = ["--decoder-threads", n].iter().map(|s| s.to_string()).collect();
            let e = Options::from_args(&args).unwrap_err().to_string();
            assert!(e.contains("load.decoder_threads"), "{n}: {e}");
            let doc = format!(r#"{{"load": {{"decoder_threads": {n}}}}}"#);
            let e = Options::from_json(&doc).unwrap_err().to_string();
            assert!(e.contains("load.decoder_threads"), "{n}: {e}");
        }
    }

    /// #593 AC3, #984: `load.cpu_threadpool` reaches the voice when given; unset keeps the engine's default (on for
    /// Android, off elsewhere), and `per_compute` turns an Android default off.
    #[test]
    fn a_given_threadpool_reaches_the_voice_and_unset_keeps_the_default() {
        assert_eq!(
            voice(&[]).persistent_pool,
            ggtts_qwen3_tts::engine::DEFAULT_PERSISTENT_POOL
        );
        assert!(!voice(&["--cpu-threadpool", "per_compute"]).persistent_pool);
        assert!(voice(&["--cpu-threadpool", "persistent"]).persistent_pool);
        let args: Vec<String> = ["--cpu-threadpool", "per_compute"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        let o = Options::from_args(&args).unwrap();
        let mut v = Voice {
            persistent_pool: true,
            ..Voice::default()
        };
        Tuning::of(&o.load).apply(&mut v);
        assert!(!v.persistent_pool, "per_compute turns the Android default off");
    }

    /// #351 AC1: with none given, the voice is the engine's default, the one every render used before.
    #[test]
    fn no_setting_leaves_the_default_voice() {
        let (a, b) = (voice(&[]), Voice::default());
        assert_eq!(
            (a.sampling, a.max_frames, a.language),
            (b.sampling, b.max_frames, b.language)
        );
    }

    #[test]
    fn each_setting_reaches_the_voice() {
        let v = voice(&[
            "--temperature",
            "0.7",
            "--top-k",
            "30",
            "--top-p",
            "0.95",
            "--repetition-penalty",
            "1.1",
            "--subtalker-temperature",
            "0.8",
            "--subtalker-top-k",
            "40",
            "--subtalker-top-p",
            "0.9",
            "--max-frames",
            "600",
            "--language",
            "en",
        ]);
        let s = v.sampling;
        assert_eq!(
            (s.temperature, s.top_k, s.top_p, s.repetition_penalty),
            (0.7, 30, 0.95, 1.1)
        );
        assert_eq!(
            (s.subtalker_temperature, s.subtalker_top_k, s.subtalker_top_p),
            (Some(0.8), Some(40), Some(0.9))
        );
        assert_eq!((v.max_frames, v.language.as_str()), (600, "en"));
        assert_eq!(voice(&["--subtalker-speculate", "4"]).speculate, 4);
        assert_eq!(voice(&[]).speculate, 1, "unset is off");
        assert_eq!(
            voice(&[
                "--subtalker-speculate",
                "4",
                "--subtalker-draft-offsets",
                "o.safetensors"
            ])
            .draft_offsets,
            Some("o.safetensors".into())
        );
        assert_eq!(voice(&[]).draft_offsets, None, "unset drafts from the rows unchanged");
        assert_eq!(
            voice(&["--subtalker-speculate", "2", "--subtalker-draft-tree", "t.json"]).draft_tree,
            Some("t.json".into())
        );
        assert_eq!(voice(&[]).draft_tree, None, "unset verifies a chain");
        // The sub-talker samples with its own settings, and with the talker's where none is given.
        let sub = s.subtalker();
        assert_eq!(
            (sub.temperature, sub.top_k, sub.top_p, sub.repetition_penalty),
            (0.8, 40, 0.9, 1.0)
        );
        let talker_only = voice(&["--temperature", "0.7"]).sampling.subtalker();
        assert_eq!(
            (talker_only.temperature, talker_only.top_k, talker_only.top_p),
            (0.7, 50, 1.0)
        );
    }
}
