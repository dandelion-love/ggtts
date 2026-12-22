//! Raw, unsafe bindings to ggml at [`GGML_COMMIT`], with ggml built from source by CMake (CPU, static).
//!
//! Everything is behind the `ggml` feature; without it the crate holds only the pin. Nothing here is safe: a
//! tensor is a raw `*mut ggml_tensor`, and a failed `GGML_ASSERT` aborts the process rather than returning an
//! error, so callers validate before they call. See `README.md` for the build and for what in ggml's C API fights
//! Rust.

/// The ggml commit the bindings were generated from and the submodule is pinned to.
pub const GGML_COMMIT: &str = "af97976c7810cdabb1863172f31c432dab767de7";

#[cfg(feature = "ggml")]
#[allow(
    non_upper_case_globals,
    non_camel_case_types,
    non_snake_case,
    dead_code,
    clippy::all,
    clippy::pedantic
)]
mod raw {
    include!(concat!(env!("OUT_DIR"), "/bindings.rs"));
}

#[cfg(feature = "ggml")]
pub use raw::*;

/// The CPU threads to run a graph with now: `configured`, but never more than `allowed`, the CPUs that may be used
/// at this moment. A `configured` of 0 or less is returned as it is: unset, so the count the engine was loaded with
/// stands, as before this cap existed.
///
/// More threads than allowed CPUs does not just waste them: ggml's threads wait for each other at every step, so a
/// thread the kernel has parked stalls the rest. Measured on an Android phone whose off-screen app is confined to
/// three cores: four threads did not finish a line in 400 s that three threads rendered in 87 s.
pub fn cap_threads(configured: i32, allowed: usize) -> i32 {
    if configured <= 0 {
        return configured;
    }
    configured.min(allowed.clamp(1, i32::MAX as usize) as i32)
}

/// The threads a graph asking for `configured` may run on while another asking for `beside` runs at once (#595: the
/// codec decoder beside the talker under the overlapped scheduler): `configured`, capped so that the two together ask
/// for no more than `allowed` CPUs, and never below one. The other graph keeps its own cap ([`cap_threads`]), so when
/// it alone takes every CPU this one still gets one.
pub fn threads_beside(configured: i32, beside: i32, allowed: usize) -> i32 {
    if configured <= 0 {
        return configured;
    }
    let other = cap_threads(beside.max(0), allowed).max(0) as usize;
    cap_threads(configured, allowed.saturating_sub(other).max(1))
}

/// The CPUs the calling thread may run on, as `std::thread::available_parallelism` reports them, read afresh.
///
/// * **Linux and Android:** the calling thread's affinity mask (`sched_getaffinity(0)`), and cgroup CPU quotas. A
///   cpuset applies to every thread of a process, so on Android, where an app is moved to a smaller cpuset when it
///   leaves the screen, the render thread's mask follows it.
/// * **Windows:** the number of logical processors (`GetSystemInfo`). It does **not** see affinity or job-object
///   limits, so on Windows this cap never lowers the count below the machine's processors.
/// * **macOS:** the number of logical CPUs.
pub fn allowed_cpus_now() -> usize {
    std::thread::available_parallelism().map(|n| n.get()).unwrap_or(1)
}

/// How long a read of the allowed CPUs is reused.
pub const ALLOWED_CPUS_TTL: std::time::Duration = std::time::Duration::from_millis(100);

/// The cache rule, apart from the clock and the reader: reuse `last` while it is younger than [`ALLOWED_CPUS_TTL`],
/// else call `read`. Returns the count and the entry to keep.
pub fn cached_cpus(
    last: Option<(std::time::Instant, usize)>,
    now: std::time::Instant,
    read: impl FnOnce() -> usize,
) -> (usize, (std::time::Instant, usize)) {
    match last {
        Some((at, n)) if now.saturating_duration_since(at) < ALLOWED_CPUS_TTL => (n, (at, n)),
        _ => {
            let n = read();
            (n, (now, n))
        }
    }
}

/// [`allowed_cpus_now`], re-read at most every 100 ms: it re-reads cgroup files (about 23 us a call), and a render
/// computes many graphs a second. A change of cpuset is seen within 100 ms. The cache is per thread, because on Linux
/// and Android the read is the calling thread's affinity mask: two engines on threads with different masks each see
/// their own.
pub fn allowed_cpus() -> usize {
    use std::cell::Cell;
    thread_local! {
        static LAST: Cell<Option<(std::time::Instant, usize)>> = const { Cell::new(None) };
    }
    LAST.with(|last| {
        let (n, keep) = cached_cpus(last.get(), std::time::Instant::now(), allowed_cpus_now);
        last.set(Some(keep));
        n
    })
}

/// [`cap_threads`] against [`allowed_cpus`]: the count the engines run a graph with.
pub fn threads_now(configured: i32) -> i32 {
    cap_threads(configured, allowed_cpus())
}

/// A CPU backend with `threads` threads: the one call that makes one. On a build with CPU variants (arm64 Android)
/// it first loads the variant chosen for this CPU ([`cpu_variant`]); null if that fails (said on stderr and, on
/// Android, in the log) or if ggml cannot make the backend.
///
/// # Safety
/// The caller owns the returned handle and frees it with `ggml_backend_free`.
#[cfg(feature = "ggml")]
pub unsafe fn cpu_backend_init(threads: i32) -> ggml_backend_t {
    if let Err(e) = variants::ensure_loaded() {
        variants::say_once(&format!("ggtts: no ggml CPU code could be loaded: {e}"));
        return std::ptr::null_mut();
    }
    let b = ggml_backend_init_by_type(GGML_BACKEND_DEVICE_TYPE_CPU, std::ptr::null());
    if !b.is_null() {
        set_cpu_threads(b, threads);
    }
    b
}

/// The environment variable NVIDIA's libraries read to override TF32 tensor-core math; `0` disables it in cuBLAS.
pub const TF32_OVERRIDE: &str = "NVIDIA_TF32_OVERRIDE";

/// ggml's CUDA switch for its graph fusions: `1` turns them off (`ggml-cuda/ggml-cuda.cu`, read once into a static at
/// the first graph a process computes).
pub const DISABLE_FUSION: &str = "GGML_CUDA_DISABLE_FUSION";

/// What an engine needs of CUDA's f32 math (#1332).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CudaPrecision {
    /// Full f32 products: cuBLAS without TF32 ([`TF32_OVERRIDE`] `0`) and ggml's fusions off ([`DISABLE_FUSION`]
    /// `1`). VoxCPM and Kitten-TTS 2 need it to match their CPU path.
    F32,
    /// ggml's defaults, TF32 and fusions on: faster, and enough for an engine whose checks pass with them
    /// (Qwen3-TTS).
    Fast,
}

