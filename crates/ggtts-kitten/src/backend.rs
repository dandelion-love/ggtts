//! Where the graphs run: the CPU, or the first CUDA device with the CPU as the scheduler's fallback for any op
//! the CUDA backend lacks (the arrangement ggtts's Qwen3-TTS engine uses). Weights and the KV cache live in the
//! device's own buffers; every graph runs through one scheduler.

use std::ptr;
use std::rc::Rc;

use ggtts_ggml_sys as g;

/// Where the graphs run.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Device {
    #[default]
    Cpu,
    /// The first CUDA device. Needs a ggml built with CUDA (`ggtts-ggml-sys/cuda`).
    Cuda,
}

impl Device {
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "cpu" => Some(Device::Cpu),
            "cuda" => Some(Device::Cuda),
            _ => None,
        }
    }
}

/// The process-wide precision switches, set by [`g::cuda_backend_init`] when the first CUDA request in the process asks
/// for `F32` (#1332). Why each matters for Kitten: ggml puts every cuBLAS handle in TF32 tensor-op mode
/// (`ggml/src/ggml-cuda/common.cuh`), so an f32 product of more than 16 columns (every convolution here is an f32
/// `im2col` and such a product, and so is attention over a prompt) rounds both operands to a 10-bit mantissa; and a
/// fused one-column product and add reads its precision from the add (`ggml-cuda/mmvf.cu:650`), so the
/// `GGML_PREC_F32` set on each generated token's output and down projections is lost and an f16 matrix is
/// accumulated in `half2`. Whether cuBLAS honours a value set inside the process is measured, not assumed:
/// `scripts/cuda_probe.sh` runs the decoder check once more with the override exported from the shell.
pub use g::{DISABLE_FUSION, TF32_OVERRIDE};

/// One line for a log: what this process asks of cuBLAS's TF32 math and of ggml's CUDA fusions.
pub fn cuda_note() -> String {
    let tf32 = match std::env::var(TF32_OVERRIDE).as_deref() {
        Ok("0") => format!("{TF32_OVERRIDE}=0: cuBLAS asked for full f32 products"),
        Ok(v) => format!("{TF32_OVERRIDE}={v}: cuBLAS may use TF32"),
        Err(_) => format!("{TF32_OVERRIDE} unset: cuBLAS uses TF32 (ggml's default)"),
    };
    let fusion = match std::env::var(DISABLE_FUSION).as_deref() {
        Ok(v) if v.trim().parse::<i32>().unwrap_or(0) != 0 => format!("{DISABLE_FUSION}={v}: fusions off"),
        Ok(v) => format!("{DISABLE_FUSION}={v}: fusions on"),
        Err(_) => format!("{DISABLE_FUSION} unset: fusions on (ggml's default)"),
    };
    format!("{tf32}; {fusion}")
}

/// The largest graph any Kitten graph builds, in nodes.
pub const GRAPH_SIZE: usize = 16384;

pub struct Backend {
    pub device: Device,
    pub threads: usize,
    pub backend: g::ggml_backend_t,
    fallback: g::ggml_backend_t,
    pub sched: g::ggml_backend_sched_t,
}

impl Backend {
    pub fn new(device: Device, threads: usize) -> Result<Rc<Self>, String> {
        // SAFETY: constructors; Self owns every handle and frees them in Drop.
        unsafe {
            let cpu = || g::cpu_backend_init(threads as i32);
            let backend = match device {
                Device::Cpu => cpu(),
                Device::Cuda => g::cuda_backend_init(g::CudaPrecision::F32)?,
            };
            if backend.is_null() {
                return Err(format!(
                    "failed to initialise the {device:?} backend (is ggml built with it?)"
                ));
            }
            let fallback = if device == Device::Cuda { cpu() } else { ptr::null_mut() };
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
                backend,
                fallback,
                sched,
            }))
        }
    }

    /// Allocate every tensor of a no-alloc context in this device's buffer.
    pub(crate) fn alloc(&self, ctx: *mut g::ggml_context) -> Result<g::ggml_backend_buffer_t, String> {
        // SAFETY: ctx is a live no-alloc context; the caller owns the returned buffer.
        let buf = unsafe { g::ggml_backend_alloc_ctx_tensors(ctx, self.backend) };
        if buf.is_null() {
            return Err(format!("failed to allocate a {:?} buffer", self.device));
        }
        Ok(buf)
    }
}

impl Drop for Backend {
    fn drop(&mut self) {
        // SAFETY: owned; the scheduler first.
        unsafe {
            g::ggml_backend_sched_free(self.sched);
            g::ggml_backend_free(self.backend);
            if !self.fallback.is_null() {
                g::ggml_backend_free(self.fallback);
            }
        }
    }
}
