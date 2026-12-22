//! The encoder: audio samples in, latent frames out. It is what reads a clip whose voice is to be cloned.
//!
//! VoxCPM's VAE encoder mirrors its decoder ([`crate::vae`]). A convolution of seven taps takes the one channel of
//! audio to the encoder's width; then, for each of the encoder's rates, three residual units (the decoder's own
//! kind) are followed by a snake activation and a downsampling, a convolution whose kernel is twice its stride and
//! which doubles the width; a last convolution of three taps gives each latent frame its channels. The reference
//! takes that convolution's output, the mean of the frame's distribution, as the frame: nothing is drawn.
//!
//! **Causal, so it runs in blocks.** No convolution reads a later sample, and what one reads from the past is a
//! fixed number of its own input columns, which is the carried state. [`Encoder::encode_block`] takes that state
//! in and gives it back, so a clip encoded a second at a time is the same arithmetic as the clip encoded at once,
//! and the memory it takes is one block's whatever the clip's length. A fresh state is all zeros, which is the
//! zero padding the reference starts a clip with.
//!
//! **Arithmetic.** The residual units are the decoder's. Every other convolution is a matrix product over a
//! window of its input: the window's columns are gathered so that a tap varies fastest and then the channel, which
//! is the order a convolution's weight is stored in, so the weight is used as the file holds it, at the type the
//! file holds it in, whether the file keeps its taps and inputs as two dimensions or as one.
//!
//! An encoder is loaded to prepare a reference and dropped once the reference is made: it shares no weights with
//! the decoder and a render does not need it. The reference is `voxcpm` 2.0.3's `AudioVAE.encode`;
//! `tests/encode.rs` holds the encoder to it.

use std::path::Path;
use std::ptr;
use std::rc::Rc;

use ggtts_ggml_sys as g;

use crate::backend::Backend;
use crate::layout::{self, downsampling_reach, Config, DILATIONS, ENCODER_PREFIX, MU_KERNEL};
use crate::vae::{Graph, Loader, Snake, Unit, T, TAPS};

/// The latent frames [`Encoder::encode`] hands [`Encoder::encode_block`] at a time: a second of audio.
pub const WHOLE_BLOCK: usize = 25;

struct Block {
    units: Vec<Unit>,
    act: Snake,
    /// The downsampling's weight, `[2 x stride x width, 2 x width]`.
    down: T,
    bias: T,
    stride: usize,
    /// The columns before its input the downsampling reads.
    reach: usize,
    width: usize,
}

/// A loaded encoder.
pub struct Encoder {
    be: Rc<Backend>,
    ctx: *mut g::ggml_context,
    buf: g::ggml_backend_buffer_t,
    pub config: Config,
    /// The first convolution's weight, `[taps, width]`.
    first: T,
    first_bias: T,
    blocks: Vec<Block>,
    /// The last convolution's weight, `[3 x width, latent channels]`.
    mu: T,
    mu_bias: T,
}

impl Drop for Encoder {
    fn drop(&mut self) {
        // SAFETY: owned by this encoder; nothing else holds them once it is dropped.
        unsafe {
            if !self.buf.is_null() {
                g::ggml_backend_buffer_free(self.buf);
            }
            g::ggml_free(self.ctx);
        }
    }
}

impl Encoder {
    /// Load the encoder half of the model file at `path` onto `be`. A file that states no encoder is refused.
    pub fn load(path: &Path, be: Rc<Backend>) -> Result<Encoder, String> {
        let at = |e: String| format!("{}: {e}", path.display());
        let layout = layout::inspect(path).map_err(|e| e.to_string())?;
        let config = layout.config.clone();
        let file_len = ggtts_core::fdpath::open(path)
            .and_then(|f| f.metadata())
            .map(|m| m.len())
            .ok();
        layout::check_encoder(&layout, file_len).map_err(|e| at(format!("no encoder to read a clip with: {e}")))?;
        let file = ggtts_core::fdpath::open(path).map_err(|e| at(e.to_string()))?;
        let tensors = 64 + config.encoder_rates.len() * 64;
        // SAFETY: a no-alloc context for the weights' headers; the encoder owns it and its buffer.
        let ctx = unsafe {
            g::ggml_init(g::ggml_init_params {
                mem_size: tensors * g::ggml_tensor_overhead(),
                mem_buffer: ptr::null_mut(),
                no_alloc: true,
            })
        };
        if ctx.is_null() {
            return Err("ggml_init failed for the encoder's weights".into());
        }
        let mut l = Loader {
            layout: &layout,
            file,
            ctx,
            pending: Vec::new(),
        };
        let built = Self::read(&mut l, &config);
        let pending = std::mem::take(&mut l.pending);
        let free = |e: String| {
            // SAFETY: nothing holds the context yet.
            unsafe { g::ggml_free(ctx) };
            e
        };
        let (first, first_bias, blocks, mu, mu_bias) = built.map_err(free)?;
        let buf = be.alloc(ctx).map_err(free)?;
        for (t, bytes) in &pending {
            // SAFETY: each tensor was made for exactly these bytes.
            unsafe {
                debug_assert_eq!(g::ggml_nbytes(*t), bytes.len());
                g::ggml_backend_tensor_set(*t, bytes.as_ptr().cast(), 0, bytes.len());
            }
        }
        Ok(Encoder {
            be,
            ctx,
            buf,
            config,
            first,
            first_bias,
            blocks,
            mu,
            mu_bias,
        })
    }