/// What [`cuda_backend_init`] does with a request, given what the process settled on. Kept apart from the backend so
/// both orders can be tested without a GPU.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CudaPrecisionStep {
    /// The first CUDA request in the process: settle on it, setting the two variables first if it is `F32`.
    Settle(CudaPrecision),
    /// The process already runs at this precision, or at a higher one this request accepts.
    Proceed,
    /// A `Fast` request in a process settled on `F32`: it runs, at f32 and so slower.
    ProceedInF32,
    /// An `F32` request in a process that opened CUDA without it: the variables are read once, so it cannot get it.
    Refuse,
}

/// The step for `want`, where `settled` is the precision the process's first CUDA request settled on and `env_f32`
/// whether the environment already asks for f32 ([`env_asks_f32`]; a process started with both variables set gets
/// f32 whatever its first engine asked for).
pub fn cuda_precision_step(settled: Option<CudaPrecision>, want: CudaPrecision, env_f32: bool) -> CudaPrecisionStep {
    use CudaPrecision::*;
    match (settled, want) {
        (None, w) => CudaPrecisionStep::Settle(w),
        (Some(F32), F32) | (Some(Fast), Fast) => CudaPrecisionStep::Proceed,
        (Some(F32), Fast) => CudaPrecisionStep::ProceedInF32,
        (Some(Fast), F32) if env_f32 => CudaPrecisionStep::Proceed,
        (Some(Fast), F32) => CudaPrecisionStep::Refuse,
    }
}

/// Whether the environment asks cuBLAS for full f32 and ggml for no fusions.
pub fn env_asks_f32() -> bool {
    std::env::var(TF32_OVERRIDE).as_deref() == Ok("0")
        && std::env::var(DISABLE_FUSION).is_ok_and(|v| v.trim().parse::<i32>().unwrap_or(0) != 0)
}

/// The refusal [`cuda_backend_init`] returns for an `F32` request in a process that opened CUDA without it.
pub const CUDA_F32_REFUSED: &str = "CUDA was already opened without f32 precision in this process (by an engine \
     that runs with TF32 on), and the switches are read once per process; set NVIDIA_TF32_OVERRIDE=0 and \
     GGML_CUDA_DISABLE_FUSION=1 before the process starts, or load this engine first";

#[cfg(feature = "ggml")]
static CUDA_SETTLED: std::sync::Mutex<Option<CudaPrecision>> = std::sync::Mutex::new(None);
#[cfg(feature = "ggml")]
static CUDA_SLOWER_NOTE: std::sync::Once = std::sync::Once::new();

/// A CUDA backend at `want` precision: the one call every engine makes one with (#1332). `Ok(null)` if ggml has no
/// CUDA device or no CUDA backend; `Err` if `want` cannot be had in this process.
///
/// cuBLAS and ggml read [`TF32_OVERRIDE`] and [`DISABLE_FUSION`] once per process, so the first CUDA request settles
/// the precision for every engine after it ([`cuda_precision_step`]):
/// - `F32` first sets both (unless the caller set either; a value the caller set is kept, so
///   `NVIDIA_TF32_OVERRIDE=1` reproduces ggml's TF32 behaviour). A later `Fast` engine then runs at f32, slower, and
///   says so once in the log (target `ggtts`).
/// - `Fast` first sets nothing. A later `F32` engine is refused with [`CUDA_F32_REFUSED`], unless the process was
///   started with both variables asking for f32.
///
/// A host that opened CUDA itself before any ggtts engine is outside this: the variables are then the host's to set
/// at its start.
///
/// # Safety
/// The caller owns the returned handle and frees it with `ggml_backend_free`. A first `F32` call sets two
/// environment variables; it must not race another thread reading or writing the environment, which holds where the
/// engines call it, on the thread that loads the engine and before that engine starts any.
#[cfg(feature = "ggml")]
pub unsafe fn cuda_backend_init(want: CudaPrecision) -> Result<ggml_backend_t, String> {
    let mut settled = CUDA_SETTLED.lock().unwrap_or_else(|e| e.into_inner());
    match cuda_precision_step(*settled, want, env_asks_f32()) {
        CudaPrecisionStep::Settle(p) => {
            if p == CudaPrecision::F32 {
                for (name, value) in [(TF32_OVERRIDE, "0"), (DISABLE_FUSION, "1")] {
                    if std::env::var_os(name).is_none() {
                        std::env::set_var(name, value);
                    }
                }
            }
            // Settled only once CUDA is open: an open that found no device leaves no CUDA state to settle.
            let b = ggml_backend_init_by_type(GGML_BACKEND_DEVICE_TYPE_GPU, std::ptr::null());
            if !b.is_null() {
                *settled = Some(p);
            }
            return Ok(b);
        }
        CudaPrecisionStep::Proceed => {}
        CudaPrecisionStep::ProceedInF32 => CUDA_SLOWER_NOTE.call_once(|| {
            tracing::info!(
                target: "ggtts",
                component = "ggml",
                event = "cuda_precision",
                "CUDA runs at f32 in this process (an engine that needs it opened CUDA first), so a TF32 engine runs slower"
            );
        }),
        CudaPrecisionStep::Refuse => return Err(CUDA_F32_REFUSED.into()),
    }
    Ok(ggml_backend_init_by_type(
        GGML_BACKEND_DEVICE_TYPE_GPU,
        std::ptr::null(),
    ))
}

#[cfg(test)]
mod cuda_precision_tests {
    use super::CudaPrecision::{Fast, F32};
    use super::CudaPrecisionStep::*;
    use super::*;

    #[test]
    fn the_first_request_settles_and_fast_sets_nothing() {
        assert_eq!(cuda_precision_step(None, Fast, false), Settle(Fast));
        assert_eq!(cuda_precision_step(None, F32, false), Settle(F32));
        // Qwen3-TTS alone: every later request is Fast too, and nothing ever asks for the variables.
        assert_eq!(cuda_precision_step(Some(Fast), Fast, false), Proceed);
    }

    #[test]
    fn f32_after_fast_is_refused_unless_the_process_started_with_f32() {
        assert_eq!(cuda_precision_step(Some(Fast), F32, false), Refuse);
        assert_eq!(cuda_precision_step(Some(Fast), F32, true), Proceed);
    }

