//! The ggml backend the generator's graphs run on: the CPU, or the first CUDA device with the CPU as the scheduler's
//! fallback for any op the CUDA backend lacks (the arrangement Kitten-TTS 2 and Qwen3-TTS use). Weights live in the
//! device's own buffers, and every graph runs through one scheduler.

use std::ptr;
use std::rc::Rc;

use ggtts_ggml_sys as g;

/// The largest graph the generator builds, in nodes.
pub const GRAPH_SIZE: usize = 16384;

/// Where the graphs run.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Device {
    #[default]
    Cpu,
    /// The first CUDA device. Needs a ggml built with CUDA (this crate's `cuda` feature).
    Cuda,
}

/// The process-wide precision switches, set by [`g::cuda_backend_init`] for an `F32` request (#1332).
pub use g::{DISABLE_FUSION, TF32_OVERRIDE};

/// The widest product ggml's CUDA backend sends to its small-batch `mmf` kernel (`ggml-cuda/mmf.cu`,
/// `ggml_cuda_should_use_mmf`). On Ampere and later that kernel multiplies an f32 matrix on TF32 tensor cores
/// (`mma.cuh`, `m16n8k8 ... tf32`), rounding both operands to a 10-bit mantissa whatever precision the product
/// asks for, and no environment variable reaches it. One column goes to the f32 mat-vec kernel and more than this
/// many to cuBLAS, which honours [`TF32_OVERRIDE`]; so a product of 2 to 16 columns is padded to one more than this.
/// Kitten-TTS 2 does the same (`ggtts-kitten`'s `CUDA_MMF_MAX_COLS`).
pub const CUDA_MMF_MAX_COLS: i64 = 16;

/// `a` times `b` (`ggml_mul_mat`), held to f32 on CUDA: an unquantized product asks for f32 precision, and one of 2
/// to [`CUDA_MMF_MAX_COLS`] columns is padded with zero columns past the TF32 small-batch kernel, then cut back.
/// On the CPU it is the plain product. A quantized matrix is left to ggml's quantized kernels either way.
///
/// # Safety
/// `ctx`, `a` and `b` are live ggml handles of one graph.
pub(crate) unsafe fn mul_mat(
    device: Device,
    ctx: *mut g::ggml_context,
    a: *mut g::ggml_tensor,
    b: *mut g::ggml_tensor,
) -> *mut g::ggml_tensor {
    unsafe {
        if device != Device::Cuda || g::ggml_is_quantized((*a).type_) {
            return g::ggml_mul_mat(ctx, a, b);
        }
        let n = (*b).ne[1];
        if !(2..=CUDA_MMF_MAX_COLS).contains(&n) {
            let y = g::ggml_mul_mat(ctx, a, b);
            g::ggml_mul_mat_set_prec(y, g::GGML_PREC_F32);
            return y;
        }
        let b = if g::ggml_is_contiguous(b) {
            b
        } else {
            g::ggml_cont(ctx, b)
        };
        let padded = g::ggml_pad(ctx, b, 0, (CUDA_MMF_MAX_COLS + 1 - n) as i32, 0, 0);
        let y = g::ggml_mul_mat(ctx, a, padded);
        g::ggml_mul_mat_set_prec(y, g::GGML_PREC_F32);
        let (ne, nb) = ((*y).ne, (*y).nb);
        if ne[2] == 1 && ne[3] == 1 {
            // The first n columns of a matrix are contiguous.
            g::ggml_view_2d(ctx, y, ne[0], n, nb[1], 0)
        } else {
            g::ggml_cont(
                ctx,
                g::ggml_view_4d(ctx, y, ne[0], n, ne[2], ne[3], nb[1], nb[2], nb[3], 0),
            )
        }
    }
}

pub struct Backend {
    pub device: Device,
    pub threads: usize,
    /// The threads of a graph that may run at the same time as this backend's (the generator's, beside the
    /// decoder's under the overlapped scheduler). Given, every compute caps this backend's CPU threads so the two
    /// together ask for no more CPUs than this process may use ([`g::threads_beside`], the rule Qwen3-TTS's codec
    /// decoder keeps); `None` caps them alone.
    pub beside: Option<i32>,
    pub(crate) backend: g::ggml_backend_t,
    /// The CPU backend under a CUDA one, for the ops CUDA lacks; null on the CPU.
    fallback: g::ggml_backend_t,
    pub(crate) sched: g::ggml_backend_sched_t,
    // Dropped after Backend::drop frees the scheduler and the backend that uses it.
    _pool: Option<g::ThreadPool>,
}

impl Backend {
    /// A CPU backend running `threads` threads.
    pub fn cpu(threads: usize) -> Result<Rc<Self>, String> {
        Self::new(Device::Cpu, threads, None)
    }

    /// A CPU backend running `threads` threads, capped at every compute to leave a graph of `beside` threads that
    /// runs at the same time its CPUs ([`Backend::beside`]).
    pub fn cpu_beside(threads: usize, beside: Option<i32>) -> Result<Rc<Self>, String> {
        Self::new(Device::Cpu, threads, beside)
    }

    /// A backend on `device`. On CUDA, the CPU backend (with `threads` threads) runs whatever the CUDA backend
    /// cannot, and `beside` caps only those CPU threads.
    pub fn new(device: Device, threads: usize, beside: Option<i32>) -> Result<Rc<Self>, String> {
        Self::new_with_pool(device, threads, beside, false)
    }

