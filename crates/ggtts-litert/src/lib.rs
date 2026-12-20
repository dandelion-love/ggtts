//! The binding to Google's LiteRT runtime that every engine's LiteRT parts share (#1231).
//!
//! LiteRT's runtime, `libLiteRt.so` (Apache-2.0, from Google Maven's `com.google.ai.edge.litert:litert`), is opened
//! at load with `dlopen`, not linked, so a build that uses this crate still runs where the library is absent: asking
//! for a LiteRT runtime there is an error naming the option and the library. Only the C API's compiled-model calls
//! are used, declared here from LiteRT's `litert/c` headers at v2.4.1 (the version the Android build pins).
//!
//! This crate opens the library ([`Api::open`]), makes the environment, reads and compiles a model file for the CPU or
//! the GPU ([`Compiled::load`]), and lists its signatures. What a signature means, its tensors and buffers, is the
//! engine's: the Qwen3-TTS codec decoder is `ggtts-qwen3-tts`'s `litert` module.
//!
//! The CPU accelerator's thread count is passed the way LiteRT's own CPU options pass it: an opaque option
//! `cpu_options` whose payload is the text `num_threads = <n>\n` (`litert/c/options/litert_cpu_options.cc`), with
//! XNNPACK's weight cache file beside it when there is one ([`cache_file`]). On the GPU the options' `precision` is
//! fp32 for `litert-gpu` and fp16 only for `litert-gpu-fp16` ([`gpu_options`]), and the CPU runs the ops the GPU
//! delegate cannot. LiteRT opens the GPU accelerator, `libLiteRtClGlAccelerator.so`, from the directory
//! `libLiteRt.so` was opened from; with no GPU accelerator registered, a GPU load is refused rather than run on the
//! CPU alone.
//!
//! Unix only: on other targets the crate is empty.
#![cfg(unix)]

use std::ffi::{c_char, c_int, c_void, CStr, CString};
use std::path::{Path, PathBuf};
use std::ptr;

use ggtts_core::engine::EngineError;

/// The option every error names (on the GPU, reworded to [`Accel::option`]).
pub const OPTION: &str = "load.codec_runtime litert-cpu";

/// Where LiteRT runs a model: the `load.codec_runtime` values that name LiteRT.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Accel {
    /// XNNPACK on the CPU, with the thread count and weight cache.
    Cpu,
    /// The GPU accelerator, at fp32 precision.
    Gpu,
    /// The GPU accelerator, at fp16 precision (#759): opt-in, never what `litert-gpu` runs.
    GpuFp16,
}

impl Accel {
    /// The `load.codec_runtime` value.
    pub fn runtime(self) -> &'static str {
        match self {
            Accel::Cpu => "litert-cpu",
            Accel::Gpu => "litert-gpu",
            Accel::GpuFp16 => "litert-gpu-fp16",
        }
    }

    /// The option, as every error names it.
    pub fn option(self) -> &'static str {
        match self {
            Accel::Cpu => OPTION,
            Accel::Gpu => "load.codec_runtime litert-gpu",
            Accel::GpuFp16 => "load.codec_runtime litert-gpu-fp16",
        }
    }

    /// The `load.codec_runtime` value's accelerator, or None for a value that is not LiteRT's.
    pub fn of_runtime(runtime: &str) -> Option<Self> {
        match runtime {
            "litert-cpu" => Some(Accel::Cpu),
            "litert-gpu" => Some(Accel::Gpu),
            "litert-gpu-fp16" => Some(Accel::GpuFp16),
            _ => None,
        }
    }

    /// Whether it runs on the GPU accelerator, at either precision.
    pub fn is_gpu(self) -> bool {
        matches!(self, Accel::Gpu | Accel::GpuFp16)
    }

    /// An error made under the CPU's option, reworded to name this accelerator's.
    pub fn reword(self, e: EngineError) -> EngineError {
        match self {
            Accel::Cpu => e,
            Accel::Gpu | Accel::GpuFp16 => EngineError(e.0.replacen(OPTION, self.option(), 1)),
        }
    }
}

/// The library opened at load.
pub const LIBRARY: &str = "libLiteRt.so";

pub const STATUS_OK: c_int = 0;
pub const HW_CPU: c_int = 1;
pub const HW_GPU: c_int = 2;
/// `kLiteRtEnvOptionTagRuntimeLibraryDir` (`litert/c/litert_environment_options.h`).
pub const ENV_RUNTIME_LIBRARY_DIR: c_int = 22;
/// `kLiteRtAnyTypeString` (`litert/c/litert_any.h`).
pub const ANY_STRING: c_int = 8;
pub const LOCK_READ: c_int = 0;
pub const LOCK_WRITE: c_int = 1;
pub const ELEMENT_FLOAT32: c_int = 1;
pub const ELEMENT_INT32: c_int = 2;

pub type Handle = *mut c_void;

/// `LiteRtRankedTensorType` (`litert/c/litert_model_types.h`): the element type, then `LiteRtLayout`, whose first
/// word holds the rank in its low 7 bits and a has-strides bit, then 8 dimensions and 8 strides. 72 bytes, as the
/// header's own static assertions fix it.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct RankedTensorType {
    pub element_type: c_int,
    pub rank_bits: u32,
    pub dimensions: [i32; 8],
    pub strides: [u32; 8],
}

impl RankedTensorType {
    pub fn dims(&self) -> &[i32] {
        &self.dimensions[..(self.rank_bits & 0x7f).min(8) as usize]
    }
}

/// `LiteRtEnvOption`: a tag, then at offset 8 a `LiteRtAny` (its type, then an 8-byte union at offset 8 within it).
/// 24 bytes, as the header's own static assertions fix it on 64-bit targets.
#[repr(C)]
pub struct EnvOption {
    pub tag: c_int,
    pub any: Any,
}

/// `LiteRtAny` holding a string.
#[repr(C)]
pub struct Any {
    pub any_type: c_int,
    pub value: *const c_char,
}

