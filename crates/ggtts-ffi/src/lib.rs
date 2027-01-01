//! ggtts behind a C-ABI, for the Android binding (and any other host that speaks C). The surface is
//! `docs/android/binding-api.md`; the header is `include/ggtts.h`.
//!
//! * **Handles are ids, not pointers.** Engines live in a registry behind a `u64` id that is never reused, so a call
//!   after [`ggtts_free`], or with id `0`, is [`GGTTS_ERR_HANDLE`], never a use of freed memory.
//! * **The registry is locked only to look an engine up, never while it renders.** Each engine has its own lock, taken
//!   with `try_lock`: a second call on an engine that is rendering (from its own stream callback, or another thread)
//!   is [`GGTTS_ERR_BUSY`], never a deadlock. Different engines render at once, and [`ggtts_free`] never waits for a
//!   render: it drops the registry's reference, and the engine goes when the render holding it returns.
//! * **No panic unwinds across the boundary.** The entry points that reach an engine or the registry
//!   ([`ggtts_load`], [`ggtts_load_with`], [`ggtts_load_opts`], [`ggtts_render`], [`ggtts_render_stream`],
//!   [`ggtts_render_opts`], [`ggtts_free`]) run inside
//!   `catch_unwind`, and a panic comes back as [`GGTTS_ERR_PANIC`] with its message; the engine that panicked is
//!   dropped from the registry. [`ggtts_capabilities`] is wrapped too. [`ggtts_pcm_free`], [`ggtts_string_free`],
//!   [`ggtts_last_error`], [`ggtts_last_error_key`], [`ggtts_abi_version`] and [`ggtts_options_schema`] are not: two
//!   drop a box, two read a thread-local, two return a constant. `catch_unwind` catches unwinding panics only: an
//!   abort, a stack overflow or a crash in C code still ends the process.
//! * **Errors are a code plus a message:** [`ggtts_last_error`] holds the calling thread's last message, and
//!   [`ggtts_last_error_key`] the schema key of the option a [`GGTTS_ERR_ARG`] refused, when it refused one.
//! * **The surface is versioned and only grows.** [`GGTTS_ABI_VERSION`] (and [`ggtts_abi_version`]) goes up by one
//!   whenever a function, a struct or a code is added; an exported function never changes its signature or its
//!   behaviour. Version 2 added [`ggtts_load_with`] and [`GgttsSettings`] (a Qwen3-TTS speaker and style
//!   instruction). Version 3 added three trailing fields to [`GgttsSettings`]: the device, and the default model
//!   files' cache directory and download permission. A version-2 struct (its `size` is
//!   [`GGTTS_SETTINGS_V2_SIZE`]) still loads exactly as it did. Version 4 added [`ggtts_load_opts`] and
//!   [`ggtts_render_opts`], which take options documents (JSON, every option of `ggtts_core::options::TABLE`);
//!   [`GgttsSettings`] is frozen at version 3, and a new option goes in a document. Version 5 added
//!   [`ggtts_options_schema`], [`ggtts_capabilities`] with [`ggtts_string_free`], and [`ggtts_last_error_key`], so a
//!   binding learns the options, an engine's capabilities and a refused option's key from the library itself.
//! * **One render path.** [`ggtts_render`] and [`ggtts_render_stream`] build the document their arguments mean and
//!   render it as [`ggtts_render_opts`] does ([`binding::render_document`]); the struct loads build the options their
//!   settings mean and load them as [`ggtts_load_opts`] does, keeping their own refusals' words.
//!
//! With the `jni` feature, `jni.rs` adds the `Java_ggtts_Native_*` entry points over the same functions.

use std::cell::RefCell;
use std::collections::HashMap;
use std::ffi::{c_char, c_void, CStr, CString};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard, OnceLock};

use ggtts_core::options::{Options, Refusal, Source};
use ggtts_load::binding::{self, Held, Slot};

#[cfg(feature = "jni")]
mod jni;
/// The Kotlin binding's document calls in plain Rust, under the JNI layer: public to Rust hosts and tests (the
/// conformance test probes Kotlin through it), not part of the C-ABI.
pub mod kotlin;

pub const GGTTS_OK: i32 = binding::OK;
/// A NULL, non-UTF-8 or out-of-range argument.
pub const GGTTS_ERR_ARG: i32 = binding::ERR_ARG;
/// No engine with this id: never loaded, already freed, or `0`.
pub const GGTTS_ERR_HANDLE: i32 = binding::ERR_HANDLE;
/// The engine refused: a missing file, not a GGUF, an unknown engine, a failed render.
pub const GGTTS_ERR_ENGINE: i32 = binding::ERR_ENGINE;
/// A panic inside ggtts, caught at the boundary.
pub const GGTTS_ERR_PANIC: i32 = binding::ERR_PANIC;
/// The stream callback asked to stop.
pub const GGTTS_ERR_STOPPED: i32 = binding::ERR_STOPPED;
/// The engine is rendering: a call on it from its own stream callback, or from another thread meanwhile.
pub const GGTTS_ERR_BUSY: i32 = binding::ERR_BUSY;

/// The C-ABI's version: 1 was the surface before [`ggtts_load_with`]; 2 added it and [`GgttsSettings`]; 3 added the
/// struct's `device`, `cache_dir` and `allow_download` fields; 4 added [`ggtts_load_opts`] and [`ggtts_render_opts`];
/// 5 added [`ggtts_options_schema`], [`ggtts_capabilities`], [`ggtts_string_free`] and [`ggtts_last_error_key`].
/// Version 6 adds one-shot cancellation tokens and cancellable stream rendering.
/// Version 7 adds synchronous load progress notices.
/// Version 8 adds cooperative load cancellation. Version 9 adds cancellable evidence streaming.
/// Version 10 adds an engine-owned catalog of verified model releases.
/// Version 11 adds independent steering URL prefetch.
/// Version 12 combines the evidence, boundary-stream, catalog, steering and adaptive-clock APIs.
/// Version 13 adds [`ggtts_configure`]: a person sets the install up for the device once (#830).
/// Version 14 adds [`ggtts_version`], this library's build, so a host can tell a saved report from another build (#843).
/// Version 15 adds incremental playback planning using the adaptive output clock.
/// Version 16 adds cancellable offline book rendering.
/// Version 17 adds cancellable, non-overwriting book export.
/// Version 18 adds opt-in reserve-checked boundary prefetch.
/// Version 19 adds exact speech-end offsets and shared adaptive playback defaults.
/// Version 20 adds the separate render timing event callback.
/// Version 22 adds the boundary stream's not-spoken completion flag (16): the kept draw was judged silent.
pub const GGTTS_ABI_VERSION: u32 = 22;

/// The settings [`ggtts_load_with`] takes, by pointer. **Frozen at version 3**: no field is ever added; a new option
/// goes in an options document ([`ggtts_load_opts`], [`ggtts_render_opts`]). `size` is `sizeof(ggtts_settings)` as the caller's header
/// declares it, so a later version can add fields and still tell an older caller's struct apart. A NULL or empty
/// string is no setting: the result is what [`ggtts_load`] gives.
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct GgttsSettings {
    /// `sizeof(ggtts_settings)`.
    pub size: usize,
    /// A Qwen3-TTS speaker name (case is ignored); NULL or empty for the engine's default speaker.
    pub speaker: *const c_char,
    /// A Qwen3-TTS style instruction ("Speak slowly and softly."); NULL or empty for none.
    pub instruction: *const c_char,
    /// Version 3: `cpu` or `cuda`; NULL or empty for `cpu`.
    pub device: *const c_char,
    /// Version 3: the root of the default model files' cache; NULL or empty for ggtts-render's (`GGTTS_CACHE_DIR`,
    /// else the platform's per-user cache directory).
    pub cache_dir: *const c_char,
    /// Version 3: 1 downloads a default model file missing from the cache; 0 (the default) never downloads.
    pub allow_download: i32,
}

/// `sizeof(ggtts_settings)` in a version-2 header: `size`, `speaker` and `instruction`. A struct of this size loads
/// as it did in version 2: on the CPU, from the paths given only.
pub const GGTTS_SETTINGS_V2_SIZE: usize = std::mem::offset_of!(GgttsSettings, device);

/// The C-ABI's version, [`GGTTS_ABI_VERSION`] of the library actually loaded: a caller built against a newer header
/// checks it before calling a function the library may not have.
#[no_mangle]
pub extern "C" fn ggtts_abi_version() -> u32 {
    GGTTS_ABI_VERSION
}

/// Version 14: this library's build, `"<version> <commit>"` ([`ggtts_core::build_id`]), the value a
/// [`ggtts_configure`] report records as `ggtts_build`. A host that kept a report compares the two and configures again
/// when they differ, after an update changed the library (#843). Static UTF-8: never freed, the same pointer on every
/// call.
#[no_mangle]
pub extern "C" fn ggtts_version() -> *const c_char {
    static BUILD: OnceLock<CString> = OnceLock::new();
    BUILD
        .get_or_init(|| CString::new(ggtts_core::build_id()).unwrap_or_default())
        .as_ptr()
}

type Fail = binding::Fail;

thread_local! {
    static LAST_ERROR: RefCell<CString> = RefCell::new(CString::default());
    static LAST_ERROR_KEY: RefCell<Option<CString>> = const { RefCell::new(None) };
}

fn set_error(msg: &str, key: Option<&str>) {
    let c = CString::new(msg.replace('\0', " ")).unwrap_or_default();
    LAST_ERROR.with(|e| *e.borrow_mut() = c);
    let key = key.and_then(|k| CString::new(k).ok());
    LAST_ERROR_KEY.with(|e| *e.borrow_mut() = key);
}

/// Run `f`, turning an error or a panic into a status ([`binding::guard_keyed`]), and record the message and the
/// refused key ([`ggtts_last_error_key`], [`binding::refused_key`]).
fn guard(f: impl FnOnce() -> Result<(), Fail>) -> i32 {
    match binding::guard_keyed(f) {
        Ok(()) => {
            set_error("", None);
            GGTTS_OK
        }
        Err(((code, msg), key)) => {
            set_error(&msg, key.as_deref());
            code
        }
    }
}

static NEXT_ID: AtomicU64 = AtomicU64::new(1);
static ENGINES: Mutex<Option<HashMap<u64, Slot>>> = Mutex::new(None);
/// The render defaults a load document gave, by handle: every render on it starts from them.
static DEFAULTS: Mutex<Option<HashMap<u64, Options>>> = Mutex::new(None);

fn defaults() -> MutexGuard<'static, Option<HashMap<u64, Options>>> {
    DEFAULTS.lock().unwrap_or_else(|p| p.into_inner())
}

/// Every handle's load cache settings ([`binding::LoadCache`]), from whatever load made it: a render resolves a
/// steering URL with them.
static LOAD_CACHE: Mutex<Option<HashMap<u64, binding::LoadCache>>> = Mutex::new(None);

/// Model files, speaker and settings retained from the actual load. Offline manifests
/// need this identity to avoid resuming chunks from a different model, or in another language.
#[derive(Clone)]
struct LoadedIdentity {
    files: Vec<ggtts_models::ModelFile>,
    speaker: Option<String>,
    /// The load section, without the settings that change no audio ([`audio_settings`]).
    load: ggtts_core::options::Load,
}

impl LoadedIdentity {
    fn of(o: &Options, files: Vec<ggtts_models::ModelFile>, speaker: Option<String>) -> Self {
        LoadedIdentity {
            files,
            speaker,
            load: audio_settings(&o.load),
        }
    }
}

/// The settings of a load that decide its audio, for a book's manifest: the language, the sampler and the caps
/// ([`ggtts_core::options::Load::sampling`]), each unset when not given. How many threads run the work is left out,
/// because it changes no sample. So is the LiteRT decoder's path: the manifest names that file by its hash, and on
/// Android the path is a descriptor, another one on every load.
fn audio_settings(load: &ggtts_core::options::Load) -> ggtts_core::options::Load {
    ggtts_core::options::Load {
        subtalker_threads: None,
        decoder_threads: None,
        cpu_threadpool: None,
        codec_litert: None,
        ..load.clone()
    }
}
static LOADED_IDENTITY: Mutex<Option<HashMap<u64, LoadedIdentity>>> = Mutex::new(None);
fn loaded_identity() -> MutexGuard<'static, Option<HashMap<u64, LoadedIdentity>>> {
    LOADED_IDENTITY.lock().unwrap_or_else(|p| p.into_inner())
}

fn load_cache() -> MutexGuard<'static, Option<HashMap<u64, binding::LoadCache>>> {
    LOAD_CACHE.lock().unwrap_or_else(|p| p.into_inner())
}

/// A refused option, as [`GGTTS_ERR_ARG`] with its schema key ([`ggtts_last_error_key`]).
fn refused(r: Refusal) -> Fail {
    binding::refusal_err(r)
}

/// The registry, locked for a lookup, an insert or a remove and never longer. None of those panics, so a poisoned lock
/// still holds a whole map.
fn registry() -> MutexGuard<'static, Option<HashMap<u64, Slot>>> {
    ENGINES.lock().unwrap_or_else(|p| p.into_inner())
}

fn no_engine(handle: u64) -> Fail {
    (
        GGTTS_ERR_HANDLE,
        format!("no engine with handle {handle} (never loaded, or freed)"),
    )
}

/// Run `f` on the engine ([`binding::with_engine`]). The registry lock is released before `f` runs, so `f` (and a
/// stream callback inside it) may call any entry point; the engine's own lock is taken with `try_lock`, so a second
/// call on a rendering engine is [`GGTTS_ERR_BUSY`]. If `f` panics, the engine is dropped from the registry and the
/// call is [`GGTTS_ERR_PANIC`]. `f` gets the engine and the instruction it was loaded with.
fn with_engine<T>(
    handle: u64,
    f: impl FnOnce(&mut dyn ggtts_core::engine::Engine, Option<&str>) -> Result<T, Fail>,
) -> Result<T, Fail> {
    let slot = registry()
        .get_or_insert_with(HashMap::new)
        .get(&handle)
        .cloned()
        .ok_or_else(|| no_engine(handle))?;
    binding::with_engine(
        &slot,
        |why| match why {
            binding::Unusable::Busy => (
                GGTTS_ERR_BUSY,
                format!(
                    "the engine with handle {handle} is rendering (a call from its own stream callback, or from \
                     another thread)"
                ),
            ),
            // A panic inside a render evicts the engine (below), so a call that looked it up just before the
            // eviction never uses it either.
            binding::Unusable::Poisoned | binding::Unusable::Panicked => no_engine(handle),
        },
        // The registry is never locked while an engine's lock is waited on, so taking it here cannot deadlock.
        || {
            registry().get_or_insert_with(HashMap::new).remove(&handle);
            loaded_identity().get_or_insert_with(HashMap::new).remove(&handle);
        },
        f,
    )
}

/// A required C string argument.
///
/// # Safety
/// `p` is NULL or points to a NUL-terminated string.
unsafe fn arg<'a>(p: *const c_char, name: &str) -> Result<&'a str, Fail> {
    if p.is_null() {
        return Err((GGTTS_ERR_ARG, format!("{name} is NULL")));
    }
    unsafe { CStr::from_ptr(p) }
        .to_str()
        .map_err(|_| (GGTTS_ERR_ARG, format!("{name} is not UTF-8")))
}

/// An optional C string argument: NULL is `None`.
///
/// # Safety
/// As [`arg`].
unsafe fn opt_arg<'a>(p: *const c_char, name: &str) -> Result<Option<&'a str>, Fail> {
    if p.is_null() {
        Ok(None)
    } else {
        unsafe { arg(p, name) }.map(Some)
    }
}

/// The device setting: `cpu` or `cuda`; `None` (no setting) is `cpu`.
fn parse_device(s: Option<&str>) -> Result<binding::Device, Fail> {
    match s {
        None => Ok(binding::Device::Cpu),
        Some(name) => binding::Device::from_name(name).ok_or_else(|| {
            (
                GGTTS_ERR_ARG,
                format!("settings.device must be cpu or cuda, not {name:?}"),
            )
        }),
    }
}

/// How a version-3 load finds the default model files: the cache root (`None`: ggtts-render's) and whether a missing
/// file may be downloaded.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct Models<'a> {
    cache_dir: Option<&'a str>,
    allow_download: bool,
}

/// The settings of one load: a Qwen3-TTS speaker and style instruction, the device, and (version 3 only) how the
/// default model files are found, `None` for each one not given. An empty string is no setting. `models` is `None`
/// for [`ggtts_load`], NULL settings and a version-2 struct, which load only the paths given, as they always have.
#[derive(Debug, Clone, Default)]
struct Settings<'a> {
    speaker: Option<&'a str>,
    instruction: Option<&'a str>,
    device: Option<&'a str>,
    models: Option<Models<'a>>,
    /// The Qwen3-TTS sampler settings, frame cap and language: an options document's only.
    tuning: ggtts_load::Tuning,
}

impl<'a> Settings<'a> {
    fn new(speaker: Option<&'a str>, instruction: Option<&'a str>) -> Self {
        Settings {
            speaker: speaker.filter(|s| !s.is_empty()),
            instruction: instruction.filter(|s| !s.is_empty()),
            ..Settings::default()
        }
    }

    /// The settings struct a C caller passed: NULL is no settings. A version-2 struct (`size` is
    /// [`GGTTS_SETTINGS_V2_SIZE`]) is read up to `instruction` and nothing after it.
    ///
    /// # Safety
    /// `p` is NULL or points to a readable [`GgttsSettings`] of at least `size` bytes whose strings are NULL or
    /// NUL-terminated.
    unsafe fn from_c(p: *const GgttsSettings) -> Result<Self, Fail> {
        if p.is_null() {
            return Ok(Settings::default());
        }
        let size = unsafe { std::ptr::addr_of!((*p).size).read_unaligned() };
        let known = std::mem::size_of::<GgttsSettings>();
        if size != known && size != GGTTS_SETTINGS_V2_SIZE {
            return Err((
                GGTTS_ERR_ARG,
                format!(
                    "settings.size is {size}; this library (C-ABI version {GGTTS_ABI_VERSION}) reads a ggtts_settings \
                     of {known} bytes, or {GGTTS_SETTINGS_V2_SIZE} from a version-2 header: set size to \
                     sizeof(ggtts_settings)"
                ),
            ));
        }
        // Only the fields the caller's struct has are read: a version-2 caller's memory ends at `instruction`.
        let speaker = unsafe { std::ptr::addr_of!((*p).speaker).read_unaligned() };
        let instruction = unsafe { std::ptr::addr_of!((*p).instruction).read_unaligned() };
        let mut settings = Settings::new(unsafe { opt_arg(speaker, "settings.speaker") }?, unsafe {
            opt_arg(instruction, "settings.instruction")
        }?);
        if size == known {
            let s = unsafe { &*p };
            let empty_is_none = |o: Option<&'a str>| o.filter(|s| !s.is_empty());
            settings.device = empty_is_none(unsafe { opt_arg(s.device, "settings.device") }?);
            let allow_download = match s.allow_download {
                0 => false,
                1 => true,
                other => {
                    return Err((
                        GGTTS_ERR_ARG,
                        format!("settings.allow_download must be 0 or 1, not {other}"),
                    ))
                }
            };
            settings.models = Some(Models {
                cache_dir: empty_is_none(unsafe { opt_arg(s.cache_dir, "settings.cache_dir") }?),
                allow_download,
            });
        }
        Ok(settings)
    }
}

