//! The decoder: latent frames in, audio samples out.
//!
//! VoxCPM's VAE decoder is a stack of causal convolutions. A depthwise convolution and a widening read the latent
//! frame; then, for each of the decoder's rates, an upsampling (a transposed convolution whose kernel is twice its
//! stride) is followed by three residual units (a dilated depthwise convolution and a mixing matrix, each after a
//! snake activation); a last convolution brings the channels down to one, through a tanh.
//!
//! **Causal means it streams.** No convolution reads a later frame, so a sample is final as soon as its frame is
//! in. What a convolution reads from the past is a fixed number of its own input columns, and that is the whole of
//! the carried state: for each wide convolution its last `6 x dilation` input columns, and for each upsampling the
//! half of its last input frame's output that lands in the next frame. [`Vae::decode_block`] takes that state in
//! and gives it back, so a chunk decoded a patch at a time is the same arithmetic as the chunk decoded at once. A
//! fresh state is all zeros, which is the zero padding the reference implementation starts a chunk with.
//!
//! **Arithmetic.** The wide convolutions are depthwise, so each is seven shifted multiply-adds in 32-bit floats and
//! no matrix product; the mixing matrices and the upsamplings are matrix products at the type the file stores
//! their weights in. The reference is `voxcpm` 2.0.3's `AudioVAE`; `tests/decode.rs` holds the decoder to it.

use std::io::{Read, Seek, SeekFrom};
use std::path::Path;
use std::ptr;
use std::rc::Rc;

use ggtts_ggml_sys as g;

use crate::backend::{Backend, GRAPH_SIZE};
use crate::layout::{self, Config, Layout, Version, DECODER_PREFIX, DILATIONS, KERNEL};

pub(crate) type T = *mut g::ggml_tensor;

pub(crate) const TAPS: usize = KERNEL as usize;

/// The frames [`Vae::decode`] hands [`Vae::decode_block`] at a time. A whole chunk in one graph would hold every
/// stage's activations for the whole chunk at once; in blocks the peak is one block's.
pub const WHOLE_BLOCK: usize = 16;

/// A snake activation's two vectors: `alpha`, and `1 / (alpha + 1e-9)`.
#[derive(Clone, Copy)]
pub(crate) struct Snake {
    pub(crate) alpha: T,
    pub(crate) inverse: T,
}

/// A residual unit: a dilated depthwise convolution and a mixing matrix, each after a snake activation.
pub(crate) struct Unit {
    pub(crate) dilation: usize,
    pub(crate) first: Snake,
    pub(crate) taps: [T; TAPS],
    pub(crate) taps_bias: T,
    pub(crate) second: Snake,
    pub(crate) mix: T,
    pub(crate) mix_bias: T,
}

struct Block {
    /// The output rate's scale and offset for this block's input, where the decoder is conditioned on one.
    rate_condition: Option<(T, T)>,
    act: Snake,
    /// The half of the upsampling's kernel that lands in the input frame's own samples, `[in, out * rate]`.
    now: T,
    /// The half that lands in the next frame's.
    next: T,
    bias: T,
    rate: usize,
    out: usize,
    units: Vec<Unit>,
}

/// A loaded decoder.
pub struct Vae {
    be: Rc<Backend>,
    ctx: *mut g::ggml_context,
    buf: g::ggml_backend_buffer_t,
    pub config: Config,
    first_taps: [T; TAPS],
    first_bias: T,
    widen: T,
    widen_bias: T,
    blocks: Vec<Block>,
    last_act: Snake,
    last_taps: [T; TAPS],
    last_bias: T,
}

impl Drop for Vae {
    fn drop(&mut self) {
        // SAFETY: owned by this decoder; nothing else holds them once it is dropped.
        unsafe {
            if !self.buf.is_null() {
                g::ggml_backend_buffer_free(self.buf);
            }
            g::ggml_free(self.ctx);
        }
    }
}