/// The C API entry points, from the opened library.
pub struct Api {
    pub lib: Handle,
    pub create_environment: unsafe extern "C" fn(c_int, *const EnvOption, *mut Handle) -> c_int,
    pub num_accelerators: unsafe extern "C" fn(Handle, *mut usize) -> c_int,
    pub accelerator: unsafe extern "C" fn(Handle, usize, *mut Handle) -> c_int,
    pub accelerator_hardware: unsafe extern "C" fn(Handle, *mut c_int) -> c_int,
    pub destroy_environment: unsafe extern "C" fn(Handle),
    pub create_model_from_file: unsafe extern "C" fn(Handle, *const c_char, *mut Handle) -> c_int,
    pub create_model_from_buffer: unsafe extern "C" fn(Handle, *const c_void, usize, *mut Handle) -> c_int,
    pub destroy_model: unsafe extern "C" fn(Handle),
    pub num_signatures: unsafe extern "C" fn(Handle, *mut usize) -> c_int,
    pub signature: unsafe extern "C" fn(Handle, usize, *mut Handle) -> c_int,
    pub signature_key: unsafe extern "C" fn(Handle, *mut *const c_char) -> c_int,
    pub num_signature_inputs: unsafe extern "C" fn(Handle, *mut usize) -> c_int,
    pub num_signature_outputs: unsafe extern "C" fn(Handle, *mut usize) -> c_int,
    pub signature_input_name: unsafe extern "C" fn(Handle, usize, *mut *const c_char) -> c_int,
    pub signature_output_name: unsafe extern "C" fn(Handle, usize, *mut *const c_char) -> c_int,
    pub signature_input: unsafe extern "C" fn(Handle, usize, *mut Handle) -> c_int,
    pub signature_output: unsafe extern "C" fn(Handle, usize, *mut Handle) -> c_int,
    pub ranked_tensor_type: unsafe extern "C" fn(Handle, *mut RankedTensorType) -> c_int,
    pub create_options: unsafe extern "C" fn(*mut Handle) -> c_int,
    pub destroy_options: unsafe extern "C" fn(Handle),
    pub set_accelerators: unsafe extern "C" fn(Handle, c_int) -> c_int,
    pub create_opaque_options: unsafe extern "C" fn(
        *const c_char,
        *mut c_void,
        Option<unsafe extern "C" fn(*mut c_void)>,
        *mut Handle,
    ) -> c_int,
    pub add_opaque_options: unsafe extern "C" fn(Handle, Handle) -> c_int,
    pub create_compiled_model: unsafe extern "C" fn(Handle, Handle, Handle, *mut Handle) -> c_int,
    pub destroy_compiled_model: unsafe extern "C" fn(Handle),
    pub input_requirements: unsafe extern "C" fn(Handle, usize, usize, *mut Handle) -> c_int,
    pub output_requirements: unsafe extern "C" fn(Handle, usize, usize, *mut Handle) -> c_int,
    pub create_buffer: unsafe extern "C" fn(Handle, *const RankedTensorType, Handle, *mut Handle) -> c_int,
    pub destroy_buffer: unsafe extern "C" fn(Handle),
    pub lock: unsafe extern "C" fn(Handle, *mut *mut c_void, c_int) -> c_int,
    pub unlock: unsafe extern "C" fn(Handle) -> c_int,
    pub run: unsafe extern "C" fn(Handle, usize, usize, *mut Handle, usize, *mut Handle) -> c_int,
}

/// The CPU accelerator's options, as LiteRT's own CPU options encode them (TOML): the thread count, and the weight
/// cache file when there is one.
pub fn cpu_options(threads: i32, cache: Option<&Path>) -> String {
    let mut text = format!("num_threads = {}\n", threads.max(1));
    if let Some(path) = cache {
        let quoted = path.to_string_lossy().replace('\\', "\\\\").replace('"', "\\\"");
        text.push_str(&format!("weight_cache_file_path = \"{quoted}\"\n"));
    }
    text
}

/// The GPU accelerator's options, as LiteRT's own GPU options encode them (TOML): the precision,
/// `kLiteRtDelegatePrecisionFp32` (2) for `litert-gpu` and `kLiteRtDelegatePrecisionFp16` (1) only for
/// `litert-gpu-fp16` (#759). Never LiteRT's default (0), which leaves the precision to the delegate.
pub fn gpu_options(accel: Accel) -> String {
    match accel {
        Accel::GpuFp16 => "precision = 1\n".to_string(),
        Accel::Cpu | Accel::Gpu => "precision = 2\n".to_string(),
    }
}

/// The directory the library `handle` was opened from, found by one of its symbols: where LiteRT looks for its GPU
/// accelerator. None where the platform cannot say.
fn library_dir(symbol: *const c_void) -> Option<PathBuf> {
    // SAFETY: dladdr fills `info` for an address inside a loaded object; the name it gives is owned by the loader.
    unsafe {
        let mut info: libc::Dl_info = std::mem::zeroed();
        if libc::dladdr(symbol, &mut info) == 0 || info.dli_fname.is_null() {
            return None;
        }
        let file = PathBuf::from(CStr::from_ptr(info.dli_fname).to_string_lossy().into_owned());
        file.parent()
            .filter(|d| !d.as_os_str().is_empty())
            .map(Path::to_path_buf)
    }
}