    #[test]
    fn fast_after_f32_runs_at_f32() {
        assert_eq!(cuda_precision_step(Some(F32), Fast, false), ProceedInF32);
        assert_eq!(cuda_precision_step(Some(F32), F32, true), Proceed);
    }

    #[test]
    fn the_refusal_names_the_fix() {
        assert!(CUDA_F32_REFUSED.contains("NVIDIA_TF32_OVERRIDE=0"));
        assert!(CUDA_F32_REFUSED.contains("GGML_CUDA_DISABLE_FUSION=1"));
    }
}

/// Whether `b` runs on the CPU. Asked of the backend's device, so it holds whether the CPU code is linked in or
/// loaded as a variant (`ggml_backend_is_cpu` lives in the CPU code, which a variant build does not link).
///
/// # Safety
/// `b` must be a live backend.
#[cfg(feature = "ggml")]
pub unsafe fn backend_is_cpu(b: ggml_backend_t) -> bool {
    let d = ggml_backend_get_device(b);
    !d.is_null() && ggml_backend_dev_type(d) == GGML_BACKEND_DEVICE_TYPE_CPU
}

/// Set a CPU backend's thread count, through the backend's registry (`ggml_backend_set_n_threads`), so it works
/// whether the CPU code is linked in or loaded as a variant. Returns whether the backend took it.
///
/// # Safety
/// `b` must be a live CPU backend.
#[cfg(feature = "ggml")]
pub unsafe fn set_cpu_threads(b: ggml_backend_t, threads: i32) -> bool {
    let d = ggml_backend_get_device(b);
    if d.is_null() {
        return false;
    }
    let reg = ggml_backend_dev_backend_reg(d);
    let f = ggml_backend_reg_get_proc_address(reg, c"ggml_backend_set_n_threads".as_ptr());
    if f.is_null() {
        return false;
    }
    let f: unsafe extern "C" fn(ggml_backend_t, std::os::raw::c_int) = std::mem::transmute(f);
    f(b, threads);
    true
}

/// A CPU threadpool that outlives the graphs it runs (#593). Without one, ggml makes a disposable pool for every
/// compute (when built without OpenMP, as on Android): it starts `threads - 1` threads and joins them again, for each
/// of a frame's sixteen graphs. Attached to a CPU backend ([`ThreadPool::attach`]), every compute on that backend
/// reuses these threads. Its size is fixed when it is made: a compute asking for more threads runs on the pool's
/// (ggml caps it), so the pool never grows.
///
/// Made and freed through the CPU registry's proc addresses (`ggml_threadpool_new`, `ggml_threadpool_free`,
/// `ggml_backend_cpu_set_threadpool`), so it is the same call on a static build and on a build whose CPU code is
/// loaded as a variant (arm64 Android).
#[cfg(feature = "ggml")]
pub struct ThreadPool {
    pool: ggml_threadpool_t,
    threads: i32,
    free: ThreadpoolFree,
    set: ThreadpoolSet,
}

#[cfg(feature = "ggml")]
type ThreadpoolNew = unsafe extern "C" fn(*mut ggml_threadpool_params) -> ggml_threadpool_t;
#[cfg(feature = "ggml")]
type ThreadpoolFree = unsafe extern "C" fn(ggml_threadpool_t);
#[cfg(feature = "ggml")]
type ThreadpoolSet = unsafe extern "C" fn(ggml_backend_t, ggml_threadpool_t);

// SAFETY: the pool is driven only from the thread computing a graph on a backend it is attached to, one compute at a
// time; ggml's worker threads synchronise with that thread inside the compute.
#[cfg(feature = "ggml")]
unsafe impl Send for ThreadPool {}

/// The three CPU registry functions a [`ThreadPool`] needs, or why one is missing.
#[cfg(feature = "ggml")]
unsafe fn threadpool_procs() -> Result<(ThreadpoolNew, ThreadpoolFree, ThreadpoolSet), String> {
    variants::ensure_loaded()?;
    let dev = ggml_backend_dev_by_type(GGML_BACKEND_DEVICE_TYPE_CPU);
    if dev.is_null() {
        return Err("no CPU device".into());
    }
    let reg = ggml_backend_dev_backend_reg(dev);
    let proc = |name: &std::ffi::CStr| {
        let f = ggml_backend_reg_get_proc_address(reg, name.as_ptr());
        if f.is_null() {
            Err(format!("the CPU backend offers no {}", name.to_string_lossy()))
        } else {
            Ok(f)
        }
    };
    let new = proc(c"ggml_threadpool_new")?;
    let free = proc(c"ggml_threadpool_free")?;
    let set = proc(c"ggml_backend_cpu_set_threadpool")?;
    Ok((
        std::mem::transmute::<*mut std::ffi::c_void, ThreadpoolNew>(new),
        std::mem::transmute::<*mut std::ffi::c_void, ThreadpoolFree>(free),
        std::mem::transmute::<*mut std::ffi::c_void, ThreadpoolSet>(set),
    ))
}

/// Whether this build's CPU code offers the functions a [`ThreadPool`] is made with, and if not, why.
///
/// # Safety
/// Plain registry calls.
#[cfg(feature = "ggml")]
pub unsafe fn threadpool_available() -> Result<(), String> {
    threadpool_procs().map(|_| ())
}

#[cfg(feature = "ggml")]
impl ThreadPool {
    /// A pool of `threads` threads (the computing thread is one of them), polling for work at ggml's default level
    /// between computes. Refuses a count below one or above ggml's `GGML_MAX_N_THREADS` (512).
    ///
    /// # Safety
    /// Plain registry calls. The pool is freed on drop, which must come after every backend it is attached to is freed.
    pub unsafe fn new(threads: i32) -> Result<Self, String> {
        Self::new_with_sleep(threads, false)
    }

    /// Request a paused pool with no idle polling. OpenMP manages its own workers.
    ///
    /// # Safety
    /// The pool must outlive every backend it is attached to.
    pub unsafe fn new_sleeping(threads: i32) -> Result<Self, String> {
        Self::new_with_sleep(threads, true)
    }

    unsafe fn new_with_sleep(threads: i32, sleep_when_idle: bool) -> Result<Self, String> {
        if !(1..=512).contains(&threads) {
            return Err(format!("a CPU threadpool needs 1 to 512 threads, not {threads}"));
        }
        let (new, free, set) = threadpool_procs()?;
        let mut params = ggml_threadpool_params_default(threads);
        if sleep_when_idle {
            params.poll = 0;
            params.paused = true;
        }
        let pool = new(&mut params);
        if pool.is_null() {
            return Err(format!("ggml could not start a pool of {threads} threads"));
        }
        Ok(Self {
            pool,
            threads,
            free,
            set,
        })
    }