    #[allow(clippy::type_complexity)]
    fn read(l: &mut Loader, config: &Config) -> Result<(T, T, Vec<Block>, T, T), String> {
        let p = ENCODER_PREFIX;
        let dim = config.encoder_dim.ok_or("the file states no encoder")? as usize;
        let bias = |l: &mut Loader, name: String| -> Result<T, String> {
            let b = l.floats(&name)?;
            Ok(l.vector(&b))
        };
        // `[taps, 1, width]` in the file: a tap varies fastest, which is the window's order.
        let w = l.floats(&format!("{p}block.0.weight"))?;
        let first = l.tensor(0, [TAPS, dim], crate::vae::bytes_of(&w));
        let first_bias = bias(l, format!("{p}block.0.bias"))?;
        let mut blocks = Vec::new();
        let mut width = dim;
        for (i, rate) in config.encoder_rates.iter().enumerate() {
            let m = format!("{p}block.{}.block", i + 1);
            let mut units = Vec::new();
            for (unit, dilation) in DILATIONS.iter().enumerate() {
                units.push(l.unit(&format!("{m}.{unit}.block"), width, *dilation as usize)?);
            }
            let n = DILATIONS.len();
            let stride = *rate as usize;
            blocks.push(Block {
                units,
                act: l.snake(&format!("{m}.{n}.alpha"))?,
                down: l.matrix(&format!("{m}.{}.weight", n + 1), 2 * stride * width, 2 * width)?,
                bias: bias(l, format!("{m}.{}.bias", n + 1))?,
                stride,
                reach: downsampling_reach(config.version, *rate) as usize,
                width,
            });
            width *= 2;
        }
        let latent = config.vae_latent_dim as usize;
        let mu = l.matrix(&format!("{p}fc_mu.weight"), MU_KERNEL as usize * width, latent)?;
        let mu_bias = bias(l, format!("{p}fc_mu.bias"))?;
        Ok((first, first_bias, blocks, mu, mu_bias))
    }

    /// The rate of the samples the encoder reads.
    pub fn sample_rate(&self) -> u32 {
        self.config.sample_rate as u32
    }

    /// The channels of a latent frame.
    pub fn latent_dim(&self) -> usize {
        self.config.vae_latent_dim as usize
    }

    /// The samples the encoder reads for one latent frame.
    pub fn samples_per_frame(&self) -> usize {
        self.config.encoder_rates.iter().product::<u64>() as usize
    }

    /// The carried state's parts, as `(channels, columns)`, in the order the encoder reads them.
    pub fn state_shape(&self) -> Vec<(usize, usize)> {
        let reach = TAPS - 1;
        let mut out = vec![(1, reach)];
        for b in &self.blocks {
            out.extend(b.units.iter().map(|u| (b.width, reach * u.dilation)));
            out.push((b.width, b.reach));
        }
        let width = self.blocks.last().map_or(0, |b| 2 * b.width);
        out.push((width, MU_KERNEL as usize - 1));
        out
    }

    /// Encode a whole clip (a whole number of latent frames' samples, in -1..1) from a fresh state. Gives its
    /// latent frames, `frames[f * channels + c]`.
    pub fn encode(&self, samples: &[f32]) -> Result<Vec<f32>, String> {
        let hop = self.samples_per_frame();
        let mut state = Vec::new();
        let mut frames = Vec::with_capacity(samples.len() / hop.max(1) * self.latent_dim());
        for block in samples.chunks(WHOLE_BLOCK * hop) {
            frames.extend(self.encode_block(block, &mut state)?);
        }
        Ok(frames)
    }