/// A 16-bit float's value.
fn half(h: u16) -> f32 {
    let sign = u32::from(h >> 15) << 31;
    let exponent = u32::from(h >> 10) & 0x1f;
    let mantissa = u32::from(h) & 0x3ff;
    let bits = match (exponent, mantissa) {
        (0, 0) => sign,
        (0, mut m) => {
            // A subnormal: shift its leading bit up to the implicit place.
            let mut e = 113u32;
            while m & 0x400 == 0 {
                m <<= 1;
                e -= 1;
            }
            sign | (e << 23) | ((m & 0x3ff) << 13)
        }
        (31, m) => sign | 0x7f80_0000 | (m << 13),
        (e, m) => sign | ((e + 112) << 23) | (m << 13),
    };
    f32::from_bits(bits)
}

pub(crate) fn bytes_of(xs: &[f32]) -> Vec<u8> {
    xs.iter().flat_map(|x| x.to_le_bytes()).collect()
}

/// Reads the VAE's tensors out of the model file and makes the backend's copies.
pub(crate) struct Loader<'a> {
    pub(crate) layout: &'a Layout,
    pub(crate) file: std::fs::File,
    pub(crate) ctx: *mut g::ggml_context,
    pub(crate) pending: Vec<(T, Vec<u8>)>,
}

impl Loader<'_> {
    pub(crate) fn raw(&mut self, name: &str) -> Result<(Vec<u8>, u32), String> {
        let info = &self.layout.tensors[name];
        let elements: u64 = info.dims.iter().product();
        // SAFETY: a type the layout check accepted.
        let row = unsafe { g::ggml_row_size(info.ggml_type as g::ggml_type, elements as i64) };
        let mut bytes = vec![0u8; row];
        self.file
            .seek(SeekFrom::Start(self.layout.data_start + info.offset))
            .and_then(|_| self.file.read_exact(&mut bytes))
            .map_err(|e| format!("{name}: the file ends before its {row} bytes ({e})"))?;
        Ok((bytes, info.ggml_type))
    }

    /// A tensor the layout check held to the float types, as 32-bit floats.
    pub(crate) fn floats(&mut self, name: &str) -> Result<Vec<f32>, String> {
        let (bytes, ty) = self.raw(name)?;
        Ok(match ty {
            0 => bytes
                .chunks_exact(4)
                .map(|c| f32::from_le_bytes(c.try_into().unwrap()))
                .collect(),
            _ => bytes
                .chunks_exact(2)
                .map(|c| half(u16::from_le_bytes(c.try_into().unwrap())))
                .collect(),
        })
    }

    /// A backend tensor of `dims` and `ty` that will hold `bytes`.
    pub(crate) fn tensor(&mut self, ty: u32, dims: [usize; 2], bytes: Vec<u8>) -> T {
        // SAFETY: the loader's context is live and sized for every tensor the decoder makes.
        let t = unsafe { g::ggml_new_tensor_2d(self.ctx, ty as g::ggml_type, dims[0] as i64, dims[1] as i64) };
        self.pending.push((t, bytes));
        t
    }

    pub(crate) fn vector(&mut self, values: &[f32]) -> T {
        self.tensor(0, [values.len(), 1], bytes_of(values))
    }

    pub(crate) fn snake(&mut self, name: &str) -> Result<Snake, String> {
        let alpha = self.floats(name)?;
        let inverse: Vec<f32> = alpha.iter().map(|a| 1.0 / (a + 1e-9)).collect();
        Ok(Snake {
            alpha: self.vector(&alpha),
            inverse: self.vector(&inverse),
        })
    }

    /// A depthwise convolution's weight (`[taps, 1, channels]` in the file) as one vector a tap.
    pub(crate) fn taps(&mut self, name: &str, channels: usize) -> Result<[T; TAPS], String> {
        let w = self.floats(name)?;
        let mut out = [ptr::null_mut(); TAPS];
        for (k, slot) in out.iter_mut().enumerate() {
            let tap: Vec<f32> = (0..channels).map(|c| w[k + TAPS * c]).collect();
            *slot = self.vector(&tap);
        }
        Ok(out)
    }

    /// The residual unit whose tensors start with `u`, `width` channels wide.
    pub(crate) fn unit(&mut self, u: &str, width: usize, dilation: usize) -> Result<Unit, String> {
        let first = self.snake(&format!("{u}.0.alpha"))?;
        let taps = self.taps(&format!("{u}.1.weight"), width)?;
        let taps_bias = self.floats(&format!("{u}.1.bias"))?;
        let taps_bias = self.vector(&taps_bias);
        let second = self.snake(&format!("{u}.2.alpha"))?;
        let mix = self.matrix(&format!("{u}.3.weight"), width, width)?;
        let mix_bias = self.floats(&format!("{u}.3.bias"))?;
        let mix_bias = self.vector(&mix_bias);
        Ok(Unit {
            dilation,
            first,
            taps,
            taps_bias,
            second,
            mix,
            mix_bias,
        })
    }

    /// A matrix kept at the file's type.
    pub(crate) fn matrix(&mut self, name: &str, inputs: usize, outputs: usize) -> Result<T, String> {
        let (bytes, ty) = self.raw(name)?;
        Ok(self.tensor(ty, [inputs, outputs], bytes))
    }

    /// An upsampling's weight (`[2 x rate, out, in]` in the file) as its two halves, each `[in, out * rate]` with
    /// the output channel varying fastest, so a product's column is one frame's samples channel by channel.
    fn halves(&mut self, name: &str, inputs: usize, outputs: usize, rate: usize) -> Result<(T, T), String> {
        let (bytes, ty) = self.raw(name)?;
        let size = if ty == 0 { 4 } else { 2 };
        let kernel = 2 * rate;
        let mut halves = [
            vec![0u8; inputs * outputs * rate * size],
            vec![0u8; inputs * outputs * rate * size],
        ];
        for ci in 0..inputs {
            for co in 0..outputs {
                for k in 0..kernel {
                    let from = (k + kernel * (co + outputs * ci)) * size;
                    let to = (ci + inputs * (co + outputs * (k % rate))) * size;
                    halves[k / rate][to..to + size].copy_from_slice(&bytes[from..from + size]);
                }
            }
        }
        let [now, next] = halves;
        Ok((
            self.tensor(ty, [inputs, outputs * rate], now),
            self.tensor(ty, [inputs, outputs * rate], next),
        ))
    }
}