    /// The threads it was made with; a compute never runs on more.
    pub fn threads(&self) -> i32 {
        self.threads
    }

    /// Run every later compute on CPU backend `b` on this pool. Returns whether it did: false for a null or non-CPU
    /// backend, which is left alone.
    ///
    /// # Safety
    /// `b` must be null or live, and freed before this pool is.
    pub unsafe fn attach(&self, b: ggml_backend_t) -> bool {
        if b.is_null() || !backend_is_cpu(b) {
            return false;
        }
        (self.set)(b, self.pool);
        true
    }
}

/// Run later computes on CPU backend `b` on a disposable pool per compute again, as ggml does by default. A null or
/// non-CPU backend, or a build without the threadpool functions, is left alone.
///
/// # Safety
/// `b` must be null or live.
#[cfg(feature = "ggml")]
pub unsafe fn detach_threadpool(b: ggml_backend_t) {
    if b.is_null() || !backend_is_cpu(b) {
        return;
    }
    if let Ok((_, _, set)) = threadpool_procs() {
        set(b, std::ptr::null_mut());
    }
}

#[cfg(feature = "ggml")]
impl Drop for ThreadPool {
    fn drop(&mut self) {
        // SAFETY: owned and freed once; the owner frees every backend using it first (see `new`).
        unsafe { (self.free)(self.pool) }
    }
}

/// ggml's CPU repack buffer type (`CPU_REPACK`), or null if the CPU code offers none. Found through the CPU registry's
/// `ggml_backend_dev_get_extra_bufts`, so it is the same call on a static build and on a variant build. A weight
/// placed in it is rearranged into interleaved blocks when it is set, and multiplied by ggml's GEMM/GEMV kernels for
/// that layout. It can only be set whole and never read back, and only `mul_mat` reads it.
///
/// # Safety
/// Plain registry calls; the returned type lives for the process.
#[cfg(feature = "ggml")]
pub unsafe fn cpu_repack_buffer_type() -> ggml_backend_buffer_type_t {
    if variants::ensure_loaded().is_err() {
        return std::ptr::null_mut();
    }
    let dev = ggml_backend_dev_by_type(GGML_BACKEND_DEVICE_TYPE_CPU);
    if dev.is_null() {
        return std::ptr::null_mut();
    }
    let reg = ggml_backend_dev_backend_reg(dev);
    let f = ggml_backend_reg_get_proc_address(reg, c"ggml_backend_dev_get_extra_bufts".as_ptr());
    if f.is_null() {
        return std::ptr::null_mut();
    }
    let f: unsafe extern "C" fn(ggml_backend_dev_t) -> *mut ggml_backend_buffer_type_t = std::mem::transmute(f);
    // `GGTTS_CPU_EXTRA_BUFT` names another of ggml's extra CPU buffer types instead (`CPU_KLEIDIAI` on a KleidiAI
    // build), to measure its kernels (#722). Unset is `CPU_REPACK`.
    let want = std::env::var("GGTTS_CPU_EXTRA_BUFT").unwrap_or_else(|_| "CPU_REPACK".into());
    let mut p = f(dev);
    while !p.is_null() && !(*p).is_null() {
        if std::ffi::CStr::from_ptr(ggml_backend_buft_name(*p)).to_bytes() == want.as_bytes() {
            return *p;
        }
        p = p.add(1);
    }
    std::ptr::null_mut()
}

/// The CPU features ggml's CPU code reports (`ggml_backend_get_features`): `NEON`, `DOTPROD`, `MATMUL_INT8` and so
/// on, for the code actually loaded.
///
/// # Safety
/// Plain registry calls.
#[cfg(feature = "ggml")]
pub unsafe fn cpu_features() -> Vec<String> {
    let mut out = Vec::new();
    if variants::ensure_loaded().is_err() {
        return out;
    }
    let dev = ggml_backend_dev_by_type(GGML_BACKEND_DEVICE_TYPE_CPU);
    if dev.is_null() {
        return out;
    }
    let reg = ggml_backend_dev_backend_reg(dev);
    let f = ggml_backend_reg_get_proc_address(reg, c"ggml_backend_get_features".as_ptr());
    if f.is_null() {
        return out;
    }
    let f: unsafe extern "C" fn(ggml_backend_reg_t) -> *mut ggml_backend_feature = std::mem::transmute(f);
    let mut p = f(reg);
    while !p.is_null() && !(*p).name.is_null() {
        out.push(std::ffi::CStr::from_ptr((*p).name).to_string_lossy().into_owned());
        p = p.add(1);
    }
    out
}

/// Whether ggml at [`GGML_COMMIT`] repacks a q8_0 weight of `rows` rows (`ne[1]`) on a CPU with `features`: on ARM
/// with NEON and int8 matrix multiply (`q8_0_4x8`) or dot product (`q8_0_4x4`), when the rows are a multiple of 4
/// (`ggml_repack_get_optimal_repack_type` in `src/ggml-cpu/repack.cpp`). It has no q8_0 repack for x86 at this pin.
/// A weight placed in the repack buffer without a kernel would abort the process when set, so this decides first.
pub fn repacks_q8_0<S: AsRef<str>>(rows: i64, features: &[S]) -> bool {
    let has = |f: &str| features.iter().any(|x| x.as_ref() == f);
    rows > 0 && rows % 4 == 0 && has("NEON") && (has("MATMUL_INT8") || has("DOTPROD"))
}

/// Whether ggml at [`GGML_COMMIT`] repacks a q4_0 weight of `rows` rows (`ne[1]`) on an ARM CPU with `features`:
/// with NEON and int8 matrix multiply (`q4_0_4x8`) or dot product (`q4_0_4x4`), when the rows are a multiple of 4
/// (`ggml_repack_get_optimal_repack_type`). An SVE CPU with 256-bit vectors takes `q4_0_8x8` when the rows are a
/// multiple of 8, and otherwise falls through to the 4-row layouts, so the rule here holds there too. ggml also
/// repacks q4_0 on x86 with AVX2 (`q4_0_8x8`); this says no there, so x86 keeps its plain path until that is measured.
pub fn repacks_q4_0<S: AsRef<str>>(rows: i64, features: &[S]) -> bool {
    let has = |f: &str| features.iter().any(|x| x.as_ref() == f);
    rows > 0 && rows % 4 == 0 && has("NEON") && (has("MATMUL_INT8") || has("DOTPROD"))
}