/// How the C-ABI words the refusals that name its own settings ([`binding::Wording`]).
const WORDING: binding::Wording = binding::Wording {
    choose_speaker: ". Choose one with the speaker setting",
    device_setting: "settings.device",
    cpu_only,
    no_engines_for_defaults: "",
    offline_hint: " (downloading is off: allow it with the allow_download setting)",
    file_checks: binding::FileChecks::InTurn,
};

/// How a load document words the same refusals: by the document's keys.
const DOCUMENT_WORDING: binding::Wording = binding::Wording {
    choose_speaker: ". Choose one with load.speaker",
    device_setting: "load.device",
    cpu_only,
    no_engines_for_defaults: "",
    offline_hint: " (downloading is off: set load.offline to false to allow it)",
    file_checks: binding::FileChecks::InTurn,
};

fn cpu_only(engine: &str, _: binding::Device) -> String {
    format!("the {engine} engine runs on the CPU only")
}

/// The cache a version-3 load resolves the default model files in: `cache_dir`, else ggtts-render's.
fn cache_for(cache_dir: Option<&str>) -> Result<ggtts_models::Cache, String> {
    match cache_dir {
        Some(dir) => Ok(ggtts_models::Cache::new(PathBuf::from(dir))),
        None => ggtts_models::Cache::default_root()
            .map(ggtts_models::Cache::new)
            .map_err(|e| format!("{e}, or the cache_dir setting")),
    }
}

/// The engine for a name ([`binding::open`]). The fake engine needs no files. With version-3 settings and engine
/// `qwen3-tts`, a model or codec not given is the pinned default `ggtts-render` uses, from the same cache and verified
/// against the same sha256, downloaded only when `allow_download` is set.
struct LoadFetch<'a> {
    inner: &'a dyn ggtts_models::Fetch,
    signal: Option<&'a ggtts_core::cancel::CancelSignal>,
}
struct LoadReader {
    inner: Box<dyn std::io::Read>,
    signal: ggtts_core::cancel::CancelSignal,
}
impl std::io::Read for LoadReader {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        if self.signal.is_cancelled() {
            return Err(std::io::Error::other("download cancelled"));
        }
        let result = self.inner.read(buf);
        if self.signal.is_cancelled() {
            return Err(std::io::Error::other("download cancelled"));
        }
        result
    }
}
impl ggtts_models::Fetch for LoadFetch<'_> {
    fn open(&self, url: &str) -> Result<Box<dyn std::io::Read>, String> {
        if self.cancelled() {
            return Err("download cancelled".into());
        }
        let reader = self.inner.open(url)?;
        if self.cancelled() {
            return Err("download cancelled".into());
        }
        Ok(match self.signal {
            Some(signal) => Box::new(LoadReader {
                inner: reader,
                signal: signal.clone(),
            }),
            None => reader,
        })
    }
    fn cancelled(&self) -> bool {
        self.signal.is_some_and(|signal| signal.is_cancelled())
    }
}

struct LoadReporting<'a> {
    wording: &'a binding::Wording,
    notice: &'a mut dyn FnMut(&str),
    signal: Option<&'a ggtts_core::cancel::CancelSignal>,
}

fn open_engine(
    engine: &str,
    model: Option<&str>,
    codec: Option<&str>,
    voice: Option<&str>,
    threads: i32,
    settings: Settings<'_>,
    reporting: LoadReporting<'_>,
) -> Result<binding::Opened, Fail> {
    let LoadReporting {
        wording,
        notice,
        signal,
    } = reporting;
    // The C-ABI refuses a setting the engine does not take before it reads the device; `binding::open` checks again.
    if engine != "qwen3-tts" {
        binding::refuse_settings(engine, settings.speaker, settings.instruction)?;
    }
    let device = parse_device(settings.device)?;
    let cache_dir = settings.models.and_then(|m| m.cache_dir);
    let cache = || cache_for(cache_dir);
    let http = ggtts_models::Http::default();
    let fetch = LoadFetch { inner: &http, signal };
    let models = settings.models.map(|m| binding::Models {
        cache: &cache,
        offline: !m.allow_download,
        fetch: &fetch,
    });
    let opened = binding::open(
        binding::Request {
            engine,
            model: model.map(PathBuf::from),
            codec: codec.map(PathBuf::from),
            voice: voice.map(PathBuf::from),
            speaker: settings.speaker,
            instruction: settings.instruction,
            device,
            threads,
            models,
            tuning: settings.tuning,
        },
        wording,
        notice,
    )?;
    Ok(opened)
}

/// Load an engine and write its handle.
///
/// # Safety
/// The strings are NULL or NUL-terminated; `handle` is NULL or writable.
#[no_mangle]
pub unsafe extern "C" fn ggtts_load(
    engine: *const c_char,
    model: *const c_char,
    codec: *const c_char,
    voice: *const c_char,
    threads: i32,
    handle: *mut u64,
) -> i32 {
    guard(|| unsafe { load(engine, model, codec, voice, threads, Settings::default(), handle) })
}

/// [`ggtts_load`] with voice settings (C-ABI version 2). `settings` may be NULL, and a NULL or empty string in it is
/// no setting: with neither set, the engine and its output are what `ggtts_load` gives. A setting is refused, never
/// ignored: an unknown speaker is [`GGTTS_ERR_ENGINE`] with the model's speakers in the message; an instruction on a
/// checkpoint that takes none (a Base checkpoint, or a `custom_voice` one below 1.7B) is `GGTTS_ERR_ENGINE` with the
/// library's message; either setting on an engine other than `qwen3-tts` is [`GGTTS_ERR_ARG`]. Each refusal comes before
/// any text is rendered, and no handle is written.
///
/// Version 3 (a struct of the full size): `device` chooses `cpu` (the default) or `cuda`, and a build without the CUDA
/// backend refuses `cuda` with [`GGTTS_ERR_ENGINE`] before reading any file. With engine `qwen3-tts` and the model or
/// codec NULL, the missing file is the pinned default `ggtts-render` uses, from the same cache and verified against the
/// same sha256, downloaded only when `allow_download` is 1; and with no model and no speaker, the speaker is the
/// default model's default. A version-2 struct, or NULL settings, loads only the paths given, on the CPU, as before.
///
/// # Safety
/// As [`ggtts_load`]; `settings` is NULL or points to a readable [`GgttsSettings`] of at least `size` bytes, whose
/// `size` is set.
#[no_mangle]
pub unsafe extern "C" fn ggtts_load_with(
    engine: *const c_char,
    model: *const c_char,
    codec: *const c_char,
    voice: *const c_char,
    threads: i32,
    settings: *const GgttsSettings,
    handle: *mut u64,
) -> i32 {
    guard(|| unsafe {
        let settings = Settings::from_c(settings)?;
        load(engine, model, codec, voice, threads, settings, handle)
    })
}

/// The body of both struct loads: the options the arguments and settings mean, loaded as a document is
/// ([`load_options`]). A struct load reads the default model files only with a version-3 struct, and keeps its own
/// refusals' words: the device is read as the struct reads it, after a setting the engine does not take.
///
/// # Safety
/// As [`ggtts_load`].
unsafe fn load(
    engine: *const c_char,
    model: *const c_char,
    codec: *const c_char,
    voice: *const c_char,
    threads: i32,
    settings: Settings<'_>,
    handle: *mut u64,
) -> Result<(), Fail> {
    if handle.is_null() {
        return Err((GGTTS_ERR_ARG, "handle is NULL".into()));
    }
    let engine = unsafe { arg(engine, "engine") }?;
    let (model, codec, voice) = unsafe {
        (
            opt_arg(model, "model")?,
            opt_arg(codec, "codec")?,
            opt_arg(voice, "voice")?,
        )
    };
    let mut o = Options::default();
    o.load.engine = engine.to_string();
    o.load.model = model.map(PathBuf::from);
    o.load.codec = codec.map(PathBuf::from);
    o.load.voice = voice.map(PathBuf::from);
    o.load.speaker = settings.speaker.map(String::from);
    o.load.device = settings.device.map(String::from);
    o.load.threads = Some(threads);
    o.render.instruction = settings.instruction.map(String::from);
    if let Some(m) = settings.models {
        o.load.cache_dir = m.cache_dir.map(PathBuf::from);
        o.load.offline = !m.allow_download;
    }
    let id = load_options(&o, settings.models.is_some(), false)?;
    unsafe { *handle = id };
    Ok(())
}

/// Load the engine an options value names, register it and return its handle. `default_files`: a model or codec not
/// given is the engine's pinned default, from `load.cache_dir`, downloaded unless `load.offline`. `document`: the
/// value is a load document, checked whole against the engine before anything is read ([`ggtts_core::options::check`]);
/// otherwise only a speaker or instruction the engine does not take is refused first, as the struct loads always have.
fn load_options(o: &Options, default_files: bool, document: bool) -> Result<u64, Fail> {
    let e = open_options(o, default_files, document, &mut |_| {}, None)?;
    Ok(register_opened(o, e))
}

/// The engine a load document names, with the document checked whole against that engine's capabilities: the one
/// check a document load makes before anything is read or opened. [`open_options`] and the Kotlin binding's test
/// seam (`kotlin::load_over`) both call it, so the two cannot drift apart.
pub(crate) fn checked_document_engine(o: &Options) -> Result<String, Fail> {
    let engine = binding::document_engine(o)?;
    if let Some(caps) = ggtts_core::capabilities::Capabilities::of(&engine) {
        ggtts_core::options::check(o, &caps).map_err(refused)?;
    }
    Ok(engine)
}

/// Map a document's cache and offline policy to the shared resolver.
fn document_models<'a>(options: &Options, cache_dir: Option<&'a str>) -> Models<'a> {
    Models {
        cache_dir,
        allow_download: !options.load.offline,
    }
}

/// [`load_options`]' first half: the engine an options value names, opened, not yet registered.
fn open_options(
    o: &Options,
    default_files: bool,
    document: bool,
    notice: &mut dyn FnMut(&str),
    signal: Option<&ggtts_core::cancel::CancelSignal>,
) -> Result<binding::Opened, Fail> {
    let path = |p: &Option<PathBuf>| p.as_ref().map(|p| p.to_string_lossy().into_owned());
    let (model, codec, voice) = (path(&o.load.model), path(&o.load.codec), path(&o.load.voice));
    // "auto" is a document's engine only: a struct load names its engine, and "auto" is no engine there.
    let engine = if document {
        checked_document_engine(o)?
    } else {
        o.load.engine.clone()
    };
    let cache_dir = path(&o.load.cache_dir);
    let settings = Settings {
        speaker: o.load.speaker.as_deref().filter(|s| !s.is_empty()),
        instruction: o.render.instruction.as_deref().filter(|s| !s.is_empty()),
        device: o.load.device.as_deref(),
        models: default_files.then(|| document_models(o, cache_dir.as_deref())),
        tuning: ggtts_load::Tuning::of(&o.load),
    };
    open_engine(
        &engine,
        model.as_deref(),
        codec.as_deref(),
        voice.as_deref(),
        o.load.threads.unwrap_or(0),
        settings,
        LoadReporting {
            wording: if document { &DOCUMENT_WORDING } else { &WORDING },
            notice,
            signal,
        },
    )
}

/// On Android, route the engine's `tracing` events to logcat under the tag `ggtts` (#865), through
/// `tracing-android`'s layer, once per process and only if the host has not installed a global subscriber of its own.
/// The filter is the one every front end shares ([`ggtts_load::log::filter`]): the engine's targets (`ggtts` and the
/// `ggtts_*` crates' module paths) at the load document's `observe.log_level`, `info` when unset, read on each event.
/// `adb logcat -s ggtts` then shows each read's settings, plan and piece timings. Elsewhere it does nothing: a desktop
/// or Rust host installs its own subscriber, if any, before the first load, and may filter it with the same
/// [`ggtts_load::log::filter`].
fn android_logcat() {
    #[cfg(target_os = "android")]
    {
        static ONCE: std::sync::Once = std::sync::Once::new();
        ONCE.call_once(|| {
            use tracing_subscriber::{layer::SubscriberExt, Layer};
            // A logcat that cannot be opened leaves the reads unlogged, never failed.
            if let Ok(logcat) = tracing_android::layer("ggtts") {
                let subscriber = tracing_subscriber::registry().with(logcat.with_filter(ggtts_load::log::filter()));
                let _ = tracing::subscriber::set_global_default(subscriber);
            }
        });
    }
}

/// [`load_options`]' second half: an opened engine registered under a new handle, with the load's cache settings
/// kept for the renders on it.
fn register(o: &Options, e: Held) -> u64 {
    android_logcat();
    let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
    registry().get_or_insert_with(HashMap::new).insert(id, binding::slot(e));
    load_cache()
        .get_or_insert_with(HashMap::new)
        .insert(id, binding::LoadCache::of(o));
    id
}

fn register_opened(o: &Options, opened: binding::Opened) -> u64 {
    let identity = LoadedIdentity::of(o, opened.files, opened.speaker);
    let id = register(o, opened.held);
    loaded_identity().get_or_insert_with(HashMap::new).insert(id, identity);
    id
}

/// Load an engine from an options document (C-ABI version 4): the `load` section, and `render` defaults every render
/// on the handle starts from. A document with no model loads the engine's default files, downloading a missing one
/// unless `load.offline` is true. A malformed document, an unknown key, a wrong type, an option a load does not take
/// (a trace, a stream, a report) and one the engine does not support are [`GGTTS_ERR_ARG`] before anything is read.
///
/// # Safety
/// `options_json` is NULL or NUL-terminated; `handle` is NULL or writable.
#[no_mangle]
pub unsafe extern "C" fn ggtts_load_opts(options_json: *const c_char, handle: *mut u64) -> i32 {
    guard(|| {
        if handle.is_null() {
            return Err((GGTTS_ERR_ARG, "handle is NULL".into()));
        }
        let json = unsafe { arg(options_json, "options_json") }?;
        let o = Options::from_json(json).map_err(refused)?;
        binding::check_document(&o, true)?;
        let id = load_document(&o)?;
        unsafe { *handle = id };
        Ok(())
    })
}

/// Load with synchronous progress notices, valid only for the duration of each callback.
/// # Safety
/// Pointers follow ggtts_load_opts; callback and context must remain valid until return.
#[no_mangle]
pub unsafe extern "C" fn ggtts_load_opts_with_progress(
    options_json: *const c_char,
    handle: *mut u64,
    callback: Option<unsafe extern "C" fn(*const c_char, *mut std::ffi::c_void)>,
    context: *mut std::ffi::c_void,
) -> i32 {
    guard(|| {
        if handle.is_null() {
            return Err((GGTTS_ERR_ARG, "handle is NULL".into()));
        }
        let json = unsafe { arg(options_json, "options_json") }?;
        let o = Options::from_json(json).map_err(refused)?;
        binding::check_document(&o, true)?;
        let mut notice = |message: &str| forward_load_notice(callback, context, message);
        let e = open_options(&o, true, true, &mut notice, None)?;
        unsafe { *handle = register_document_opened(&o, e) };
        Ok(())
    })
}

/// Load with cooperative cancellation and synchronous progress notices.
/// Blocking network calls and model loading cannot be interrupted.
/// # Safety
/// Pointers and callback follow ggtts_load_opts_with_progress.
#[no_mangle]
pub unsafe extern "C" fn ggtts_load_opts_cancellable(
    options_json: *const c_char,
    handle: *mut u64,
    token: u64,
    callback: Option<unsafe extern "C" fn(*const c_char, *mut c_void)>,
    context: *mut c_void,
) -> i32 {
    guard(|| {
        if handle.is_null() {
            return Err((GGTTS_ERR_ARG, "handle is NULL".into()));
        }
        let signal = cancel_registry()
            .get(token)
            .ok_or((GGTTS_ERR_HANDLE, "unknown cancellation token".into()))?;
        if signal.is_cancelled() {
            return Err((GGTTS_ERR_STOPPED, "model preparation stopped".into()));
        }
        let json = unsafe { arg(options_json, "options_json") }?;
        let o = Options::from_json(json).map_err(refused)?;
        binding::check_document(&o, true)?;
        let mut notice = |message: &str| {
            if !signal.is_cancelled() {
                forward_load_notice(callback, context, message);
            }
        };
        let opened = open_options(&o, true, true, &mut notice, Some(&signal));
        if signal.is_cancelled() {
            return Err((GGTTS_ERR_STOPPED, "model preparation stopped".into()));
        }
        let e = opened?;
        unsafe { *handle = register_document_opened(&o, e) };
        Ok(())
    })
}

fn forward_load_notice(
    callback: Option<unsafe extern "C" fn(*const c_char, *mut c_void)>,
    context: *mut c_void,
    message: &str,
) {
    if let Some(cb) = callback {
        if let Ok(text) = CString::new(message) {
            unsafe { cb(text.as_ptr(), context) };
        }
    }
}

/// Load the engine a checked load document names and keep its render defaults with the handle: the body of
/// [`ggtts_load_opts`], which the Kotlin binding's document load calls too.
fn load_document(o: &Options) -> Result<u64, Fail> {
    let e = open_options(o, true, true, &mut |_| {}, None)?;
    Ok(register_document_opened(o, e))
}

/// An opened engine registered as a document load: [`register`], and the document's render defaults kept with the
/// handle (the render section, marked as given where the document gave it).
fn register_document(o: &Options, e: Held) -> u64 {
    let id = register(o, e);
    defaults()
        .get_or_insert_with(HashMap::new)
        .insert(id, binding::render_defaults(o));
    id
}

fn register_document_opened(o: &Options, opened: binding::Opened) -> u64 {
    let identity = LoadedIdentity::of(o, opened.files, opened.speaker);
    let id = register_document(o, opened.held);
    loaded_identity().get_or_insert_with(HashMap::new).insert(id, identity);
    id
}

