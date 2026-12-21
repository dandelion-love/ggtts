//! The compute backend and its scheduler, as qwen3-tts.cpp sets them up (`src/gguf_loader.cpp:29-55`,
//! `src/decoder/decoder_loader.cpp:453-484`, `src/transformer/transformer_loader.cpp:252-266`): on CPU, one CPU
//! backend; on CUDA, the CUDA backend first and a CPU backend as the scheduler's fallback.

use std::ptr;

use ggtts_core::engine::EngineError;
use ggtts_ggml_sys as g;

/// The CPUs a pool of `threads` threads keeps its `threads - 1` workers on (#986): the CPUs whose capacity is above
/// the smallest and below the largest, the middle cluster of a phone's CPU. [`Cpu::place_workers`] narrows it to the
/// CPUs the process may use at the time. The computing thread, left to the
/// scheduler, then has the biggest core to itself, and no worker lands on a little core. On a Galaxy Z Fold5 Android's
/// scheduler sometimes kept two of the pool's threads on the one prime core. ggml's barrier spins, so each wait then
/// lasted a scheduler slice, and the first prefill after load took 13-35 s instead of 0.4 s. Each worker gets the
/// whole cluster, never one core: a thread held to a single core the CPU controller pauses has its affinity reset.
/// Empty, so nothing is pinned, when the capacities cannot be read, when the middle cluster has fewer CPUs than the
/// workers, for one thread, or with `GGTTS_CPU_PIN=0`. Every CPU the system has counts, not only those allowed now:
/// a load in the background, held to the little cores, still finds the cluster for the reads after it.
pub fn worker_cpus(threads: usize) -> Vec<usize> {
    if threads < 2 || std::env::var("GGTTS_CPU_PIN").is_ok_and(|v| v == "0") {
        return Vec::new();
    }
    let mut ranked: Vec<(u64, usize)> = Vec::new();
    for cpu in 0..CPU_LIMIT {
        if !std::path::Path::new(&format!("/sys/devices/system/cpu/cpu{cpu}")).exists() {
            break;
        }
        let path = format!("/sys/devices/system/cpu/cpu{cpu}/cpu_capacity");
        match std::fs::read_to_string(&path)
            .ok()
            .and_then(|s| s.trim().parse::<u64>().ok())
        {
            Some(cap) => ranked.push((cap, cpu)),
            None => return Vec::new(),
        }
    }
    pick_worker_cpus(ranked, threads)
}

/// CPU numbers [`worker_cpus`] looks at, ggml's own limit.
const CPU_LIMIT: usize = 512;

/// Where the workers go, given the middle cluster `middle` and the CPUs `allowed` now: the cluster's allowed CPUs when
/// they are at least `workers`, else every allowed CPU, which undoes the pin. Android narrows a thread's CPUs to its
/// process's cpuset (on a Galaxy Z Fold5, `0-2` in the background, `0-6` in the foreground and `0-7` on top), so
/// three workers kept to the one middle CPU a cpuset might leave would spin on one core, the stall the pin removes.
pub fn worker_target(middle: &[usize], allowed: &[usize], workers: usize) -> Vec<usize> {
    let kept: Vec<usize> = middle.iter().copied().filter(|c| allowed.contains(c)).collect();
    if kept.len() >= workers.max(1) {
        kept
    } else {
        allowed.to_vec()
    }
}

/// [`worker_cpus`]' choice from `(capacity, cpu)` pairs: the CPUs strictly between the smallest and largest capacity,
/// in ascending order; empty when they are fewer than the `threads - 1` workers.
pub fn pick_worker_cpus(ranked: Vec<(u64, usize)>, threads: usize) -> Vec<usize> {
    let (Some(lo), Some(hi)) = (ranked.iter().map(|r| r.0).min(), ranked.iter().map(|r| r.0).max()) else {
        return Vec::new();
    };
    let mut cpus: Vec<usize> = ranked.iter().filter(|r| r.0 > lo && r.0 < hi).map(|r| r.1).collect();
    if threads < 2 || cpus.len() < threads - 1 {
        return Vec::new();
    }
    cpus.sort_unstable();
    cpus
}