/// The weight cache file for `tflite` in `dir`, named `<stem>-<place>-<content>.xnnpack`. `place` hashes the file's
/// full path, so two exports with the same name in different folders keep separate caches. `content` hashes its size,
/// modification time and its first and last 64 KiB, so an export rewritten in place gets a new cache even when its
/// size and modification time are kept. Older caches of the same export (same stem and place) are removed when a new
/// key is made, so a replaced export does not leave its cache behind; so are caches of the same stem in the older
/// `<stem>-<key>.xnnpack` form, which every export now replaces. None, and so no cache, when `dir` cannot be made or
/// the file cannot be read: the export then packs its weights in memory, as without a cache, which is slower to load
/// and larger but answers the same.
///
/// An export given as an open descriptor (`/proc/self/fd/<n>`, [`ggtts_core::fdpath`]) is read through that
/// descriptor, never reopened by path, and named by the file the descriptor points at, so it gets the key it would
/// get by that path (#1256).
pub fn cache_file(dir: &Path, tflite: &Path) -> Option<PathBuf> {
    let mut file = ggtts_core::fdpath::open(tflite).ok()?;
    let meta = file.metadata().ok()?;
    let full = if ggtts_core::fdpath::fd_of(tflite).is_some() {
        std::fs::read_link(tflite).ok()?
    } else {
        std::fs::canonicalize(tflite).ok()?
    };
    let modified = meta
        .modified()
        .ok()?
        .duration_since(std::time::UNIX_EPOCH)
        .ok()?
        .as_nanos();
    let place = fnv1a(FNV_START, full.to_string_lossy().as_bytes());
    let mut content = fnv1a(FNV_START, format!("{}\0{modified}\0", meta.len()).as_bytes());
    for chunk in edges(&mut file, meta.len())? {
        content = fnv1a(content, &chunk);
    }
    let stem = full.file_stem()?.to_string_lossy().into_owned();
    std::fs::create_dir_all(dir).ok()?;
    let mine = format!("{stem}-{place:016x}-");
    let name = format!("{mine}{content:016x}.xnnpack");
    if let Ok(entries) = std::fs::read_dir(dir) {
        for e in entries.flatten() {
            let other = e.file_name().to_string_lossy().into_owned();
            let Some(key) = other
                .strip_prefix(&format!("{stem}-"))
                .and_then(|k| k.strip_suffix(".xnnpack"))
            else {
                continue;
            };
            let hex = |k: &str| k.len() == 16 && k.bytes().all(|b| b.is_ascii_hexdigit());
            let older_form = hex(key);
            let older_of_mine = other.starts_with(&mine) && other != name && key.len() == 33;
            if older_form || older_of_mine {
                let _ = std::fs::remove_file(e.path());
            }
        }
    }
    Some(dir.join(name))
}

/// The cache key's sample of an export: its first and last 64 KiB (the whole file when it is shorter than 128 KiB).
const EDGE: u64 = 64 * 1024;

fn edges(f: &mut std::fs::File, len: u64) -> Option<Vec<Vec<u8>>> {
    use std::io::{Read, Seek, SeekFrom};
    let mut read = |from: u64, n: u64| -> Option<Vec<u8>> {
        f.seek(SeekFrom::Start(from)).ok()?;
        let mut buf = vec![0u8; n as usize];
        f.read_exact(&mut buf).ok()?;
        Some(buf)
    };
    if len <= 2 * EDGE {
        return Some(vec![read(0, len)?]);
    }
    Some(vec![read(0, EDGE)?, read(len - EDGE, EDGE)?])
}

// FNV-1a, 64-bit: stable across Rust versions, unlike std's DefaultHasher.
const FNV_START: u64 = 0xcbf2_9ce4_8422_2325;

fn fnv1a(mut key: u64, bytes: &[u8]) -> u64 {
    for b in bytes {
        key = (key ^ u64::from(*b)).wrapping_mul(0x0100_0000_01b3);
    }
    key
}

pub fn err(what: impl std::fmt::Display) -> EngineError {
    EngineError(format!("{OPTION}: {what}"))
}

pub fn check(status: c_int, call: &str) -> Result<(), EngineError> {
    if status == STATUS_OK {
        Ok(())
    } else {
        Err(err(format!("LiteRT's {call} failed with status {status}")))
    }
}

/// How the runtime and its GPU accelerator are opened. `RTLD_NODELETE` keeps a library mapped after its last
/// `dlclose`. LiteRT's environment loads the GPU accelerator even for a CPU model, and unloads it when the environment
/// is destroyed; the accelerator has registered thread-exit destructors (pthread keys) on the threads that ran a model
/// by then, so on Android a thread that exited after its model dropped called them in an unmapped library and crashed
/// (SIGSEGV in `pthread_key_clean_all`, #823).
const OPEN_FLAGS: c_int = libc::RTLD_NOW | libc::RTLD_LOCAL | libc::RTLD_NODELETE;

/// LiteRT's GPU accelerator library.
pub const GPU_ACCELERATOR: &str = "libLiteRtClGlAccelerator.so";

/// Keeps LiteRT's GPU accelerator mapped for the life of the process, wherever LiteRT would find it: on the loader's
/// path and beside the runtime (`symbol` is one of the runtime's). Nothing happens where it is absent.
fn pin_accelerator(symbol: *const c_void) {
    let mut names = vec![PathBuf::from(GPU_ACCELERATOR)];
    if let Some(dir) = library_dir(symbol) {
        names.push(dir.join(GPU_ACCELERATOR));
    }
    for n in names {
        if let Ok(c) = CString::new(n.to_string_lossy().as_bytes()) {
            // SAFETY: dlopen with a valid C string. The handle is deliberately never closed: the pin is the point.
            let _ = unsafe { libc::dlopen(c.as_ptr(), OPEN_FLAGS) };
        }
    }
}

/// Whether `library` is mapped in this process now, without opening it.
pub fn is_loaded(library: &str) -> bool {
    let Ok(name) = CString::new(library) else {
        return false;
    };
    // SAFETY: RTLD_NOLOAD only looks the name up; a handle it returns is released at once.
    unsafe {
        let h = libc::dlopen(name.as_ptr(), libc::RTLD_NOW | libc::RTLD_NOLOAD);
        if h.is_null() {
            return false;
        }
        libc::dlclose(h);
        true
    }
}