/// Render `text` to mono f32 PCM. Free the buffer with [`ggtts_pcm_free`].
///
/// # Safety
/// `text` is NUL-terminated; `pcm`, `len` and `rate` are writable.
#[no_mangle]
pub unsafe extern "C" fn ggtts_render(
    handle: u64,
    text: *const c_char,
    seed: u64,
    pcm: *mut *mut f32,
    len: *mut usize,
    rate: *mut u32,
) -> i32 {
    guard(|| {
        if pcm.is_null() || len.is_null() || rate.is_null() {
            return Err((GGTTS_ERR_ARG, "pcm, len and rate must not be NULL".into()));
        }
        let text = unsafe { arg(text, "text") }?;
        let doc = seed_document(seed);
        let (samples, sample_rate) = render(handle, text, &doc, None)?;
        let boxed = samples.into_boxed_slice();
        let n = boxed.len();
        unsafe {
            *pcm = Box::into_raw(boxed) as *mut f32;
            *len = n;
            *rate = sample_rate;
        }
        Ok(())
    })
}

/// The stream callback: `user`, a piece's samples and its rate. Return 0 to go on, anything else to stop.
pub type PieceFn = extern "C" fn(user: *mut c_void, samples: *const f32, len: usize, rate: u32) -> i32;
/// A versioned JSONL timing event, NUL-terminated and valid only during the callback.
pub type TimingFn = extern "C" fn(user: *mut c_void, event_json: *const c_char) -> i32;

/// Render `text`, handing each kept chunk's piece to `on_piece` before the level step.
///
/// # Safety
/// `text` is NUL-terminated; `on_piece` is a valid function; `user` is passed through untouched.
#[no_mangle]
pub unsafe extern "C" fn ggtts_render_stream(
    handle: u64,
    text: *const c_char,
    seed: u64,
    on_piece: Option<PieceFn>,
    user: *mut c_void,
) -> i32 {
    guard(|| {
        let on_piece = on_piece.ok_or((GGTTS_ERR_ARG, "on_piece is NULL".to_string()))?;
        let text = unsafe { arg(text, "text") }?;
        let mut doc = seed_document(seed);
        doc.output.stream = Some("raw".into());
        doc.marks.sources.insert("output.stream".into(), Source::Document);
        let mut piece = |samples: &[f32], rate: u32| on_piece(user, samples.as_ptr(), samples.len(), rate) == 0;
        render(handle, text, &doc, Some(&mut piece)).map(drop)
    })
}

/// Borrowed callback data. Text is UTF-8, not NUL terminated; all pointers expire on return.
#[repr(C)]
pub struct StreamEvidence {
    pub chunk: usize,
    pub text: *const u8,
    pub text_len: usize,
    pub seed: u64,
    pub draw: u32,
    pub stop: u32,
    pub start: usize,
    pub speech_end: usize,
    pub samples: *const f32,
    pub len: usize,
    pub rate: u32,
}
pub type EvidenceFn = extern "C" fn(user: *mut c_void, evidence: *const StreamEvidence) -> i32;

/// Stream raw pieces with kept identity. Evidence is provisional until successful return.
/// # Safety
/// text and callback must be valid; user is passed through unchanged.
#[no_mangle]
pub unsafe extern "C" fn ggtts_render_stream_evidence(
    handle: u64,
    text: *const c_char,
    seed: u64,
    callback: Option<EvidenceFn>,
    user: *mut c_void,
) -> i32 {
    guard(|| {
        let text = unsafe { arg(text, "text") }?;
        let callback = callback.ok_or((GGTTS_ERR_ARG, "callback is NULL".to_string()))?;
        let mut doc = seed_document(seed);
        doc.output.stream = Some("raw".into());
        doc.marks.sources.insert("output.stream".into(), Source::Document);
        render_evidence(handle, text, &doc, callback, user, None).map(drop)
    })
}

/// Stream using an options document; NULL denotes an empty document.
/// # Safety
/// text and callback must be valid; options_json is NULL or valid; user passes through.
#[no_mangle]
pub unsafe extern "C" fn ggtts_render_document_evidence(
    handle: u64,
    text: *const c_char,
    options_json: *const c_char,
    callback: Option<EvidenceFn>,
    user: *mut c_void,
) -> i32 {
    guard(|| {
        let text = unsafe { arg(text, "text") }?;
        let callback = callback.ok_or((GGTTS_ERR_ARG, "callback is NULL".to_string()))?;
        let doc = match unsafe { opt_arg(options_json, "options_json") }? {
            None => Options::default(),
            Some(json) => Options::from_render_json(json).map_err(refused)?,
        };
        binding::check_document(&doc, false)?;
        render_evidence(handle, text, &doc, callback, user, None).map(drop)
    })
}

/// Stream kept-piece evidence with an explicit one-shot cancellation token.
/// The evidence is provisional until a successful return. Frame streaming is refused.
///
/// # Safety
/// Strings must be valid NUL-terminated pointers; callback must be valid for the call.
#[no_mangle]
pub unsafe extern "C" fn ggtts_render_document_evidence_cancellable(
    handle: u64,
    text: *const c_char,
    options_json: *const c_char,
    cancel_id: u64,
    callback: Option<EvidenceFn>,
    user: *mut c_void,
) -> i32 {
    guard(|| {
        let signal = cancel_registry()
            .get(cancel_id)
            .ok_or((GGTTS_ERR_HANDLE, "unknown cancellation token".into()))?;
        let text = unsafe { arg(text, "text") }?;
        let callback = callback.ok_or((GGTTS_ERR_ARG, "callback is NULL".to_string()))?;
        let doc = match unsafe { opt_arg(options_json, "options_json") }? {
            None => Options::default(),
            Some(json) => Options::from_render_json(json).map_err(refused)?,
        };
        binding::check_document(&doc, false)?;
        render_evidence(handle, text, &doc, callback, user, Some(&signal)).map(drop)
    })
}

fn render_evidence(
    handle: u64,
    text: &str,
    doc: &Options,
    callback: EvidenceFn,
    user: *mut c_void,
    cancel: Option<&ggtts_core::cancel::CancelSignal>,
) -> Result<(Vec<f32>, u32), Fail> {
    let base = defaults().get_or_insert_with(HashMap::new).get(&handle).cloned();
    let mut o = match base {
        Some(b) => binding::layer_render(&b, doc.clone())?,
        None => doc.clone(),
    };
    if let Some(cache) = load_cache().get_or_insert_with(HashMap::new).get(&handle) {
        cache.apply(&mut o);
    }
    with_engine(handle, |engine, instruction| {
        if o.render.instruction.is_none() {
            o.render.instruction = instruction.map(String::from);
        }
        let mut sink = |p: ggtts_core::pipeline::StreamEvidencePiece<'_>| {
            let stop = match p.stop {
                ggtts_core::engine::Stop::Eos => 0,
                ggtts_core::engine::Stop::Cap => 1,
                ggtts_core::engine::Stop::Abort => 2,
            };
            let evidence = StreamEvidence {
                chunk: p.chunk,
                text: p.text.as_ptr(),
                text_len: p.text.len(),
                seed: p.seed,
                draw: p.draw,
                stop,
                start: p.start,
                speech_end: p.speech_end,
                samples: p.samples.as_ptr(),
                len: p.samples.len(),
                rate: p.sample_rate,
            };
            callback(user, &evidence) == 0
        };
        match cancel {
            Some(signal) => binding::render_document_evidence_cancellable(engine, text, &o, &mut sink, signal),
            None => binding::render_document_evidence(engine, text, &o, &mut sink),
        }
    })
}

/// The render document `seed` means on the struct functions: the story seed's salt, marked as given so it is laid
/// over a load document's defaults as a document's would be.
fn seed_document(seed: u64) -> Options {
    let mut doc = Options::default();
    doc.render.seed_salt = Some(seed.to_string());
    doc.marks.sources.insert("render.seed_salt".into(), Source::Document);
    doc
}

/// Render `text` on the engine `handle` names with a render document laid over the load's defaults, the instruction
/// it was loaded with standing in for one the document does not give ([`binding::render_document`]).
fn render(
    handle: u64,
    text: &str,
    doc: &Options,
    on_piece: Option<binding::PieceSink<'_>>,
) -> Result<(Vec<f32>, u32), Fail> {
    let base = defaults().get_or_insert_with(HashMap::new).get(&handle).cloned();
    let mut o = match base {
        Some(b) => binding::layer_render(&b, doc.clone())?,
        None => doc.clone(),
    };
    // A steering URL is resolved with the load's offline and cache settings, which no render document carries.
    if let Some(cache) = load_cache().get_or_insert_with(HashMap::new).get(&handle) {
        cache.apply(&mut o);
    }
    with_engine(handle, |e, instruction| {
        if o.render.instruction.is_none() {
            o.render.instruction = instruction.map(String::from);
        }
        binding::render_document(e, text, &o, on_piece)
    })
}

/// Render `text` with an options document (C-ABI version 4), laid over the load's render defaults; NULL is the empty
/// document. With `on_piece` NULL and no `output.stream` it is a whole read: `pcm`, `len` and `rate` get the samples,
/// as [`ggtts_render`] gives them. With `on_piece` set it is a stream: each kept chunk goes to `on_piece`, levelled as
/// `ggtts-render --stream` levels it (one gain from the first `output.stream_level_seconds`, 5 s unless given) unless
/// the document says `"output": {"stream": "raw"}` or `"stream_raw": true`, which hand each piece over before the level
/// step, as [`ggtts_render_stream`] does; `pcm`, `len` and `rate` are all NULL or all set (then they also get the
/// whole read). `output.stream` with `on_piece` NULL has nowhere to send the pieces. A malformed document, an unknown
/// key, a wrong type, a load option, an option a binding does not take, and one the engine does not support are
/// [`GGTTS_ERR_ARG`] before anything is rendered.
///
/// # Safety
/// `text` is NUL-terminated; `options_json` is NULL or NUL-terminated; `on_piece` is NULL or a valid function; `pcm`,
/// `len` and `rate` are writable, or (for a stream only) NULL; `user` is passed through untouched.
#[no_mangle]
#[allow(clippy::too_many_arguments)]
pub unsafe extern "C" fn ggtts_render_opts(
    handle: u64,
    text: *const c_char,
    options_json: *const c_char,
    on_piece: Option<PieceFn>,
    user: *mut c_void,
    pcm: *mut *mut f32,
    len: *mut usize,
    rate: *mut u32,
) -> i32 {
    guard(|| {
        let text = unsafe { arg(text, "text") }?;
        let doc = match unsafe { opt_arg(options_json, "options_json") }? {
            None => Options::default(),
            Some(json) => Options::from_render_json(json).map_err(refused)?,
        };
        binding::check_document(&doc, false)?;
        let given = [pcm.is_null(), len.is_null(), rate.is_null()];
        let outputs = given.iter().all(|null| !null);
        let stream = doc.output.stream.is_some() || on_piece.is_some();
        if stream && !outputs && given.iter().any(|null| !null) {
            return Err((
                GGTTS_ERR_ARG,
                "a stream's pcm, len and rate are all set or all NULL: one of them alone has nowhere to write".into(),
            ));
        }
        let result = match (doc.output.stream.is_some(), on_piece) {
            (true, None) => {
                return Err((
                    GGTTS_ERR_ARG,
                    "output.stream needs on_piece: the pieces go to it".into(),
                ))
            }
            (false, None) if !outputs => return Err((GGTTS_ERR_ARG, "pcm, len and rate must not be NULL".into())),
            (false, None) => render(handle, text, &doc, None)?,
            // A stream: levelled unless the document asks for the pieces before the level step
            // (`binding::stream_mode`).
            (_, Some(f)) => {
                let mut piece = |samples: &[f32], r: u32| f(user, samples.as_ptr(), samples.len(), r) == 0;
                render(handle, text, &doc, Some(&mut piece))?
            }
        };
        if outputs {
            let (samples, sample_rate) = result;
            let boxed = samples.into_boxed_slice();
            let n = boxed.len();
            unsafe {
                *pcm = Box::into_raw(boxed) as *mut f32;
                *len = n;
                *rate = sample_rate;
            }
        }
        Ok(())
    })
}

/// Allocate a one-shot cancellation token. The returned ID is never reused.
///
/// # Safety
/// out must point to writable u64 storage.
#[no_mangle]
pub unsafe extern "C" fn ggtts_cancel_new(out: *mut u64) -> i32 {
    guard(|| {
        if out.is_null() {
            return Err((GGTTS_ERR_ARG, "cancel output is NULL".into()));
        }
        let id = cancel_registry()
            .create()
            .ok_or((GGTTS_ERR_ARG, "cancel IDs exhausted".into()))?;
        unsafe {
            *out = id;
        }
        Ok(())
    })
}

static CANCEL_REGISTRY: OnceLock<ggtts_core::cancel::CancelRegistry> = OnceLock::new();
fn cancel_registry() -> &'static ggtts_core::cancel::CancelRegistry {
    CANCEL_REGISTRY.get_or_init(Default::default)
}

/// Signal cancellation without acquiring an engine's render lock.
#[no_mangle]
pub extern "C" fn ggtts_cancel_signal(id: u64) -> i32 {
    guard(|| {
        if cancel_registry().cancel(id) {
            Ok(())
        } else {
            Err((GGTTS_ERR_HANDLE, "unknown cancellation token".into()))
        }
    })
}

/// Remove a token. An in-flight render retains its own signal clone.
#[no_mangle]
pub extern "C" fn ggtts_cancel_free(id: u64) -> i32 {
    guard(|| {
        if cancel_registry().remove(id) {
            Ok(())
        } else {
            Err((GGTTS_ERR_HANDLE, "unknown cancellation token".into()))
        }
    })
}

/// Stream a render document with an explicit cancellation token.
/// Unsupported engines refuse before generation; cancellation is ERR_STOPPED.
///
/// # Safety
/// Strings must be valid NUL-terminated pointers; callback must be valid.
#[no_mangle]
pub unsafe extern "C" fn ggtts_render_opts_cancellable(
    handle: u64,
    text: *const c_char,
    options_json: *const c_char,
    cancel_id: u64,
    on_piece: Option<PieceFn>,
    user: *mut c_void,
) -> i32 {
    guard(|| {
        let signal = cancel_registry()
            .get(cancel_id)
            .ok_or((GGTTS_ERR_HANDLE, "unknown cancellation token".into()))?;
        let text = unsafe { arg(text, "text") }?;
        let doc = match unsafe { opt_arg(options_json, "options_json") }? {
            None => Options::default(),
            Some(json) => Options::from_render_json(json).map_err(refused)?,
        };
        binding::check_document(&doc, false)?;
        let callback = on_piece.ok_or((GGTTS_ERR_ARG, "stream callback is NULL".into()))?;
        let base = defaults().get_or_insert_with(HashMap::new).get(&handle).cloned();
        let mut o = match base {
            Some(base) => binding::layer_render(&base, doc)?,
            None => doc,
        };
        if let Some(cache) = load_cache().get_or_insert_with(HashMap::new).get(&handle) {
            cache.apply(&mut o);
        }
        with_engine(handle, |engine, instruction| {
            if o.render.instruction.is_none() {
                o.render.instruction = instruction.map(String::from);
            }
            let mut sink = |samples: &[f32], rate: u32| callback(user, samples.as_ptr(), samples.len(), rate) == 0;
            binding::render_document_cancellable(engine, text, &o, &mut sink, &signal).map(|_| ())
        })
    })
}

/// Stream raw pieces and receive the matching `ggtts-read-timing/1` JSONL event lines.
/// Existing stream entry points keep their original callback shape and behavior.
/// The timing callback is called after a successful render with planned/observed
/// measurements; it does not affect inference or sampler order.
///
/// `cancel_id` may be zero to disable cooperative cancellation.
/// # Safety
/// All strings and callbacks must be valid for the duration of this call.
#[no_mangle]
pub unsafe extern "C" fn ggtts_render_opts_timing_cancellable(
    handle: u64,
    text: *const c_char,
    options_json: *const c_char,
    cancel_id: u64,
    on_timing: Option<TimingFn>,
    timing_user: *mut c_void,
    on_piece: Option<PieceFn>,
    piece_user: *mut c_void,
) -> i32 {
    unsafe {
        render_opts_observed(
            handle,
            text,
            options_json,
            cancel_id,
            on_timing,
            timing_user,
            on_piece,
            piece_user,
            None,
        )
    }
}

/// A plan or piece progress observation. The interpretation of the numeric fields depends on kind.
pub type ProgressFn = extern "C" fn(user: *mut c_void, kind: u32, index_or_count: u64, value: u64, rate: u32);

/// Stream raw chunks with read progress and optional `ggtts-read-timing/1` events.
///
/// # Safety
/// All strings and callbacks must be valid for the duration of this call.
#[no_mangle]
pub unsafe extern "C" fn ggtts_render_opts_progress_cancellable(
    handle: u64,
    text: *const c_char,
    options_json: *const c_char,
    cancel_id: u64,
    on_timing: Option<TimingFn>,
    timing_user: *mut c_void,
    on_piece: Option<PieceFn>,
    piece_user: *mut c_void,
    on_progress: Option<ProgressFn>,
    progress_user: *mut c_void,
) -> i32 {
    unsafe {
        render_opts_observed(
            handle,
            text,
            options_json,
            cancel_id,
            on_timing,
            timing_user,
            on_piece,
            piece_user,
            Some((on_progress, progress_user)),
        )
    }
}