impl Vae {
    /// Load the decoder half of the model file at `path` onto `be`. `generator` is the version of the generator
    /// this decoder will serve, when there is one: a decoder of the other version is refused.
    pub fn load(path: &Path, be: Rc<Backend>, generator: Option<Version>) -> Result<Vae, String> {
        // The decoder's own tensors are all it asks of the file, so a file that holds the decoder alone loads.
        let layout = layout::inspect_decoder(path).map_err(|e| e.to_string())?;
        let config = layout.config.clone();
        if let Some(generator) = generator.filter(|g| *g != config.version) {
            return Err(format!(
                "{}: the decoder is a {} model's and the generator is a {} model's; each version's latent frames \
                 are its own",
                path.display(),
                config.version.name(),
                generator.name()
            ));
        }
        let file_len = ggtts_core::fdpath::open(path)
            .and_then(|f| f.metadata())
            .map(|m| m.len())
            .ok();
        layout::check_decoder(&layout, file_len).map_err(|e| e.to_string())?;
        if config.vae_latent_dim != config.feat_dim {
            return Err(format!(
                "{}: the generator makes latent frames of {} values and the decoder reads frames of {}",
                path.display(),
                config.feat_dim,
                config.vae_latent_dim
            ));
        }
        let file = ggtts_core::fdpath::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let tensors = 64 + config.decoder_rates.len() * 64;
        // SAFETY: a no-alloc context for the weights' headers; the decoder owns it and its buffer.
        let ctx = unsafe {
            g::ggml_init(g::ggml_init_params {
                mem_size: tensors * g::ggml_tensor_overhead(),
                mem_buffer: ptr::null_mut(),
                no_alloc: true,
            })
        };
        if ctx.is_null() {
            return Err("ggml_init failed for the decoder's weights".into());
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
        let (first_taps, first_bias, widen, widen_bias, blocks, last_act, last_taps, last_bias) =
            built.map_err(free)?;
        let buf = be.alloc(ctx).map_err(free)?;
        for (t, bytes) in &pending {
            // SAFETY: each tensor was made for exactly these bytes.
            unsafe {
                debug_assert_eq!(g::ggml_nbytes(*t), bytes.len());
                g::ggml_backend_tensor_set(*t, bytes.as_ptr().cast(), 0, bytes.len());
            }
        }
        Ok(Vae {
            be,
            ctx,
            buf,
            config,
            first_taps,
            first_bias,
            widen,
            widen_bias,
            blocks,
            last_act,
            last_taps,
            last_bias,
        })
    }

    #[allow(clippy::type_complexity)]
    fn read(l: &mut Loader, config: &Config) -> Result<([T; TAPS], T, T, T, Vec<Block>, Snake, [T; TAPS], T), String> {
        let p = DECODER_PREFIX;
        let (latent, dim) = (config.vae_latent_dim as usize, config.decoder_dim as usize);
        let first_taps = l.taps(&format!("{p}model.0.weight"), latent)?;
        let bias = l.floats(&format!("{p}model.0.bias"))?;
        let first_bias = l.vector(&bias);
        let widen = l.matrix(&format!("{p}model.1.weight"), latent, dim)?;
        let bias = l.floats(&format!("{p}model.1.bias"))?;
        let widen_bias = l.vector(&bias);
        let bucket = config.sr_bucket();
        let mut blocks = Vec::new();
        let mut width = dim;
        for (i, rate) in config.decoder_rates.iter().enumerate() {
            let (wide, narrow, rate) = (width, width / 2, *rate as usize);
            let m = format!("{p}model.{}.block", i + 2);
            let rate_condition = match config.sr_boundaries.is_empty() {
                true => None,
                false => {
                    let c = format!("{p}sr_cond_model.{}", i + 2);
                    let row = |all: Vec<f32>| all[bucket * wide..(bucket + 1) * wide].to_vec();
                    let scale = row(l.floats(&format!("{c}.scale_embed.weight"))?);
                    let offset = row(l.floats(&format!("{c}.bias_embed.weight"))?);
                    Some((l.vector(&scale), l.vector(&offset)))
                }
            };
            let act = l.snake(&format!("{m}.0.alpha"))?;
            let (now, next) = l.halves(&format!("{m}.1.weight"), wide, narrow, rate)?;
            let bias = l.floats(&format!("{m}.1.bias"))?;
            let bias = l.vector(&bias);
            let mut units = Vec::new();
            for (unit, dilation) in DILATIONS.iter().enumerate() {
                units.push(l.unit(&format!("{m}.{}.block", unit + 2), narrow, *dilation as usize)?);
            }
            blocks.push(Block {
                rate_condition,
                act,
                now,
                next,
                bias,
                rate,
                out: narrow,
                units,
            });
            width = narrow;
        }
        let n = config.decoder_rates.len();
        let last_act = l.snake(&format!("{p}model.{}.alpha", n + 2))?;
        // The last convolution has one output channel, so its weight is `[taps, channels]`: a row a tap.
        let w = l.floats(&format!("{p}model.{}.weight", n + 3))?;
        let mut last_taps = [ptr::null_mut(); TAPS];
        for (k, slot) in last_taps.iter_mut().enumerate() {
            let tap: Vec<f32> = (0..width).map(|c| w[k + TAPS * c]).collect();
            *slot = l.tensor(0, [width, 1], bytes_of(&tap));
        }
        let bias = l.floats(&format!("{p}model.{}.bias", n + 3))?;
        let last_bias = l.vector(&bias);
        Ok((
            first_taps, first_bias, widen, widen_bias, blocks, last_act, last_taps, last_bias,
        ))
    }

    /// The rate of the samples the decoder returns.
    pub fn sample_rate(&self) -> u32 {
        self.config.out_sample_rate as u32
    }

    /// The channels of a latent frame.
    pub fn latent_dim(&self) -> usize {
        self.config.vae_latent_dim as usize
    }

    /// The samples one latent frame decodes to.
    pub fn samples_per_frame(&self) -> usize {
        self.config.samples_per_frame() as usize
    }

    /// The carried state's parts, as `(channels, columns)`, in the order the decoder reads them.
    pub fn state_shape(&self) -> Vec<(usize, usize)> {
        let reach = TAPS - 1;
        let mut out = vec![(self.latent_dim(), reach)];
        for b in &self.blocks {
            out.push((b.out * b.rate, 1));
            out.extend(b.units.iter().map(|u| (b.out, reach * u.dilation)));
        }
        out.push((
            self.blocks.last().map_or(self.config.decoder_dim as usize, |b| b.out),
            reach,
        ));
        out
    }

    /// Decode a whole chunk's latent frames (`frames[f * channels + c]`) from a fresh state.
    pub fn decode(&self, latents: &[f32]) -> Result<Vec<f32>, String> {
        let mut state = Vec::new();
        let mut audio = Vec::with_capacity(latents.len() / self.latent_dim().max(1) * self.samples_per_frame());
        for block in latents.chunks(WHOLE_BLOCK * self.latent_dim()) {
            audio.extend(self.decode_block(block, &mut state)?);
        }
        Ok(audio)
    }

    /// Decode the next frames of a chunk (`frames[f * channels + c]`, any number of whole frames) and update
    /// `state`, which is empty at the chunk's start. Every sample returned is final.
    pub fn decode_block(&self, latents: &[f32], state: &mut Vec<Vec<f32>>) -> Result<Vec<f32>, String> {
        let channels = self.latent_dim();
        if latents.is_empty() {
            return Ok(Vec::new());
        }
        if latents.len() % channels != 0 {
            return Err(format!(
                "the decoder reads latent frames of {channels} values and was handed {} values, which is not a whole \
                 number of frames",
                latents.len()
            ));
        }
        let shape = self.state_shape();
        if state.is_empty() {
            *state = shape.iter().map(|(c, n)| vec![0.0; c * n]).collect();
        }
        if state.len() != shape.len() || state.iter().zip(&shape).any(|(s, (c, n))| s.len() != c * n) {
            return Err("the carried state is not this decoder's".into());
        }
        let frames = latents.len() / channels;
        let mut gr = Graph::new(&self.be, state)?;
        let mut x = gr.input(channels, frames, latents);
        x = gr.depthwise(x, &self.first_taps, self.first_bias, 1);
        x = gr.linear(self.widen, self.widen_bias, x);
        for b in &self.blocks {
            if let Some((scale, offset)) = b.rate_condition {
                x = gr.scaled(x, scale, offset);
            }
            x = gr.snake(x, b.act);
            x = gr.upsample(x, b);
            for u in &b.units {
                x = gr.residual(x, u);
            }
        }
        x = gr.snake(x, self.last_act);
        let audio = gr.last(x, &self.last_taps, self.last_bias);
        let (samples, carried) = gr.run(audio)?;
        *state = carried;
        Ok(samples)
    }
}

/// One block's graph being built: its context, the inputs to set once it is allocated, and the carried state it
/// reads and writes, part by part in build order.
pub(crate) struct Graph<'a> {
    be: &'a Backend,
    pub(crate) ctx: *mut g::ggml_context,
    gf: *mut g::ggml_cgraph,
    inputs: Vec<(T, Vec<u8>)>,
    state: &'a [Vec<f32>],
    carried_out: Vec<T>,
}