impl Api {
    /// Opens `library` and finds every entry point, or says which is missing.
    // Each transmute's target is the field it is assigned to, whose type is the header's declaration.
    #[allow(clippy::missing_transmute_annotations)]
    pub fn open(library: &str) -> Result<Self, EngineError> {
        let name = CString::new(library).map_err(|_| err("the library name has a NUL byte"))?;
        // SAFETY: dlopen with a valid C string; the handle is kept until the model's `Compiled` drops.
        let lib = unsafe { libc::dlopen(name.as_ptr(), OPEN_FLAGS) };
        if lib.is_null() {
            // SAFETY: dlerror returns a thread-local message or null.
            let why = unsafe {
                let e = libc::dlerror();
                if e.is_null() {
                    "no reason given".to_string()
                } else {
                    CStr::from_ptr(e).to_string_lossy().into_owned()
                }
            };
            return Err(err(format!(
                "LiteRT's runtime {library} could not be opened ({why}); it ships with the Android build when \
                 LiteRT is included"
            )));
        }
        macro_rules! sym {
            ($name:literal) => {{
                let c = concat!($name, "\0");
                // SAFETY: dlsym on the open handle; the pointer is transmuted to the C signature the v2.4.1 header
                // declares for it.
                let p = unsafe { libc::dlsym(lib, c.as_ptr().cast()) };
                if p.is_null() {
                    // SAFETY: the handle came from dlopen above and is closed once.
                    unsafe { libc::dlclose(lib) };
                    return Err(err(format!(
                        "{library} has no {} (not LiteRT 2.x's C API)",
                        $name
                    )));
                }
                // SAFETY: as above.
                unsafe { std::mem::transmute::<*mut c_void, _>(p) }
            }};
        }
        let api = Self {
            lib,
            create_environment: sym!("LiteRtCreateEnvironment"),
            num_accelerators: sym!("LiteRtGetNumAccelerators"),
            accelerator: sym!("LiteRtGetAccelerator"),
            accelerator_hardware: sym!("LiteRtGetAcceleratorHardwareSupport"),
            destroy_environment: sym!("LiteRtDestroyEnvironment"),
            create_model_from_file: sym!("LiteRtCreateModelFromFile"),
            create_model_from_buffer: sym!("LiteRtCreateModelFromBuffer"),
            destroy_model: sym!("LiteRtDestroyModel"),
            num_signatures: sym!("LiteRtGetNumModelSignatures"),
            signature: sym!("LiteRtGetModelSignature"),
            signature_key: sym!("LiteRtGetSignatureKey"),
            num_signature_inputs: sym!("LiteRtGetNumSignatureInputs"),
            num_signature_outputs: sym!("LiteRtGetNumSignatureOutputs"),
            signature_input_name: sym!("LiteRtGetSignatureInputName"),
            signature_output_name: sym!("LiteRtGetSignatureOutputName"),
            signature_input: sym!("LiteRtGetSignatureInputTensorByIndex"),
            signature_output: sym!("LiteRtGetSignatureOutputTensorByIndex"),
            ranked_tensor_type: sym!("LiteRtGetRankedTensorType"),
            create_options: sym!("LiteRtCreateOptions"),
            destroy_options: sym!("LiteRtDestroyOptions"),
            set_accelerators: sym!("LiteRtSetOptionsHardwareAccelerators"),
            create_opaque_options: sym!("LiteRtCreateOpaqueOptions"),
            add_opaque_options: sym!("LiteRtAddOpaqueOptions"),
            create_compiled_model: sym!("LiteRtCreateCompiledModel"),
            destroy_compiled_model: sym!("LiteRtDestroyCompiledModel"),
            input_requirements: sym!("LiteRtGetCompiledModelInputBufferRequirements"),
            output_requirements: sym!("LiteRtGetCompiledModelOutputBufferRequirements"),
            create_buffer: sym!("LiteRtCreateManagedTensorBufferFromRequirements"),
            destroy_buffer: sym!("LiteRtDestroyTensorBuffer"),
            lock: sym!("LiteRtLockTensorBuffer"),
            unlock: sym!("LiteRtUnlockTensorBuffer"),
            run: sym!("LiteRtRunCompiledModel"),
        };
        pin_accelerator(api.create_environment as *const c_void);
        Ok(api)
    }
}

/// The payload destructor LiteRT calls for the CPU options' text.
unsafe extern "C" fn free_cstring(p: *mut c_void) {
    if !p.is_null() {
        // SAFETY: the payload was made by CString::into_raw in `compile`.
        drop(unsafe { CString::from_raw(p.cast()) });
    }
}

/// A file mapped read-only from an open descriptor ([`Mapping::of`]).
pub struct Mapping {
    addr: *mut c_void,
    len: usize,
}

impl Mapping {
    /// Maps the whole file `path` names. Android hands an app a file from a folder the user picked as an open
    /// descriptor (`/proc/self/fd/<n>`), and opening that path makes the kernel check access to the file underneath,
    /// which the app may not have: LiteRT's own open fails ("Could not open '/proc/self/fd/182'") and the load falls
    /// back to ggml. So the descriptor is duplicated ([`ggtts_core::fdpath::open`]) and mapped, never reopened.
    pub fn of(path: &Path) -> Result<Self, EngineError> {
        use std::os::fd::AsRawFd;
        let file = ggtts_core::fdpath::open(path)
            .map_err(|e| err(format!("cannot read the LiteRT decoder file {}: {e}", path.display())))?;
        let len = file
            .metadata()
            .map_err(|e| err(format!("cannot read the LiteRT decoder file {}: {e}", path.display())))?
            .len() as usize;
        if len == 0 {
            return Err(err(format!("the LiteRT decoder file {} is empty", path.display())));
        }
        // SAFETY: a fresh private read-only mapping of an open descriptor; the mapping outlives the descriptor, which
        // drops when this returns, and is unmapped once, in Drop.
        let addr = unsafe {
            libc::mmap(
                ptr::null_mut(),
                len,
                libc::PROT_READ,
                libc::MAP_PRIVATE,
                file.as_raw_fd(),
                0,
            )
        };
        if addr == libc::MAP_FAILED {
            return Err(err(format!(
                "cannot map the LiteRT decoder file {}: {}",
                path.display(),
                std::io::Error::last_os_error()
            )));
        }
        Ok(Self { addr, len })
    }

    /// The mapped bytes.
    pub fn bytes(&self) -> &[u8] {
        // SAFETY: addr is a live mapping of len readable bytes until Drop.
        unsafe { std::slice::from_raw_parts(self.addr.cast::<u8>(), self.len) }
    }
}

impl Drop for Mapping {
    fn drop(&mut self) {
        // SAFETY: the mapping made in `of`, unmapped once.
        unsafe {
            libc::munmap(self.addr, self.len);
        }
    }
}

/// A model file compiled for one accelerator, with the opened library, the environment and the model it needs.
///
/// The buffers made for its signatures are the caller's, and are to be released before this drops; it then releases
/// the compiled model, the model, the environment and the library, in that order, and unmaps the file last.
pub struct Compiled {
    pub api: Api,
    pub env: Handle,
    pub model: Handle,
    pub compiled: Handle,
    pub accel: Accel,
    /// The runtime library directory given to the environment, kept for as long as the environment lives.
    library_dir: Option<CString>,
    /// The model file mapped from its descriptor, when it arrived as `/proc/self/fd/<n>`; the model reads it, so it
    /// is unmapped only after the model is destroyed (a field drops after [`Drop::drop`]).
    mapping: Option<Mapping>,
}