#[allow(clippy::too_many_arguments)]
unsafe fn render_opts_observed(
    handle: u64,
    text: *const c_char,
    options_json: *const c_char,
    cancel_id: u64,
    on_timing: Option<TimingFn>,
    timing_user: *mut c_void,
    on_piece: Option<PieceFn>,
    piece_user: *mut c_void,
    progress: Option<(Option<ProgressFn>, *mut c_void)>,
) -> i32 {
    guard(|| {
        let signal = if cancel_id == 0 {
            None
        } else {
            Some(
                cancel_registry()
                    .get(cancel_id)
                    .ok_or((GGTTS_ERR_HANDLE, "unknown cancellation token".into()))?,
            )
        };
        let text = unsafe { arg(text, "text") }?;
        let doc = match unsafe { opt_arg(options_json, "options_json") }? {
            None => Options::default(),
            Some(json) => Options::from_render_json(json).map_err(refused)?,
        };
        binding::check_document(&doc, false)?;
        let progress = match progress {
            Some((callback, user)) => Some((
                callback.ok_or((GGTTS_ERR_ARG, "progress callback is NULL".into()))?,
                user,
            )),
            None => {
                on_timing.ok_or((GGTTS_ERR_ARG, "timing callback is NULL".into()))?;
                None
            }
        };
        let piece = on_piece.ok_or((GGTTS_ERR_ARG, "stream callback is NULL".into()))?;
        let base = defaults().get_or_insert_with(HashMap::new).get(&handle).cloned();
        let mut o = match base {
            Some(base) => binding::layer_render(&base, doc)?,
            None => doc,
        };
        if let Some(cache) = load_cache().get_or_insert_with(HashMap::new).get(&handle) {
            cache.apply(&mut o);
        }
        with_engine(handle, |engine, instruction| {
            if o.render.instruction.is_none() {
                o.render.instruction = instruction.map(String::from);
            }
            let mut piece_sink =
                |samples: &[f32], rate: u32| piece(piece_user, samples.as_ptr(), samples.len(), rate) == 0;
            let mut timing_sink = |event: &str| {
                let Ok(event) = CString::new(event) else { return false };
                on_timing.is_some_and(|timing| timing(timing_user, event.as_ptr()) == 0)
            };
            if let Some((callback, user)) = progress {
                use ggtts_core::pipeline::ReadProgress;
                let mut progress_sink = |event| match event {
                    ReadProgress::Plan {
                        chunks,
                        predicted_generation_end_ms,
                    } => {
                        callback(user, 0, chunks as u64, predicted_generation_end_ms.unwrap_or(0), 0);
                    }
                    ReadProgress::Piece {
                        index,
                        trailing_hold_samples,
                        sample_rate,
                    } => {
                        callback(user, 1, index as u64, trailing_hold_samples as u64, sample_rate);
                    }
                };
                return binding::render_document_progress(
                    engine,
                    text,
                    &o,
                    &mut piece_sink,
                    on_timing
                        .is_some()
                        .then_some(&mut timing_sink as &mut dyn FnMut(&str) -> bool),
                    Some(&mut progress_sink),
                    signal.as_ref(),
                )
                .map(|_| ());
            }
            match signal.as_ref() {
                Some(signal) => binding::render_document_timing_cancellable(
                    engine,
                    text,
                    &o,
                    &mut piece_sink,
                    &mut timing_sink,
                    signal,
                ),
                None => binding::render_document_timing(engine, text, &o, &mut piece_sink, &mut timing_sink),
            }
            .map(|_| ())
        })
    })
}

/// An ordered raw PCM or chunk-completion event; all pointers are borrowed during the callback.
#[repr(C)]
pub struct BoundaryEvent {
    pub kind: u32,  // 0 PCM, 1 chunk complete
    pub flags: u32, // PCM provisional=1; completion sentence=2, paragraph=4, input=8, not spoken=16 (ABI 22)
    pub chunk: usize,
    pub text: *const u8,
    pub text_len: usize,
    pub start: usize,
    pub samples: *const f32,
    pub len: usize,
    pub rate: u32,
    /// End of speech before any trailing gap; present since ABI 19.
    pub speech_end: usize,
}
pub type BoundaryFn = extern "C" fn(user: *mut c_void, event: *const BoundaryEvent) -> i32;

/// Raw options-document stream with planned chunk events and a one-shot cancellation token.
/// # Safety
/// The strings and callback must be valid for the duration of this call.
#[no_mangle]
pub unsafe extern "C" fn ggtts_render_opts_boundaries_cancellable(
    handle: u64,
    text: *const c_char,
    options_json: *const c_char,
    cancel_id: u64,
    callback: Option<BoundaryFn>,
    user: *mut c_void,
) -> i32 {
    guard(|| {
        let signal = cancel_registry()
            .get(cancel_id)
            .ok_or((GGTTS_ERR_HANDLE, "unknown cancellation token".into()))?;
        let text = unsafe { arg(text, "text") }?;
        let doc = match unsafe { opt_arg(options_json, "options_json") }? {
            None => Options::default(),
            Some(json) => Options::from_render_json(json).map_err(refused)?,
        };
        binding::check_document(&doc, false)?;
        let callback = callback.ok_or((GGTTS_ERR_ARG, "event callback is NULL".into()))?;
        let base = defaults().get_or_insert_with(HashMap::new).get(&handle).cloned();
        let mut o = match base {
            Some(base) => binding::layer_render(&base, doc)?,
            None => doc,
        };
        if let Some(cache) = load_cache().get_or_insert_with(HashMap::new).get(&handle) {
            cache.apply(&mut o);
        }
        with_engine(handle, |engine, instruction| {
            if o.render.instruction.is_none() {
                o.render.instruction = instruction.map(String::from);
            }
            let mut sink =
                |event: ggtts_core::pipeline::BoundaryStreamEvent<'_>| dispatch_boundary(event, callback, user);
            binding::render_document_boundaries_cancellable(engine, text, &o, &mut sink, &signal).map(|_| ())
        })
    })
}

fn dispatch_boundary(
    event: ggtts_core::pipeline::BoundaryStreamEvent<'_>,
    callback: BoundaryFn,
    user: *mut c_void,
) -> bool {
    use ggtts_core::pipeline::BoundaryStreamEvent;
    let data = match event {
        BoundaryStreamEvent::Pcm {
            chunk,
            text,
            start,
            samples,
            sample_rate,
            provisional,
        } => BoundaryEvent {
            kind: 0,
            flags: u32::from(provisional),
            chunk,
            text: text.as_ptr(),
            text_len: text.len(),
            start,
            samples: samples.as_ptr(),
            len: samples.len(),
            rate: sample_rate,
            speech_end: 0,
        },
        BoundaryStreamEvent::ChunkComplete {
            chunk,
            text,
            speech_end,
            end,
            sentence_end,
            paragraph_end,
            end_of_input,
            not_spoken,
        } => BoundaryEvent {
            kind: 1,
            flags: (u32::from(sentence_end) << 1)
                | (u32::from(paragraph_end) << 2)
                | (u32::from(end_of_input) << 3)
                | (u32::from(not_spoken) << 4),
            chunk,
            text: text.as_ptr(),
            text_len: text.len(),
            start: end,
            samples: std::ptr::null(),
            len: 0,
            rate: 0,
            speech_end,
        },
    };
    callback(user, &data) == 0
}

/// The shared default maximum wait for interactive playback, in milliseconds.
#[no_mangle]
pub extern "C" fn ggtts_adaptive_default_wait_ms() -> u32 {
    ggtts_core::adaptive_buffer::DEFAULT_PLAYBACK_WAIT_MS
}

/// Stream bounded incremental work using the shared playback-reserve policy.
/// The clock is created before rendering and becomes bound when the first PCM
/// establishes the output sample rate. `opening_ceiling` is a text-unit limit,
/// not a decoder frame size; zero selects the shared model-relative default.
///
/// # Safety
/// `text` and `options_json` are valid C strings (options may be NULL); the
/// callback and its user pointer remain valid throughout the call.
#[no_mangle]
pub unsafe extern "C" fn ggtts_render_opts_adaptive_cancellable(
    handle: u64,
    text: *const c_char,
    options_json: *const c_char,
    cancel_id: u64,
    clock_id: u64,
    opening_ceiling: u32,
    callback: Option<BoundaryFn>,
    user: *mut c_void,
) -> i32 {
    guard(|| {
        let signal = cancel_registry()
            .get(cancel_id)
            .ok_or((GGTTS_ERR_HANDLE, "unknown cancellation token".into()))?;
        adaptive_buffer::clock_planning_reserve(clock_id)?;
        let text = unsafe { arg(text, "text") }?;
        let doc = match unsafe { opt_arg(options_json, "options_json") }? {
            None => Options::default(),
            Some(json) => Options::from_render_json(json).map_err(refused)?,
        };
        binding::check_document(&doc, false)?;
        let callback = callback.ok_or((GGTTS_ERR_ARG, "event callback is NULL".into()))?;
        let base = defaults().get_or_insert_with(HashMap::new).get(&handle).cloned();
        let mut o = match base {
            Some(base) => binding::layer_render(&base, doc)?,
            None => doc,
        };
        if let Some(cache) = load_cache().get_or_insert_with(HashMap::new).get(&handle) {
            cache.apply(&mut o);
        }
        with_engine(handle, |engine, instruction| {
            if o.render.instruction.is_none() {
                o.render.instruction = instruction.map(String::from);
            }
            let normal = o.chunk_profile(engine.profile()).story_ceiling;
            let policy = if opening_ceiling == 0 {
                ggtts_core::planning::AdaptivePlanning::default_for(normal)
            } else {
                ggtts_core::planning::AdaptivePlanning::new(normal, opening_ceiling as usize)
            }
            .map_err(|message| (GGTTS_ERR_ARG, message.into()))?;
            let mut planning = ggtts_core::planning::AdaptivePlanningSession::new(policy);
            let mut failure: Option<Fail> = None;
            let mut choose = |_paragraph| match adaptive_buffer::clock_planning_reserve(clock_id) {
                Ok(reserve) => planning.choose(ggtts_core::planning::PlanningMode::Playback, reserve),
                Err(error) => {
                    failure = Some(error);
                    signal.cancel();
                    planning.choose(ggtts_core::planning::PlanningMode::Offline, None)
                }
            };
            let mut sink =
                |event: ggtts_core::pipeline::BoundaryStreamEvent<'_>| dispatch_boundary(event, callback, user);
            let result = binding::render_document_incremental(engine, text, &o, Some(&signal), &mut choose, &mut sink);
            if let Some(error) = failure {
                return Err(error);
            }
            result.map(|_| ())
        })
    })
}

/// Render an EPUB without playback pacing, preserving completed chunks for resume.
/// Model file hashes and the selected speaker are pinned into chapter manifests.
///
/// # Safety
/// `epub_path` and `out_dir` are NUL-terminated paths. `options_json` is NULL
/// or a NUL-terminated render document. The cancellation token is one-shot.
#[no_mangle]
pub unsafe extern "C" fn ggtts_book_render_offline_cancellable(
    handle: u64,
    epub_path: *const c_char,
    out_dir: *const c_char,
    options_json: *const c_char,
    cancel_id: u64,
) -> i32 {
    guard(|| {
        let signal = cancel_registry()
            .get(cancel_id)
            .ok_or((GGTTS_ERR_HANDLE, "unknown cancellation token".into()))?;
        if signal.is_cancelled() {
            return Err((GGTTS_ERR_STOPPED, "offline render cancelled".into()));
        }
        let path = unsafe { arg(epub_path, "epub_path") }?;
        let out = PathBuf::from(unsafe { arg(out_dir, "out_dir") }?);
        if out.as_os_str().is_empty() {
            return Err((GGTTS_ERR_ARG, "out_dir is empty".into()));
        }
        let mut doc = match unsafe { opt_arg(options_json, "options_json") }? {
            None => Options::default(),
            Some(json) => Options::from_render_json(json).map_err(refused)?,
        };
        // A book's seed root is the one book option this entry takes: every chunk's seed is derived from it and the
        // chunk's place in the book. It is taken out before the binding's document check, which refuses ggtts-book's
        // options on a text read, so `book.include_skippable` and the rest are still refused here.
        let seed_root = doc.book.seed_root.take();
        doc.marks.sources.remove("book.seed_root");
        binding::check_document(&doc, false)?;
        if doc.render.seed.is_some() || doc.output.stream.is_some() || doc.output.stream_raw {
            return Err((
                GGTTS_ERR_ARG,
                "offline book rendering needs story options without a stream".into(),
            ));
        }
        if doc.observe != Default::default() {
            return Err((GGTTS_ERR_ARG, "offline book observation is not supported".into()));
        }
        if doc.render.seed_salt.is_some() {
            // A reader's seed reaches a book as its seed root, which every chunk's seed is derived from with its
            // place in the book; a salt would be silently unused.
            return Err((
                GGTTS_ERR_ARG,
                "render.seed_salt: a book's seeds come from book.seed_root and each chunk's place in the book".into(),
            ));
        }
        if doc.render.anchor_out.is_some() {
            // A book keeps its narrator in its work directory (anchor.f32); it is given one as render.anchor_clip.
            return Err((
                GGTTS_ERR_ARG,
                "render.anchor_out: a book keeps its narrator in its work directory (anchor.f32), so it writes no anchor file"
                    .into(),
            ));
        }
        let base = defaults().get_or_insert_with(HashMap::new).get(&handle).cloned();
        let mut options = match base {
            Some(base) => binding::layer_render(&base, doc)?,
            None => doc,
        };
        // Given in this document or as a default in the load's.
        if options.render.read_language.is_some() {
            return Err(refused(Refusal {
                key: "render.read_language".into(),
                message: "a book is read in one language, fixed when its engine loads: give load.language".into(),
            }));
        }
        if let Some(cache) = load_cache().get_or_insert_with(HashMap::new).get(&handle) {
            cache.apply(&mut options);
        }
        let mut identity = loaded_identity()
            .get_or_insert_with(HashMap::new)
            .get(&handle)
            .cloned()
            .ok_or_else(|| (GGTTS_ERR_HANDLE, "loaded model identity is unavailable".into()))?;
        let mut input =
            open_book_snapshot(path).map_err(|e| (GGTTS_ERR_ARG, format!("could not open EPUB snapshot: {e}")))?;
        let bytes = read_book_input(&mut input, &signal)?;
        let limits = ggtts_book::Limits {
            entry_bytes: 16 * 1024 * 1024,
            book_bytes: 16 * 1024 * 1024,
            ..Default::default()
        };
        let book = ggtts_book::Book::read_with_limits(bytes, limits)
            .map_err(|e| (GGTTS_ERR_ARG, format!("could not inspect EPUB: {e}")))?;
        let mut hashes = Vec::with_capacity(identity.files.len());
        for file in &mut identity.files {
            if signal.is_cancelled() {
                return Err((GGTTS_ERR_STOPPED, "offline render cancelled".into()));
            }
            file.ensure_sha256()
                .map_err(|e| (GGTTS_ERR_ENGINE, format!("could not identify model file: {e}")))?;
            hashes.push((file.role.clone(), file.sha256.clone().expect("successful hash")));
        }
        with_engine(handle, |engine, instruction| {
            if signal.is_cancelled() {
                return Err((GGTTS_ERR_STOPPED, "offline render cancelled".into()));
            }
            if hashes.is_empty() && engine.info().family != "fake" {
                return Err((
                    GGTTS_ERR_ENGINE,
                    "loaded model files have no verifiable identity".into(),
                ));
            }
            if options.render.instruction.is_none() {
                options.render.instruction = instruction.map(String::from);
            }
            let mut checked = ggtts_core::options::check(&options, &engine.capabilities())
                .map_err(refused)?
                .options;
            ggtts_load::resolve_steer(&mut checked, &mut |_| {}).map_err(refused)?;
            checked.read_steering().map_err(refused)?;
            let profile = checked.chunk_profile(engine.profile());
            let opts = checked.render_options(engine.profile()).map_err(refused)?;
            if opts.frame_streams() {
                return Err((GGTTS_ERR_ARG, "offline book rendering requires chunk delivery".into()));
            }
            if !matches!(opts.scheduler.as_str(), "auto" | "sequential" | "overlapped") {
                return Err((
                    GGTTS_ERR_ARG,
                    "offline book rendering currently supports only exact schedulers".into(),
                ));
            }
            let source = ggtts_book::render::provenance(engine, &hashes, identity.speaker.as_deref());
            // A render document holds no load settings, so the ones the engine was loaded with are recorded here: a book
            // stopped in one language and continued in another renders again instead of mixing the two.
            checked.load = identity.load.clone();
            let render_identity = ggtts_book::render::render_identity(&checked, engine.info());
            let settings = ggtts_book::render::BookRender {
                include_skippable: false,
                opts,
            };
            let seed_root = seed_root
                .clone()
                .unwrap_or_else(|| ggtts_book::plan::DEFAULT_SEED_ROOT.to_string());
            let result = ggtts_book::render::render_book_lazy_cancellable(
                engine,
                &book,
                &profile,
                &source,
                &render_identity,
                &seed_root,
                &out,
                &settings,
                &mut ggtts_core::pipeline::DurationJudge,
                &mut ggtts_core::trace::NullEvents,
                Some(&signal),
            );
            if signal.is_cancelled() {
                return Err((
                    GGTTS_ERR_STOPPED,
                    "offline render cancelled; completed chunks can be resumed".into(),
                ));
            }
            result.map(|_| ()).map_err(|e| (GGTTS_ERR_ENGINE, e))
        })
    })
}

/// Publish a completed offline book as a new lossless FLAC or M4B file.
/// Existing destinations are never replaced. Cancellation before publication
/// removes the temporary output; a completed publication is success.
///
/// # Safety
/// `work_dir` and `output_path` are valid NUL-terminated UTF-8 paths.
#[no_mangle]
pub unsafe extern "C" fn ggtts_book_export_cancellable(
    work_dir: *const c_char,
    output_path: *const c_char,
    cancel_id: u64,
) -> i32 {
    guard(|| {
        let signal = cancel_registry()
            .get(cancel_id)
            .ok_or((GGTTS_ERR_HANDLE, "unknown cancellation token".into()))?;
        if signal.is_cancelled() {
            return Err((GGTTS_ERR_STOPPED, "offline export cancelled".into()));
        }
        let work = PathBuf::from(unsafe { arg(work_dir, "work_dir") }?);
        let output = PathBuf::from(unsafe { arg(output_path, "output_path") }?);
        if work.as_os_str().is_empty() || output.as_os_str().is_empty() {
            return Err((GGTTS_ERR_ARG, "export paths must not be empty".into()));
        }
        match ggtts_book::export::export_new_file_cancellable(&work, &output, Some(&signal)) {
            Ok(_) => Ok(()),
            Err(_) if signal.is_cancelled() => Err((GGTTS_ERR_STOPPED, "offline export cancelled".into())),
            Err(error) => Err((GGTTS_ERR_ENGINE, error)),
        }
    })
}

/// Free a buffer [`ggtts_render`] returned.
///
/// # Safety
/// `pcm` and `len` are exactly what one `ggtts_render` call wrote, freed once.
#[no_mangle]
pub unsafe extern "C" fn ggtts_pcm_free(pcm: *mut f32, len: usize) {
    if !pcm.is_null() {
        drop(unsafe { Box::from_raw(std::ptr::slice_from_raw_parts_mut(pcm, len)) });
    }
}

/// Release an engine. Its id is never reused, so a later call with it is [`GGTTS_ERR_HANDLE`]. It never waits: if the
/// engine is rendering (on another thread, or this call comes from its own stream callback), that render finishes and
/// the engine is dropped when it returns.
#[no_mangle]
pub extern "C" fn ggtts_free(handle: u64) -> i32 {
    guard(|| {
        // The registry guard is a temporary, so it is released before `slot`, and the engine with it, drops.
        let slot = registry().get_or_insert_with(HashMap::new).remove(&handle);
        defaults().get_or_insert_with(HashMap::new).remove(&handle);
        load_cache().get_or_insert_with(HashMap::new).remove(&handle);
        loaded_identity().get_or_insert_with(HashMap::new).remove(&handle);
        slot.map(drop).ok_or_else(|| no_engine(handle))
    })
}