impl Drop for Graph<'_> {
    fn drop(&mut self) {
        // SAFETY: owned.
        unsafe { g::ggml_free(self.ctx) };
    }
}

// SAFETY (for every method): the graph's context is live for the graph's life, every tensor passed in belongs to
// it or to the decoder's weights, and shapes are the ones the decoder's checked configuration gives. A matrix here
// is `[channels, time]`: a column is one moment.
impl<'a> Graph<'a> {
    pub(crate) fn new(be: &'a Backend, state: &'a [Vec<f32>]) -> Result<Self, String> {
        unsafe {
            let ctx = g::ggml_init(g::ggml_init_params {
                mem_size: g::ggml_tensor_overhead() * GRAPH_SIZE + g::ggml_graph_overhead_custom(GRAPH_SIZE, false),
                mem_buffer: ptr::null_mut(),
                no_alloc: true,
            });
            if ctx.is_null() {
                return Err("ggml_init failed for a VAE graph".into());
            }
            Ok(Graph {
                be,
                ctx,
                gf: g::ggml_new_graph_custom(ctx, GRAPH_SIZE, false),
                inputs: Vec::new(),
                state,
                carried_out: Vec::new(),
            })
        }
    }

    pub(crate) fn input(&mut self, channels: usize, columns: usize, data: &[f32]) -> T {
        debug_assert_eq!(channels * columns, data.len());
        let x = unsafe { g::ggml_new_tensor_2d(self.ctx, g::GGML_TYPE_F32, channels as i64, columns as i64) };
        unsafe { g::ggml_set_input(x) };
        self.inputs.push((x, bytes_of(data)));
        x
    }