/// The CPUs this thread may run on.
#[cfg(any(target_os = "linux", target_os = "android"))]
fn allowed_cpu_list() -> Vec<usize> {
    caller_affinity().map_or_else(Vec::new, |set| {
        (0..libc::CPU_SETSIZE as usize)
            .filter(|&c| unsafe { libc::CPU_ISSET(c, &set) })
            .collect()
    })
}
#[cfg(not(any(target_os = "linux", target_os = "android")))]
fn allowed_cpu_list() -> Vec<usize> {
    Vec::new()
}

/// This thread's CPU affinity; none where it cannot be read.
#[cfg(any(target_os = "linux", target_os = "android"))]
fn caller_affinity() -> Option<libc::cpu_set_t> {
    // SAFETY: a zeroed cpu_set_t is valid, and sched_getaffinity writes at most its size.
    unsafe {
        let mut set: libc::cpu_set_t = std::mem::zeroed();
        (libc::sched_getaffinity(0, std::mem::size_of::<libc::cpu_set_t>(), &mut set) == 0).then_some(set)
    }
}

/// The name the talker's pool workers carry (at most 15 bytes, the kernel's limit).
const WORKER_NAME: &str = "ggtts-cpu";

/// Set this thread's name, returning the old one; none where it cannot be read or set.
#[cfg(any(target_os = "linux", target_os = "android"))]
fn rename_thread(name: &str) -> Option<String> {
    let mut old = [0u8; 16];
    let new = std::ffi::CString::new(name).ok()?;
    // SAFETY: PR_GET_NAME writes at most 16 bytes; PR_SET_NAME reads a NUL-terminated string.
    unsafe {
        if libc::prctl(libc::PR_GET_NAME, old.as_mut_ptr()) != 0 || libc::prctl(libc::PR_SET_NAME, new.as_ptr()) != 0 {
            return None;
        }
    }
    let end = old.iter().position(|&b| b == 0).unwrap_or(old.len());
    Some(String::from_utf8_lossy(&old[..end]).into_owned())
}
#[cfg(not(any(target_os = "linux", target_os = "android")))]
fn rename_thread(_: &str) -> Option<String> {
    None
}

/// The ids of this process's threads named `name`, other than the calling thread.
#[cfg(any(target_os = "linux", target_os = "android"))]
fn named_tasks(name: &str) -> Vec<i32> {
    // SAFETY: gettid has no preconditions.
    let me = unsafe { libc::gettid() };
    let Ok(dir) = std::fs::read_dir("/proc/self/task") else {
        return Vec::new();
    };
    dir.filter_map(|e| e.ok()?.file_name().to_str()?.parse::<i32>().ok())
        .filter(|&t| t != me)
        .filter(|t| std::fs::read_to_string(format!("/proc/self/task/{t}/comm")).is_ok_and(|c| c.trim_end() == name))
        .collect()
}
#[cfg(not(any(target_os = "linux", target_os = "android")))]
fn named_tasks(_: &str) -> Vec<i32> {
    Vec::new()
}

/// Keep each thread of `tids` on the CPUs `cpus`; returns how many took. ggml's own placement
/// (`strict_cpu`) compiles to nothing on Android, whose C library does not define `__gnu_linux__`.
#[cfg(any(target_os = "linux", target_os = "android"))]
fn pin_threads(tids: &[i32], cpus: &[usize]) -> usize {
    if cpus.is_empty() {
        return 0;
    }
    // SAFETY: a zeroed cpu_set_t is valid; sched_setaffinity reads at most its size.
    unsafe {
        let mut set: libc::cpu_set_t = std::mem::zeroed();
        for &c in cpus {
            libc::CPU_SET(c, &mut set);
        }
        tids.iter()
            .filter(|&&tid| libc::sched_setaffinity(tid, std::mem::size_of::<libc::cpu_set_t>(), &set) == 0)
            .count()
    }
}
#[cfg(not(any(target_os = "linux", target_os = "android")))]
fn pin_threads(_: &[i32], _: &[usize]) -> usize {
    0
}