    /// Encode the next samples of a clip (any whole number of latent frames' samples) and update `state`, which
    /// is empty at the clip's start. Every frame returned is final.
    pub fn encode_block(&self, samples: &[f32], state: &mut Vec<Vec<f32>>) -> Result<Vec<f32>, String> {
        let hop = self.samples_per_frame();
        if samples.is_empty() {
            return Ok(Vec::new());
        }
        if samples.len() % hop != 0 {
            return Err(format!(
                "the encoder reads {hop} samples for a latent frame and was handed {} samples, which is not a whole \
                 number of frames",
                samples.len()
            ));
        }
        if let Some(bad) = samples.iter().find(|s| !s.is_finite()) {
            return Err(format!("the clip holds a sample that is not a number ({bad})"));
        }
        let shape = self.state_shape();
        if state.is_empty() {
            *state = shape.iter().map(|(c, n)| vec![0.0; c * n]).collect();
        }
        if state.len() != shape.len() || state.iter().zip(&shape).any(|(s, (c, n))| s.len() != c * n) {
            return Err("the carried state is not this encoder's".into());
        }
        let mut gr = Graph::new(&self.be, state)?;
        let mut x = gr.input(1, samples.len(), samples);
        x = window(&mut gr, x, self.first, self.first_bias, TAPS, 1, TAPS - 1);
        for b in &self.blocks {
            for u in &b.units {
                // The encoder has many time columns to divide among workers. The decoder
                // often has only a few and keeps the original graph (#1379).
                x = gr.residual(x, u, cfg!(all(target_os = "android", target_arch = "aarch64")));
            }
            x = gr.snake(x, b.act);
            x = window(&mut gr, x, b.down, b.bias, 2 * b.stride, b.stride, b.reach);
        }
        let taps = MU_KERNEL as usize;
        let frames = window(&mut gr, x, self.mu, self.mu_bias, taps, 1, taps - 1);
        let (frames, carried) = gr.run(frames)?;
        *state = carried;
        Ok(frames)
    }
}

/// A causal convolution as a matrix product: `kernel` taps (a whole multiple of `stride`), `stride` columns apart,
/// reading `reach` columns before its input, which is a whole number of strides long. `w` is
/// `[kernel x channels, outputs]` with a tap varying fastest.
fn window(gr: &mut Graph, x: T, w: T, bias: T, kernel: usize, stride: usize, reach: usize) -> T {
    // SAFETY: the graph's context is live and every tensor belongs to it or to the encoder's weights; the shapes
    // are the ones the encoder's checked configuration gives.
    unsafe {
        let ctx = gr.ctx;
        let (channels, columns) = ((*x).ne[0] as usize, (*x).ne[1] as usize);
        let (outputs, pieces) = (columns / stride, kernel / stride);
        debug_assert!(columns % stride == 0 && kernel % stride == 0 && reach + stride >= kernel);
        let all = gr.with_past(x, reach);
        // The columns the windows cover: output `j` reads `kernel` of them from column `j x stride`.
        let used = (outputs + pieces - 1) * stride;
        let by_time = g::ggml_cont(ctx, g::ggml_transpose(ctx, gr.columns(all, 0, used)));
        // `[stride, strides, channels]`: a window is `pieces` strides in a row.
        let strides = g::ggml_reshape_3d(
            ctx,
            by_time,
            stride as i64,
            (outputs + pieces - 1) as i64,
            channels as i64,
        );
        let mut taps: T = ptr::null_mut();
        for i in 0..pieces {
            let piece = g::ggml_cont(
                ctx,
                g::ggml_view_3d(
                    ctx,
                    strides,
                    stride as i64,
                    outputs as i64,
                    channels as i64,
                    (*strides).nb[1],
                    (*strides).nb[2],
                    i * (*strides).nb[1],
                ),
            );
            taps = match i {
                0 => piece,
                _ => g::ggml_concat(ctx, taps, piece, 0),
            };
        }
        // `[kernel, outputs, channels]` to `[kernel, channels, outputs]`, and each output's window as one column.
        let windows = g::ggml_reshape_2d(
            ctx,
            g::ggml_cont(ctx, g::ggml_permute(ctx, taps, 0, 2, 1, 3)),
            (kernel * channels) as i64,
            outputs as i64,
        );
        gr.linear(w, bias, windows)
    }
}
