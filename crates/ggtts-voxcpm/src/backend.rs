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
        let threads = threads.max(1);
        // SAFETY: constructors; Self owns every handle and frees them in Drop.
        unsafe {
            let cpu = || g::cpu_backend_init(threads as i32);
            let backend = match device {
                Device::Cpu => cpu(),
                Device::Cuda => g::ggml_backend_init_by_type(g::GGML_BACKEND_DEVICE_TYPE_GPU, ptr::null()),
            };
            if backend.is_null() {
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
            Ok(Rc::new(Backend {
                device,
                threads,
                beside,
                backend,
                fallback,
                sched,
            }))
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
    use super::compute_threads;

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