/// Where the graphs run.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Device {
    #[default]
    Cpu,
    /// The first CUDA device. Needs the `cuda` feature.
    Cuda,
}

impl Device {
    pub fn is_cuda(self) -> bool {
        self == Device::Cuda
    }

    /// `cpu` or `cuda`.
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "cpu" => Some(Device::Cpu),
            "cuda" => Some(Device::Cuda),
            _ => None,
        }
    }

    /// A fresh backend of this device's type; the CPU one gets `threads` threads. Null on failure.
    pub(crate) fn init_backend(self, threads: i32) -> g::ggml_backend_t {
        // SAFETY: plain constructor calls; the caller owns the handle.
        unsafe {
            match self {
                Device::Cpu => g::cpu_backend_init(threads),
                // Fast never fails: TF32 is enough for Qwen3-TTS, so it runs at whatever the process settled on.
                Device::Cuda => g::cuda_backend_init(g::CudaPrecision::Fast).unwrap_or(ptr::null_mut()),
            }
        }
    }
}

/// The reference's default thread count: half the hardware threads, at least one
/// (`default_cpu_thread_count`, `src/gguf_loader.cpp`).
pub fn default_threads() -> i32 {
    let n = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(1) / 2;
    n.max(1) as i32
}

/// The compute backend (CPU, or CUDA with a CPU fallback) and a scheduler over them.
pub struct Cpu {
    pub device: Device,
    pub backend: g::ggml_backend_t,
    fallback: g::ggml_backend_t,
    pub sched: g::ggml_backend_sched_t,
    /// The CPU threads asked for; each compute runs with no more than the process may use then
    /// ([`g::cap_sched_threads`]).
    pub threads: i32,
    /// The threads of a graph that may run at the same time as this one ([`g::threads_beside`]); none caps this
    /// one's threads alone.
    pub beside: Option<i32>,
    /// The persistent threadpool every compute on the CPU backends runs on (#593, `load.cpu_threadpool`
    /// `persistent`); none makes ggml start a disposable one per compute. Declared last, so it is freed after the
    /// backends that use it ([`Drop`] frees those first).
    pool: Option<g::ThreadPool>,
    /// The pool's worker threads, when they are placed (#986); empty when they are left to the scheduler.
    workers: Vec<i32>,
    /// The middle cluster the workers are kept to ([`worker_cpus`]).
    middle: Vec<usize>,
    /// The CPUs the workers were last logged on, so a read logs only a change.
    logged: Option<Vec<usize>>,
}

impl Cpu {
    /// Place the pool's workers for the CPUs this process may use now ([`worker_target`]), and log where they went
    /// when that changed. Called before each read: Android rewrites a thread's CPUs when its process moves between
    /// cpusets, so a placement made at load may be gone, or may no longer fit. Nothing when the workers are not placed.
    pub fn place_workers(&mut self) {
        if self.workers.is_empty() {
            return;
        }
        let (target, pinned) = self.apply_placement();
        if self.logged.as_ref() != Some(&target) {
            let pin = if target.iter().all(|c| self.middle.contains(c)) {
                "kept to"
            } else {
                "unpinned, on"
            };
            tracing::info!(
                target: "ggtts",
                component = "cpu",
                event = "pool_placed",
                "CPU pool: {pinned} of {} workers {pin} CPUs {target:?} (middle cluster {:?})",
                self.workers.len(),
                self.middle
            );
            self.logged = Some(target);
        }
    }