/// Whether ggml repacks a weight of ggml type `type_` and `rows` rows on a CPU with `features`: q8_0
/// ([`repacks_q8_0`]) and q4_0 ([`repacks_q4_0`]). Every other type stays on the plain path.
#[cfg(feature = "ggml")]
pub fn repacks<S: AsRef<str>>(type_: ggml_type, rows: i64, features: &[S]) -> bool {
    match type_ {
        GGML_TYPE_Q8_0 => repacks_q8_0(rows, features),
        GGML_TYPE_Q4_0 => repacks_q4_0(rows, features),
        _ => false,
    }
}

/// The ggml CPU code this process runs: `built in` on a build without CPU variants, the chosen variant's name (such
/// as `android_armv8.6_1`) once one is loaded, or `not loaded yet`.
#[cfg(feature = "ggml")]
pub fn cpu_variant() -> String {
    variants::current()
}

/// The variant's name in a CPU variant's file name: `libggml-cpu-android_armv8.6_1.so` -> `android_armv8.6_1`.
pub fn variant_name(file: &str) -> &str {
    file.strip_prefix("libggml-cpu-")
        .and_then(|s| s.strip_suffix(".so"))
        .unwrap_or(file)
}

/// Choose the CPU variant to load: among `files`, the one `score` rates highest (0 means it cannot run on this
/// CPU), or the one `forced` names (a variant name, from `GGTTS_CPU_VARIANT`), which must exist and be able to run.
/// Returns the file and its score. Kept apart from loading, so the rule is tested on any host.
pub fn choose_variant<'a>(
    files: &[&'a str],
    forced: Option<&str>,
    mut score: impl FnMut(&str) -> i32,
) -> Result<(&'a str, i32), String> {
    let names = || files.iter().map(|f| variant_name(f)).collect::<Vec<_>>().join(", ");
    if let Some(want) = forced {
        let Some(file) = files.iter().copied().find(|f| variant_name(f) == want) else {
            return Err(format!(
                "GGTTS_CPU_VARIANT={want} is not one of the variants built: {}",
                names()
            ));
        };
        let s = score(file);
        if s <= 0 {
            return Err(format!(
                "GGTTS_CPU_VARIANT={want} cannot run on this CPU (it lacks an extension it needs)"
            ));
        }
        return Ok((file, s));
    }
    let mut best: Option<(&str, i32)> = None;
    for &f in files {
        let s = score(f);
        if s > 0 && best.is_none_or(|(_, b)| s > b) {
            best = Some((f, s));
        }
    }
    best.ok_or_else(|| format!("none of the CPU variants can run on this CPU: {}", names()))
}

#[cfg(all(feature = "ggml", not(ggml_cpu_dl)))]
mod variants {
    pub fn ensure_loaded() -> Result<(), String> {
        Ok(())
    }
    pub fn current() -> String {
        "built in".into()
    }
    pub fn say_once(msg: &str) {
        tracing::info!(target: "ggtts", component = "ggml", event = "cpu_variant", "{msg}");
    }
}

/// Loading a CPU variant: each variant file is opened by name (the dynamic linker finds it beside the library on
/// Android, packed in the APK or extracted, and through `LD_LIBRARY_PATH` for the command line), asked for its
/// `ggml_backend_score` and closed; the best is then loaded into ggml's registry with `ggml_backend_load`. This is
/// ggml's own `ggml_backend_load_best` without its directory scan, which cannot see libraries packed in an APK.
#[cfg(all(feature = "ggml", ggml_cpu_dl))]
mod variants {
    use std::ffi::{CStr, CString};
    use std::os::raw::{c_char, c_int, c_void};
    use std::sync::{Mutex, OnceLock};

    extern "C" {
        fn dlopen(file: *const c_char, flags: c_int) -> *mut c_void;
        fn dlsym(handle: *mut c_void, name: *const c_char) -> *mut c_void;
        fn dlclose(handle: *mut c_void) -> c_int;
    }
    const RTLD_NOW: c_int = 2;

    #[cfg(target_os = "android")]
    #[link(name = "log")]
    extern "C" {
        fn __android_log_write(prio: c_int, tag: *const c_char, text: *const c_char) -> c_int;
    }

    static LOADED: OnceLock<Result<(String, i32), String>> = OnceLock::new();
    static SAID: Mutex<bool> = Mutex::new(false);

    /// As the engine's log event (target `ggtts`, #865), once per process. On Android, while no subscriber is installed
    /// (the variant loads before the C ABI installs logcat's), straight to the log as well, so it is never lost.
    pub fn say_once(msg: &str) {
        let mut said = SAID.lock().unwrap_or_else(|e| e.into_inner());
        if *said {
            return;
        }
        *said = true;
        say(msg);
    }

    fn say(msg: &str) {
        tracing::info!(target: "ggtts", component = "ggml", event = "cpu_variant", "{msg}");
        #[cfg(target_os = "android")]
        if !tracing::dispatcher::has_been_set() {
            if let Ok(text) = CString::new(msg) {
                // SAFETY: both strings are NUL-terminated and live for the call. 4 is ANDROID_LOG_INFO.
                unsafe { __android_log_write(4, c"ggtts".as_ptr(), text.as_ptr()) };
            }
        }
    }

    fn score(file: &str) -> i32 {
        let Ok(path) = CString::new(file) else { return 0 };
        // SAFETY: dlopen/dlsym/dlclose on a NUL-terminated name; the symbol is ggml's `int ggml_backend_score(void)`,
        // which only reads the CPU's feature bits.
        unsafe {
            let h = dlopen(path.as_ptr(), RTLD_NOW);
            if h.is_null() {
                return 0;
            }
            let f = dlsym(h, c"ggml_backend_score".as_ptr());
            let s = if f.is_null() {
                0
            } else {
                let f: unsafe extern "C" fn() -> c_int = std::mem::transmute(f);
                f()
            };
            dlclose(h);
            s
        }
    }

    fn load() -> Result<(String, i32), String> {
        let files: Vec<&str> = env!("GGTTS_GGML_CPU_VARIANT_FILES").split(',').collect();
        let forced = std::env::var("GGTTS_CPU_VARIANT").ok().filter(|s| !s.is_empty());
        let (file, s) = super::choose_variant(&files, forced.as_deref(), score)?;
        let path = CString::new(file).map_err(|e| e.to_string())?;
        // SAFETY: a NUL-terminated name; ggml keeps the library open for the life of the process.
        let reg = unsafe { super::ggml_backend_load(path.as_ptr()) };
        if reg.is_null() {
            return Err(format!("ggml could not load {file}"));
        }
        // SAFETY: a live registry's name is a NUL-terminated string it owns.
        let reg_name = unsafe { CStr::from_ptr(super::ggml_backend_reg_name(reg)) }
            .to_string_lossy()
            .into_owned();
        let how = if forced.is_some() {
            "forced by GGTTS_CPU_VARIANT"
        } else {
            "the best this CPU can run"
        };
        say(&format!(
            "ggtts: ggml CPU variant {} ({how}; score {s}; backend {reg_name})",
            super::variant_name(file)
        ));
        Ok((file.to_string(), s))
    }