    /// The next part of the carried state, as an input.
    fn carried_in(&mut self, channels: usize, columns: usize) -> T {
        let part = &self.state[self.carried_out.len()];
        self.input(channels, columns, part)
    }

    /// Columns `from..from + n` of `x`.
    pub(crate) fn columns(&self, x: T, from: usize, n: usize) -> T {
        unsafe { g::ggml_view_2d(self.ctx, x, (*x).ne[0], n as i64, (*x).nb[1], from * (*x).nb[1]) }
    }

    /// Columns `from..from + n` of `x`, kept for the next block.
    fn carry_out(&mut self, x: T, from: usize, n: usize) {
        unsafe {
            let kept = g::ggml_cont(self.ctx, self.columns(x, from, n));
            g::ggml_set_output(kept);
            g::ggml_build_forward_expand(self.gf, kept);
            self.carried_out.push(kept);
        }
    }

    /// `x` with the `reach` columns before it: the last block's, or zeros at a chunk's start.
    pub(crate) fn with_past(&mut self, x: T, reach: usize) -> T {
        unsafe {
            let (channels, columns) = ((*x).ne[0] as usize, (*x).ne[1] as usize);
            let past = self.carried_in(channels, reach);
            let all = g::ggml_concat(self.ctx, past, x, 1);
            self.carry_out(all, columns, reach);
            all
        }
    }