    /// Set the workers' CPUs to [`worker_target`] for now; returns the CPUs and how many workers took them.
    fn apply_placement(&self) -> (Vec<usize>, usize) {
        let target = worker_target(&self.middle, &allowed_cpu_list(), self.workers.len());
        let pinned = pin_threads(&self.workers, &target);
        (target, pinned)
    }

    /// Before a compute: the CPU backends get the configured threads, capped at the CPUs this process may use now,
    /// and at the persistent pool's threads when there is one. The last cap is ours, not ggml's: ggml caps a compute
    /// at its pool only when built without OpenMP, and with OpenMP a compute asking for more threads than the pool has
    /// indexes past the pool's workers (measured: a segfault on desktop Linux, #593).
    ///
    /// # Safety
    /// `self.sched` is live for as long as `self` is.
    pub unsafe fn cap_threads(&self) {
        let threads = match self.beside {
            Some(other) => g::threads_beside(self.threads, other, g::allowed_cpus()),
            None => self.threads,
        };
        let threads = match self.pool_threads() {
            Some(pool) if threads > 0 => threads.min(pool),
            _ => threads,
        };
        g::cap_sched_threads(self.sched, threads);
    }

    /// Run every later compute on this backend's CPU backends on one persistent threadpool of [`Self::threads`]
    /// threads (`persistent`), or on a disposable pool per compute, as ggml does by default (`!persistent`). A
    /// compute asking for fewer threads runs on that many of the pool's; one asking for more runs on the pool's, which
    /// never grows. A build whose CPU code lacks the threadpool functions is refused, never run without the pool.
    /// Exact: the thread count and its pool change speed only, never the samples.
    pub fn set_persistent_pool(&mut self, persistent: bool) -> Result<(), EngineError> {
        self.set_persistent_pool_placed(persistent, false)
    }

    /// As [`set_persistent_pool`](Self::set_persistent_pool); with `pin`, the pool's workers are kept to the middle
    /// CPU cluster ([`worker_cpus`], #986), each allowed all of it, and the computing thread is left to the scheduler.
    /// [`place_workers`](Self::place_workers) checks the placement again before each read. Pinning changes where the
    /// threads run, never the samples.
    pub fn set_persistent_pool_placed(&mut self, persistent: bool, pin: bool) -> Result<(), EngineError> {
        if !persistent {
            // SAFETY: both handles are live or null; a null pool detaches.
            unsafe {
                g::detach_threadpool(self.backend);
                g::detach_threadpool(self.fallback);
            }
            self.pool = None;
            self.workers = Vec::new();
            return Ok(());
        }
        // Made once, at the threads of the first call: a later call, even after the threads change, keeps it, so the
        // pool never grows mid-render (a compute asking for more runs on the pool's).
        if self.pool.is_some() {
            return Ok(());
        }
        // SAFETY: the pool outlives the backends it is attached to (field order and Drop above).
        unsafe {
            let threads = self.threads.max(1);
            let cpus = if pin { worker_cpus(threads as usize) } else { Vec::new() };
            // ggml's workers take the name of the thread that starts them, so a name of our own marks them.
            // Workers of an earlier pool in this process carry the name too, so only new ones count.
            let earlier = if cpus.is_empty() {
                Vec::new()
            } else {
                named_tasks(WORKER_NAME)
            };
            let renamed = if cpus.is_empty() {
                None
            } else {
                rename_thread(WORKER_NAME)
            };
            let made = g::ThreadPool::new(threads);
            if let Some(old) = renamed {
                rename_thread(&old);
            }
            let pool = made.map_err(|e| EngineError(format!("load.cpu_threadpool persistent: {e}")))?;
            if !cpus.is_empty() {
                self.workers = named_tasks(WORKER_NAME)
                    .into_iter()
                    .filter(|t| !earlier.contains(t))
                    .collect();
                self.middle = cpus;
                self.apply_placement();
            }
            let mut attached = false;
            for b in [self.backend, self.fallback] {
                attached |= pool.attach(b);
            }
            if attached {
                self.pool = Some(pool);
            }
        }
        Ok(())
    }

