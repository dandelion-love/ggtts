//! The codec decoder on Google's LiteRT runtime (#583, #758, #759): `load.codec_runtime = "litert-cpu"`, `"litert-gpu"`
//! or `"litert-gpu-fp16"`.
//!
//! The decoder is the codec's LiteRT export (`scripts/litert/codec_export_shared.py`): one `.tflite` file whose
//! signatures `t<N>` each take codes `[1, 16, N]` int32 and give samples `[1, 1, N * 1920]` float32. A chunk of `F`
//! frames is decoded whole by the smallest signature with `N >= F`, its codes right-padded with zeros; the decoder is
//! causal, so the first `F * 1920` samples are the chunk's own (`docs/android/knowledge/research/litert-codec.md`).
//! A chunk longer than every whole-window signature uses an optional b<N> carried-state signature; without one it is
//! refused here, and the engine may route it to its ggml fallback. The carried stream is explicit and experimental.
//!
//! LiteRT's runtime, `libLiteRt.so` (Apache-2.0, from Google Maven's `com.google.ai.edge.litert:litert`), is opened
//! at load with `dlopen`, not linked, so a build with this feature still runs where the library is absent: asking for
//! the LiteRT decoder there is an error naming the option and the library. Only the C API's compiled-model calls
//! are used, declared here from LiteRT's `litert/c` headers at v2.4.1 (the version the Android build pins).
//!
//! The CPU accelerator's thread count is passed the way LiteRT's own CPU options pass it: an opaque option
//! `cpu_options` whose payload is the text `num_threads = <n>\n` (`litert/c/options/litert_cpu_options.cc`).
//!
//! XNNPACK repacks the decoder's fp16 weights for each signature it compiles, which on a Galaxy Z Fold5 took the
//! render's peak memory from 3.28 GB (ggml's decoder) to about 4.6 GB. With a cache directory (`load.cache_dir`'s
//! `litert/`), the same options name a weight cache file (`weight_cache_file_path`): XNNPACK packs each weight once,
//! writes it there on the first load and maps it on later ones ([`cache_file`]).
//!
//! On the GPU ([`Accel::Gpu`], #758) the decoder runs at fp32 precision: the GPU options' `precision = 2`
//! (`litert/c/options/litert_gpu_options.cc`). The accelerators asked for are the GPU and the CPU, in that order, as
//! LiteRT's own GPU examples ask: the GPU delegate takes about 990 of each window's 1,160 ops, and the CPU runs the
//! rest (the codebook lookup and the dequantize of the fp16 weights), which the GPU delegate does not support. With
//! the GPU alone, compiling fails (status 504 on a Galaxy Z Fold5). fp16 precision is its own runtime,
//! `litert-gpu-fp16` ([`Accel::GpuFp16`], #759): the same GPU and CPU with `precision = 1`
//! (`kLiteRtDelegatePrecisionFp16`), opt-in and never the default. Its output drifts from fp32's (correlation about
//! 0.977 on a Galaxy Z Fold5), and a blind A/B listen heard no difference on 6 of 6 pairs (6 pairs, one voice, one
//! phone GPU, Adreno 740); it took about 119 ms per second of audio against fp32's 262, with about half the GPU
//! memory. `litert-gpu` stays at fp32. The GPU accelerator is a second
//! library, `libLiteRtClGlAccelerator.so` from `com.google.ai.edge.litert:litert-gpu`, which LiteRT opens itself from
//! the directory named by the environment's runtime library option, set here to the directory `libLiteRt.so` was
//! opened from. Two refusals keep the GPU from ever decoding silently wrong or silently on the CPU:
//! * no accelerator with GPU support registered (the library is absent or failed to load): refused, never a run on the CPU alone;
//! * the decoder file has no `gpufix1` signature: refused. LiteRT 2.4.1's GPU delegate decodes the codec as first
//!   exported wrong without any error, and `codec_export_shared.py` marks a file exported with the two rewrites that
//!   fix it (#747, `docs/android/knowledge/research/litert-gpu-codec-fix.md`).