impl Compiled {
    /// Opens `library` ([`LIBRARY`] in use), reads the model file `tflite` and compiles it for `accel`: on the CPU
    /// with `threads` threads and, with `cache`, XNNPACK's packed weights kept in that file between loads
    /// ([`cache_file`]); on the GPU at the accelerator's precision. `refuse` is shown the file's signature keys before
    /// it is compiled, and may refuse it (Qwen3-TTS's codec needs a marker signature on the GPU).
    pub fn load(
        library: &str,
        tflite: &Path,
        accel: Accel,
        threads: i32,
        cache: Option<&Path>,
        refuse: impl FnOnce(&[String]) -> Result<(), EngineError>,
    ) -> Result<Self, EngineError> {
        let api = Api::open(library)?;
        let mut c = Self {
            api,
            env: ptr::null_mut(),
            model: ptr::null_mut(),
            compiled: ptr::null_mut(),
            accel,
            library_dir: None,
            mapping: None,
        };
        c.compile(tflite, threads, cache, refuse)?;
        Ok(c)
    }

    fn compile(
        &mut self,
        tflite: &Path,
        threads: i32,
        cache: Option<&Path>,
        refuse: impl FnOnce(&[String]) -> Result<(), EngineError>,
    ) -> Result<(), EngineError> {
        let a = &self.api;
        let path = CString::new(tflite.to_string_lossy().as_bytes()).map_err(|_| err("the path has a NUL byte"))?;
        let gpu = self.accel.is_gpu();
        // The GPU accelerator library is looked for beside libLiteRt.so.
        self.library_dir = if gpu {
            library_dir(a.create_environment as *const c_void)
                .and_then(|d| CString::new(d.to_string_lossy().as_bytes()).ok())
        } else {
            None
        };
        let dir = &self.library_dir;
        let env_options: Vec<EnvOption> = dir
            .iter()
            .map(|d| EnvOption {
                tag: ENV_RUNTIME_LIBRARY_DIR,
                any: Any {
                    any_type: ANY_STRING,
                    value: d.as_ptr(),
                },
            })
            .collect();
        // SAFETY: each call is given handles LiteRT returned and outlives none of them; every handle made here is
        // stored in `self` and released in Drop, or released here before returning. `env_options` outlives
        // CreateEnvironment, and the directory string it points to lives as long as the model.
        unsafe {
            check(
                (a.create_environment)(env_options.len() as c_int, env_options.as_ptr(), &mut self.env),
                "CreateEnvironment",
            )?;
            if gpu && !self.has_gpu_accelerator()? {
                return Err(err(format!(
                    "LiteRT registered no GPU accelerator: its library libLiteRtClGlAccelerator.so (from \
                     com.google.ai.edge.litert:litert-gpu) is absent from {} or could not be loaded; nothing decodes \
                     on the CPU in its place",
                    dir.as_ref()
                        .map_or("the library path".to_string(), |d| d.to_string_lossy().into_owned())
                )));
            }
            // A file that arrived as an open descriptor is read through it, mapped; LiteRT never opens that path.
            if ggtts_core::fdpath::fd_of(tflite).is_some() {
                let mapping = Mapping::of(tflite)?;
                // The mapped memory stays put when the Mapping moves into self.
                let (addr, len) = (mapping.addr.cast_const(), mapping.len);
                self.mapping = Some(mapping);
                check(
                    (a.create_model_from_buffer)(self.env, addr, len, &mut self.model),
                    "CreateModelFromBuffer",
                )
            } else {
                check(
                    (a.create_model_from_file)(self.env, path.as_ptr(), &mut self.model),
                    "CreateModelFromFile",
                )
            }
            .map_err(|e| EngineError(format!("{} ({})", e.0, tflite.display())))?;
            refuse(&self.signature_keys()?)?;
            let mut options: Handle = ptr::null_mut();
            check((a.create_options)(&mut options), "CreateOptions")?;
            let compiled = (|| {
                // On the GPU, the CPU runs the ops the GPU delegate cannot (the codebook lookup and the weights'
                // dequantize, about 170 of 1,160 per window), as LiteRT's own GPU-and-CPU option list asks.
                let mut opaque_options = vec![(c"cpu_options", cpu_options(threads, cache))];
                let hw = if gpu {
                    opaque_options.insert(0, (c"gpu_options", gpu_options(self.accel)));
                    HW_GPU | HW_CPU
                } else {
                    HW_CPU
                };
                check((a.set_accelerators)(options, hw), "SetOptionsHardwareAccelerators")?;
                for (name, text) in opaque_options {
                    let text = CString::new(text).map_err(|_| err("the cache path has a NUL byte"))?;
                    let payload = text.into_raw();
                    let mut opaque: Handle = ptr::null_mut();
                    let s = (a.create_opaque_options)(name.as_ptr(), payload.cast(), Some(free_cstring), &mut opaque);
                    if s != STATUS_OK {
                        free_cstring(payload.cast());
                        return Err(err(format!("LiteRT's CreateOpaqueOptions failed with status {s}")));
                    }
                    check((a.add_opaque_options)(options, opaque), "AddOpaqueOptions")?;
                }
                let mut compiled: Handle = ptr::null_mut();
                check(
                    (a.create_compiled_model)(self.env, self.model, options, &mut compiled),
                    "CreateCompiledModel",
                )?;
                Ok(compiled)
            })();
            (a.destroy_options)(options);
            self.compiled = compiled?;
        }
        Ok(())
    }

    /// Whether an accelerator that supports the GPU registered in this model's environment.
    unsafe fn has_gpu_accelerator(&self) -> Result<bool, EngineError> {
        let a = &self.api;
        let mut n = 0usize;
        // SAFETY: the caller's; the environment is this model's.
        unsafe {
            check((a.num_accelerators)(self.env, &mut n), "GetNumAccelerators")?;
            for i in 0..n {
                let mut acc: Handle = ptr::null_mut();
                check((a.accelerator)(self.env, i, &mut acc), "GetAccelerator")?;
                let mut hw: c_int = 0;
                check((a.accelerator_hardware)(acc, &mut hw), "GetAcceleratorHardwareSupport")?;
                if hw & HW_GPU != 0 {
                    return Ok(true);
                }
            }
        }
        Ok(false)
    }