    /// The persistent pool's threads, if one is attached.
    pub fn pool_threads(&self) -> Option<i32> {
        self.pool.as_ref().map(|p| p.threads())
    }

    pub fn new(threads: i32, graph_size: usize) -> Result<Self, EngineError> {
        Self::on(Device::Cpu, threads, graph_size)
    }

    pub fn on(device: Device, threads: i32, graph_size: usize) -> Result<Self, EngineError> {
        let backend = device.init_backend(threads);
        if backend.is_null() {
            return Err(EngineError(format!("failed to initialize the {device:?} backend")));
        }
        let fallback = if device.is_cuda() {
            Device::Cpu.init_backend(threads)
        } else {
            ptr::null_mut()
        };
        // SAFETY: both handles are live; Self owns them and the scheduler.
        unsafe {
            let mut backends = vec![backend];
            if !fallback.is_null() {
                backends.push(fallback);
            }
            let sched = g::ggml_backend_sched_new(
                backends.as_mut_ptr(),
                ptr::null_mut(),
                backends.len() as i32,
                graph_size,
                false,
                true,
            );
            if sched.is_null() {
                g::ggml_backend_free(backend);
                if !fallback.is_null() {
                    g::ggml_backend_free(fallback);
                }
                return Err(EngineError("failed to create the backend scheduler".into()));
            }
            Ok(Self {
                device,
                backend,
                fallback,
                sched,
                threads,
                beside: None,
                pool: None,
                workers: Vec::new(),
                middle: Vec::new(),
                logged: None,
            })
        }
    }
}

impl Drop for Cpu {
    fn drop(&mut self) {
        // SAFETY: owned; freed once, scheduler first.
        unsafe {
            g::ggml_backend_sched_free(self.sched);
            g::ggml_backend_free(self.backend);
            if !self.fallback.is_null() {
                g::ggml_backend_free(self.fallback);
            }
        }
    }
}

/// A reusable buffer for graph metadata, and a no-alloc context over it for one graph build.
pub struct Meta {
    buf: Vec<u8>,
}

impl Meta {
    pub fn new(n_nodes: usize) -> Self {
        // SAFETY: size queries only.
        let size = unsafe { g::ggml_tensor_overhead() * n_nodes + g::ggml_graph_overhead_custom(n_nodes, false) };
        Self { buf: vec![0; size] }
    }

    /// A fresh no-alloc context over the buffer. The caller frees it with `ggml_free` before the next call.
    pub fn context(&mut self) -> *mut g::ggml_context {
        let params = g::ggml_init_params {
            mem_size: self.buf.len(),
            mem_buffer: self.buf.as_mut_ptr().cast(),
            no_alloc: true,
        };
        // SAFETY: the buffer outlives the context by the contract above.
        unsafe { g::ggml_init(params) }
    }
}

#[cfg(test)]
mod pin_tests {
    use super::pick_worker_cpus;

    // A Galaxy Z Fold5's capacities (Snapdragon 8 Gen 2), as read from sysfs: three little cores, four middle, one prime.
    fn sd8g2() -> Vec<(u64, usize)> {
        vec![
            (266, 0),
            (266, 1),
            (266, 2),
            (811, 3),
            (811, 4),
            (811, 5),
            (811, 6),
            (1024, 7),
        ]
    }

    #[test]
    fn workers_keep_to_the_middle_cluster() {
        assert_eq!(pick_worker_cpus(sd8g2(), 4), vec![3, 4, 5, 6]);
        assert_eq!(pick_worker_cpus(sd8g2(), 5), vec![3, 4, 5, 6]);
        assert_eq!(pick_worker_cpus(sd8g2(), 2), vec![3, 4, 5, 6]);
    }