    /// A backend with an optional persistent CPU threadpool. Each compute still applies its usual thread cap.
    pub fn new_with_pool(
        device: Device,
        threads: usize,
        beside: Option<i32>,
        persistent_pool: bool,
    ) -> Result<Rc<Self>, String> {
        if persistent_pool && device != Device::Cpu {
            return Err("VoxCPM persistent threadpool requires the CPU device".into());
        }

        let threads = threads.max(1);
        if persistent_pool && threads > 512 {
            return Err(format!(
                "VoxCPM persistent pool supports up to 512 threads, got {threads}"
            ));
        }
        // SAFETY: constructors; Self owns every handle and frees them in Drop.
        unsafe {
            let cpu = || g::cpu_backend_init(threads as i32);
            let backend = match device {
                Device::Cpu => cpu(),
                Device::Cuda => g::cuda_backend_init(g::CudaPrecision::F32)?,
            };
            if backend.is_null() {
                if device == Device::Cuda {
                    // No fallback to the CPU (#1278): the engine lists `cuda` as a device, so a load that asked
                    // for it and cannot have it is refused, and the log says so beside the error.
                    tracing::warn!(
                        target: "ggtts",
                        component = "load",
                        event = "device_refused",
                        fields_json = %r#"{"engine":"voxcpm","device":"cuda"}"#,
                        "load refused: voxcpm on cuda: no CUDA device was found"
                    );
                }
                return Err(match device {
                    Device::Cpu => "failed to initialise the CPU backend".into(),
                    Device::Cuda => "failed to initialise the CUDA backend: no CUDA device was found, or ggml was \
                                     built without CUDA"
                        .into(),
                });
            }
            let fallback = match device {
                Device::Cpu => ptr::null_mut(),
                Device::Cuda => {
                    let f = cpu();
                    if f.is_null() {
                        g::ggml_backend_free(backend);
                        return Err("failed to initialise the CPU backend under CUDA".into());
                    }
                    f
                }
            };
            let mut list = vec![backend];
            if !fallback.is_null() {
                list.push(fallback);
            }
            let sched = g::ggml_backend_sched_new(
                list.as_mut_ptr(),
                ptr::null_mut(),
                list.len() as i32,
                GRAPH_SIZE,
                false,
                true,
            );
            if sched.is_null() {
                g::ggml_backend_free(backend);
                if !fallback.is_null() {
                    g::ggml_backend_free(fallback);
                }
                return Err("failed to create the backend scheduler".into());
            }
            let mut owned = Self {
                device,
                threads,
                beside,
                backend,
                fallback,
                sched,
                _pool: None,
            };
            if persistent_pool {
                let pool = g::ThreadPool::new_sleeping(threads as i32)?;
                if !pool.attach(backend) {
                    return Err("failed to attach the VoxCPM persistent CPU threadpool".into());
                }
                owned._pool = Some(pool);
            }
            Ok(Rc::new(owned))
        }
    }

    /// The threads a compute runs on now: [`Backend::threads`], capped beside [`Backend::beside`] when given.
    pub fn compute_threads(&self) -> i32 {
        compute_threads(self.threads as i32, self.beside, g::allowed_cpus())
    }

    /// Allocate every tensor of `ctx` on the backend.
    pub(crate) fn alloc(&self, ctx: *mut g::ggml_context) -> Result<g::ggml_backend_buffer_t, String> {
        // SAFETY: `ctx` is a live no-alloc context; the caller owns the returned buffer.
        let buf = unsafe { g::ggml_backend_alloc_ctx_tensors(ctx, self.backend) };
        match buf.is_null() {
            true => Err("failed to allocate tensors on the backend".into()),
            false => Ok(buf),
        }
    }
}

impl Drop for Backend {
    fn drop(&mut self) {
        // SAFETY: owned; the scheduler first, then the backends it ran on.
        unsafe {
            g::ggml_backend_sched_free(self.sched);
            g::ggml_backend_free(self.backend);
            if !self.fallback.is_null() {
                g::ggml_backend_free(self.fallback);
            }
        }
    }
}

/// [`Backend::compute_threads`] for `allowed` CPUs.
pub fn compute_threads(threads: i32, beside: Option<i32>, allowed: usize) -> i32 {
    match beside {
        Some(other) => g::threads_beside(threads, other, allowed),
        None => threads,
    }
}

#[cfg(test)]
mod tests {
    use super::{compute_threads, Backend, Device};

    #[test]
    fn invalid_persistent_pool_requests_fail_before_native_setup() {
        for (device, threads, message) in [(Device::Cuda, 4, "CPU device"), (Device::Cpu, 513, "512 threads")] {
            let err = Backend::new_with_pool(device, threads, None, true).err().unwrap();
            assert!(err.contains(message), "{err}");
        }
    }

    /// The decoder beside the generator, at 1, 2 and 4 CPUs and every decoder count up to them: the two ask for no
    /// more CPUs than there are, except that each always keeps one; alone, the decoder keeps its count.
    #[test]
    fn the_decoder_leaves_the_generator_its_cpus() {
        for cpus in [1usize, 2, 4] {
            for generator in 1..=cpus as i32 {
                for decoder in 1..=cpus as i32 {
                    let n = compute_threads(decoder, Some(generator), cpus);
                    assert!(n >= 1, "{cpus} {generator} {decoder}");
                    assert!(n <= decoder, "{cpus} {generator} {decoder}: {n}");
                    if generator < cpus as i32 {
                        assert!(
                            generator + n <= cpus as i32,
                            "{cpus} cpus, generator {generator}, decoder {n}"
                        );
                    } else {
                        assert_eq!(n, 1, "the generator takes every CPU: the decoder keeps one");
                    }
                }
            }
        }
        assert_eq!(compute_threads(3, Some(1), 4), 3);
        assert_eq!(compute_threads(4, Some(2), 4), 2);
        assert_eq!(compute_threads(4, None, 4), 4);
    }
}