    pub fn ensure_loaded() -> Result<(), String> {
        LOADED.get_or_init(load).as_ref().map(|_| ()).map_err(Clone::clone)
    }

    pub fn current() -> String {
        match LOADED.get() {
            Some(Ok((file, _))) => super::variant_name(file).to_string(),
            Some(Err(e)) => format!("failed: {e}"),
            None => "not loaded yet".into(),
        }
    }
}

/// Whether to say that the cap lowered `configured` to `running`: only when it did, and only the first time `said`
/// is consulted for it (it is set then).
pub fn warn_once(configured: i32, running: i32, said: &std::sync::atomic::AtomicBool) -> bool {
    running < configured && !said.swap(true, std::sync::atomic::Ordering::Relaxed)
}

/// Before a graph compute: set every CPU backend on `sched` to [`threads_now`]`(configured)`. The count can change
/// between computes, because the CPUs a process may use can change while it runs. The thread count changes speed
/// only: the engines' output is the same at any count. A `configured` of 0 or less leaves the backends as loaded.
/// The first time the cap lowers the count, it says so once, as a `warn` log event at target `ggtts`. Returns whether
/// this call said so.
///
/// # Safety
/// `sched` must be a live scheduler.
#[cfg(feature = "ggml")]
pub unsafe fn cap_sched_threads(sched: ggml_backend_sched_t, configured: i32) -> bool {
    static WARNED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    if configured <= 0 {
        return false;
    }
    let n = threads_now(configured);
    let said = warn_once(configured, n, &WARNED);
    if said {
        tracing::warn!(
            target: "ggtts",
            component = "ggml",
            event = "threads_capped",
            "{configured} CPU threads were asked for, but only {n} CPUs may be used now; running {n} (more threads \
             than CPUs would stall). Said once."
        );
    }
    for i in 0..ggml_backend_sched_get_n_backends(sched) {
        let b = ggml_backend_sched_get_backend(sched, i);
        if !b.is_null() && backend_is_cpu(b) {
            set_cpu_threads(b, n);
        }
    }
    said
}

/// `GGML_PAD(x, n)`: a function-like macro, which bindgen does not translate. `n` must be a power of two.
pub const fn pad_to(x: i64, n: i64) -> i64 {
    (x + n - 1) & !(n - 1)
}

/// `GGML_ROPE_TYPE_NEOX`, `GGML_ROPE_TYPE_MROPE`: rope modes are `#define`d ints, re-stated here so code that
/// does not enable `ggml` can still name them in tests.
pub mod rope_mode {
    pub const NORMAL: i32 = 0;
    pub const NEOX: i32 = 2;
    pub const MROPE: i32 = 8;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pad_matches_the_macro() {
        assert_eq!(pad_to(0, 32), 0);
        assert_eq!(pad_to(1, 32), 32);
        assert_eq!(pad_to(256, 256), 256);
        assert_eq!(pad_to(257, 256), 512);
    }

    #[test]
    fn threads_are_capped_at_the_allowed_cpus() {
        assert_eq!(cap_threads(4, 8), 4, "room: the configured count");
        assert_eq!(cap_threads(4, 3), 3, "an off-screen app on three cores");
        assert_eq!(cap_threads(4, 1), 1);
        assert_eq!(cap_threads(4, 0), 1, "at least one");
        assert_eq!(cap_threads(0, 8), 0, "unset stays unset: the loaded count stands");
        assert_eq!(cap_threads(-2, 8), -2);
        assert_eq!(cap_threads(8, usize::MAX), 8);
    }

    /// #595 AC2: a decoder beside the talker gets what the talker leaves of the allowed CPUs, never below one, and the
    /// two together never ask for more than are allowed while the talker leaves any.
    #[test]
    fn threads_beside_another_graph_share_the_allowed_cpus() {
        assert_eq!(threads_beside(4, 4, 12), 4, "room for both");
        assert_eq!(threads_beside(8, 8, 12), 4, "the sum is capped: 8 + 4 = 12");
        assert_eq!(threads_beside(8, 4, 8), 4);
        assert_eq!(
            threads_beside(4, 12, 12),
            1,
            "the talker takes every CPU: the decoder keeps one"
        );
        assert_eq!(threads_beside(4, 16, 12), 1, "the talker's own cap applies first");
        assert_eq!(threads_beside(4, 4, 3), 1);
        assert_eq!(threads_beside(0, 4, 12), 0, "unset stays unset");
        for allowed in 1..=16usize {
            for t in 1..=16 {
                for d in 1..=16 {
                    let n = threads_beside(d, t, allowed);
                    assert!(n >= 1 && n <= d);
                    if (t as usize) < allowed {
                        assert!(
                            cap_threads(t, allowed) as usize + n as usize <= allowed,
                            "{d} beside {t} on {allowed}"
                        );
                    }
                }
            }
        }
    }