/// The calling thread's last error message, empty after a success. Valid until the thread's next call.
#[no_mangle]
pub extern "C" fn ggtts_last_error() -> *const c_char {
    LAST_ERROR.with(|e| e.borrow().as_ptr())
}

/// The schema key of the option the calling thread's last call refused (C-ABI version 5): set only when that call
/// returned [`GGTTS_ERR_ARG`] for one option (`"render.steer"` for steering an engine that cannot steer, the key itself
/// for an unknown one), and NULL after a success or any other error (a missing file, a NULL argument, a bad engine).
/// It is the key [`ggtts_last_error`]'s message starts with, so a binding needs no message parsing. Valid until the
/// thread's next call.
#[no_mangle]
pub extern "C" fn ggtts_last_error_key() -> *const c_char {
    LAST_ERROR_KEY.with(|e| e.borrow().as_ref().map_or(std::ptr::null(), |k| k.as_ptr()))
}

/// The JSON schema of the options documents (C-ABI version 5), as built into this library: the text of
/// `schemas/ggtts-options-1.schema.json` (`ggtts_core::options::schema`, pretty-printed, with a final newline). A
/// binding reads the options it can pass from here, so it ships no schema file of its own. Static: never freed, the
/// same pointer on every call.
#[no_mangle]
pub extern "C" fn ggtts_options_schema() -> *const c_char {
    static SCHEMA: OnceLock<CString> = OnceLock::new();
    SCHEMA
        .get_or_init(|| CString::new(options_schema_text()).unwrap_or_default())
        .as_ptr()
}

/// The text [`ggtts_options_schema`] returns.
pub fn options_schema_text() -> String {
    // A `Value` always serializes, and the schema holds no NUL.
    serde_json::to_string_pretty(&ggtts_core::options::schema()).unwrap_or_default() + "\n"
}

/// Verified releases understood by this library. Static UTF-8 JSON, never freed.
/// This lists installable releases, not arbitrary repositories or local files. A release's `files` are the ones
/// installing it fetches on this build ([`ggtts_models::install_files`]): on Android with LiteRT, a Qwen3-TTS release
/// also lists the codec's LiteRT export (role `codec_litert`, #818), which a load takes as `load.codec_litert`. It is
/// marked `"optional": true` and left out of `size_bytes`: an install without it loads, decoding on ggml. A release
/// whose load memory is measured states it as `memory_bytes`, beside `size_bytes`. Its languages are the four keys
/// [`ggtts_capabilities`] states for a loaded engine (`languages`, `languages_missing`, `languages_unchecked`,
/// `languages_defect`), so a front end can offer them before it installs anything. A release that is a newer version of
/// another one says so as `updates` ([`ggtts_models::Release::updates`]): the older one's `id`, what the newer one
/// `adds`, and the `files` (by `filename`) that the update fetches with their `size_bytes`. A front end that has the
/// older release offers the update from it. The key is absent for any other release.
/// Optional `edition` identifies a talker's family, version and bits. Its `listed_languages`
/// is the publisher's guidance for this file (empty if unavailable), separate from `languages`.
#[no_mangle]
pub extern "C" fn ggtts_model_catalog() -> *const c_char {
    static CATALOG: OnceLock<CString> = OnceLock::new();
    CATALOG
        .get_or_init(|| CString::new(model_catalog_text(ggtts_load::ANDROID_LITERT)).expect("JSON contains no NUL"))
        .as_ptr()
}

/// The text [`ggtts_model_catalog`] returns, for a build that is (`android_litert`) or is not for Android with LiteRT.
pub fn model_catalog_text(android_litert: bool) -> String {
    // An optional file is left out of a size: the release loads without it.
    let size = |files: &[&ggtts_models::Pinned]| -> u64 {
        let required = files.iter().filter(|f| !ggtts_models::is_optional_install(f));
        required.map(|f| f.size).sum()
    };
    let releases: Vec<_> = ggtts_models::RELEASES
        .iter()
        .map(|r| {
            let files = ggtts_models::install_files(r, android_litert);
            let mut entry = serde_json::json!({
                "id": r.name,
                "title": r.title,
                "description": r.description,
                "engine": r.engine,
                "size_bytes": size(&files),
                "voices": r.speakers.len(),
                "default_speaker": r.default_speaker,
                // One release only: the one a load naming no engine and no model uses. An engine's own default
                // (`--engine voxcpm` with no model) is not marked here.
                "default": ggtts_models::is_picker_default(r),
                "requires_voice": r.requires_voice,
                "licences": r.licences(),
                "files": files.iter().map(|f| {
                    let mut file = serde_json::json!({
                        "role": f.role,
                        "filename": f.file_name,
                        "url": f.url,
                        "size_bytes": f.size,
                        "sha256": f.sha256,
                        "licence": f.licence,
                        "optional": ggtts_models::is_optional_install(f),
                    });
                    // The decoder runtimes that use the export (with load.codec_runtime unset): a front end leases,
                    // binds and offers it only under one of them, by the engine's rule.
                    if ggtts_models::is_optional_install(f) {
                        file["codec_runtimes"] = serde_json::json!(ggtts_models::CODEC_LITERT_RUNTIMES);
                    }
                    file
                }).collect::<Vec<_>>(),
            });
            if let Some(edition) = r.edition {
                let multilingual = if edition.listed_languages.len() > 1 {
                    " · Multilingual"
                } else {
                    ""
                };
                entry["title"] = serde_json::json!(format!(
                    "{} {} · {}-bit{multilingual}",
                    r.title, edition.version, edition.bits
                ));
                entry["edition"] = serde_json::json!({
                    "family": r.title,
                    "version": edition.version,
                    "bits": edition.bits,
                    "listed_languages": edition.listed_languages,
                });
            }
            // The languages a load of it states (`ggtts_capabilities`), here before anything is installed.
            if let Some(m) = entry.as_object_mut() {
                m.extend(r.listing().json());
            }
            // The memory a load needs, where it is measured (`Release::memory`); the key is absent where it is not.
            if let Some(memory) = r.memory {
                entry["memory_bytes"] = serde_json::json!(memory);
            }
            // The release it is a newer version of, and what that update fetches; the key is absent where it is none.
            if let Some(update) = r.updates {
                let fetched = ggtts_models::update_files(r, android_litert);
                entry["updates"] = serde_json::json!({
                    "id": update.from,
                    "adds": update.adds,
                    "files": fetched.iter().map(|f| f.file_name).collect::<Vec<_>>(),
                    "size_bytes": size(&fetched),
                });
            }
            entry
        })
        .collect();
    serde_json::json!({"format": "ggtts-model-catalog/1", "models": releases}).to_string()
}

/// The capability statement of the engine `handle` names (C-ABI version 5): what it supports, and the speakers and
/// languages its loaded model has, as JSON (`ggtts_core::capabilities::statement`, format `ggtts-capabilities/1`).
/// `languages` lists what the model speaks, each with the `load.language` values that ask for it. `languages_missing`
/// gives a reason for each value it refuses. `languages_unchecked` holds a value the model may have, checked when it is
/// first asked for: offer it. `languages_defect` says why the file's own table was not used, or is null. `*json` gets a
/// NUL-terminated string to free with [`ggtts_string_free`], and NULL on any error. A freed or unknown handle is
/// [`GGTTS_ERR_HANDLE`]; an engine that is rendering is [`GGTTS_ERR_BUSY`].
///
/// # Safety
/// `json` is NULL or writable.
#[no_mangle]
pub unsafe extern "C" fn ggtts_capabilities(handle: u64, json: *mut *mut c_char) -> i32 {
    guard(|| {
        if json.is_null() {
            return Err((GGTTS_ERR_ARG, "json is NULL".into()));
        }
        unsafe { *json = std::ptr::null_mut() };
        let text = with_engine(handle, |e, _| Ok(ggtts_core::capabilities::statement(e).to_string()))?;
        let text = CString::new(text).map_err(|_| (GGTTS_ERR_ENGINE, "the statement holds a NUL".to_string()))?;
        unsafe { *json = text.into_raw() };
        Ok(())
    })
}

struct LimitedBookOutput<const LIMIT: usize>(Vec<u8>);

impl<const LIMIT: usize> std::io::Write for LimitedBookOutput<LIMIT> {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        if bytes.len() > LIMIT - self.0.len() {
            return Err(std::io::Error::other("EPUB output exceeds app limit"));
        }
        self.0.extend_from_slice(bytes);
        Ok(bytes.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

// Open without following a final symlink; Unix nonblocking open prevents a FIFO from hanging before fstat.
// The app passes only private snapshots. The file descriptor, not a race-prone path stat, determines its type.
fn open_book_snapshot(path: &str) -> std::io::Result<std::fs::File> {
    let mut options = std::fs::OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NONBLOCK | libc::O_NOFOLLOW | libc::O_CLOEXEC);
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        use windows_sys::Win32::Storage::FileSystem::FILE_FLAG_OPEN_REPARSE_POINT;
        options.custom_flags(FILE_FLAG_OPEN_REPARSE_POINT);
    }
    let file = options.open(path)?;
    let kind = file.metadata()?.file_type();
    if !kind.is_file() || kind.is_symlink() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "EPUB input must be a regular file",
        ));
    }
    #[cfg(windows)]
    {
        use std::os::windows::io::AsRawHandle;
        use windows_sys::Win32::Storage::FileSystem::{GetFileType, FILE_TYPE_DISK};
        // Reject named pipes and device handles even when their attributes resemble a file.
        if unsafe { GetFileType(file.as_raw_handle() as _) } != FILE_TYPE_DISK {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "EPUB input must be a disk file",
            ));
        }
    }
    Ok(file)
}

fn read_book_input(file: &mut impl std::io::Read, signal: &ggtts_core::cancel::CancelSignal) -> Result<Vec<u8>, Fail> {
    const LIMIT: usize = 32 * 1024 * 1024;
    let mut bytes = Vec::new();
    let mut chunk = [0u8; 65536];
    loop {
        if signal.is_cancelled() {
            return Err((GGTTS_ERR_STOPPED, "book inspection stopped".to_string()));
        }
        let n = file
            .read(&mut chunk)
            .map_err(|e| (GGTTS_ERR_ARG, format!("could not read EPUB: {e}")))?;
        if n == 0 {
            break;
        }
        if n > LIMIT - bytes.len() {
            return Err((GGTTS_ERR_ARG, "EPUB input exceeds app limit".into()));
        }
        bytes.extend_from_slice(&chunk[..n]);
    }
    Ok(bytes)
}

/// Inspect a bounded app-private EPUB snapshot using the shared book planner.
/// Cancellation is polled while reading and between stages, not during a parser call.
/// The caller must retain the snapshot until return and free success with ggtts_string_free.
///
/// # Safety
/// path must be a valid NUL-terminated UTF-8 string and json writable.
#[no_mangle]
pub unsafe extern "C" fn ggtts_book_inspect(path: *const c_char, token: u64, json: *mut *mut c_char) -> i32 {
    guard(|| {
        if json.is_null() {
            return Err((GGTTS_ERR_ARG, "json is NULL".into()));
        }
        unsafe { *json = std::ptr::null_mut() };
        let path = unsafe { arg(path, "path")? };
        let signal = cancel_registry()
            .get(token)
            .ok_or((GGTTS_ERR_HANDLE, "unknown cancellation token".into()))?;
        let check = || {
            if signal.is_cancelled() {
                Err((GGTTS_ERR_STOPPED, "book inspection stopped".to_string()))
            } else {
                Ok(())
            }
        };
        check()?;
        const OUTPUT: usize = 16 * 1024 * 1024;
        let mut file =
            open_book_snapshot(path).map_err(|e| (GGTTS_ERR_ARG, format!("could not open EPUB snapshot: {e}")))?;
        let bytes = read_book_input(&mut file, &signal)?;
        check()?;
        let limits = ggtts_book::Limits {
            entry_bytes: OUTPUT as u64,
            book_bytes: OUTPUT as u64,
            ..Default::default()
        };
        let book = ggtts_book::Book::read_with_limits(bytes, limits)
            .map_err(|e| (GGTTS_ERR_ARG, format!("could not inspect EPUB: {e}")))?;
        check()?;
        let blocks = book
            .chapters
            .iter()
            .try_fold(0usize, |n, c| n.checked_add(c.blocks.len()))
            .ok_or((GGTTS_ERR_ARG, "EPUB block count exceeds app limit".into()))?;
        if blocks > 10000 {
            return Err((GGTTS_ERR_ARG, "EPUB block count exceeds app limit".into()));
        }
        let value = ggtts_book::inspect::inspect_book(&book, "qwen3-tts", ggtts_book::plan::DEFAULT_SEED_ROOT)
            .map_err(|e| (GGTTS_ERR_ARG, e))?;
        check()?;
        let mut out = LimitedBookOutput::<OUTPUT>(Vec::new());
        serde_json::to_writer(&mut out, &value)
            .map_err(|e| (GGTTS_ERR_ARG, format!("could not serialize EPUB: {e}")))?;
        check()?;
        let out = CString::new(out.0).map_err(|_| (GGTTS_ERR_ENGINE, "EPUB result contains NUL".into()))?;
        unsafe { *json = out.into_raw() };
        Ok(())
    })
}

/// Fetch a steering URL into the engine cache without loading a model.
/// `cache_dir` may be NULL to use the engine's standard cache. `offline` is 0
/// or 1. On success `path` receives a string owned by the caller.
///
/// # Safety
/// `url` and non-NULL `cache_dir` must point to valid NUL-terminated UTF-8;
/// `path` must be writable and the returned string freed with ggtts_string_free.
#[no_mangle]
pub unsafe extern "C" fn ggtts_prefetch_steer(
    url: *const c_char,
    cache_dir: *const c_char,
    offline: i32,
    path: *mut *mut c_char,
) -> i32 {
    guard(|| {
        if path.is_null() {
            return Err((GGTTS_ERR_ARG, "path is NULL".into()));
        }
        unsafe { *path = std::ptr::null_mut() };
        if offline != 0 && offline != 1 {
            return Err((GGTTS_ERR_ARG, "offline must be 0 or 1".into()));
        }
        let url = unsafe { arg(url, "url")? };
        let cache = if cache_dir.is_null() {
            None
        } else {
            Some(std::path::Path::new(unsafe { arg(cache_dir, "cache_dir")? }))
        };
        let resolved = ggtts_load::prefetch_steer(url, cache, offline == 1, &mut |_| {}).map_err(refused)?;
        let text = resolved
            .to_str()
            .ok_or((GGTTS_ERR_ENGINE, "cache path is not UTF-8".into()))?;
        let result = CString::new(text).map_err(|_| (GGTTS_ERR_ENGINE, "cache path contains NUL".into()))?;
        unsafe { *path = result.into_raw() };
        Ok(())
    })
}

/// [`ggtts_configure`] and the Kotlin binding's `Native.configure`: [`binding::configure_document`], the entry every
/// binding shares.
pub fn configure_document(json: &str, fetch: &dyn ggtts_models::Fetch) -> Result<String, Fail> {
    binding::configure_document(json, fetch)
}

/// Set this install up for this device, once, at a person's request (C-ABI version 13, #830): pick the device
/// profile (`load.profile`, `auto` when unset, from the platform), download the files it renders with that the cache
/// lacks (never with `load.offline`), and save the choice in the cache root (`load.cache_dir`, else the per-user
/// cache), so every later load with `load.profile` unset uses it. `options_json` is an options document giving only
/// `load.engine`, `load.profile`, `load.device`, `load.offline` and `load.cache_dir`; another option is
/// [`GGTTS_ERR_ARG`]. `*report` gets the saved record as JSON (format `ggtts-profile/1`, with `saved`, its path), to
/// free with [`ggtts_string_free`], and NULL on any error.
///
/// # Safety
/// `options_json` is NULL or NUL-terminated; `report` is NULL or writable.
#[no_mangle]
pub unsafe extern "C" fn ggtts_configure(options_json: *const c_char, report: *mut *mut c_char) -> i32 {
    guard(|| {
        if report.is_null() {
            return Err((GGTTS_ERR_ARG, "report is NULL".into()));
        }
        unsafe { *report = std::ptr::null_mut() };
        let json = unsafe { arg(options_json, "options_json") }?;
        let text = configure_document(json, &ggtts_models::Http::default())?;
        let out = CString::new(text).map_err(|_| (GGTTS_ERR_ENGINE, "report contains NUL".into()))?;
        unsafe { *report = out.into_raw() };
        Ok(())
    })
}

/// Free a string returned by [`ggtts_capabilities`], [`ggtts_book_inspect`], [`ggtts_prefetch_steer`] or
/// [`ggtts_configure`]. NULL is no string.
///
/// # Safety
/// `s` is NULL or exactly one returned string, freed once.
#[no_mangle]
pub unsafe extern "C" fn ggtts_string_free(s: *mut c_char) {
    if !s.is_null() {
        drop(unsafe { CString::from_raw(s) });
    }
}

/// The calling thread's last refused key as a Rust string, for the JNI layer and the tests.
pub fn last_error_key() -> Option<String> {
    LAST_ERROR_KEY.with(|e| e.borrow().as_ref().map(|k| k.to_string_lossy().into_owned()))
}

/// The backend a loaded engine runs on, as its engine reports it (`ggml-cpu`, `ggml-cuda`, or the fake engine's), for
/// a Rust host and the tests. Not part of the C-ABI.
pub fn backend_of(handle: u64) -> Result<String, String> {
    with_engine(handle, |e, _| Ok(e.info().backend.clone())).map_err(|(_, m)| m)
}

/// The last error as a Rust string, for the JNI layer and the tests.
pub fn last_error() -> String {
    LAST_ERROR.with(|e| e.borrow().to_string_lossy().into_owned())
}

#[cfg(test)]
#[path = "../../ggtts-book/tests/common/mod.rs"]
mod shared_book_fixtures;

#[cfg(test)]
mod loaded_identity_tests {
    use super::*;