    /// The model's signature keys.
    ///
    /// # Safety
    /// The model must be loaded (it is, once [`Compiled::load`] returns).
    pub unsafe fn signature_keys(&self) -> Result<Vec<String>, EngineError> {
        let a = &self.api;
        let mut n = 0usize;
        let mut keys = Vec::new();
        // SAFETY: the caller's; the model is this model's.
        unsafe {
            check((a.num_signatures)(self.model, &mut n), "GetNumModelSignatures")?;
            for i in 0..n {
                let mut sig: Handle = ptr::null_mut();
                check((a.signature)(self.model, i, &mut sig), "GetModelSignature")?;
                let mut key: *const c_char = ptr::null();
                check((a.signature_key)(sig, &mut key), "GetSignatureKey")?;
                keys.push(CStr::from_ptr(key).to_string_lossy().into_owned());
            }
        }
        Ok(keys)
    }
}

/// One named tensor of a signature, with the buffer made for it.
pub struct Port {
    /// Its name in the signature (`args_0`, `output_0`, ...).
    pub name: String,
    /// Its element type and shape.
    pub ty: RankedTensorType,
    /// Its buffer, made for the compiled model.
    pub buffer: Handle,
}

impl Port {
    /// The number of elements it holds.
    pub fn len(&self) -> usize {
        self.ty.dims().iter().map(|d| (*d).max(0) as usize).product()
    }

    /// Whether it holds no elements.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

/// One signature of a compiled model, with a buffer for every input and output, made once ([`Compiled::signature`]).
/// Release it with [`Compiled::release`] before the model drops.
pub struct Signature {
    /// Its index in the model.
    pub index: usize,
    /// Its key (`b16`, `t64`, ...).
    pub key: String,
    /// Its inputs, in the signature's order.
    pub inputs: Vec<Port>,
    /// Its outputs, in the signature's order.
    pub outputs: Vec<Port>,
}

impl Signature {
    /// The input named `name`.
    pub fn input(&self, name: &str) -> Result<&Port, EngineError> {
        self.inputs
            .iter()
            .find(|p| p.name == name)
            .ok_or_else(|| err(format!("signature {} has no input {name}", self.key)))
    }

    /// The output named `name`.
    pub fn output(&self, name: &str) -> Result<&Port, EngineError> {
        self.outputs
            .iter()
            .find(|p| p.name == name)
            .ok_or_else(|| err(format!("signature {} has no output {name}", self.key)))
    }
}

impl Compiled {
    /// The signature `key`, with a buffer made for each of its inputs and outputs.
    pub fn signature(&self, key: &str) -> Result<Signature, EngineError> {
        let a = &self.api;
        let mut n = 0usize;
        // SAFETY: the model and compiled model are this one's; every handle LiteRT returns is used only while they
        // live, and each buffer made here is released by `release` (or here, on an error).
        unsafe {
            check((a.num_signatures)(self.model, &mut n), "GetNumModelSignatures")?;
            for index in 0..n {
                let mut sig: Handle = ptr::null_mut();
                check((a.signature)(self.model, index, &mut sig), "GetModelSignature")?;
                let mut k: *const c_char = ptr::null();
                check((a.signature_key)(sig, &mut k), "GetSignatureKey")?;
                if k.is_null() || CStr::from_ptr(k).to_string_lossy() != key {
                    continue;
                }
                let mut out = Signature {
                    index,
                    key: key.to_string(),
                    inputs: Vec::new(),
                    outputs: Vec::new(),
                };
                let made = self.ports(sig, index, &mut out);
                if let Err(e) = made {
                    self.release(out);
                    return Err(e);
                }
                return Ok(out);
            }
        }
        Err(err(format!("the model file has no signature {key}")))
    }

    /// Fills `out`'s inputs and outputs from the signature `sig` at `index`.
    unsafe fn ports(&self, sig: Handle, index: usize, out: &mut Signature) -> Result<(), EngineError> {
        let a = &self.api;
        // SAFETY: the caller's.
        unsafe {
            for input in [true, false] {
                let mut n = 0usize;
                if input {
                    check((a.num_signature_inputs)(sig, &mut n), "GetNumSignatureInputs")?;
                } else {
                    check((a.num_signature_outputs)(sig, &mut n), "GetNumSignatureOutputs")?;
                }
                for i in 0..n {
                    let (mut name, mut tensor, mut req): (*const c_char, Handle, Handle) =
                        (ptr::null(), ptr::null_mut(), ptr::null_mut());
                    if input {
                        check((a.signature_input_name)(sig, i, &mut name), "GetSignatureInputName")?;
                        check(
                            (a.signature_input)(sig, i, &mut tensor),
                            "GetSignatureInputTensorByIndex",
                        )?;
                        check(
                            (a.input_requirements)(self.compiled, index, i, &mut req),
                            "GetCompiledModelInputBufferRequirements",
                        )?;
                    } else {
                        check((a.signature_output_name)(sig, i, &mut name), "GetSignatureOutputName")?;
                        check(
                            (a.signature_output)(sig, i, &mut tensor),
                            "GetSignatureOutputTensorByIndex",
                        )?;
                        check(
                            (a.output_requirements)(self.compiled, index, i, &mut req),
                            "GetCompiledModelOutputBufferRequirements",
                        )?;
                    }
                    let mut ty: RankedTensorType = std::mem::zeroed();
                    check((a.ranked_tensor_type)(tensor, &mut ty), "GetRankedTensorType")?;
                    let mut buffer: Handle = ptr::null_mut();
                    check(
                        (a.create_buffer)(self.env, &ty, req, &mut buffer),
                        "CreateManagedTensorBuffer",
                    )?;
                    let name = if name.is_null() {
                        String::new()
                    } else {
                        CStr::from_ptr(name).to_string_lossy().into_owned()
                    };
                    let port = Port { name, ty, buffer };
                    if input {
                        out.inputs.push(port);
                    } else {
                        out.outputs.push(port);
                    }
                }
            }
        }
        Ok(())
    }