    pub(crate) fn add(&self, a: T, b: T) -> T {
        unsafe { g::ggml_add(self.ctx, a, b) }
    }

    fn scaled(&self, x: T, scale: T, offset: T) -> T {
        unsafe { g::ggml_add(self.ctx, g::ggml_mul(self.ctx, x, scale), offset) }
    }

    /// `x + sin(alpha x)^2 / alpha`, channel by channel.
    pub(crate) fn snake(&self, x: T, s: Snake) -> T {
        unsafe {
            let sin = g::ggml_sin(self.ctx, g::ggml_mul(self.ctx, x, s.alpha));
            g::ggml_add(
                self.ctx,
                x,
                g::ggml_mul(self.ctx, g::ggml_sqr(self.ctx, sin), s.inverse),
            )
        }
    }

    pub(crate) fn linear(&self, w: T, bias: T, x: T) -> T {
        unsafe { g::ggml_add(self.ctx, crate::backend::mul_mat(self.be.device, self.ctx, w, x), bias) }
    }

    /// A residual unit: `x` plus what the unit makes of it.
    pub(crate) fn residual(&mut self, x: T, u: &Unit) -> T {
        let mut y = self.snake(x, u.first);
        y = self.depthwise(y, &u.taps, u.taps_bias, u.dilation);
        y = self.snake(y, u.second);
        y = self.linear(u.mix, u.mix_bias, y);
        self.add(x, y)
    }

    /// A causal depthwise convolution of seven taps, `dilation` columns apart.
    pub(crate) fn depthwise(&mut self, x: T, taps: &[T; TAPS], bias: T, dilation: usize) -> T {
        self.depthwise_impl(
            x,
            taps,
            bias,
            dilation,
            cfg!(all(target_os = "android", target_arch = "aarch64")),
        )
    }