    /// What a book records of a load is what decides its audio: the same book on more threads, or with the same decoder
    /// file under another descriptor, is the same book.
    #[test]
    fn a_book_records_the_audio_settings_and_no_others() {
        let recorded = |load: &str| {
            let o = Options::from_json(&format!(r#"{{"load": {load}}}"#)).unwrap();
            serde_json::Value::from(LoadedIdentity::of(&o, vec![], None).load.sampling())
        };
        let work = r#""subtalker_threads": 2, "decoder_threads": 3, "cpu_threadpool": "persistent",
            "codec_litert": "/proc/self/fd/7""#;
        assert_eq!(recorded(&format!("{{{work}}}")), serde_json::json!({}));
        assert_eq!(
            recorded(&format!(
                r#"{{"language": "yue", "top_k": 20, "codec_runtime": "ggml", {work}}}"#
            )),
            serde_json::json!({"language": "yue", "top_k": 20, "codec_runtime": "ggml"})
        );
    }
}

#[cfg(test)]
mod chunk_input_tests {
    use super::*;
    use ggtts_core::engine::Engine;
    use std::sync::Arc;

    #[test]
    fn punctuation_only_is_an_argument_error_before_render() {
        let engine = ggtts_fake::FakeEngine::default();
        let (code, message) = binding::plan(&engine, "？！").unwrap_err();
        assert_eq!(code, GGTTS_ERR_ARG);
        assert!(message.contains("punctuation-only"));
    }
    extern "C" fn count(user: *mut std::ffi::c_void, _: *const f32, _: usize, _: u32) -> i32 {
        unsafe {
            *(user as *mut usize) += 1;
        }
        0
    }

    struct CountingEngine {
        inner: ggtts_fake::FakeEngine,
        calls: Arc<AtomicU64>,
    }

    impl Engine for CountingEngine {
        fn info(&self) -> &ggtts_core::engine::EngineInfo {
            self.inner.info()
        }
        fn profile(&self) -> &ggtts_core::profile::Profile {
            self.inner.profile()
        }
        fn generate(
            &mut self,
            req: &ggtts_core::engine::ChunkRequest<'_>,
        ) -> Result<ggtts_core::engine::Generated, ggtts_core::engine::EngineError> {
            self.calls.fetch_add(1, Ordering::SeqCst);
            self.inner.generate(req)
        }
        fn decode(
            &mut self,
            req: &ggtts_core::engine::DecodeRequest<'_>,
        ) -> Result<ggtts_core::engine::Pcm, ggtts_core::engine::EngineError> {
            self.inner.decode(req)
        }
    }

    #[test]
    fn exported_render_and_stream_reject_before_any_output() {
        use std::ffi::CString;
        let text = CString::new("好。\n？！").unwrap();
        let calls = Arc::new(AtomicU64::new(0));
        let engine = CountingEngine {
            inner: ggtts_fake::FakeEngine::default(),
            calls: calls.clone(),
        };
        let handle = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        registry()
            .get_or_insert_with(HashMap::new)
            .insert(handle, binding::slot(Held::checked(Box::new(engine), None)));
        let (mut pcm, mut len, mut rate) = (std::ptr::null_mut(), 0, 0);
        assert_eq!(
            unsafe { ggtts_render(handle, text.as_ptr(), 1, &mut pcm, &mut len, &mut rate) },
            GGTTS_ERR_ARG
        );
        assert!(pcm.is_null());
        let mut callbacks = 0usize;
        assert_eq!(
            unsafe {
                ggtts_render_stream(
                    handle,
                    text.as_ptr(),
                    1,
                    Some(count),
                    &mut callbacks as *mut usize as *mut std::ffi::c_void,
                )
            },
            GGTTS_ERR_ARG
        );
        assert_eq!(callbacks, 0);
        assert_eq!(calls.load(Ordering::SeqCst), 0, "invalid input invoked generate");
        assert_eq!(ggtts_free(handle), GGTTS_OK);
    }

    /// The fake engine, recording each request's instruction and rendering it as none. A stand-in for an engine that
    /// takes an instruction, so it says so.
    struct Recording {
        inner: ggtts_fake::FakeEngine,
        seen: Arc<Mutex<Vec<Option<String>>>>,
    }

    impl Engine for Recording {
        fn capabilities(&self) -> ggtts_core::capabilities::Capabilities {
            ggtts_core::capabilities::Capabilities::of("qwen3-tts").unwrap()
        }
        fn info(&self) -> &ggtts_core::engine::EngineInfo {
            self.inner.info()
        }
        fn profile(&self) -> &ggtts_core::profile::Profile {
            self.inner.profile()
        }
        fn generate(
            &mut self,
            req: &ggtts_core::engine::ChunkRequest<'_>,
        ) -> Result<ggtts_core::engine::Generated, ggtts_core::engine::EngineError> {
            self.seen.lock().unwrap().push(req.instruction.map(String::from));
            self.inner.generate(&ggtts_core::engine::ChunkRequest {
                instruction: None,
                ..*req
            })
        }
        fn decode(
            &mut self,
            req: &ggtts_core::engine::DecodeRequest<'_>,
        ) -> Result<ggtts_core::engine::Pcm, ggtts_core::engine::EngineError> {
            self.inner.decode(req)
        }
    }

    /// What every request of a render and a stream carries, on an engine held with `instruction`.
    fn seen_with(instruction: Option<&str>) -> Vec<Option<String>> {
        let seen = Arc::new(Mutex::new(Vec::new()));
        let engine = Recording {
            inner: ggtts_fake::FakeEngine::default(),
            seen: seen.clone(),
        };
        let handle = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        registry()
            .get_or_insert_with(HashMap::new)
            .insert(handle, binding::slot(Held::checked(Box::new(engine), instruction)));
        let text = std::ffi::CString::new("今日天氣好好，我哋去海邊行下。\n行完之後，去食飯。").unwrap();
        let (mut pcm, mut len, mut rate) = (std::ptr::null_mut(), 0, 0);
        assert_eq!(
            unsafe { ggtts_render(handle, text.as_ptr(), 1, &mut pcm, &mut len, &mut rate) },
            GGTTS_OK,
            "{}",
            last_error()
        );
        unsafe { ggtts_pcm_free(pcm, len) };
        let mut pieces = 0usize;
        assert_eq!(
            unsafe {
                ggtts_render_stream(
                    handle,
                    text.as_ptr(),
                    1,
                    Some(count),
                    &mut pieces as *mut usize as *mut std::ffi::c_void,
                )
            },
            GGTTS_OK,
            "{}",
            last_error()
        );
        assert_eq!(ggtts_free(handle), GGTTS_OK);
        let seen = seen.lock().unwrap().clone();
        assert!(seen.len() >= 4, "two chunks on each path: {seen:?}");
        seen
    }

    /// The instruction an engine is loaded with reaches every request of its renders and streams; without one, none.
    #[test]
    fn the_loaded_instruction_reaches_every_request() {
        let seen = seen_with(Some("Speak slowly."));
        assert!(seen.iter().all(|i| i.as_deref() == Some("Speak slowly.")), "{seen:?}");
        let seen = seen_with(None);
        assert!(seen.iter().all(Option::is_none), "{seen:?}");
    }

    /// An empty string in the settings is no setting, so a caller passing `""` gets what `ggtts_load` gives.
    #[test]
    fn empty_settings_are_no_settings() {
        let s = Settings::new(Some(""), Some(""));
        assert_eq!((s.speaker, s.instruction), (None, None));
        let s = Settings::new(Some("hk_voice_777"), Some("Speak slowly."));
        assert_eq!(
            (s.speaker, s.instruction),
            (Some("hk_voice_777"), Some("Speak slowly."))
        );
    }
}

#[cfg(test)]
mod default_model_tests {
    use super::*;
    use std::cell::RefCell;

    /// A fetcher that records each URL it is asked for and fails, so a test sees whether a download was tried.
    #[derive(Default)]
    struct Recording(RefCell<Vec<String>>);

    impl ggtts_models::Fetch for Recording {
        fn open(&self, url: &str) -> Result<Box<dyn std::io::Read>, String> {
            self.0.borrow_mut().push(url.to_string());
            Err("no network in this test".into())
        }
    }

    fn empty_cache(name: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!("ggtts-ffi-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        root
    }

    /// A cache already holding the default files, as ggtts-render's tests make one: each a sparse file of the pinned
    /// size with the record of an earlier check, so nothing is downloaded or hashed.
    fn prepared_cache(name: &str) -> PathBuf {
        prepared_cache_of(name, &ggtts_models::QWEN3_TTS)
    }

    /// [`prepared_cache`] with the files of `release`.
    fn prepared_cache_of(name: &str, release: &ggtts_models::Release) -> PathBuf {
        let root = empty_cache(name);
        let cache = ggtts_models::Cache::new(root.clone());
        for p in release.files {
            let path = cache.path_for(p);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::File::create(&path).unwrap().set_len(p.size).unwrap();
            let mtime = std::fs::metadata(&path)
                .unwrap()
                .modified()
                .unwrap()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos();
            let record = serde_json::json!({"sha256": p.sha256, "size": p.size, "mtime_ns": mtime.to_string()});
            std::fs::write(
                path.with_file_name(format!("{}.verified", p.file_name)),
                record.to_string(),
            )
            .unwrap();
        }
        root
    }

    /// The default files a version-3 load with these settings resolves, as [`open_engine`] resolves them: the C-ABI's
    /// cache and wording.
    fn default_files(
        model: Option<&str>,
        codec: Option<&str>,
        models: Models<'_>,
        engines_built: bool,
        fetch: &Recording,
    ) -> Result<binding::DefaultFiles, Fail> {
        let cache = || cache_for(models.cache_dir);
        let models = binding::Models {
            cache: &cache,
            offline: !models.allow_download,
            fetch,
        };
        binding::resolve_defaults(
            &ggtts_models::QWEN3_TTS,
            model.map(PathBuf::from),
            codec.map(PathBuf::from),
            &models,
            engines_built,
            &WORDING,
            &mut |_| {},
        )
    }

    fn resolve(
        root: &std::path::Path,
        model: Option<&str>,
        codec: Option<&str>,
        allow_download: bool,
        fetch: &Recording,
    ) -> Result<binding::DefaultFiles, Fail> {
        let models = Models {
            cache_dir: Some(root.to_str().unwrap()),
            allow_download,
        };
        default_files(model, codec, models, true, fetch)
    }

    /// With no paths, the pinned default files from the cache and the default model's default speaker; a given path
    /// is used as it is, and a given model keeps its own speaker. Nothing is fetched.
    #[test]
    fn the_default_files_and_speaker_come_from_the_cache() {
        let root = prepared_cache("defaults");
        let cache = ggtts_models::Cache::new(root.clone());
        let [talker, codec] = ggtts_models::QWEN3_TTS.files else {
            panic!("two default files")
        };
        let fetch = Recording::default();
        let files = resolve(&root, None, None, false, &fetch).unwrap();
        assert_eq!(
            (files.model, files.codec, files.speaker),
            (cache.path_for(talker), cache.path_for(codec), Some("hk_voice_343"))
        );
        let files = resolve(&root, Some("my-talker.gguf"), None, false, &fetch).unwrap();
        assert_eq!(files.model, PathBuf::from("my-talker.gguf"));
        assert_eq!(files.codec, cache.path_for(codec));
        assert_eq!(files.speaker, None, "a given model keeps its own default speaker");
        let files = resolve(&root, None, Some("my-codec.gguf"), false, &fetch).unwrap();
        assert_eq!(files.model, cache.path_for(talker));
        assert_eq!(files.codec, PathBuf::from("my-codec.gguf"));
        assert_eq!(files.speaker, Some("hk_voice_343"));
        assert!(fetch.0.borrow().is_empty(), "fetched {:?}", fetch.0.borrow());
        let _ = std::fs::remove_dir_all(root);
    }

    /// The options document used by Flutter reaches the shared resolver with
    /// the same offline bit. A recording fetcher plants a detectable network attempt.
    #[test]
    fn document_offline_refuses_missing_default_before_fetch() {
        let root = empty_cache("document-offline");
        let fetch = Recording::default();
        for (offline, expected_calls) in [(true, 0), (false, 1)] {
            let json = format!(r#"{{"load":{{"offline":{offline}}}}}"#);
            let options = Options::from_json(&json).unwrap();
            let models = document_models(&options, Some(root.to_str().unwrap()));
            let result = default_files(None, None, models, true, &fetch);
            assert!(result.is_err());
            assert_eq!(fetch.0.borrow().len(), expected_calls);
        }
        let _ = std::fs::remove_dir_all(root);
    }

    /// Downloading off (the default): a file missing from the cache is an error naming the file and its URL, and
    /// nothing is fetched. Downloading on: the pinned URL is fetched, and its failure is the error.
    #[test]
    fn a_missing_file_is_downloaded_only_when_allowed() {
        let root = empty_cache("offline");
        let fetch = Recording::default();
        let (code, msg) = resolve(&root, None, None, false, &fetch).unwrap_err();
        assert_eq!(code, GGTTS_ERR_ENGINE);
        for p in ggtts_models::QWEN3_TTS.files {
            assert!(msg.contains(p.file_name) && msg.contains(p.url), "{msg}");
        }
        assert!(msg.contains("allow_download"), "{msg}");
        assert!(fetch.0.borrow().is_empty(), "fetched {:?}", fetch.0.borrow());

        let (code, msg) = resolve(&root, None, None, true, &fetch).unwrap_err();
        assert_eq!(code, GGTTS_ERR_ENGINE);
        let talker = &ggtts_models::QWEN3_TTS.files[0];
        assert_eq!(*fetch.0.borrow(), [talker.url.to_string()]);
        assert!(
            msg.contains("no network in this test") && msg.contains(talker.url),
            "{msg}"
        );
        let _ = std::fs::remove_dir_all(root);
    }

    /// #1428: with downloading off, a cache that holds only the release the default updates is refused by naming that one,
    /// beside the missing file and the setting that allows a download.
    #[test]
    fn the_refusal_names_the_older_release_that_is_in_the_cache() {
        let root = prepared_cache_of("older-release", &ggtts_models::QWEN3_TTS_V005);
        let fetch = Recording::default();
        let (code, msg) = resolve(&root, None, None, false, &fetch).unwrap_err();
        assert_eq!(code, GGTTS_ERR_ENGINE);
        assert!(
            msg.starts_with("hk-cantonese-1.7b-v0.0.5 is in the cache and can be loaded now; "),
            "{msg}"
        );
        let talker = &ggtts_models::QWEN3_TTS.files[0];
        assert!(msg.contains(talker.url) && msg.contains("allow_download"), "{msg}");
        assert!(fetch.0.borrow().is_empty(), "fetched {:?}", fetch.0.borrow());
        let _ = std::fs::remove_dir_all(root);
    }

    /// A build without engines looks nothing up and fetches nothing, as ggtts-render.
    #[test]
    fn a_build_without_engines_fetches_nothing() {
        let root = empty_cache("no-engines");
        let fetch = Recording::default();
        let models = Models {
            cache_dir: Some(root.to_str().unwrap()),
            allow_download: true,
        };
        let (code, msg) = default_files(None, None, models, false, &fetch).unwrap_err();
        assert_eq!(code, GGTTS_ERR_ENGINE);
        assert_eq!(
            msg,
            "this build has no qwen3-tts engine (built without the ggml feature)"
        );
        assert!(fetch.0.borrow().is_empty());
        assert!(!root.exists(), "the cache was touched");
    }

    /// A version-2 struct is read up to `instruction` only: whatever follows it in the caller's memory is not a
    /// setting, so it loads only the paths given, on the CPU. A version-3 struct reads every field.
    #[test]
    fn a_version_2_struct_reads_no_version_3_field() {
        #[repr(C)]
        struct V2ThenJunk {
            size: usize,
            speaker: *const c_char,
            instruction: *const c_char,
            junk: [u8; 64],
        }
        let v2 = V2ThenJunk {
            size: GGTTS_SETTINGS_V2_SIZE,
            speaker: c"hk_voice_777".as_ptr(),
            instruction: std::ptr::null(),
            junk: [0xff; 64],
        };
        assert_eq!(GGTTS_SETTINGS_V2_SIZE, 3 * std::mem::size_of::<usize>());
        let s = unsafe { Settings::from_c(&v2 as *const V2ThenJunk as *const GgttsSettings) }.unwrap();
        assert_eq!(s.speaker, Some("hk_voice_777"));
        assert_eq!((s.device, s.models), (None, None));

        let v3 = GgttsSettings {
            size: std::mem::size_of::<GgttsSettings>(),
            speaker: std::ptr::null(),
            instruction: std::ptr::null(),
            device: c"cuda".as_ptr(),
            cache_dir: c"".as_ptr(),
            allow_download: 1,
        };
        let s = unsafe { Settings::from_c(&v3) }.unwrap();
        assert_eq!(s.device, Some("cuda"));
        assert_eq!(
            s.models,
            Some(Models {
                cache_dir: None,
                allow_download: true
            })
        );
        let bad = GgttsSettings {
            allow_download: 2,
            ..v3
        };
        let (code, msg) = unsafe { Settings::from_c(&bad) }.unwrap_err();
        assert_eq!(code, GGTTS_ERR_ARG);
        assert_eq!(msg, "settings.allow_download must be 0 or 1, not 2");
    }
}

#[cfg(test)]
mod cancellation_ffi_tests {
    use super::*;
    use ggtts_core::cancel::{CancelOutcome, CancelSignal};
    use ggtts_core::engine::{ChunkRequest, Engine, EngineError, EngineInfo, Generated, Pcm};
    use ggtts_core::profile::Profile;
    use std::sync::mpsc;
    use std::time::Duration;

    struct Blocking {
        inner: ggtts_fake::FakeEngine,
        started: mpsc::Sender<()>,
        first: bool,
    }

    impl Engine for Blocking {
        fn info(&self) -> &EngineInfo {
            self.inner.info()
        }
        fn profile(&self) -> &Profile {
            self.inner.profile()
        }
        fn generate(&mut self, req: &ChunkRequest<'_>) -> Result<Generated, EngineError> {
            self.inner.generate(req)
        }
        fn decode(&mut self, req: &ggtts_core::engine::DecodeRequest<'_>) -> Result<Pcm, EngineError> {
            self.inner.decode(req)
        }
        fn supports_cancellation(&self) -> bool {
            true
        }
        fn generate_cancellable(
            &mut self,
            req: &ChunkRequest<'_>,
            signal: &CancelSignal,
        ) -> Result<CancelOutcome<Generated>, EngineError> {
            if self.first {
                self.first = false;
                self.started.send(()).unwrap();
                let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
                while !signal.is_cancelled() && std::time::Instant::now() < deadline {
                    std::thread::yield_now();
                }
                if !signal.is_cancelled() {
                    return Err(EngineError("test cancellation timed out".into()));
                }
                Ok(CancelOutcome::Stopped)
            } else {
                self.inner.generate(req).map(CancelOutcome::Completed)
            }
        }
    }

    extern "C" fn accept(_: *mut c_void, _: *const f32, _: usize, _: u32) -> i32 {
        0
    }

    #[derive(Default)]
    struct EvidenceCapture {
        pieces: Vec<(usize, usize, usize, usize, u32, String)>,
        samples: Vec<f32>,
        cancel_on_first: Option<u64>,
    }

    extern "C" fn capture_evidence(user: *mut c_void, evidence: *const StreamEvidence) -> i32 {
        let capture = unsafe { &mut *(user as *mut EvidenceCapture) };
        let piece = unsafe { &*evidence };
        let text = unsafe { std::slice::from_raw_parts(piece.text, piece.text_len) };
        capture.pieces.push((
            piece.chunk,
            piece.start,
            piece.speech_end,
            piece.len,
            piece.rate,
            String::from_utf8_lossy(text).into_owned(),
        ));
        capture
            .samples
            .extend_from_slice(unsafe { std::slice::from_raw_parts(piece.samples, piece.len) });
        if let Some(token) = capture.cancel_on_first.take() {
            ggtts_cancel_signal(token);
        }
        0
    }

    extern "C" fn capture_plain(user: *mut c_void, samples: *const f32, len: usize, _rate: u32) -> i32 {
        let capture = unsafe { &mut *(user as *mut Vec<f32>) };
        capture.extend_from_slice(unsafe { std::slice::from_raw_parts(samples, len) });
        0
    }

    struct CancelOnPiece {
        token: u64,
        pieces: Vec<usize>,
        samples: Vec<f32>,
    }

    extern "C" fn cancel_on_first_piece(user: *mut c_void, samples: *const f32, len: usize, _rate: u32) -> i32 {
        let capture = unsafe { &mut *(user as *mut CancelOnPiece) };
        capture.pieces.push(len);
        capture
            .samples
            .extend_from_slice(unsafe { std::slice::from_raw_parts(samples, len) });
        if capture.pieces.len() == 1 {
            assert_eq!(ggtts_cancel_signal(capture.token), GGTTS_OK);
        }
        0
    }

    extern "C" fn capture_timing_json(user: *mut c_void, event_json: *const c_char) -> i32 {
        let events = unsafe { &mut *(user as *mut Vec<serde_json::Value>) };
        events.push(serde_json::from_slice(unsafe { CStr::from_ptr(event_json) }.to_bytes()).unwrap());
        0
    }

    extern "C" fn refuse_first_timing_json(user: *mut c_void, event_json: *const c_char) -> i32 {
        let events = unsafe { &mut *(user as *mut Vec<serde_json::Value>) };
        events.push(serde_json::from_slice(unsafe { CStr::from_ptr(event_json) }.to_bytes()).unwrap());
        1
    }

    fn cancellable_fake_handle() -> u64 {
        let (started, _waiting) = mpsc::channel();
        register(
            &Options::default(),
            Held::checked(
                Box::new(Blocking {
                    inner: ggtts_fake::FakeEngine::default(),
                    started,
                    first: false,
                }),
                None,
            ),
        )
    }

    extern "C" fn cancel_on_plan_progress(user: *mut c_void, kind: u32, count: u64, _: u64, rate: u32) {
        assert_eq!(kind, 0);
        assert!(count > 0);
        assert_eq!(rate, 0);
        assert_eq!(ggtts_cancel_signal(unsafe { *user.cast::<u64>() }), GGTTS_OK);
    }

    #[test]
    fn progress_can_cancel_before_the_first_pcm_with_timing_enabled() {
        let handle = cancellable_fake_handle();
        let text = CString::new("First sentence. Second sentence.").unwrap();
        let options = CString::new(r#"{"output":{"stream":"raw"}}"#).unwrap();
        let mut token = 0;
        assert_eq!(unsafe { ggtts_cancel_new(&mut token) }, GGTTS_OK);
        let mut audio = CancelOnPiece {
            token,
            pieces: Vec::new(),
            samples: Vec::new(),
        };
        let mut events: Vec<serde_json::Value> = Vec::new();
        let status = unsafe {
            ggtts_render_opts_progress_cancellable(
                handle,
                text.as_ptr(),
                options.as_ptr(),
                token,
                Some(capture_timing_json),
                (&mut events as *mut Vec<_>).cast(),
                Some(cancel_on_first_piece),
                (&mut audio as *mut CancelOnPiece).cast(),
                Some(cancel_on_plan_progress),
                (&mut token as *mut u64).cast(),
            )
        };
        assert_eq!(status, GGTTS_ERR_STOPPED);
        assert!(audio.pieces.is_empty());
        assert_eq!(events.len(), 2);
        assert_eq!(events[0]["ev"], "read_start");
        assert_eq!(events[1]["status"], "cancelled");
        assert_eq!(events[1]["delivered_samples"], 0);
        assert_eq!(ggtts_cancel_free(token), GGTTS_OK);
        assert_eq!(ggtts_free(handle), GGTTS_OK);
    }

    #[test]
    fn timing_observation_preserves_pcm_and_cancellation_after_a_delivered_piece() {
        let text = CString::new("First sentence. Second sentence.").unwrap();
        let raw = CString::new(r#"{"output":{"stream":"raw"}}"#).unwrap();

        let plain_handle = cancellable_fake_handle();
        let mut plain_token = 0;
        assert_eq!(unsafe { ggtts_cancel_new(&mut plain_token) }, GGTTS_OK);
        let mut plain = CancelOnPiece {
            token: plain_token,
            pieces: Vec::new(),
            samples: Vec::new(),
        };
        let plain_code = unsafe {
            ggtts_render_opts_cancellable(
                plain_handle,
                text.as_ptr(),
                raw.as_ptr(),
                plain_token,
                Some(cancel_on_first_piece),
                &mut plain as *mut CancelOnPiece as *mut c_void,
            )
        };
        let plain_error = last_error();

        let traced_handle = cancellable_fake_handle();
        let mut traced_token = 0;
        assert_eq!(unsafe { ggtts_cancel_new(&mut traced_token) }, GGTTS_OK);
        let mut traced = CancelOnPiece {
            token: traced_token,
            pieces: Vec::new(),
            samples: Vec::new(),
        };
        let mut events: Vec<serde_json::Value> = Vec::new();
        let traced_code = unsafe {
            ggtts_render_opts_timing_cancellable(
                traced_handle,
                text.as_ptr(),
                raw.as_ptr(),
                traced_token,
                Some(capture_timing_json),
                &mut events as *mut _ as *mut c_void,
                Some(cancel_on_first_piece),
                &mut traced as *mut CancelOnPiece as *mut c_void,
            )
        };
        let traced_error = last_error();

        assert_eq!(plain_code, GGTTS_ERR_STOPPED);
        assert_eq!(traced_code, plain_code);
        assert_eq!(traced_error, plain_error);
        assert_eq!(traced.pieces, plain.pieces);
        assert_eq!(traced.samples, plain.samples);
        assert_eq!(traced.pieces.len(), 1);
        assert_eq!(events.first().unwrap()["ev"], "read_start");
        assert_eq!(events.last().unwrap()["ev"], "read_end");
        assert_eq!(events.last().unwrap()["status"], "cancelled");
        assert_eq!(events.last().unwrap()["delivered_samples"], traced.samples.len());
        let stages = events.iter().filter(|e| e["ev"] == "piece_stage").collect::<Vec<_>>();
        assert_eq!(stages.len(), 2);
        assert_eq!(stages[0]["stage"], "delivery");
        assert_eq!(stages[1]["stage"], "callback");
        assert!(stages
            .iter()
            .all(|stage| stage["order"] == 0 && stage["piece_id"] == "0"));
        assert_eq!(stages[0]["offset_ms"], stages[1]["offset_ms"]);
        assert!(stages[1]["duration_ms"].as_u64().is_some());
        assert!(!events
            .iter()
            .any(|e| e["ev"] == "piece_plan" || e["ev"] == "piece_delivery"));

        // A callback refusal while reporting a cancellation terminal stops subsequent notifications.
        let refused_handle = cancellable_fake_handle();
        let mut refused_token = 0;
        assert_eq!(unsafe { ggtts_cancel_new(&mut refused_token) }, GGTTS_OK);
        let mut refused = CancelOnPiece {
            token: refused_token,
            pieces: Vec::new(),
            samples: Vec::new(),
        };
        let mut refused_events: Vec<serde_json::Value> = Vec::new();
        let refused_code = unsafe {
            ggtts_render_opts_timing_cancellable(
                refused_handle,
                text.as_ptr(),
                raw.as_ptr(),
                refused_token,
                Some(refuse_first_timing_json),
                &mut refused_events as *mut _ as *mut c_void,
                Some(cancel_on_first_piece),
                &mut refused as *mut CancelOnPiece as *mut c_void,
            )
        };
        assert_eq!(refused_code, plain_code);
        assert_eq!(last_error(), plain_error);
        assert_eq!(refused.pieces, plain.pieces);
        assert_eq!(refused.samples, plain.samples);
        assert_eq!(refused_events.len(), 1);
        assert_eq!(refused_events[0]["ev"], "read_start");
        assert_eq!(ggtts_cancel_free(refused_token), GGTTS_OK);
        assert_eq!(ggtts_free(refused_handle), GGTTS_OK);

        assert_eq!(ggtts_cancel_free(plain_token), GGTTS_OK);
        assert_eq!(ggtts_cancel_free(traced_token), GGTTS_OK);
        assert_eq!(ggtts_free(plain_handle), GGTTS_OK);
        assert_eq!(ggtts_free(traced_handle), GGTTS_OK);
    }

    #[test]
    fn ffi_signal_interrupts_busy_generation_and_next_render_is_independent() {
        let (started, waiting) = mpsc::channel();
        let handle = register(
            &Options::default(),
            Held::checked(
                Box::new(Blocking {
                    inner: ggtts_fake::FakeEngine::default(),
                    started,
                    first: true,
                }),
                None,
            ),
        );
        let mut statement = std::ptr::null_mut();
        assert_eq!(unsafe { ggtts_capabilities(handle, &mut statement) }, GGTTS_OK);
        let json: serde_json::Value =
            serde_json::from_str(unsafe { CStr::from_ptr(statement) }.to_str().unwrap()).unwrap();
        assert_eq!(json["cancellable"], true);
        unsafe { ggtts_string_free(statement) };
        let mut token = 0;
        assert_eq!(unsafe { ggtts_cancel_new(&mut token) }, GGTTS_OK);
        let worker = std::thread::spawn(move || {
            let text = CString::new("test.").unwrap();
            unsafe {
                ggtts_render_opts_cancellable(
                    handle,
                    text.as_ptr(),
                    std::ptr::null(),
                    token,
                    Some(accept),
                    std::ptr::null_mut(),
                )
            }
        });
        waiting
            .recv_timeout(Duration::from_secs(5))
            .expect("render did not start");
        assert_eq!(ggtts_cancel_signal(token), GGTTS_OK);
        assert_eq!(ggtts_cancel_free(token), GGTTS_OK);
        assert_eq!(worker.join().unwrap(), GGTTS_ERR_STOPPED);

        let mut next = 0;
        assert_eq!(unsafe { ggtts_cancel_new(&mut next) }, GGTTS_OK);
        assert_ne!(token, next);
        let text = CString::new("test.").unwrap();
        assert_eq!(
            unsafe {
                ggtts_render_opts_cancellable(
                    handle,
                    text.as_ptr(),
                    std::ptr::null(),
                    next,
                    Some(accept),
                    std::ptr::null_mut(),
                )
            },
            GGTTS_OK
        );
        assert_eq!(ggtts_cancel_free(next), GGTTS_OK);
        assert_eq!(ggtts_free(handle), GGTTS_OK);
    }

    #[test]
    fn cancellable_evidence_stops_in_generation_and_at_a_callback_then_retries() {
        let (started, waiting) = mpsc::channel();
        let handle = register(
            &Options::default(),
            Held::checked(
                Box::new(Blocking {
                    inner: ggtts_fake::FakeEngine::default(),
                    started,
                    first: true,
                }),
                None,
            ),
        );
        let mut token = 0;
        assert_eq!(unsafe { ggtts_cancel_new(&mut token) }, GGTTS_OK);
        let worker = std::thread::spawn(move || {
            let text =
                CString::new("First sentence has a few more words.\nAnother sentence follows after it.").unwrap();
            let mut capture = EvidenceCapture::default();
            let result = unsafe {
                ggtts_render_document_evidence_cancellable(
                    handle,
                    text.as_ptr(),
                    std::ptr::null(),
                    token,
                    Some(capture_evidence),
                    &mut capture as *mut _ as *mut c_void,
                )
            };
            (result, capture)
        });
        waiting
            .recv_timeout(Duration::from_secs(5))
            .expect("render did not start");
        assert_eq!(ggtts_cancel_signal(token), GGTTS_OK);
        assert_eq!(ggtts_cancel_free(token), GGTTS_OK);
        let (result, capture) = worker.join().unwrap();
        assert_eq!(result, GGTTS_ERR_STOPPED);
        assert!(capture.pieces.is_empty());

        let mut next = 0;
        assert_eq!(unsafe { ggtts_cancel_new(&mut next) }, GGTTS_OK);
        let text = CString::new("First sentence has a few more words.\nAnother sentence follows after it.").unwrap();
        let mut capture = EvidenceCapture::default();
        assert_eq!(
            unsafe {
                ggtts_render_document_evidence_cancellable(
                    handle,
                    text.as_ptr(),
                    std::ptr::null(),
                    next,
                    Some(capture_evidence),
                    &mut capture as *mut _ as *mut c_void,
                )
            },
            GGTTS_OK
        );
        assert!(capture.pieces.len() >= 2);
        assert_eq!(capture.pieces[0].0, 0);
        assert_eq!(capture.pieces[0].1, 0);
        let mut end = 0;
        for (index, piece) in capture.pieces.iter().enumerate() {
            assert_eq!(piece.0, index);
            assert_eq!(piece.1, end);
            assert!(piece.2 >= piece.1 && piece.2 <= piece.1 + piece.3);
            assert!(piece.4 > 0 && !piece.5.is_empty());
            end += piece.3;
        }
        assert_eq!(end, capture.samples.len());
        assert_eq!(ggtts_cancel_free(next), GGTTS_OK);

        // The fake engine tracks distinct chunk texts when choosing amplitudes, so use a fresh engine for parity.
        let (unused_sender, _) = mpsc::channel();
        let plain_handle = register(
            &Options::default(),
            Held::checked(
                Box::new(Blocking {
                    inner: ggtts_fake::FakeEngine::default(),
                    started: unused_sender,
                    first: false,
                }),
                None,
            ),
        );
        let mut plain_token = 0;
        assert_eq!(unsafe { ggtts_cancel_new(&mut plain_token) }, GGTTS_OK);
        let mut plain = Vec::<f32>::new();
        assert_eq!(
            unsafe {
                ggtts_render_opts_cancellable(
                    plain_handle,
                    text.as_ptr(),
                    std::ptr::null(),
                    plain_token,
                    Some(capture_plain),
                    &mut plain as *mut _ as *mut c_void,
                )
            },
            GGTTS_OK
        );
        assert_eq!(capture.samples.len(), plain.len());
        assert!(
            capture.samples.iter().zip(&plain).all(|(a, b)| a == b),
            "evidence must not alter the delivered audio"
        );
        assert_eq!(ggtts_cancel_free(plain_token), GGTTS_OK);
        assert_eq!(ggtts_free(plain_handle), GGTTS_OK);

        let mut during_callback = 0;
        assert_eq!(unsafe { ggtts_cancel_new(&mut during_callback) }, GGTTS_OK);
        let mut stopped = EvidenceCapture {
            cancel_on_first: Some(during_callback),
            ..Default::default()
        };
        assert_eq!(
            unsafe {
                ggtts_render_document_evidence_cancellable(
                    handle,
                    text.as_ptr(),
                    std::ptr::null(),
                    during_callback,
                    Some(capture_evidence),
                    &mut stopped as *mut _ as *mut c_void,
                )
            },
            GGTTS_ERR_STOPPED
        );
        assert_eq!(stopped.pieces.len(), 1);
        assert_eq!(ggtts_cancel_free(during_callback), GGTTS_OK);
        assert_eq!(ggtts_free(handle), GGTTS_OK);
    }
    #[derive(Default)]
    struct Boundaries {
        records: Vec<(u32, u32, usize, usize, usize, Vec<u8>)>,
        speech_ends: Vec<(usize, usize)>,
        samples: usize,
        audio: Vec<f32>,
        stop_on_pcm: bool,
    }
    extern "C" fn record_boundary(user: *mut c_void, e: *const BoundaryEvent) -> i32 {
        let c = unsafe { &mut *(user as *mut Boundaries) };
        let e = unsafe { &*e };
        let text = unsafe { std::slice::from_raw_parts(e.text, e.text_len) }.to_vec();
        c.records.push((e.kind, e.flags, e.chunk, e.start, e.len, text));
        if e.kind == 1 {
            c.speech_ends.push((e.speech_end, e.start));
        }
        if e.kind == 0 {
            c.samples += e.len;
            c.audio
                .extend_from_slice(unsafe { std::slice::from_raw_parts(e.samples, e.len) });
        }
        i32::from(c.stop_on_pcm && e.kind == 0)
    }

    /// #1399 AC3: a chunk whose kept draw is silent completes with the not-spoken flag (16) in the C stream, and one
    /// spoken completes without it. The fake engine declares the VoxCPM profile, which redraws a silent draw twice;
    /// planted silent on every draw, the chunk keeps its last draw.
    #[test]
    fn boundary_completion_flags_a_chunk_that_was_not_spoken() {
        let text = "一二三四。";
        let flags_for = |seconds: f64| {
            let script = std::collections::HashMap::from([(text.to_string(), vec![seconds])]);
            let fake = ggtts_fake::FakeEngine::with_profile(
                ggtts_core::engines::VOXCPM_PROFILE,
                script,
                std::collections::HashMap::new(),
            );
            let (started, _waiting) = mpsc::channel();
            let engine = Blocking {
                inner: fake,
                started,
                first: false,
            };
            let handle = register(&Options::default(), Held::checked(Box::new(engine), None));
            let mut token = 0;
            assert_eq!(unsafe { ggtts_cancel_new(&mut token) }, GGTTS_OK);
            let input = CString::new(text).unwrap();
            let raw = CString::new(r#"{"output":{"stream":"raw"}}"#).unwrap();
            let mut c = Boundaries::default();
            assert_eq!(
                unsafe {
                    ggtts_render_opts_boundaries_cancellable(
                        handle,
                        input.as_ptr(),
                        raw.as_ptr(),
                        token,
                        Some(record_boundary),
                        (&mut c as *mut Boundaries).cast(),
                    )
                },
                GGTTS_OK
            );
            assert_eq!(ggtts_cancel_free(token), GGTTS_OK);
            assert_eq!(ggtts_free(handle), GGTTS_OK);
            c.records.iter().filter(|r| r.0 == 1).map(|r| r.1).collect::<Vec<u32>>()
        };
        let silent = flags_for(0.1);
        assert_eq!(silent.len(), 1);
        assert_ne!(silent[0] & 16, 0, "a silent kept draw is flagged: {silent:?}");
        let spoken = flags_for(1.2);
        assert_eq!(spoken.len(), 1);
        assert_eq!(spoken[0] & 16, 0, "a spoken chunk is not flagged: {spoken:?}");
    }

    extern "C" fn collect_plain_audio(user: *mut c_void, samples: *const f32, len: usize, _rate: u32) -> i32 {
        let out = unsafe { &mut *(user as *mut Vec<f32>) };
        out.extend_from_slice(unsafe { std::slice::from_raw_parts(samples, len) });
        0
    }

    #[test]
    fn boundary_stream_orders_pcm_and_planned_ends_and_refuses_levelled() {
        let (started, _waiting) = mpsc::channel();
        let handle = register(
            &Options::default(),
            Held::checked(
                Box::new(Blocking {
                    inner: ggtts_fake::FakeEngine::default(),
                    started,
                    first: false,
                }),
                None,
            ),
        );
        let mut token = 0;
        assert_eq!(unsafe { ggtts_cancel_new(&mut token) }, GGTTS_OK);
        let text = CString::new("first sentence. second sentence. third sentence.").unwrap();
        let raw =
            CString::new(r#"{"output":{"stream":"raw"},"render":{"chunk_ceiling":12,"split_at_sentence_end":true}}"#)
                .unwrap();
        let mut c = Boundaries::default();
        assert_eq!(
            unsafe {
                ggtts_render_opts_boundaries_cancellable(
                    handle,
                    text.as_ptr(),
                    raw.as_ptr(),
                    token,
                    Some(record_boundary),
                    (&mut c as *mut Boundaries).cast(),
                )
            },
            GGTTS_OK
        );
        assert!(c.records.iter().filter(|r| r.0 == 1).count() > 1);
        let mut offset = 0;
        let mut completed = 0;
        for (kind, _flags, chunk, start, len, text) in &c.records {
            assert!(!text.is_empty());
            assert_eq!(*chunk, completed);
            if *kind == 0 {
                assert_eq!(*start, offset);
                offset += len;
            } else {
                assert_eq!(*start, offset);
                completed += 1;
            }
        }
        assert_eq!(offset, c.samples);
        assert!(c.speech_ends.iter().all(|(speech_end, end)| speech_end <= end));
        assert!(c.speech_ends.iter().any(|(speech_end, end)| speech_end < end));
        assert_eq!(c.speech_ends.last().unwrap().0, c.speech_ends.last().unwrap().1);
        // FakeEngine keeps per-text state, so compare fresh equivalent engines.
        let (other_started, _other_waiting) = mpsc::channel();
        let other_handle = register(
            &Options::default(),
            Held::checked(
                Box::new(Blocking {
                    inner: ggtts_fake::FakeEngine::default(),
                    started: other_started,
                    first: false,
                }),
                None,
            ),
        );
        let mut legacy = Vec::<f32>::new();
        assert_eq!(
            unsafe {
                ggtts_render_opts_cancellable(
                    other_handle,
                    text.as_ptr(),
                    raw.as_ptr(),
                    token,
                    Some(collect_plain_audio),
                    (&mut legacy as *mut Vec<f32>).cast(),
                )
            },
            GGTTS_OK
        );
        assert_eq!(c.audio.len(), legacy.len(), "PCM length differs");
        let mismatch = c.audio.iter().zip(&legacy).position(|(a, b)| a != b);
        assert!(mismatch.is_none(), "PCM differs at {mismatch:?}");
        assert_eq!(ggtts_free(other_handle), GGTTS_OK);
        assert_ne!(c.records.last().unwrap().1 & 8, 0);
        let levelled = CString::new(r#"{"output":{"stream":"levelled"}}"#).unwrap();
        let count = c.records.len();
        assert_eq!(
            unsafe {
                ggtts_render_opts_boundaries_cancellable(
                    handle,
                    text.as_ptr(),
                    levelled.as_ptr(),
                    token,
                    Some(record_boundary),
                    (&mut c as *mut Boundaries).cast(),
                )
            },
            GGTTS_ERR_ARG
        );
        assert_eq!(c.records.len(), count);
        let mut stop = Boundaries {
            stop_on_pcm: true,
            ..Boundaries::default()
        };
        assert_eq!(
            unsafe {
                ggtts_render_opts_boundaries_cancellable(
                    handle,
                    text.as_ptr(),
                    raw.as_ptr(),
                    token,
                    Some(record_boundary),
                    (&mut stop as *mut Boundaries).cast(),
                )
            },
            GGTTS_ERR_STOPPED
        );
        assert_eq!(stop.records.len(), 1);
        assert_eq!(ggtts_cancel_free(token), GGTTS_OK);
        assert_eq!(ggtts_free(handle), GGTTS_OK);
    }

    #[test]
    fn boundary_stream_stop_during_generation_has_no_events() {
        let (started, waiting) = mpsc::channel();
        let handle = register(
            &Options::default(),
            Held::checked(
                Box::new(Blocking {
                    inner: ggtts_fake::FakeEngine::default(),
                    started,
                    first: true,
                }),
                None,
            ),
        );
        let mut token = 0;
        assert_eq!(unsafe { ggtts_cancel_new(&mut token) }, GGTTS_OK);
        let worker = std::thread::spawn(move || {
            let text = CString::new("test.").unwrap();
            let raw = CString::new(r#"{"output":{"stream":"raw"}}"#).unwrap();
            let mut capture = Boundaries::default();
            let rc = unsafe {
                ggtts_render_opts_boundaries_cancellable(
                    handle,
                    text.as_ptr(),
                    raw.as_ptr(),
                    token,
                    Some(record_boundary),
                    (&mut capture as *mut Boundaries).cast(),
                )
            };
            (rc, capture.records.len())
        });
        waiting
            .recv_timeout(Duration::from_secs(5))
            .expect("render did not start");
        assert_eq!(ggtts_cancel_signal(token), GGTTS_OK);
        assert_eq!(worker.join().unwrap(), (GGTTS_ERR_STOPPED, 0));
        assert_eq!(ggtts_cancel_free(token), GGTTS_OK);
        assert_eq!(ggtts_free(handle), GGTTS_OK);
    }

    #[test]
    fn boundary_stream_refuses_bad_arguments_before_callback() {
        let (started, _waiting) = mpsc::channel();
        let handle = register(
            &Options::default(),
            Held::checked(
                Box::new(Blocking {
                    inner: ggtts_fake::FakeEngine::default(),
                    started,
                    first: false,
                }),
                None,
            ),
        );
        let text = CString::new("test.").unwrap();
        let malformed = CString::new("{").unwrap();
        let raw = CString::new(r#"{"output":{"stream":"raw"}}"#).unwrap();
        let mut token = 0;
        assert_eq!(unsafe { ggtts_cancel_new(&mut token) }, GGTTS_OK);
        let mut c = Boundaries::default();
        let user = (&mut c as *mut Boundaries).cast();
        assert_eq!(
            unsafe {
                ggtts_render_opts_boundaries_cancellable(
                    handle,
                    text.as_ptr(),
                    malformed.as_ptr(),
                    token,
                    Some(record_boundary),
                    user,
                )
            },
            GGTTS_ERR_ARG
        );
        assert_eq!(
            unsafe {
                ggtts_render_opts_boundaries_cancellable(
                    handle,
                    text.as_ptr(),
                    raw.as_ptr(),
                    0,
                    Some(record_boundary),
                    user,
                )
            },
            GGTTS_ERR_HANDLE
        );
        assert_eq!(
            unsafe { ggtts_render_opts_boundaries_cancellable(handle, text.as_ptr(), raw.as_ptr(), token, None, user) },
            GGTTS_ERR_ARG
        );
        assert!(c.records.is_empty());
        assert_eq!(ggtts_cancel_free(token), GGTTS_OK);
        assert_eq!(ggtts_free(handle), GGTTS_OK);
    }

    struct BlockedSink {
        entered: mpsc::Sender<()>,
        proceed: mpsc::Receiver<()>,
        calls: usize,
    }
    extern "C" fn blocked_boundary(user: *mut c_void, _e: *const BoundaryEvent) -> i32 {
        let c = unsafe { &mut *(user as *mut BlockedSink) };
        c.calls += 1;
        if c.calls == 1 {
            let _ = c.entered.send(());
            let _ = c.proceed.recv_timeout(Duration::from_secs(5));
        }
        0
    }

    #[test]
    fn boundary_stream_stop_while_callback_blocked_suppresses_completion() {
        let (started, _) = mpsc::channel();
        let handle = register(
            &Options::default(),
            Held::checked(
                Box::new(Blocking {
                    inner: ggtts_fake::FakeEngine::default(),
                    started,
                    first: false,
                }),
                None,
            ),
        );
        let mut token = 0;
        assert_eq!(unsafe { ggtts_cancel_new(&mut token) }, GGTTS_OK);
        let (entered_tx, entered_rx) = mpsc::channel();
        let (proceed_tx, proceed_rx) = mpsc::channel();
        let worker = std::thread::spawn(move || {
            let text = CString::new("test.").unwrap();
            let raw = CString::new(r#"{"output":{"stream":"raw"}}"#).unwrap();
            let mut capture = BlockedSink {
                entered: entered_tx,
                proceed: proceed_rx,
                calls: 0,
            };
            let rc = unsafe {
                ggtts_render_opts_boundaries_cancellable(
                    handle,
                    text.as_ptr(),
                    raw.as_ptr(),
                    token,
                    Some(blocked_boundary),
                    (&mut capture as *mut BlockedSink).cast(),
                )
            };
            (rc, capture.calls)
        });
        entered_rx
            .recv_timeout(Duration::from_secs(5))
            .expect("callback did not start");
        assert_eq!(ggtts_cancel_signal(token), GGTTS_OK);
        proceed_tx.send(()).unwrap();
        assert_eq!(worker.join().unwrap(), (GGTTS_ERR_STOPPED, 1));
        assert_eq!(ggtts_cancel_free(token), GGTTS_OK);
        assert_eq!(ggtts_free(handle), GGTTS_OK);
    }
}

#[cfg(test)]
mod load_progress_tests {
    use super::*;
    use std::ffi::CString;

    unsafe extern "C" fn notice(_message: *const c_char, context: *mut c_void) {
        unsafe { *(context as *mut usize) += 1 };
    }

    unsafe extern "C" fn collect(message: *const c_char, context: *mut c_void) {
        let messages = unsafe { &mut *(context as *mut Vec<String>) };
        messages.push(unsafe { CStr::from_ptr(message) }.to_str().unwrap().to_owned());
    }

    #[test]
    fn actual_downloader_progress_reaches_c_callback() {
        struct Slow;
        struct SlowReader(bool);
        impl std::io::Read for SlowReader {
            fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
                if self.0 {
                    return Ok(0);
                }
                std::thread::sleep(ggtts_models::PROGRESS_EVERY + std::time::Duration::from_millis(100));
                self.0 = true;
                buf[0] = b'a';
                Ok(1)
            }
        }
        impl ggtts_models::Fetch for Slow {
            fn open(&self, _url: &str) -> Result<Box<dyn std::io::Read>, String> {
                Ok(Box::new(SlowReader(false)))
            }
        }
        let root = std::env::temp_dir().join(format!("ggtts-progress-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let cache = ggtts_models::Cache::new(root.clone());
        let pin = ggtts_models::Pinned {
            role: "model",
            file_name: "model.gguf",
            url: "https://example.invalid/model",
            size: 1,
            sha256: "ca978112ca1bbdcafac231b39a23dc4da786eff8147c4e72b9807785afee48bb",
            licence: "test",
        };
        let mut messages = Vec::<String>::new();
        let context = (&mut messages as *mut Vec<String>).cast();
        let mut report = |message: &str| forward_load_notice(Some(collect), context, message);
        cache.download(&pin, &Slow, &mut report).unwrap();
        assert!(
            messages.iter().any(|message| message.contains("(100%)")),
            "{messages:?}"
        );
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn cancellation_during_blocked_read_cleans_partial_and_retry_works() {
        use ggtts_models::Fetch;
        use std::sync::mpsc;
        use std::thread;
        use std::time::Duration;

        struct GateFetch {
            entered: mpsc::Sender<()>,
            release: std::sync::Mutex<mpsc::Receiver<()>>,
        }
        struct GateReader {
            entered: mpsc::Sender<()>,
            release: mpsc::Receiver<()>,
            done: bool,
        }
        impl std::io::Read for GateReader {
            fn read(&mut self, b: &mut [u8]) -> std::io::Result<usize> {
                if self.done {
                    return Ok(0);
                }
                self.entered.send(()).unwrap();
                self.release.recv_timeout(Duration::from_secs(3)).unwrap();
                self.done = true;
                b[0] = b'a';
                Ok(1)
            }
        }
        impl Fetch for GateFetch {
            fn open(&self, _: &str) -> Result<Box<dyn std::io::Read>, String> {
                let (_, dummy) = mpsc::channel();
                let receiver = std::mem::replace(&mut *self.release.lock().unwrap(), dummy);
                Ok(Box::new(GateReader {
                    entered: self.entered.clone(),
                    release: receiver,
                    done: false,
                }))
            }
        }
        struct Fast;
        impl Fetch for Fast {
            fn open(&self, _: &str) -> Result<Box<dyn std::io::Read>, String> {
                Ok(Box::new(std::io::Cursor::new(vec![b'a'])))
            }
        }
        let root = std::env::temp_dir().join(format!("ggtts-cancel-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let pin = ggtts_models::Pinned {
            role: "model",
            file_name: "model.gguf",
            url: "https://example.invalid/model",
            size: 1,
            sha256: "ca978112ca1bbdcafac231b39a23dc4da786eff8147c4e72b9807785afee48bb",
            licence: "test",
        };
        let signal = ggtts_core::cancel::CancelSignal::new();
        let worker_signal = signal.clone();
        let (entered, seen) = mpsc::channel();
        let (release, resume) = mpsc::channel();
        let worker_root = root.clone();
        let worker = thread::spawn(move || {
            let cache = ggtts_models::Cache::new(worker_root);
            let source = GateFetch {
                entered,
                release: std::sync::Mutex::new(resume),
            };
            let fetch = LoadFetch {
                inner: &source,
                signal: Some(&worker_signal),
            };
            cache.download(&pin, &fetch, &mut |_| {})
        });
        seen.recv_timeout(Duration::from_secs(3)).unwrap();
        signal.cancel();
        release.send(()).unwrap();
        assert!(worker.join().unwrap().is_err());
        let cache = ggtts_models::Cache::new(root.clone());
        assert!(!cache.path_for(&pin).exists());
        assert_eq!(
            std::fs::read_dir(cache.path_for(&pin).parent().unwrap())
                .unwrap()
                .count(),
            0
        );
        let fresh = ggtts_core::cancel::CancelSignal::new();
        let fetch = LoadFetch {
            inner: &Fast,
            signal: Some(&fresh),
        };
        assert!(cache.download(&pin, &fetch, &mut |_| {}).unwrap().is_file());
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn cancelled_load_never_publishes_handle_and_new_token_works() {
        let mut token = 0;
        assert_eq!(unsafe { ggtts_cancel_new(&mut token) }, GGTTS_OK);
        assert_eq!(ggtts_cancel_signal(token), GGTTS_OK);
        let input = CString::new(r#"{"load":{"engine":"fake"}}"#).unwrap();
        let mut handle = 42;
        assert_eq!(
            unsafe { ggtts_load_opts_cancellable(input.as_ptr(), &mut handle, token, None, std::ptr::null_mut()) },
            GGTTS_ERR_STOPPED
        );
        assert_eq!(handle, 42);
        assert_eq!(ggtts_cancel_free(token), GGTTS_OK);
        let mut fresh = 0;
        assert_eq!(unsafe { ggtts_cancel_new(&mut fresh) }, GGTTS_OK);
        assert_eq!(
            unsafe { ggtts_load_opts_cancellable(input.as_ptr(), &mut handle, fresh, None, std::ptr::null_mut()) },
            GGTTS_OK
        );
        assert_eq!(ggtts_free(handle), GGTTS_OK);
        assert_eq!(ggtts_cancel_free(fresh), GGTTS_OK);
    }

    #[test]
    fn fake_load_with_progress_preserves_success_and_error() {
        let input = CString::new(r#"{"load":{"engine":"fake"}}"#).unwrap();
        let mut handle = 0;
        let mut calls = 0usize;
        let rc = unsafe {
            ggtts_load_opts_with_progress(
                input.as_ptr(),
                &mut handle,
                Some(notice),
                (&mut calls as *mut usize).cast(),
            )
        };
        assert_eq!(rc, GGTTS_OK);
        assert_ne!(handle, 0);
        assert_eq!(calls, 0);
        assert_eq!(ggtts_free(handle), GGTTS_OK);
        let invalid = CString::new(r#"{"load":{"unknown":1}}"#).unwrap();
        let mut untouched = 42;
        let rc = unsafe {
            ggtts_load_opts_with_progress(
                invalid.as_ptr(),
                &mut untouched,
                Some(notice),
                (&mut calls as *mut usize).cast(),
            )
        };
        assert_eq!(rc, GGTTS_ERR_ARG);
        assert_eq!(untouched, 42);
        assert_eq!(calls, 0);
    }
}

#[cfg(test)]
mod book_inspect_input_tests {
    use super::*;
    #[test]
    fn serialization_refuses_output_over_the_limit() {
        let mut out = LimitedBookOutput::<8>(Vec::new());
        assert!(serde_json::to_writer(&mut out, &"123456789").is_err());
        assert!(out.0.len() <= 8);
    }

    #[test]
    fn cancellation_during_input_is_observed_without_returning_partial_bytes() {
        struct CancelOnRead(ggtts_core::cancel::CancelSignal);
        impl std::io::Read for CancelOnRead {
            fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
                self.0.cancel();
                buffer[0] = 7;
                Ok(1)
            }
        }
        let signal = ggtts_core::cancel::CancelSignal::new();
        let result = read_book_input(&mut CancelOnRead(signal.clone()), &signal);
        assert!(matches!(result, Err((GGTTS_ERR_STOPPED, _))));
    }
}

mod adaptive_buffer;