    #[test]
    fn a_cpuset_that_leaves_too_few_middle_cpus_undoes_the_pin() {
        use super::worker_target;
        let middle = [3, 4, 5, 6];
        // Top app (0-7) and foreground (0-6): the whole cluster.
        assert_eq!(worker_target(&middle, &[0, 1, 2, 3, 4, 5, 6, 7], 3), vec![3, 4, 5, 6]);
        assert_eq!(worker_target(&middle, &[0, 1, 2, 3, 4, 5, 6], 3), vec![3, 4, 5, 6]);
        // Background on a Fold5 (0-2): no middle CPU, so every allowed CPU.
        assert_eq!(worker_target(&middle, &[0, 1, 2], 3), vec![0, 1, 2]);
        // A cpuset of the little cores and one middle core: three workers would share CPU 3, so they get all four.
        assert_eq!(worker_target(&middle, &[0, 1, 2, 3], 3), vec![0, 1, 2, 3]);
        assert_eq!(worker_target(&middle, &[0, 1, 2, 3, 4], 2), vec![3, 4]);
    }

    #[test]
    fn nothing_pinned_when_it_cannot_help() {
        assert!(pick_worker_cpus(sd8g2(), 1).is_empty());
        assert!(
            pick_worker_cpus(sd8g2(), 6).is_empty(),
            "five workers, four middle CPUs"
        );
        assert!(pick_worker_cpus(vec![(1024, 0), (1024, 1), (1024, 2)], 2).is_empty());
        // Two clusters, as on a 4+4 big.LITTLE part: no middle, so nothing is pinned (never onto little cores).
        assert!(pick_worker_cpus(vec![(400, 0), (400, 1), (1024, 2), (1024, 3)], 2).is_empty());
        assert!(pick_worker_cpus(Vec::new(), 4).is_empty());
    }

    // The pinning itself, on a host: a thread found by its name, pinned to the first CPU it may use.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_new_thread_is_found_and_pinned() {
        let cpu = super::allowed_cpu_list()[0];
        let (tx, rx) = std::sync::mpsc::channel::<()>();
        let t = std::thread::Builder::new()
            .name("pin-probe".into())
            .spawn(move || rx.recv().ok())
            .unwrap();
        let mut new: Vec<i32> = Vec::new();
        for _ in 0..100 {
            new = super::named_tasks("pin-probe");
            if !new.is_empty() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert_eq!(new.len(), 1, "the probe thread is listed");
        assert_eq!(super::pin_threads(&new, &[cpu]), 1);
        let mut set: libc::cpu_set_t = unsafe { std::mem::zeroed() };
        assert_eq!(
            unsafe { libc::sched_getaffinity(new[0], std::mem::size_of::<libc::cpu_set_t>(), &mut set) },
            0
        );
        let on: Vec<usize> = (0..libc::CPU_SETSIZE as usize)
            .filter(|&c| unsafe { libc::CPU_ISSET(c, &set) })
            .collect();
        assert_eq!(on, vec![cpu]);
        tx.send(()).unwrap();
        t.join().unwrap();
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_thread_started_under_a_new_name_carries_it_and_the_old_name_returns() {
        let t = std::thread::Builder::new()
            .name("rename-probe".into())
            .spawn(|| {
                let old = super::rename_thread("ggtts-cpu-t").unwrap();
                let (tx, rx) = std::sync::mpsc::channel::<()>();
                let child = std::thread::spawn(move || rx.recv().ok());
                std::thread::sleep(std::time::Duration::from_millis(20));
                let children = super::named_tasks("ggtts-cpu-t");
                super::rename_thread(&old);
                let back = super::rename_thread(&old).unwrap();
                tx.send(()).unwrap();
                child.join().unwrap();
                (old, children.len(), back)
            })
            .unwrap();
        let (old, children, back) = t.join().unwrap();
        assert_eq!(old, "rename-probe");
        assert_eq!(
            children, 1,
            "the child inherits the name; the renamed thread itself is left out"
        );
        assert_eq!(back, "rename-probe");
    }
}