    /// A thread confined to one CPU must read one allowed CPU, so the cap gives it one thread, through every reader
    /// the engines use: the fresh read, the per-thread cached one, and `threads_now`. This is the case the cap exists
    /// for, made on any Linux machine (CI included) by restricting this test's own thread: a reader of the machine's
    /// processor count, a cache shared across threads, or a `threads_now` that skips the cap would fail here.
    ///
    /// The cache is warmed before the thread is confined, then read again past its TTL, so a cache that never
    /// refreshes fails too. The thread is confined to one CPU it is already allowed (the lowest in its own mask),
    /// not a fixed CPU 0, which a runner's cpuset may exclude; if the kernel refuses, the test says so and skips.
    #[cfg(any(target_os = "linux", target_os = "android"))]
    #[test]
    fn a_thread_confined_to_one_cpu_is_capped_to_one_thread() {
        extern "C" {
            fn sched_getaffinity(pid: i32, cpusetsize: usize, mask: *mut u64) -> i32;
            fn sched_setaffinity(pid: i32, cpusetsize: usize, mask: *const u64) -> i32;
        }
        let read = std::thread::spawn(|| {
            // pid 0 is the calling thread: only this spawned thread is confined; other tests are not affected.
            let mut mask = [0u64; 16];
            let size = std::mem::size_of_val(&mask);
            if unsafe { sched_getaffinity(0, size, mask.as_mut_ptr()) } != 0 {
                eprintln!(
                    "skipped: sched_getaffinity refused ({})",
                    std::io::Error::last_os_error()
                );
                return None;
            }
            let before = allowed_cpus(); // warms this thread's cache
            let Some(word) = mask.iter().position(|w| *w != 0) else {
                eprintln!("skipped: the thread's affinity mask is empty");
                return None;
            };
            let mut one = [0u64; 16];
            one[word] = 1u64 << mask[word].trailing_zeros();
            if unsafe { sched_setaffinity(0, size, one.as_ptr()) } != 0 {
                eprintln!(
                    "skipped: sched_setaffinity refused ({})",
                    std::io::Error::last_os_error()
                );
                return None;
            }
            std::thread::sleep(ALLOWED_CPUS_TTL + std::time::Duration::from_millis(20));
            Some((
                before,
                (allowed_cpus_now(), allowed_cpus(), threads_now(8), threads_now(0)),
            ))
        })
        .join()
        .unwrap();
        let Some((before, read)) = read else { return };
        assert_eq!(read, (1, 1, 1, 0), "one allowed CPU, so one thread; unset stays unset");
        if before == 1 {
            eprintln!("note: this machine allows one CPU already, so the stale-cache case is not exercised here");
        }
    }

    /// The cache's rule: a read younger than the TTL is reused, an older one is read again.
    #[test]
    fn the_cpu_count_is_reread_once_the_cache_is_stale() {
        use std::time::{Duration, Instant};
        let t0 = Instant::now();
        let fresh = Some((t0, 3));
        assert_eq!(cached_cpus(None, t0, || 8), (8, (t0, 8)), "nothing cached: read");
        let soon = t0 + Duration::from_millis(50);
        assert_eq!(
            cached_cpus(fresh, soon, || 8),
            (3, (t0, 3)),
            "younger than the TTL: reused, not read"
        );
        let later = t0 + ALLOWED_CPUS_TTL;
        assert_eq!(
            cached_cpus(fresh, later, || 8),
            (8, (later, 8)),
            "as old as the TTL: read again"
        );
    }

    /// The warning: said once, and only when the cap lowered the count.
    #[test]
    fn the_cap_is_said_once_and_only_when_it_lowers_the_count() {
        use std::sync::atomic::AtomicBool;
        let said = AtomicBool::new(false);
        assert!(!warn_once(4, 4, &said), "not lowered: nothing to say");
        assert!(warn_once(4, 3, &said), "lowered: said");
        assert!(!warn_once(4, 3, &said), "said once");
        assert!(!warn_once(8, 1, &said));
    }

    /// The cap on a live scheduler whose CPU backend was configured for far more threads than this process may use:
    /// the call is safe there and the graph's result is unchanged. (The CPU backend keeps its thread count private,
    /// so the count itself is checked through `cap_threads` above, and its effect by a run on a confined device.)
    #[cfg(feature = "ggml")]
    #[test]
    fn capping_a_live_scheduler_keeps_its_results() {
        unsafe {
            let cpu = cpu_backend_init(64);
            assert!(!cpu.is_null());
            assert!(backend_is_cpu(cpu));
            assert!(set_cpu_threads(cpu, 64));
            assert_eq!(cpu_variant(), "built in");
            let mut backends = [cpu];
            let sched = ggml_backend_sched_new(backends.as_mut_ptr(), std::ptr::null_mut(), 1, 64, false, true);
            assert!(!sched.is_null());
            let params = ggml_init_params {
                mem_size: 1 << 20,
                mem_buffer: std::ptr::null_mut(),
                no_alloc: true,
            };
            let ctx = ggml_init(params);
            let a = ggml_new_tensor_1d(ctx, GGML_TYPE_F32, 1024);
            let b = ggml_new_tensor_1d(ctx, GGML_TYPE_F32, 1024);
            let c = ggml_add(ctx, a, b);
            let gf = ggml_new_graph(ctx);
            ggml_build_forward_expand(gf, c);
            assert!(ggml_backend_sched_alloc_graph(sched, gf));
            let av: Vec<f32> = (0..1024).map(|i| i as f32).collect();
            let bv = vec![0.5f32; 1024];
            ggml_backend_tensor_set(a, av.as_ptr().cast(), 0, 4096);
            ggml_backend_tensor_set(b, bv.as_ptr().cast(), 0, 4096);
            // The only caller in this test process, so the once-only warning is this test's to see. On a machine
            // that allows 64 CPUs or more there is nothing to lower, so nothing to say.
            let lowers = allowed_cpus() < 64;
            assert_eq!(cap_sched_threads(sched, 64), lowers, "the first lowering is said");
            assert!(!cap_sched_threads(sched, 64), "and said once");
            assert!(!cap_sched_threads(sched, 0), "unset: nothing to say");
            assert_eq!(ggml_backend_sched_graph_compute(sched, gf), GGML_STATUS_SUCCESS);
            let mut out = vec![0f32; 1024];
            ggml_backend_tensor_get(c, out.as_mut_ptr().cast(), 0, 4096);
            assert!(out.iter().enumerate().all(|(i, v)| *v == i as f32 + 0.5));
            ggml_backend_sched_free(sched);
            ggml_backend_free(cpu);
            ggml_free(ctx);
        }
    }

    #[test]
    fn pin_is_a_full_sha() {
        assert_eq!(GGML_COMMIT.len(), 40);
        assert!(GGML_COMMIT.bytes().all(|b| b.is_ascii_hexdigit()));
    }

    #[cfg(feature = "ggml")]
    #[test]
    fn rope_modes_match_the_header() {
        assert_eq!(rope_mode::NEOX, GGML_ROPE_TYPE_NEOX as i32);
        assert_eq!(rope_mode::MROPE, GGML_ROPE_TYPE_MROPE as i32);
    }