    fn depthwise_impl(&mut self, x: T, taps: &[T; TAPS], bias: T, dilation: usize, fused: bool) -> T {
        // SAFETY: with_past builds contiguous f32 columns. Loader::taps and the bias are
        // channel vectors. ggml copies the input pointers into the node and owns the output.
        unsafe {
            let columns = (*x).ne[1] as usize;
            let all = self.with_past(x, (TAPS - 1) * dilation);
            if fused && self.be.device == crate::backend::Device::Cpu {
                let [a, b, c, d, e, f, last] = *taps;
                let mut args = [all, a, b, c, d, e, f, last, bias];
                let width = (*x).ne[0];
                assert!(args
                    .iter()
                    .all(|&t| (*t).type_ == g::GGML_TYPE_F32 && g::ggml_is_contiguous(t) && (*t).ne[0] == width));
                return g::ggml_custom_4d(
                    self.ctx,
                    g::GGML_TYPE_F32,
                    width,
                    (*x).ne[1],
                    1,
                    1,
                    args.as_mut_ptr(),
                    args.len() as i32,
                    Some(depthwise_cpu),
                    g::GGML_N_TASKS_MAX,
                    ptr::null_mut(),
                );
            }
            let mut y = ptr::null_mut();
            for (k, tap) in taps.iter().enumerate() {
                let term = g::ggml_mul(self.ctx, self.columns(all, k * dilation, columns), *tap);
                y = if k == 0 { term } else { g::ggml_add(self.ctx, y, term) };
            }
            g::ggml_add(self.ctx, y, bias)
        }
    }

    /// A causal transposed convolution of stride `rate` and kernel `2 x rate`: each input frame writes its own
    /// `rate` samples and adds to the next frame's.
    fn upsample(&mut self, x: T, b: &Block) -> T {
        unsafe {
            let frames = (*x).ne[1] as usize;
            let rows = b.out * b.rate;
            let now = crate::backend::mul_mat(self.be.device, self.ctx, b.now, x);
            let next = crate::backend::mul_mat(self.be.device, self.ctx, b.next, x);
            let from_before = self.carried_in(rows, 1);
            let landed = match frames {
                1 => from_before,
                _ => g::ggml_concat(self.ctx, from_before, self.columns(next, 0, frames - 1), 1),
            };
            self.carry_out(next, frames - 1, 1);
            let y = g::ggml_add(self.ctx, now, landed);
            let y = g::ggml_reshape_2d(
                self.ctx,
                g::ggml_cont(self.ctx, y),
                b.out as i64,
                (b.rate * frames) as i64,
            );
            g::ggml_add(self.ctx, y, b.bias)
        }
    }

    /// The last convolution, seven taps down to one channel, and the tanh.
    fn last(&mut self, x: T, taps: &[T; TAPS], bias: T) -> T {
        unsafe {
            let columns = (*x).ne[1] as usize;
            let all = self.with_past(x, TAPS - 1);
            let mut y = ptr::null_mut();
            for (k, tap) in taps.iter().enumerate() {
                let term = crate::backend::mul_mat(self.be.device, self.ctx, *tap, self.columns(all, k, columns));
                y = if k == 0 { term } else { g::ggml_add(self.ctx, y, term) };
            }
            g::ggml_tanh(self.ctx, g::ggml_add(self.ctx, y, bias))
        }
    }

    /// Allocate, set the inputs, compute, and read back the output (`audio`) and the carried state.
    pub(crate) fn run(self, audio: T) -> Result<(Vec<f32>, Vec<Vec<f32>>), String> {
        let be = self.be;
        let read = |t: T| unsafe {
            let n = g::ggml_nbytes(t) / 4;
            let mut v = vec![0f32; n];
            g::ggml_backend_tensor_get(t, v.as_mut_ptr().cast(), 0, n * 4);
            v
        };
        unsafe {
            g::ggml_set_output(audio);
            g::ggml_build_forward_expand(self.gf, audio);
            g::ggml_backend_sched_reset(be.sched);
            if !g::ggml_backend_sched_alloc_graph(be.sched, self.gf) {
                return Err("ggml_backend_sched_alloc_graph failed for a VAE graph".into());
            }
            for (x, bytes) in &self.inputs {
                g::ggml_backend_tensor_set(*x, bytes.as_ptr().cast(), 0, bytes.len());
            }
            g::cap_sched_threads(be.sched, be.compute_threads());
            let status = g::ggml_backend_sched_graph_compute(be.sched, self.gf);
            if status != g::GGML_STATUS_SUCCESS {
                return Err(format!("VAE graph compute failed: {status}"));
            }
        }
        debug_assert_eq!(self.carried_out.len(), self.state.len());
        Ok((read(audio), self.carried_out.iter().map(|t| read(*t)).collect()))
    }
}

impl crate::runtime::BlockDecoder for Vae {
    fn decode_block(&mut self, latents: &[f32], state: &mut Vec<Vec<f32>>) -> Result<Vec<f32>, String> {
        Vae::decode_block(self, latents, state)
    }
}

