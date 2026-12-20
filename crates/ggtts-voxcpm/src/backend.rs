//! The ggml backend the generator's graphs run on: the CPU, with one scheduler.

use std::ptr;
use std::rc::Rc;

use ggtts_ggml_sys as g;

/// The largest graph the generator builds, in nodes.
pub const GRAPH_SIZE: usize = 16384;

pub struct Backend {
    pub threads: usize,
    /// The threads of a graph that may run at the same time as this backend's (the generator's, beside the
    /// decoder's under the overlapped scheduler). Given, every compute caps this backend's threads so the two
    /// together ask for no more CPUs than this process may use ([`g::threads_beside`], the rule Qwen3-TTS's codec
    /// decoder keeps); `None` caps them alone.
    pub beside: Option<i32>,
    pub(crate) backend: g::ggml_backend_t,
    pub(crate) sched: g::ggml_backend_sched_t,
}

impl Backend {
    /// A CPU backend running `threads` threads.
    pub fn cpu(threads: usize) -> Result<Rc<Self>, String> {
        Self::cpu_beside(threads, None)
    }

    /// A CPU backend running `threads` threads, capped at every compute to leave a graph of `beside` threads that
    /// runs at the same time its CPUs ([`Backend::beside`]).
    pub fn cpu_beside(threads: usize, beside: Option<i32>) -> Result<Rc<Self>, String> {
        // SAFETY: constructors; Self owns both handles and frees them in Drop.
        unsafe {
            let backend = g::cpu_backend_init(threads.max(1) as i32);
            if backend.is_null() {
                return Err("failed to initialise the CPU backend".into());
            }
            let mut list = [backend];
            let sched = g::ggml_backend_sched_new(list.as_mut_ptr(), ptr::null_mut(), 1, GRAPH_SIZE, false, true);
            if sched.is_null() {
                g::ggml_backend_free(backend);
                return Err("failed to create the backend scheduler".into());
            }
            Ok(Rc::new(Backend {
                threads: threads.max(1),
                beside,
                backend,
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
        // SAFETY: owned; the scheduler first.
        unsafe {
            g::ggml_backend_sched_free(self.sched);
            g::ggml_backend_free(self.backend);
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