    /// Writes `data` into the float32 port `port`, which must hold exactly as many elements.
    pub fn write_f32(&self, port: &Port, data: &[f32]) -> Result<(), EngineError> {
        if port.ty.element_type != ELEMENT_FLOAT32 || port.len() != data.len() {
            return Err(err(format!(
                "{} takes {:?} (element type {}), and was handed {} float32 values",
                port.name,
                port.ty.dims(),
                port.ty.element_type,
                data.len()
            )));
        }
        let a = &self.api;
        // SAFETY: the buffer was made for this port, sized for its elements; the lock is matched by an unlock.
        unsafe {
            let mut host: *mut c_void = ptr::null_mut();
            check((a.lock)(port.buffer, &mut host, LOCK_WRITE), "LockTensorBuffer")?;
            if host.is_null() {
                return Err(err("LiteRT's LockTensorBuffer gave no memory"));
            }
            std::slice::from_raw_parts_mut(host.cast::<f32>(), data.len()).copy_from_slice(data);
            check((a.unlock)(port.buffer), "UnlockTensorBuffer")
        }
    }

    /// Reads the float32 port `port`.
    pub fn read_f32(&self, port: &Port) -> Result<Vec<f32>, EngineError> {
        if port.ty.element_type != ELEMENT_FLOAT32 {
            return Err(err(format!(
                "{} holds element type {}, not float32",
                port.name, port.ty.element_type
            )));
        }
        let a = &self.api;
        // SAFETY: as in `write_f32`.
        unsafe {
            let mut host: *mut c_void = ptr::null_mut();
            check((a.lock)(port.buffer, &mut host, LOCK_READ), "LockTensorBuffer")?;
            if host.is_null() {
                return Err(err("LiteRT's LockTensorBuffer gave no memory"));
            }
            let out = std::slice::from_raw_parts(host.cast::<f32>(), port.len()).to_vec();
            check((a.unlock)(port.buffer), "UnlockTensorBuffer")?;
            Ok(out)
        }
    }

    /// Runs `sig` on what its input buffers hold, into its output buffers.
    pub fn run(&self, sig: &Signature) -> Result<(), EngineError> {
        let mut ins: Vec<Handle> = sig.inputs.iter().map(|p| p.buffer).collect();
        let mut outs: Vec<Handle> = sig.outputs.iter().map(|p| p.buffer).collect();
        // SAFETY: every buffer was made for this signature of this compiled model.
        unsafe {
            check(
                (self.api.run)(
                    self.compiled,
                    sig.index,
                    ins.len(),
                    ins.as_mut_ptr(),
                    outs.len(),
                    outs.as_mut_ptr(),
                ),
                "RunCompiledModel",
            )
        }
    }

    /// Releases `sig`'s buffers.
    pub fn release(&self, sig: Signature) {
        for p in sig.inputs.iter().chain(&sig.outputs) {
            if !p.buffer.is_null() {
                // SAFETY: made by `signature` for this model, released once (the signature is consumed).
                unsafe { (self.api.destroy_buffer)(p.buffer) };
            }
        }
    }
}

impl Drop for Compiled {
    fn drop(&mut self) {
        let a = &self.api;
        // SAFETY: each handle was made by this model and is released once: the compiled model, the model and the
        // environment, and the library last. The caller's buffers were released before.
        unsafe {
            if !self.compiled.is_null() {
                (a.destroy_compiled_model)(self.compiled);
            }
            if !self.model.is_null() {
                (a.destroy_model)(self.model);
            }
            if !self.env.is_null() {
                (a.destroy_environment)(self.env);
            }
            libc::dlclose(a.lib);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// #818: a decoder file that arrives as `/proc/self/fd/<n>` is mapped through its descriptor, even when the file
    /// underneath is unreadable by path, as a document from a folder the user picked is to an app without a storage
    /// permission. Opening that path is what failed on a Tab S9 ("Could not open '/proc/self/fd/182'").
    #[test]
    fn a_decoder_file_given_as_a_descriptor_is_mapped_through_it_not_reopened() {
        use std::io::Write;
        use std::os::fd::AsRawFd;
        use std::os::unix::fs::PermissionsExt;
        let path = std::env::temp_dir().join(format!("ggtts-litert-fd-{}.tflite", std::process::id()));
        let bytes: Vec<u8> = (0..70_000u32).map(|i| (i % 251) as u8).collect();
        std::fs::File::create(&path).unwrap().write_all(&bytes).unwrap();
        let file = std::fs::File::open(&path).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o000)).unwrap();
        let named = std::path::PathBuf::from(format!("/proc/self/fd/{}", file.as_raw_fd()));
        let mapping = Mapping::of(&named).unwrap();
        assert_eq!(
            mapping.bytes(),
            &bytes[..],
            "the mapping holds the file, read through the descriptor"
        );
        drop(mapping);
        assert!(
            Mapping::of(std::path::Path::new("/proc/self/fd/999999")).is_err(),
            "a closed descriptor is refused"
        );
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();
        std::fs::remove_file(&path).unwrap();
    }

    #[test]
    fn the_ranked_tensor_type_is_the_headers_72_bytes() {
        assert_eq!(std::mem::size_of::<RankedTensorType>(), 72);
    }

    #[test]
    fn the_env_option_is_the_headers_24_bytes_and_the_gpu_runs_at_fp32() {
        assert_eq!(std::mem::size_of::<EnvOption>(), 24);
        assert_eq!(std::mem::offset_of!(EnvOption, any), 8);
        assert_eq!(std::mem::offset_of!(Any, value), 8);
        assert_eq!(gpu_options(Accel::Gpu), "precision = 2\n");
        assert_eq!(Accel::of_runtime("litert-gpu"), Some(Accel::Gpu));
        assert_eq!(Accel::of_runtime("litert-cpu"), Some(Accel::Cpu));
        assert_eq!(Accel::of_runtime("ggml"), None);
    }