/// Apply the seven taps in order, then the bias. ggml assigns one disjoint time range to each worker.
/// The source is the contiguous input including the carried prefix, followed by seven channel vectors and bias.
///
/// # Safety
/// Only for the f32 tensors constructed by Graph::depthwise. All inputs are read-only and live for the call.
/// The destination is a separate contiguous ggml allocation and ith is in 0..nth.
unsafe extern "C" fn depthwise_cpu(dst: T, ith: i32, nth: i32, _: *mut std::ffi::c_void) {
    unsafe {
        let cols = (*dst).ne[1] as usize;
        let width = (*dst).ne[0] as usize;
        let start = cols * ith as usize / nth as usize;
        let end = cols * (ith as usize + 1) / nth as usize;
        if start == end {
            return;
        }
        let src = (*dst).src;
        let all = src[0];
        let reach = (*all).ne[1] as usize - cols;
        let stride = reach / (TAPS - 1) * width;
        let count = (end - start) * width;
        let input = std::slice::from_raw_parts((*all).data.cast::<f32>().add(start * width), count + reach * width);
        let out = std::slice::from_raw_parts_mut((*dst).data.cast::<f32>().add(start * width), count);
        let weight = |i: usize| std::slice::from_raw_parts((*src[i + 1]).data.cast::<f32>(), width);
        let [a, b, c, d, e, f, g, bias] = std::array::from_fn(weight);
        for (t, row) in out.chunks_exact_mut(width).enumerate() {
            let at = |k: usize| &input[t * width + k * stride..][..width];
            let [x0, x1, x2, x3, x4, x5, x6] = std::array::from_fn(at);
            for j in 0..width {
                row[j] = x0[j] * a[j]
                    + x1[j] * b[j]
                    + x2[j] * c[j]
                    + x3[j] * d[j]
                    + x4[j] * e[j]
                    + x5[j] * f[j]
                    + x6[j] * g[j]
                    + bias[j];
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::half;

    #[test]
    fn fused_depthwise_preserves_bits_and_carried_prefix() {
        use super::{Backend, Graph, TAPS};
        let values = |n: usize, seed: usize| {
            (0..n)
                .map(|i| ((i * 71 + seed * 17) % 113) as f32 / 37.0 - 1.5)
                .collect::<Vec<_>>()
        };
        for threads in [1, 4] {
            let be = Backend::cpu(threads).unwrap();
            for (width, columns, dilation) in [(3, 1, 9), (16, 5, 3), (65, 127, 1), (128, 77, 9)] {
                let state = [values(width * (TAPS - 1) * dilation, 2)];
                let run = |fused| {
                    let mut gr = Graph::new(&be, &state).unwrap();
                    let x = gr.input(width, columns, &values(width * columns, 3));
                    let taps = std::array::from_fn(|k| gr.input(width, 1, &values(width, k + 5)));
                    let bias = gr.input(width, 1, &values(width, 12));
                    let y = gr.depthwise_impl(x, &taps, bias, dilation, fused);
                    let (out, next) = gr.run(y).unwrap();
                    out.into_iter()
                        .chain(next.into_iter().flatten())
                        .map(f32::to_bits)
                        .collect::<Vec<_>>()
                };
                assert_eq!(
                    run(true),
                    run(false),
                    "{width}x{columns} dilation {dilation} threads {threads}"
                );
            }
        }
    }

    #[test]
    fn sixteen_bit_floats_read_as_their_values() {
        assert_eq!(half(0x0000), 0.0);
        assert_eq!(half(0x3c00), 1.0);
        assert_eq!(half(0xc000), -2.0);
        assert_eq!(half(0x3555), 0.333_251_95);
        assert_eq!(half(0x7bff), 65504.0);
        // The smallest subnormal and the largest.
        assert_eq!(half(0x0001), 2f32.powi(-24));
        assert_eq!(half(0x03ff), 1023.0 * 2f32.powi(-24));
        assert!(half(0x7c00).is_infinite() && half(0x7e00).is_nan());
        assert!(half(0x8000) == 0.0 && half(0x8000).is_sign_negative());
    }
}
