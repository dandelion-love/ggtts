//! The ggml backend the generator's graphs run on: the CPU, with one scheduler.

use std::ptr;
use std::rc::Rc;

use ggtts_ggml_sys as g;

/// The largest graph the generator builds, in nodes.
pub const GRAPH_SIZE: usize = 16384;

pub struct Backend {
    pub threads: usize,
    pub(crate) backend: g::ggml_backend_t,
    pub(crate) sched: g::ggml_backend_sched_t,
}

impl Backend {
    /// A CPU backend running `threads` threads.
    pub fn cpu(threads: usize) -> Result<Rc<Self>, String> {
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
                backend,
                sched,
            }))
        }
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