    #[test]
    fn the_cpu_options_name_the_weight_cache_only_when_there_is_one() {
        assert_eq!(cpu_options(4, None), "num_threads = 4\n");
        assert_eq!(cpu_options(0, None), "num_threads = 1\n");
        let with = cpu_options(4, Some(Path::new(r#"/c/a "b"\x.xnnpack"#)));
        assert_eq!(
            with,
            "num_threads = 4\nweight_cache_file_path = \"/c/a \\\"b\\\"\\\\x.xnnpack\"\n"
        );
    }

    #[test]
    fn the_weight_cache_is_keyed_by_the_file_and_replaces_its_older_caches() {
        let dir = std::env::temp_dir().join(format!("ggtts-litert-cache-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let f = dir.join("model").join("codec.tflite");
        std::fs::create_dir_all(f.parent().unwrap()).unwrap();
        std::fs::write(&f, b"one").unwrap();
        let cache = dir.join("litert");
        std::fs::create_dir_all(&cache).unwrap();
        let legacy = cache.join("codec-0123456789abcdef.xnnpack");
        std::fs::write(&legacy, b"old form").unwrap();
        let first = cache_file(&cache, &f).expect("a cache file");
        assert_eq!(
            cache_file(&cache, &f),
            Some(first.clone()),
            "the same file keeps its key"
        );
        assert!(!legacy.exists(), "a cache in the older form is removed");
        let name = first.file_name().unwrap().to_string_lossy().into_owned();
        assert!(name.starts_with("codec-") && name.ends_with(".xnnpack"), "{name}");
        std::fs::write(&first, b"packed").unwrap();
        let unrelated = cache.join("other-0123456789abcdef-0123456789abcdef.xnnpack");
        std::fs::write(&unrelated, b"x").unwrap();
        std::fs::write(&f, b"a different, longer file").unwrap();
        let second = cache_file(&cache, &f).expect("a cache file");
        assert_ne!(second, first, "a changed file gets a new key");
        assert!(!first.exists(), "the older cache of the same file is removed");
        assert!(unrelated.exists(), "another file's cache is kept");
        assert_eq!(cache_file(&cache, &dir.join("missing.tflite")), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// An export given as `/proc/self/fd/<n>`, whose file no one may open by path, gets the cache it would get by
    /// path (#1256). Before, `cache_file` reopened the path and returned None, so every load packed its weights again.
    #[cfg(target_os = "linux")]
    #[test]
    fn an_export_given_as_a_descriptor_keeps_its_cache_key() {
        use std::os::fd::AsRawFd;
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("ggtts-litert-cache-fd-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let cache = dir.join("litert");
        let f = dir.join("picked").join("decoder.tflite");
        std::fs::create_dir_all(f.parent().unwrap()).unwrap();
        std::fs::write(&f, vec![3u8; 3 * EDGE as usize]).unwrap();
        let by_path = cache_file(&cache, &f).expect("a cache file by path");
        let held = std::fs::File::open(&f).unwrap();
        std::fs::set_permissions(&f, std::fs::Permissions::from_mode(0o000)).unwrap();
        let fd = PathBuf::from(format!("/proc/self/fd/{}", held.as_raw_fd()));
        let refused = std::fs::File::open(&fd).is_err();
        let by_fd = cache_file(&cache, &fd);
        std::fs::set_permissions(&f, std::fs::Permissions::from_mode(0o644)).unwrap();
        let _ = std::fs::remove_dir_all(&dir);
        // Root opens any file; anyone else is refused the path, as an app is refused a picked document.
        // SAFETY: geteuid has no preconditions.
        if unsafe { libc::geteuid() } != 0 {
            assert!(refused, "the test file must refuse a reopen by path");
        }
        assert_eq!(
            by_fd,
            Some(by_path),
            "the descriptor's export keeps the key its path has"
        );
    }

    #[test]
    fn two_exports_with_one_name_in_two_folders_keep_their_own_caches() {
        let dir = std::env::temp_dir().join(format!("ggtts-litert-cache-two-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let cache = dir.join("litert");
        let a = dir.join("a").join("decoder.tflite");
        let b = dir.join("b").join("decoder.tflite");
        for (f, body) in [(&a, b"first export".as_slice()), (&b, b"other export".as_slice())] {
            std::fs::create_dir_all(f.parent().unwrap()).unwrap();
            std::fs::write(f, body).unwrap();
        }
        let ca = cache_file(&cache, &a).expect("a cache file");
        std::fs::write(&ca, b"packed a").unwrap();
        let cb = cache_file(&cache, &b).expect("a cache file");
        std::fs::write(&cb, b"packed b").unwrap();
        assert_ne!(ca, cb, "each folder's export has its own cache");
        assert_eq!(cache_file(&cache, &a), Some(ca.clone()));
        assert!(ca.exists() && cb.exists(), "loading one never removes the other's");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_export_rewritten_in_place_with_its_size_and_time_kept_gets_a_new_cache() {
        let dir = std::env::temp_dir().join(format!("ggtts-litert-cache-same-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let cache = dir.join("litert");
        let f = dir.join("flow.tflite");
        std::fs::create_dir_all(&dir).unwrap();
        // Longer than two edges, so the change at the end is in the sampled tail, not a whole-file hash.
        let mut body = vec![7u8; 3 * EDGE as usize];
        std::fs::write(&f, &body).unwrap();
        let when = std::fs::metadata(&f).unwrap().modified().unwrap();
        let first = cache_file(&cache, &f).expect("a cache file");
        *body.last_mut().unwrap() = 8;
        std::fs::write(&f, &body).unwrap();
        std::fs::File::options()
            .write(true)
            .open(&f)
            .unwrap()
            .set_modified(when)
            .unwrap();
        let meta = std::fs::metadata(&f).unwrap();
        assert_eq!(meta.len(), 3 * EDGE, "same size");
        assert_eq!(meta.modified().unwrap(), when, "same modification time");
        let second = cache_file(&cache, &f).expect("a cache file");
        assert_ne!(second, first, "new content, new cache");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_missing_runtime_is_an_error_naming_the_option_and_the_library() {
        let f = std::env::temp_dir().join(format!("ggtts-litert-shared-missing-{}.tflite", std::process::id()));
        std::fs::write(&f, b"not a model").unwrap();
        let e = Compiled::load("libggtts-no-such-litert.so", &f, Accel::Cpu, 4, None, |_| Ok(()))
            .err()
            .expect("refused");
        assert!(e.0.starts_with(OPTION), "{}", e.0);
        assert!(e.0.contains("libggtts-no-such-litert.so"), "{}", e.0);
        let _ = std::fs::remove_file(&f);
    }
}