    #[cfg(feature = "ggml")]
    #[test]
    fn links_and_runs_one_op() {
        // A 2x2 add through a no_alloc=false context: proves the archives link and the bindings' layouts are sane.
        unsafe {
            let params = ggml_init_params {
                mem_size: 1 << 20,
                mem_buffer: std::ptr::null_mut(),
                no_alloc: false,
            };
            let ctx = ggml_init(params);
            assert!(!ctx.is_null());
            let a = ggml_new_tensor_1d(ctx, GGML_TYPE_F32, 4);
            let b = ggml_new_tensor_1d(ctx, GGML_TYPE_F32, 4);
            let pa = (*a).data as *mut f32;
            let pb = (*b).data as *mut f32;
            for i in 0..4 {
                *pa.add(i) = i as f32;
                *pb.add(i) = 10.0;
            }
            let c = ggml_add(ctx, a, b);
            let gf = ggml_new_graph(ctx);
            ggml_build_forward_expand(gf, c);
            ggml_graph_compute_with_ctx(ctx, gf, 1);
            let pc = (*c).data as *const f32;
            let got: Vec<f32> = (0..4).map(|i| *pc.add(i)).collect();
            assert_eq!(got, vec![10.0, 11.0, 12.0, 13.0]);
            ggml_free(ctx);
        }
    }
}

#[cfg(test)]
mod variant_choice {
    use super::{choose_variant, variant_name};

    const FILES: [&str; 4] = [
        "libggml-cpu-android_armv8.0_1.so",
        "libggml-cpu-android_armv8.2_1.so",
        "libggml-cpu-android_armv8.6_1.so",
        "libggml-cpu-android_armv9.2_1.so",
    ];

    /// A phone with dot product and i8mm but no SME: ggml's scores for the four, with armv9.2 unable to run.
    fn fold5(f: &str) -> i32 {
        match variant_name(f) {
            "android_armv8.0_1" => 1,
            "android_armv8.2_1" => 3,
            "android_armv8.6_1" => 23,
            _ => 0,
        }
    }

    #[test]
    fn q8_0_repacks_only_on_arm_with_dot_product_and_rows_in_fours() {
        use super::repacks_q8_0;
        let fold5 = ["NEON", "ARM_FMA", "FP16_VA", "MATMUL_INT8", "DOTPROD"];
        assert!(repacks_q8_0(2048, &fold5));
        assert!(repacks_q8_0(4, &["NEON", "DOTPROD"]));
        assert!(!repacks_q8_0(2050, &fold5), "rows not a multiple of 4");
        assert!(!repacks_q8_0(0, &fold5));
        assert!(!repacks_q8_0(2048, &["NEON"]), "a baseline ARM CPU has no q8_0 kernel");
        assert!(
            !repacks_q8_0(2048, &["AVX2", "FMA", "F16C"]),
            "no x86 q8_0 repack at this pin"
        );
        assert!(!repacks_q8_0::<&str>(2048, &[]));
    }

    #[test]
    fn q4_0_repacks_on_arm_with_dot_product_or_i8mm_and_rows_in_fours() {
        use super::repacks_q4_0;
        let fold5 = ["NEON", "ARM_FMA", "FP16_VA", "MATMUL_INT8", "DOTPROD"];
        assert!(repacks_q4_0(2048, &fold5), "i8mm: q4_0_4x8");
        assert!(repacks_q4_0(3072, &["NEON", "DOTPROD"]), "dot product only: q4_0_4x4");
        assert!(repacks_q4_0(4, &["NEON", "MATMUL_INT8"]));
        assert!(!repacks_q4_0(2050, &fold5), "rows not a multiple of 4");
        assert!(!repacks_q4_0(0, &fold5));
        assert!(
            !repacks_q4_0(2048, &["NEON"]),
            "a baseline ARM CPU has no q4_0 repack kernel"
        );
        assert!(
            !repacks_q4_0(2048, &["AVX2", "FMA", "F16C"]),
            "x86 AVX2 has a q4_0 repack, deliberately not offered here"
        );
        assert!(!repacks_q4_0::<&str>(2048, &[]));
    }

    #[test]
    #[cfg(feature = "ggml")]
    fn repacks_takes_q8_0_and_q4_0_only() {
        use super::{repacks, GGML_TYPE_F16, GGML_TYPE_F32, GGML_TYPE_Q4_0, GGML_TYPE_Q4_K, GGML_TYPE_Q8_0};
        let fold5 = ["NEON", "ARM_FMA", "FP16_VA", "MATMUL_INT8", "DOTPROD"];
        assert!(repacks(GGML_TYPE_Q8_0, 2048, &fold5));
        assert!(repacks(GGML_TYPE_Q4_0, 2048, &fold5));
        for t in [GGML_TYPE_F32, GGML_TYPE_F16, GGML_TYPE_Q4_K] {
            assert!(
                !repacks(t, 2048, &fold5),
                "type {t} is never placed in the repack buffer"
            );
        }
        assert!(
            !repacks(GGML_TYPE_Q4_0, 2050, &fold5),
            "a refused q4_0 weight stays on the plain path"
        );
        assert!(!repacks(GGML_TYPE_Q4_0, 2048, &["NEON"]));
    }

    #[test]
    fn names_come_from_file_names() {
        assert_eq!(variant_name("libggml-cpu-android_armv8.6_1.so"), "android_armv8.6_1");
        assert_eq!(variant_name("other.so"), "other.so");
    }

    #[test]
    fn the_highest_score_that_can_run_wins() {
        assert_eq!(
            choose_variant(&FILES, None, fold5),
            Ok(("libggml-cpu-android_armv8.6_1.so", 23))
        );
        // Order does not matter.
        let rev: Vec<&str> = FILES.iter().rev().copied().collect();
        assert_eq!(
            choose_variant(&rev, None, fold5),
            Ok(("libggml-cpu-android_armv8.6_1.so", 23))
        );
    }

    #[test]
    fn an_old_cpu_gets_the_baseline_and_no_cpu_gets_an_error() {
        let old = |f: &str| i32::from(variant_name(f) == "android_armv8.0_1");
        assert_eq!(
            choose_variant(&FILES, None, old),
            Ok(("libggml-cpu-android_armv8.0_1.so", 1))
        );
        assert!(choose_variant(&FILES, None, |_| 0).is_err());
        assert!(choose_variant(&[], None, fold5).is_err());
    }

    #[test]
    fn a_forced_variant_must_exist_and_be_able_to_run() {
        assert_eq!(
            choose_variant(&FILES, Some("android_armv8.0_1"), fold5),
            Ok(("libggml-cpu-android_armv8.0_1.so", 1))
        );
        let e = choose_variant(&FILES, Some("android_armv9.2_1"), fold5).unwrap_err();
        assert!(e.contains("cannot run"), "{e}");
        let e = choose_variant(&FILES, Some("android_armv7"), fold5).unwrap_err();
        assert!(e.contains("not one of") && e.contains("android_armv8.6_1"), "{e}");
    }
}