use std::ffi::{c_char, c_int, c_void, CStr, CString};
use std::path::{Path, PathBuf};
use std::ptr;

use ggtts_core::engine::{EngineError, Pcm};

#[path = "litert_stateful.rs"]
mod stateful;

use crate::codec::{CodecDecoder, Config};
use crate::stream::{Context, FrameDecoder, IncrementalDecoder};

/// The option this decoder answers to, in every error it gives (on the GPU, reworded to [`Accel::option`]).
const OPTION: &str = "load.codec_runtime litert-cpu";

/// The signature a decoder file exported with the GPU fixes carries (`codec_export_shared.py`'s `GPU_FIX_MARKER`).
pub const GPU_FIX_MARKER: &str = "gpufix1";

/// Where LiteRT runs the decoder.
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
    fn reword(self, e: EngineError) -> EngineError {
        match self {
            Accel::Cpu => e,
            Accel::Gpu | Accel::GpuFp16 => EngineError(e.0.replacen(OPTION, self.option(), 1)),
        }
    }
}

/// The library opened at load.
pub const LIBRARY: &str = "libLiteRt.so";

const STATUS_OK: c_int = 0;
const HW_CPU: c_int = 1;
const HW_GPU: c_int = 2;
/// `kLiteRtEnvOptionTagRuntimeLibraryDir` (`litert/c/litert_environment_options.h`).
const ENV_RUNTIME_LIBRARY_DIR: c_int = 22;
/// `kLiteRtAnyTypeString` (`litert/c/litert_any.h`).
const ANY_STRING: c_int = 8;
const LOCK_READ: c_int = 0;
const LOCK_WRITE: c_int = 1;
const ELEMENT_FLOAT32: c_int = 1;
const ELEMENT_INT32: c_int = 2;

type Handle = *mut c_void;

/// `LiteRtRankedTensorType` (`litert/c/litert_model_types.h`): the element type, then `LiteRtLayout`, whose first
/// word holds the rank in its low 7 bits and a has-strides bit, then 8 dimensions and 8 strides. 72 bytes, as the
/// header's own static assertions fix it.
#[repr(C)]
#[derive(Clone, Copy)]
struct RankedTensorType {
    element_type: c_int,
    rank_bits: u32,
    dimensions: [i32; 8],
    strides: [u32; 8],
}

impl RankedTensorType {
    fn dims(&self) -> &[i32] {
        &self.dimensions[..(self.rank_bits & 0x7f).min(8) as usize]
    }
}

/// `LiteRtEnvOption`: a tag, then at offset 8 a `LiteRtAny` (its type, then an 8-byte union at offset 8 within it).
/// 24 bytes, as the header's own static assertions fix it on 64-bit targets.
#[repr(C)]
struct EnvOption {
    tag: c_int,
    any: Any,
}

/// `LiteRtAny` holding a string.
#[repr(C)]
struct Any {
    any_type: c_int,
    value: *const c_char,
}

