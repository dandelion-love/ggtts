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
//! are used, declared from LiteRT's `litert/c` headers at v2.4.1 (the version the Android build pins) in the shared
//! binding, `ggtts-litert` (#1231), which every engine's LiteRT parts use; this module is the codec decoder over it.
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

use std::ffi::{c_char, c_int, c_void, CStr};
use std::path::Path;
use std::ptr;

use ggtts_core::engine::{EngineError, Pcm};
// The binding is ggtts-litert's (#1231); this module is the codec decoder over it.
use ggtts_litert::*;
pub use ggtts_litert::{cache_file, Accel, LIBRARY};

#[path = "litert_stateful.rs"]
mod stateful;

use crate::codec::{CodecDecoder, Config};
use crate::stream::{Context, FrameDecoder, IncrementalDecoder};

/// The signature a decoder file exported with the GPU fixes carries (`codec_export_shared.py`'s `GPU_FIX_MARKER`).
pub const GPU_FIX_MARKER: &str = "gpufix1";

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
    /// The decoder file compiled, with the library, environment and model; it drops after this decoder's buffers
    /// are released (a field drops after [`Drop::drop`]).
    rt: Compiled,
    /// By frame count, ascending.
    windows: Vec<Window>,
    stateful: Option<stateful::StatefulWindow>,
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
        let gpu_fix = |keys: &[String]| {
            if accel.is_gpu() && !keys.iter().any(|k| k == GPU_FIX_MARKER) {
                return Err(err(format!(
                    "{} was exported without the rewrites LiteRT's GPU needs to decode it right (no {GPU_FIX_MARKER} \
                     signature); export it again with scripts/litert/codec_export_shared.py without --no-gpu-fix (the \
                     rewrites are its default, #747)",
                    tflite.display()
                )));
            }
            Ok(())
        };
        let cache = match accel {
            Accel::Cpu => cache.and_then(|dir| cache_file(dir, tflite)),
            Accel::Gpu | Accel::GpuFp16 => None,
        };
        let rt = Compiled::load(library, tflite, accel, threads, cache.as_deref(), gpu_fix)?;
        let mut d = Self {
            config,
            accel,
            rt,
            windows: Vec::new(),
            stateful: None,
        };
        // SAFETY: the model is compiled; the buffers made here are this decoder's and released in Drop.
        unsafe {
            d.stateful = stateful::StatefulWindow::find(&d)?;
            d.windows = d.find_windows()?;
        }
        Ok(d)
    }

    /// Every signature `t<N>` with codes `[1, 16, N]` int32 in and samples `[1, 1, N * k]` float32 out, with its
    /// buffers; refuses a file with neither whole-window nor stateful signatures.
    unsafe fn find_windows(&self) -> Result<Vec<Window>, EngineError> {
        let a = &self.rt.api;
        let mut n = 0usize;
        // SAFETY: the caller's; handles are this decoder's.
        unsafe {
            check((a.num_signatures)(self.rt.model, &mut n), "GetNumModelSignatures")?;
            let mut out = Vec::new();
            for i in 0..n {
                let mut sig: Handle = ptr::null_mut();
                check((a.signature)(self.rt.model, i, &mut sig), "GetModelSignature")?;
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
                    (a.input_requirements)(self.rt.compiled, i, 0, &mut req),
                    "GetCompiledModelInputBufferRequirements",
                )?;
                check(
                    (a.create_buffer)(self.rt.env, &ti, req, &mut w.input),
                    "CreateManagedTensorBuffer",
                )?;
                check(
                    (a.output_requirements)(self.rt.compiled, i, 0, &mut req),
                    "GetCompiledModelOutputBufferRequirements",
                )?;
                check(
                    (a.create_buffer)(self.rt.env, &to, req, &mut w.output),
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
        let a = &self.rt.api;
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
                (a.run)(self.rt.compiled, w.index, 1, ins.as_mut_ptr(), 1, outs.as_mut_ptr()),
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
        let a = &self.rt.api;
        // SAFETY: each buffer was made by this decoder and is released once, before `rt` releases the compiled
        // model, the model, the environment and the library.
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
    use super::*;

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
}