/// The C API entry points, from the opened library.
struct Api {
    lib: Handle,
    create_environment: unsafe extern "C" fn(c_int, *const EnvOption, *mut Handle) -> c_int,
    num_accelerators: unsafe extern "C" fn(Handle, *mut usize) -> c_int,
    accelerator: unsafe extern "C" fn(Handle, usize, *mut Handle) -> c_int,
    accelerator_hardware: unsafe extern "C" fn(Handle, *mut c_int) -> c_int,
    destroy_environment: unsafe extern "C" fn(Handle),
    create_model_from_file: unsafe extern "C" fn(Handle, *const c_char, *mut Handle) -> c_int,
    create_model_from_buffer: unsafe extern "C" fn(Handle, *const c_void, usize, *mut Handle) -> c_int,
    destroy_model: unsafe extern "C" fn(Handle),
    num_signatures: unsafe extern "C" fn(Handle, *mut usize) -> c_int,
    signature: unsafe extern "C" fn(Handle, usize, *mut Handle) -> c_int,
    signature_key: unsafe extern "C" fn(Handle, *mut *const c_char) -> c_int,
    num_signature_inputs: unsafe extern "C" fn(Handle, *mut usize) -> c_int,
    num_signature_outputs: unsafe extern "C" fn(Handle, *mut usize) -> c_int,
    signature_input_name: unsafe extern "C" fn(Handle, usize, *mut *const c_char) -> c_int,
    signature_output_name: unsafe extern "C" fn(Handle, usize, *mut *const c_char) -> c_int,
    signature_input: unsafe extern "C" fn(Handle, usize, *mut Handle) -> c_int,
    signature_output: unsafe extern "C" fn(Handle, usize, *mut Handle) -> c_int,
    ranked_tensor_type: unsafe extern "C" fn(Handle, *mut RankedTensorType) -> c_int,
    create_options: unsafe extern "C" fn(*mut Handle) -> c_int,
    destroy_options: unsafe extern "C" fn(Handle),
    set_accelerators: unsafe extern "C" fn(Handle, c_int) -> c_int,
    create_opaque_options: unsafe extern "C" fn(
        *const c_char,
        *mut c_void,
        Option<unsafe extern "C" fn(*mut c_void)>,
        *mut Handle,
    ) -> c_int,
    add_opaque_options: unsafe extern "C" fn(Handle, Handle) -> c_int,
    create_compiled_model: unsafe extern "C" fn(Handle, Handle, Handle, *mut Handle) -> c_int,
    destroy_compiled_model: unsafe extern "C" fn(Handle),
    input_requirements: unsafe extern "C" fn(Handle, usize, usize, *mut Handle) -> c_int,
    output_requirements: unsafe extern "C" fn(Handle, usize, usize, *mut Handle) -> c_int,
    create_buffer: unsafe extern "C" fn(Handle, *const RankedTensorType, Handle, *mut Handle) -> c_int,
    destroy_buffer: unsafe extern "C" fn(Handle),
    lock: unsafe extern "C" fn(Handle, *mut *mut c_void, c_int) -> c_int,
    unlock: unsafe extern "C" fn(Handle) -> c_int,
    run: unsafe extern "C" fn(Handle, usize, usize, *mut Handle, usize, *mut Handle) -> c_int,
}

/// The CPU accelerator's options, as LiteRT's own CPU options encode them (TOML): the thread count, and the weight
/// cache file when there is one.
fn cpu_options(threads: i32, cache: Option<&Path>) -> String {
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
fn gpu_options(accel: Accel) -> String {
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

/// The weight cache file for `tflite` in `dir`: named by the decoder file's name, and keyed by its full path, size and
/// modification time, so a changed or replaced file never maps another file's packed weights. Older caches of the same
/// name are removed when a new key is made, so a replaced decoder does not leave its cache behind. None, and so no
/// cache, when `dir` cannot be made or the file cannot be read: the decoder then packs its weights in memory, as
/// without a cache, which is slower to load and larger but decodes the same.
pub fn cache_file(dir: &Path, tflite: &Path) -> Option<PathBuf> {
    let meta = std::fs::metadata(tflite).ok()?;
    let full = std::fs::canonicalize(tflite).ok()?;
    let modified = meta
        .modified()
        .ok()?
        .duration_since(std::time::UNIX_EPOCH)
        .ok()?
        .as_nanos();
    // FNV-1a, 64-bit: stable across Rust versions, unlike std's DefaultHasher.
    let mut key: u64 = 0xcbf2_9ce4_8422_2325;
    let id = format!("{}\0{}\0{modified}", full.to_string_lossy(), meta.len());
    for b in id.as_bytes() {
        key = (key ^ u64::from(*b)).wrapping_mul(0x0100_0000_01b3);
    }
    let stem = tflite.file_stem()?.to_string_lossy().into_owned();
    std::fs::create_dir_all(dir).ok()?;
    let name = format!("{stem}-{key:016x}.xnnpack");
    if let Ok(entries) = std::fs::read_dir(dir) {
        for e in entries.flatten() {
            let other = e.file_name().to_string_lossy().into_owned();
            let older = other
                .strip_prefix(&format!("{stem}-"))
                .and_then(|k| k.strip_suffix(".xnnpack"));
            if older.is_some_and(|k| k.len() == 16 && other != name) {
                let _ = std::fs::remove_file(e.path());
            }
        }
    }
    Some(dir.join(name))
}

fn err(what: impl std::fmt::Display) -> EngineError {
    EngineError(format!("{OPTION}: {what}"))
}

fn check(status: c_int, call: &str) -> Result<(), EngineError> {
    if status == STATUS_OK {
        Ok(())
    } else {
        Err(err(format!("LiteRT's {call} failed with status {status}")))
    }
}

impl Api {
    /// Opens `library` and finds every entry point, or says which is missing.
    // Each transmute's target is the field it is assigned to, whose type is the header's declaration.
    #[allow(clippy::missing_transmute_annotations)]
    fn open(library: &str) -> Result<Self, EngineError> {
        let name = CString::new(library).map_err(|_| err("the library name has a NUL byte"))?;
        // SAFETY: dlopen with a valid C string; the handle is kept for the life of the decoder.
        let lib = unsafe { libc::dlopen(name.as_ptr(), libc::RTLD_NOW | libc::RTLD_LOCAL) };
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
        Ok(Self {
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
        })
    }
}

/// The payload destructor LiteRT calls for the CPU options' text.
unsafe extern "C" fn free_cstring(p: *mut c_void) {
    if !p.is_null() {
        // SAFETY: the payload was made by CString::into_raw in `compile`.
        drop(unsafe { CString::from_raw(p.cast()) });
    }
}

/// One signature of the decoder file: its index, its frame count, and its input and output buffers, made once.
struct Window {
    index: usize,
    frames: usize,
    samples_per_frame: usize,
    input: Handle,
    output: Handle,
}

/// The codec decoder on LiteRT's CPU or GPU accelerator ([`CodecDecoder`]).
pub struct LiteRtDecoder {
    config: Config,
    accel: Accel,
    /// The runtime library directory given to the environment, kept for as long as the environment lives.
    library_dir: Option<CString>,
    api: Api,
    env: Handle,
    model: Handle,
    compiled: Handle,
    /// By frame count, ascending.
    windows: Vec<Window>,
    stateful: Option<stateful::StatefulWindow>,
    /// The decoder file mapped from its descriptor, when it arrived as `/proc/self/fd/<n>`; the model reads it, so it
    /// is unmapped only after the model is destroyed (a field drops after [`Drop::drop`]).
    mapping: Option<Mapping>,
}

/// A file mapped read-only from an open descriptor ([`Mapping::of`]).
struct Mapping {
    addr: *mut c_void,
    len: usize,
}

impl Mapping {
    /// Maps the whole file `path` names. Android hands an app a file from a folder the user picked as an open
    /// descriptor (`/proc/self/fd/<n>`), and opening that path makes the kernel check access to the file underneath,
    /// which the app may not have: LiteRT's own open fails ("Could not open '/proc/self/fd/182'") and the load falls
    /// back to ggml. So the descriptor is duplicated ([`ggtts_core::fdpath::open`]) and mapped, never reopened.
    fn of(path: &Path) -> Result<Self, EngineError> {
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

    #[cfg(test)]
    fn bytes(&self) -> &[u8] {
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

impl LiteRtDecoder {
    /// Opens LiteRT's runtime, reads the decoder file `tflite` and compiles it for `accel`: on the CPU with `threads`
    /// threads, on the GPU at fp32. `config` is the codec's, from the codec GGUF the ggml decoder would load
    /// ([`Config::of_file`]). With `cache`, XNNPACK's packed weights are kept in a file there between loads
    /// ([`cache_file`]); the GPU uses none.
    pub fn load(
        tflite: &Path,
        config: Config,
        accel: Accel,
        threads: i32,
        cache: Option<&Path>,
    ) -> Result<Self, EngineError> {
        Self::load_from(LIBRARY, tflite, config, accel, threads, cache)
    }

    /// [`load`](Self::load) with the runtime library named: for a check that a missing library is refused.
    pub fn load_from(
        library: &str,
        tflite: &Path,
        config: Config,
        accel: Accel,
        threads: i32,
        cache: Option<&Path>,
    ) -> Result<Self, EngineError> {
        Self::load_inner(library, tflite, config, accel, threads, cache).map_err(|e| accel.reword(e))
    }

    fn load_inner(
        library: &str,
        tflite: &Path,
        config: Config,
        accel: Accel,
        threads: i32,
        cache: Option<&Path>,
    ) -> Result<Self, EngineError> {
        if !tflite.is_file() {
            return Err(err(format!(
                "the LiteRT decoder file {} does not exist (load.codec_litert)",
                tflite.display()
            )));
        }
        let api = Api::open(library)?;
        let mut d = Self {
            config,
            accel,
            library_dir: None,
            api,
            env: ptr::null_mut(),
            model: ptr::null_mut(),
            compiled: ptr::null_mut(),
            windows: Vec::new(),
            stateful: None,
            mapping: None,
        };
        let cache = match accel {
            Accel::Cpu => cache.and_then(|dir| cache_file(dir, tflite)),
            Accel::Gpu | Accel::GpuFp16 => None,
        };
        d.compile(tflite, threads, cache.as_deref())?;
        Ok(d)
    }

    fn compile(&mut self, tflite: &Path, threads: i32, cache: Option<&Path>) -> Result<(), EngineError> {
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
        // CreateEnvironment, and the directory string it points to lives as long as the decoder.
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
            if gpu && !self.signature_keys()?.iter().any(|k| k == GPU_FIX_MARKER) {
                return Err(err(format!(
                    "{} was exported without the rewrites LiteRT's GPU needs to decode it right (no {GPU_FIX_MARKER} \
                     signature); export it again with scripts/litert/codec_export_shared.py without --no-gpu-fix (the \
                     rewrites are its default, #747)",
                    tflite.display()
                )));
            }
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
            self.stateful = stateful::StatefulWindow::find(self)?;
            self.windows = self.find_windows()?;
        }
        Ok(())
    }

    /// Whether an accelerator that supports the GPU registered in this decoder's environment.
    unsafe fn has_gpu_accelerator(&self) -> Result<bool, EngineError> {
        let a = &self.api;
        let mut n = 0usize;
        // SAFETY: the caller's; the environment is this decoder's.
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
    unsafe fn signature_keys(&self) -> Result<Vec<String>, EngineError> {
        let a = &self.api;
        let mut n = 0usize;
        let mut keys = Vec::new();
        // SAFETY: the caller's; the model is this decoder's.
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

    /// Every signature `t<N>` with codes `[1, 16, N]` int32 in and samples `[1, 1, N * k]` float32 out, with its
    /// buffers; refuses a file with neither whole-window nor stateful signatures.
    unsafe fn find_windows(&self) -> Result<Vec<Window>, EngineError> {
        let a = &self.api;
        let mut n = 0usize;
        // SAFETY: the caller's; handles are this decoder's.
        unsafe {
            check((a.num_signatures)(self.model, &mut n), "GetNumModelSignatures")?;
            let mut out = Vec::new();
            for i in 0..n {
                let mut sig: Handle = ptr::null_mut();
                check((a.signature)(self.model, i, &mut sig), "GetModelSignature")?;
                let mut key: *const c_char = ptr::null();
                check((a.signature_key)(sig, &mut key), "GetSignatureKey")?;
                let key = CStr::from_ptr(key).to_string_lossy().into_owned();
                let Some(frames) = key.strip_prefix('t').and_then(|n| n.parse::<usize>().ok()) else {
                    continue;
                };
                let (mut tin, mut tout): (Handle, Handle) = (ptr::null_mut(), ptr::null_mut());
                check((a.signature_input)(sig, 0, &mut tin), "GetSignatureInputTensorByIndex")?;
                check(
                    (a.signature_output)(sig, 0, &mut tout),
                    "GetSignatureOutputTensorByIndex",
                )?;
                let mut ti: RankedTensorType = std::mem::zeroed();
                let mut to: RankedTensorType = std::mem::zeroed();
                check((a.ranked_tensor_type)(tin, &mut ti), "GetRankedTensorType")?;
                check((a.ranked_tensor_type)(tout, &mut to), "GetRankedTensorType")?;
                let (di, d_o) = (ti.dims().to_vec(), to.dims().to_vec());
                let codebooks = self.config.n_codebooks;
                if ti.element_type != ELEMENT_INT32 || di != [1, codebooks, frames as i32] {
                    return Err(err(format!(
                        "signature {key} takes {di:?} (element type {}), not codes [1, {codebooks}, {frames}] int32",
                        ti.element_type
                    )));
                }
                let samples = *d_o.last().unwrap_or(&0) as usize;
                if to.element_type != ELEMENT_FLOAT32 || d_o.len() != 3 || samples == 0 || samples % frames != 0 {
                    return Err(err(format!(
                        "signature {key} gives {d_o:?} (element type {}), not samples [1, 1, {frames} * k] float32",
                        to.element_type
                    )));
                }
                let mut w = Window {
                    index: i,
                    frames,
                    samples_per_frame: samples / frames,
                    input: ptr::null_mut(),
                    output: ptr::null_mut(),
                };
                let mut req: Handle = ptr::null_mut();
                check(
                    (a.input_requirements)(self.compiled, i, 0, &mut req),
                    "GetCompiledModelInputBufferRequirements",
                )?;
                check(
                    (a.create_buffer)(self.env, &ti, req, &mut w.input),
                    "CreateManagedTensorBuffer",
                )?;
                check(
                    (a.output_requirements)(self.compiled, i, 0, &mut req),
                    "GetCompiledModelOutputBufferRequirements",
                )?;
                check(
                    (a.create_buffer)(self.env, &to, req, &mut w.output),
                    "CreateManagedTensorBuffer",
                )?;
                out.push(w);
            }
            if out.is_empty() && self.stateful.is_none() {
                return Err(err("the decoder file has no t<frames> or b<frames> signature"));
            }
            out.sort_by_key(|w| w.frames);
            Ok(out)
        }
    }

    /// The frame counts of the file's signatures, ascending.
    pub fn windows(&self) -> Vec<usize> {
        self.windows.iter().map(|w| w.frames).collect()
    }

    /// Number of frames in its carried-state signature, if present.
    pub fn carried_block_frames(&self) -> Option<usize> {
        self.stateful.as_ref().map(|s| s.frames)
    }

    /// Longest chunk this model can decode, including an optional carried-state signature.
    pub fn max_frames(&self) -> usize {
        if let Some(stateful) = &self.stateful {
            stateful.position_limit(&self.config)
        } else {
            self.windows.last().map_or(0, |w| w.frames)
        }
    }

    fn decode_frames(&mut self, codes: &[i32]) -> Result<Pcm, EngineError> {
        let nq = self.config.n_codebooks as usize;
        if codes.len() % nq != 0 {
            return Err(err(format!("{} codes is not whole frames of {nq}", codes.len())));
        }
        let frames = codes.len() / nq;
        let sample_rate = self.config.sample_rate as u32;
        if frames == 0 {
            return Ok(Pcm {
                samples: Vec::new(),
                sample_rate,
            });
        }
        if self.windows.iter().all(|w| w.frames < frames) {
            if let Some(stateful) = &self.stateful {
                return unsafe { stateful.decode(self, codes) };
            }
        }
        let Some(w) = self.windows.iter().find(|w| w.frames >= frames) else {
            return Err(err(format!(
                "a chunk of {frames} frames is longer than the decoder file's largest signature ({} frames); export \
                 one that holds it (codec_export_shared.py --frames)",
                self.windows.last().map_or(0, |w| w.frames)
            )));
        };
        let a = &self.api;
        let t = w.frames;
        // SAFETY: the buffers are this window's, sized by LiteRT for [1, 16, t] int32 and [1, 1, t * k] float32;
        // each lock is matched by an unlock before the next call.
        unsafe {
            let mut host: *mut c_void = ptr::null_mut();
            check((a.lock)(w.input, &mut host, LOCK_WRITE), "LockTensorBuffer")?;
            let input = std::slice::from_raw_parts_mut(host.cast::<i32>(), nq * t);
            input.fill(0);
            for f in 0..frames {
                for c in 0..nq {
                    input[c * t + f] = codes[f * nq + c];
                }
            }
            check((a.unlock)(w.input), "UnlockTensorBuffer")?;
            let mut ins = [w.input];
            let mut outs = [w.output];
            check(
                (a.run)(self.compiled, w.index, 1, ins.as_mut_ptr(), 1, outs.as_mut_ptr()),
                "RunCompiledModel",
            )?;
            check((a.lock)(w.output, &mut host, LOCK_READ), "LockTensorBuffer")?;
            let n = frames * w.samples_per_frame;
            let samples = std::slice::from_raw_parts(host.cast::<f32>(), n).to_vec();
            check((a.unlock)(w.output), "UnlockTensorBuffer")?;
            Ok(Pcm { samples, sample_rate })
        }
    }
}

impl Drop for LiteRtDecoder {
    fn drop(&mut self) {
        let a = &self.api;
        // SAFETY: each handle was made by this decoder and is released once, buffers before the compiled model,
        // the model and the environment, and the library last.
        unsafe {
            if let Some(w) = &mut self.stateful {
                w.release(a);
            }
            for w in &self.windows {
                if !w.input.is_null() {
                    (a.destroy_buffer)(w.input);
                }
                if !w.output.is_null() {
                    (a.destroy_buffer)(w.output);
                }
            }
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

impl CodecDecoder for LiteRtDecoder {
    fn config(&self) -> &Config {
        &self.config
    }

    fn decode(&mut self, codes: &[i32]) -> Result<Pcm, EngineError> {
        let accel = self.accel;
        self.decode_frames(codes).map_err(|e| accel.reword(e))
    }

    fn stream(&mut self, every: usize, hold: usize) -> Box<dyn FrameDecoder + '_> {
        Box::new(IncrementalDecoder::new(self, every, hold))
    }

    fn stream_in(
        &mut self,
        every: usize,
        hold: usize,
        context: Context,
    ) -> Result<Box<dyn FrameDecoder + '_>, EngineError> {
        if context.carries_state() && self.stateful.is_some() {
            let accel = self.accel;
            #[cfg(feature = "plant")]
            let reset_each = context == Context::CarriedReset;
            #[cfg(not(feature = "plant"))]
            let reset_each = false;
            return stateful::StatefulStream::new(self, reset_each)
                .map(|s| Box::new(s) as Box<dyn FrameDecoder>)
                .map_err(|e| accel.reword(e));
        }
        if context.carries_state() {
            return Err(self.accel.reword(err(
                "the LiteRT decoder cannot stream with carried state; stream it with the prefix context",
            )));
        }
        Ok(Box::new(IncrementalDecoder::with_context(self, every, hold, context)))
    }

    fn carried_block_frames(&mut self) -> Option<usize> {
        self.stateful.as_ref().map(|s| s.frames)
    }

    fn carried_block(
        &mut self,
        state: &mut crate::codec::CarriedState,
        codes: &[i32],
        pos: usize,
    ) -> Result<Vec<f32>, EngineError> {
        let accel = self.accel;
        let Some(window) = self.stateful.as_ref() else {
            return Err(accel.reword(err("this LiteRT decoder file has no carried-state signature")));
        };
        let nq = self.config.n_codebooks as usize;
        if pos.saturating_add(codes.len() / nq.max(1)) > window.position_limit(&self.config) {
            return Err(accel.reword(err("carried block position exceeds its limit")));
        }
        // SAFETY: the window's buffers belong to this decoder, as in its stream.
        unsafe { window.carried_block(self, state, codes, pos) }.map_err(|e| accel.reword(e))
    }
}

#[cfg(test)]
mod tests {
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
        let mapping = super::Mapping::of(&named).unwrap();
        assert_eq!(
            mapping.bytes(),
            &bytes[..],
            "the mapping holds the file, read through the descriptor"
        );
        drop(mapping);
        assert!(
            super::Mapping::of(std::path::Path::new("/proc/self/fd/999999")).is_err(),
            "a closed descriptor is refused"
        );
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();
        std::fs::remove_file(&path).unwrap();
    }

    use super::*;

    #[test]
    fn the_ranked_tensor_type_is_the_headers_72_bytes() {
        assert_eq!(std::mem::size_of::<RankedTensorType>(), 72);
    }

    #[test]
    fn a_missing_runtime_is_an_error_naming_the_option_and_the_library() {
        let f = std::env::temp_dir().join("ggtts-litert-missing-runtime.tflite");
        std::fs::write(&f, b"not a model").unwrap();
        let config = crate::codec::Config::of_defaults();
        let e = LiteRtDecoder::load_from("libggtts-no-such-litert.so", &f, config, Accel::Cpu, 4, None)
            .err()
            .expect("refused");
        assert!(e.0.starts_with(OPTION), "{}", e.0);
        assert!(e.0.contains("libggtts-no-such-litert.so"), "{}", e.0);
    }

    #[test]
    fn a_missing_decoder_file_is_an_error_naming_the_option() {
        let config = crate::codec::Config::of_defaults();
        let e = LiteRtDecoder::load(Path::new("/no/such/codec.tflite"), config, Accel::Cpu, 4, None)
            .err()
            .expect("refused");
        assert!(e.0.starts_with(OPTION) && e.0.contains("load.codec_litert"), "{}", e.0);
    }

    /// The binding keys a load failure to `load.codec_runtime` by this prefix (`ggtts-load`'s `codec_runtime_err`),
    /// which the app's decoder picker needs to offer ggml instead (#758).
    #[test]
    fn a_gpu_error_names_the_gpu_option() {
        let config = crate::codec::Config::of_defaults();
        let e = LiteRtDecoder::load(Path::new("/no/such/codec.tflite"), config, Accel::Gpu, 4, None)
            .err()
            .expect("refused");
        assert!(e.0.starts_with("load.codec_runtime litert-gpu:"), "{}", e.0);
        assert!(!e.0.contains("litert-cpu"), "{}", e.0);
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

    /// #759: fp16 is its own runtime. `litert-gpu` keeps fp32; only `litert-gpu-fp16` asks LiteRT for fp16, and its
    /// errors name its own value.
    #[test]
    fn fp16_is_only_litert_gpu_fp16() {
        assert_eq!(Accel::of_runtime("litert-gpu-fp16"), Some(Accel::GpuFp16));
        assert_eq!(gpu_options(Accel::GpuFp16), "precision = 1\n");
        assert_eq!(gpu_options(Accel::Gpu), "precision = 2\n");
        assert!(Accel::Gpu.is_gpu() && Accel::GpuFp16.is_gpu() && !Accel::Cpu.is_gpu());
        assert_eq!(Accel::GpuFp16.runtime(), "litert-gpu-fp16");
        let config = crate::codec::Config::of_defaults();
        let e = LiteRtDecoder::load(Path::new("/no/such/codec.tflite"), config, Accel::GpuFp16, 4, None)
            .err()
            .expect("refused");
        assert!(e.0.starts_with("load.codec_runtime litert-gpu-fp16:"), "{}", e.0);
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
        let first = cache_file(&cache, &f).expect("a cache file");
        assert_eq!(
            cache_file(&cache, &f),
            Some(first.clone()),
            "the same file keeps its key"
        );
        let name = first.file_name().unwrap().to_string_lossy().into_owned();
        assert!(name.starts_with("codec-") && name.ends_with(".xnnpack"), "{name}");
        std::fs::write(&first, b"packed").unwrap();
        let unrelated = cache.join("other-0123456789abcdef.xnnpack");
        std::fs::write(&unrelated, b"x").unwrap();
        std::fs::write(&f, b"a different, longer file").unwrap();
        let second = cache_file(&cache, &f).expect("a cache file");
        assert_ne!(second, first, "a changed file gets a new key");
        assert!(!first.exists(), "the older cache of the same file is removed");
        assert!(unrelated.exists(), "another file's cache is kept");
        assert_eq!(cache_file(&cache, &dir.join("missing.tflite")), None);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
