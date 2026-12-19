//! The generator: text tokens in, latent patches out.
//!
//! This is the half of VoxCPM that decides what is said and how. It runs four transformer stacks that share one
//! block design:
//!
//! * the **base language model** reads the text, then one embedding for each patch already made, and gives a
//!   hidden state for the next patch;
//! * the **residual language model** reads the base model's states and gives a second hidden state carrying the
//!   detail the first one's quantiser dropped;
//! * the **flow head** turns noise into a latent patch, steered by both hidden states and by the previous patch;
//! * the **local encoder** turns the finished patch back into one embedding for the language models.
//!
//! A stop head on the base model's state says when the text has been spoken. The VAE that turns latent patches
//! into audio is not here.
//!
//! Each of the four parts runs as its own graph, so each can be timed ([`Timings`]). The arithmetic follows the
//! reference implementation (`voxcpm` 2.0.3); `tests/parity.rs` holds the engine to it.

use std::collections::BTreeMap;
use std::ffi::CString;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;
use std::ptr;
use std::rc::Rc;
use std::time::{Duration, Instant};

use ggtts_core::cancel::CancelSignal;
use ggtts_ggml_sys as g;

use crate::backend::{Backend, GRAPH_SIZE};
use crate::layout::{self, Config, Stack, Version};
use crate::noise::Noise;
use crate::solver;

type T = *mut g::ggml_tensor;

struct Layer {
    attn_norm: T,
    q: T,
    k: T,
    v: T,
    o: T,
    ffn_norm: T,
    gate: T,
    up: T,
    down: T,
}

struct Weights {
    shape: Stack,
    layers: Vec<Layer>,
    norm: T,
    /// Whether positions are rotated into the queries and keys.
    rope: bool,
}

#[derive(Clone, Copy)]
struct Linear {
    w: T,
    b: T,
}

/// A loaded generator.
pub struct Model {
    be: Rc<Backend>,
    ctx: *mut g::ggml_context,
    buf: g::ggml_backend_buffer_t,
    pub config: Config,
    embed: T,
    base: Weights,
    residual: Weights,
    encoder: Weights,
    flow: Weights,
    encoder_in: Linear,
    special: T,
    flow_in: Linear,
    flow_cond: Linear,
    flow_out: Linear,
    time: [Linear; 2],
    delta_time: [Linear; 2],
    enc_to_lm: Linear,
    lm_to_dit: Linear,
    res_to_dit: Linear,
    fusion: Option<Linear>,
    fsq_in: Linear,
    fsq_out: Linear,
    stop_proj: Linear,
    stop_head: T,
}

impl Drop for Model {
    fn drop(&mut self) {
        // SAFETY: owned by this model; nothing else holds them once it is dropped.
        unsafe {
            if !self.buf.is_null() {
                g::ggml_backend_buffer_free(self.buf);
            }
            g::ggml_free(self.ctx);
        }
    }
}

/// The key and value states a language model keeps for the positions it has read.
struct Cache {
    ctx: *mut g::ggml_context,
    buf: g::ggml_backend_buffer_t,
    k: Vec<T>,
    v: Vec<T>,
    used: usize,
}

impl Cache {
    fn new(be: &Backend, w: &Weights, capacity: usize) -> Result<Self, String> {
        let s = &w.shape;
        // SAFETY: a no-alloc context sized for its tensors, allocated on the backend and freed in Drop.
        unsafe {
            let ctx = g::ggml_init(g::ggml_init_params {
                mem_size: (s.layers as usize * 2 + 1) * g::ggml_tensor_overhead(),
                mem_buffer: ptr::null_mut(),
                no_alloc: true,
            });
            if ctx.is_null() {
                return Err("ggml_init failed for a language model's cache".into());
            }
            let new = || {
                g::ggml_new_tensor_3d(
                    ctx,
                    g::GGML_TYPE_F32,
                    s.head_dim as i64,
                    s.kv_heads as i64,
                    capacity as i64,
                )
            };
            let k: Vec<T> = (0..s.layers).map(|_| new()).collect();
            let v: Vec<T> = (0..s.layers).map(|_| new()).collect();
            match be.alloc(ctx) {
                Ok(buf) => Ok(Cache {
                    ctx,
                    buf,
                    k,
                    v,
                    used: 0,
                }),
                Err(e) => {
                    g::ggml_free(ctx);
                    Err(e)
                }
            }
        }
    }
}

impl Drop for Cache {
    fn drop(&mut self) {
        // SAFETY: owned.
        unsafe {
            g::ggml_backend_buffer_free(self.buf);
            g::ggml_free(self.ctx);
        }
    }
}

/// One graph being built: its context, and the inputs to set once it is allocated.
struct Graph<'m> {
    model: &'m Model,
    ctx: *mut g::ggml_context,
    gf: *mut g::ggml_cgraph,
    inputs: Vec<(T, Vec<u8>)>,
}

impl Drop for Graph<'_> {
    fn drop(&mut self) {
        // SAFETY: owned.
        unsafe { g::ggml_free(self.ctx) };
    }
}

fn bytes_of<X: Copy>(xs: &[X]) -> Vec<u8> {
    // SAFETY: plain numbers, read as bytes.
    unsafe { std::slice::from_raw_parts(xs.as_ptr().cast::<u8>(), std::mem::size_of_val(xs)) }.to_vec()
}

// SAFETY (for every method): the graph's context is live for the graph's life, every tensor passed in belongs to
// it or to the model's weights, and shapes are the ones the model's checked configuration gives.
impl<'m> Graph<'m> {
    fn new(model: &'m Model) -> Result<Self, String> {
        unsafe {
            let ctx = g::ggml_init(g::ggml_init_params {
                mem_size: g::ggml_tensor_overhead() * GRAPH_SIZE + g::ggml_graph_overhead_custom(GRAPH_SIZE, false),
                mem_buffer: ptr::null_mut(),
                no_alloc: true,
            });
            if ctx.is_null() {
                return Err("ggml_init failed for a graph".into());
            }
            Ok(Graph {
                model,
                ctx,
                gf: g::ggml_new_graph_custom(ctx, GRAPH_SIZE, false),
                inputs: Vec::new(),
            })
        }
    }

    /// A float input of the given shape (fastest dimension first), holding `data`.
    fn input(&mut self, dims: &[usize], data: &[f32]) -> T {
        debug_assert_eq!(dims.iter().product::<usize>(), data.len());
        let d = |i: usize| dims.get(i).copied().unwrap_or(1) as i64;
        let x = unsafe { g::ggml_new_tensor_3d(self.ctx, g::GGML_TYPE_F32, d(0), d(1), d(2)) };
        unsafe { g::ggml_set_input(x) };
        self.inputs.push((x, bytes_of(data)));
        x
    }

    fn ids(&mut self, ids: &[i32]) -> T {
        let x = unsafe { g::ggml_new_tensor_1d(self.ctx, g::GGML_TYPE_I32, ids.len() as i64) };
        unsafe { g::ggml_set_input(x) };
        self.inputs.push((x, bytes_of(ids)));
        x
    }

    fn linear(&self, l: Linear, x: T) -> T {
        unsafe { g::ggml_add(self.ctx, g::ggml_mul_mat(self.ctx, l.w, x), l.b) }
    }

    fn norm(&self, x: T, weight: T) -> T {
        unsafe {
            g::ggml_mul(
                self.ctx,
                g::ggml_rms_norm(self.ctx, x, self.model.config.norm_eps),
                weight,
            )
        }
    }

    /// Column `i` of a matrix, as a vector of its own.
    fn column(&self, x: T, i: usize) -> T {
        unsafe {
            let v = g::ggml_view_1d(self.ctx, x, (*x).ne[0], i * (*x).nb[1]);
            g::ggml_cont(self.ctx, v)
        }
    }

    /// Columns `from..from + n` of a matrix.
    fn columns(&self, x: T, from: usize, n: usize) -> T {
        unsafe {
            let v = g::ggml_view_2d(self.ctx, x, (*x).ne[0], n as i64, (*x).nb[1], from * (*x).nb[1]);
            g::ggml_cont(self.ctx, v)
        }
    }

    fn as_column(&self, x: T) -> T {
        unsafe { g::ggml_reshape_2d(self.ctx, x, g::ggml_nelements(x), 1) }
    }

    fn beside(&self, a: T, b: T) -> T {
        unsafe { g::ggml_concat(self.ctx, a, b, 1) }
    }

    fn output(&self, x: T) -> T {
        unsafe {
            g::ggml_set_output(x);
            g::ggml_build_forward_expand(self.gf, x);
        }
        x
    }

    /// The rotary cosines and sines for positions `from..from + n`, each `[head_dim, 1, n]`.
    fn rotary(&mut self, from: usize, n: usize) -> (T, T) {
        let (cos, sin) = rotary_table(&self.model.config, from, n);
        let hd = self.model.config.rope_factors.len() * 2;
        (self.input(&[hd, 1, n], &cos), self.input(&[hd, 1, n], &sin))
    }

    /// Rotate positions into `x`, `[head_dim, heads, n]`: `x * cos + turn(x) * sin`, where `turn` swaps the two
    /// halves of each head and negates the one that moves first.
    fn rotate(&self, x: T, cos: T, sin: T) -> T {
        unsafe {
            let c = self.ctx;
            let (hd, heads, n) = ((*x).ne[0], (*x).ne[1], (*x).ne[2]);
            let (nb0, nb1, nb2) = ((*x).nb[0], (*x).nb[1], (*x).nb[2]);
            let half = hd / 2;
            let first = g::ggml_cont(c, g::ggml_view_3d(c, x, half, heads, n, nb1, nb2, 0));
            let second = g::ggml_cont(c, g::ggml_view_3d(c, x, half, heads, n, nb1, nb2, half as usize * nb0));
            let turned = g::ggml_concat(c, g::ggml_neg(c, second), first, 0);
            g::ggml_add(c, g::ggml_mul(c, x, cos), g::ggml_mul(c, turned, sin))
        }
    }

    /// Run a stack over `x` (`[hidden, n]`) and give its normed output, the same shape.
    ///
    /// With a cache, the stack is causal: its positions follow the cache's, their keys and values are written to
    /// it, and each position sees the cache up to itself. Without one, every position sees every other.
    fn stack(&mut self, w: &Weights, mut x: T, cache: Option<&Cache>) -> T {
        let s = &w.shape;
        let n = unsafe { (*x).ne[1] } as usize;
        let from = cache.map_or(0, |c| c.used);
        let seen = from + n;
        let (hd, nh, nkv, ni) = (s.head_dim as i64, s.heads as i64, s.kv_heads as i64, n as i64);
        let rot = w.rope.then(|| self.rotary(from, n));
        let mask = match cache {
            Some(_) if n > 1 => {
                let mut m = vec![0f32; seen * n];
                for i in 0..n {
                    for j in from + i + 1..seen {
                        m[i * seen + j] = f32::NEG_INFINITY;
                    }
                }
                self.input(&[seen, n], &m)
            }
            _ => ptr::null_mut(),
        };
        let scale = 1.0 / (s.head_dim as f32).sqrt();
        let c = self.ctx;
        unsafe {
            for (l, ly) in w.layers.iter().enumerate() {
                let h = self.norm(x, ly.attn_norm);
                let mut q = g::ggml_reshape_3d(c, g::ggml_mul_mat(c, ly.q, h), hd, nh, ni);
                let mut k = g::ggml_reshape_3d(c, g::ggml_mul_mat(c, ly.k, h), hd, nkv, ni);
                let v = g::ggml_reshape_3d(c, g::ggml_mul_mat(c, ly.v, h), hd, nkv, ni);
                if let Some((cos, sin)) = rot {
                    q = self.rotate(q, cos, sin);
                    k = self.rotate(k, cos, sin);
                }
                let (keys, values) = match cache {
                    Some(cache) => {
                        let (ck, cv) = (cache.k[l], cache.v[l]);
                        let (nb1, nb2) = ((*ck).nb[1], (*ck).nb[2]);
                        let kdst = g::ggml_view_3d(c, ck, hd, nkv, ni, nb1, nb2, from * nb2);
                        let vdst = g::ggml_view_3d(c, cv, hd, nkv, ni, nb1, nb2, from * nb2);
                        g::ggml_build_forward_expand(self.gf, g::ggml_cpy(c, k, kdst));
                        g::ggml_build_forward_expand(self.gf, g::ggml_cpy(c, v, vdst));
                        (
                            g::ggml_view_3d(c, ck, hd, nkv, seen as i64, nb1, nb2, 0),
                            g::ggml_view_3d(c, cv, hd, nkv, seen as i64, nb1, nb2, 0),
                        )
                    }
                    None => (k, v),
                };
                // A query head reads the key-value head it shares: head h reads h / (heads / kv_heads).
                let qp = g::ggml_permute(c, q, 0, 2, 1, 3); // [hd, n, heads]
                let kp = g::ggml_permute(c, keys, 0, 2, 1, 3); // [hd, seen, kv]
                let kq = g::ggml_mul_mat(c, kp, qp); // [seen, n, heads]
                let kq = g::ggml_soft_max_ext(c, kq, mask, scale, 0.0);
                let vt = g::ggml_cont(c, g::ggml_permute(c, values, 1, 2, 0, 3)); // [seen, hd, kv]
                let kqv = g::ggml_mul_mat(c, vt, kq); // [hd, n, heads]
                let att = g::ggml_cont(c, g::ggml_permute(c, kqv, 0, 2, 1, 3)); // [hd, heads, n]
                let att = g::ggml_reshape_2d(c, att, hd * nh, ni);
                x = g::ggml_add(c, x, g::ggml_mul_mat(c, ly.o, att));
                let h = self.norm(x, ly.ffn_norm);
                let gate = g::ggml_silu(c, g::ggml_mul_mat(c, ly.gate, h));
                let a = g::ggml_mul(c, gate, g::ggml_mul_mat(c, ly.up, h));
                x = g::ggml_add(c, x, g::ggml_mul_mat(c, ly.down, a));
            }
        }
        self.norm(x, w.norm)
    }

    /// The quantiser between the two language models: squeeze to a few channels, round each to a fixed number of
    /// levels, and widen again.
    ///
    /// Gives the quantised state, and the levels before rounding (an output, for [`Output::quantiser_margins`]).
    fn quantise(&self, x: T) -> (T, T) {
        let m = self.model;
        let scale = m.config.fsq_scale as f32;
        unsafe {
            let c = self.ctx;
            let levels = self.output(g::ggml_scale(c, g::ggml_tanh(c, self.linear(m.fsq_in, x)), scale));
            let h = g::ggml_scale(c, g::ggml_round(c, levels), 1.0 / scale);
            (self.linear(m.fsq_out, h), levels)
        }
    }

    /// What the flow head and the stop decision read off the two hidden states: the flow's steering and the stop
    /// head's two scores. Both are marked as outputs.
    fn heads(&self, lm: T, residual: T) -> (T, T) {
        let m = self.model;
        unsafe {
            let c = self.ctx;
            let a = self.linear(m.lm_to_dit, lm);
            let b = self.linear(m.res_to_dit, residual);
            let steer = match m.config.version {
                Version::One => g::ggml_add(c, a, b),
                Version::Two => self.beside(self.as_column(a), self.as_column(b)),
            };
            let stop = g::ggml_mul_mat(c, m.stop_head, g::ggml_silu(c, self.linear(m.stop_proj, lm)));
            (self.output(steer), self.output(stop))
        }
    }

    /// Allocate, set the inputs, compute, and read `outputs` back.
    fn run(self, outputs: &[T]) -> Result<Vec<Vec<f32>>, String> {
        let be = &self.model.be;
        unsafe {
            g::ggml_backend_sched_reset(be.sched);
            if !g::ggml_backend_sched_alloc_graph(be.sched, self.gf) {
                return Err("ggml_backend_sched_alloc_graph failed".into());
            }
            for (x, bytes) in &self.inputs {
                g::ggml_backend_tensor_set(*x, bytes.as_ptr().cast(), 0, bytes.len());
            }
            g::cap_sched_threads(be.sched, be.threads as i32);
            let status = g::ggml_backend_sched_graph_compute(be.sched, self.gf);
            if status != g::GGML_STATUS_SUCCESS {
                return Err(format!("graph compute failed: {status}"));
            }
            Ok(outputs
                .iter()
                .map(|t| {
                    let n = g::ggml_nbytes(*t) / 4;
                    let mut v = vec![0f32; n];
                    g::ggml_backend_tensor_get(*t, v.as_mut_ptr().cast(), 0, n * 4);
                    v
                })
                .collect())
        }
    }
}

/// The rotary cosines and sines for positions `from..from + n`: `n` blocks of `head_dim`, each the per-pair
/// values twice over (once for each half of a head).
pub fn rotary_table(config: &Config, from: usize, n: usize) -> (Vec<f32>, Vec<f32>) {
    let pairs = config.rope_factors.len();
    let dim = (pairs * 2) as f32;
    let mut cos = Vec::with_capacity(n * pairs * 2);
    let mut sin = Vec::with_capacity(n * pairs * 2);
    for p in from..from + n {
        let start = cos.len();
        for (i, factor) in config.rope_factors.iter().enumerate() {
            let inv_freq = 1.0 / config.rope_theta.powf((2 * i) as f32 / dim);
            let angle = (p as f32 * (1.0 / factor)) * inv_freq;
            cos.push(angle.cos() * config.rope_scale);
            sin.push(angle.sin() * config.rope_scale);
        }
        cos.extend_from_within(start..);
        sin.extend_from_within(start..);
    }
    (cos, sin)
}

/// How a render is steered.
#[derive(Debug, Clone, PartialEq)]
pub struct Settings {
    /// How many Euler steps the flow head takes for each patch. More is slower and smoother.
    pub steps: usize,
    /// How hard the flow head is pushed toward the text and voice: 1 is no push, and costs half the flow's work.
    pub guidance: f32,
    /// What the starting noise is multiplied by.
    pub temperature: f32,
    /// The model's stop is not obeyed until more than this many patches after the first exist.
    pub min_patches: usize,
    /// The length cap: generation ends after this many patches whatever the model says.
    pub max_patches: usize,
}

impl Settings {
    /// The defaults for a text of `text_tokens` tokens: ten steps, the model's own guidance, and a cap of six
    /// patches a token plus ten (and never past 2000), which is far longer than speech for that text runs.
    pub fn for_text(config: &Config, text_tokens: usize) -> Self {
        Settings {
            steps: 10,
            guidance: config.guidance,
            temperature: 1.0,
            min_patches: 2,
            max_patches: (text_tokens * 6 + 10).min(2000),
        }
    }
}

/// Why generation ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stop {
    /// The model said the text was spoken.
    Model,
    /// The length cap was reached first.
    Cap,
    /// The render was cancelled.
    Cancelled,
}

/// Where a render's time went.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Timings {
    /// Reading the text.
    pub prefill: Duration,
    /// The flow head, over every patch and step.
    pub flow: Duration,
    /// The local encoder, over every patch.
    pub encoder: Duration,
    /// The two language models' steps, over every patch.
    pub lm_step: Duration,
}

/// What a render made.
#[derive(Debug, Clone)]
pub struct Output {
    /// The latent patches, one after another. Each is `feat_dim * patch_size` values, channel by channel: channel
    /// `c`, frame `f` of a patch is at `c * patch_size + f`.
    pub latents: Vec<f32>,
    pub patches: usize,
    pub stop: Stop,
    pub timings: Timings,
    /// The two hidden states after the text was read (base, then residual), for parity checks.
    pub text_states: (Vec<f32>, Vec<f32>),
    /// The stop head's two scores (go on, stop) before each patch, for parity checks.
    pub stop_scores: Vec<[f32; 2]>,
    /// For each patch after the first, how close the quantiser came to rounding the other way when the state
    /// that patch was made from passed through it: the smallest distance of any channel from a rounding boundary,
    /// in levels (0 is on the boundary, 0.5 is as far as it gets). Two correct implementations that differ in the
    /// last bits of their arithmetic part ways where this is tiny, so a parity check reads it.
    pub quantiser_margins: Vec<f32>,
}

impl Model {
    /// Load the generator half of the model file at `path` onto `be`.
    pub fn load(path: &Path, be: Rc<Backend>) -> Result<Model, String> {
        let layout = layout::inspect(path).map_err(|e| e.to_string())?;
        let config = layout.config.clone();
        let wanted = layout::generator_tensors(&config);
        let mut file = std::fs::File::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
        // SAFETY: a no-alloc context for the weights' headers; the model owns it and its buffer.
        let ctx = unsafe {
            g::ggml_init(g::ggml_init_params {
                mem_size: (wanted.len() + 1) * g::ggml_tensor_overhead(),
                mem_buffer: ptr::null_mut(),
                no_alloc: true,
            })
        };
        if ctx.is_null() {
            return Err("ggml_init failed for the weights".into());
        }
        let mut made: BTreeMap<String, T> = BTreeMap::new();
        for (name, dims) in &wanted {
            let ty = layout.tensors[name].ggml_type as g::ggml_type;
            // SAFETY: the layout check held the shape to the configuration and the type to the known ones.
            let t = unsafe {
                match dims.len() {
                    1 => g::ggml_new_tensor_1d(ctx, ty, dims[0] as i64),
                    _ => g::ggml_new_tensor_2d(ctx, ty, dims[0] as i64, dims[1] as i64),
                }
            };
            let cname = CString::new(name.as_str()).unwrap_or_default();
            unsafe { g::ggml_set_name(t, cname.as_ptr()) };
            made.insert(name.clone(), t);
        }
        let buf = match be.alloc(ctx) {
            Ok(buf) => buf,
            Err(e) => {
                unsafe { g::ggml_free(ctx) };
                return Err(e);
            }
        };
        let get = |name: &str| made[name];
        let linear = |name: &str| Linear {
            w: get(&format!("{name}.weight")),
            b: get(&format!("{name}.bias")),
        };
        let stack = |prefix: &str, shape: &Stack, rope: bool| Weights {
            shape: *shape,
            layers: (0..shape.layers)
                .map(|i| {
                    let t = |n: &str| get(&format!("{prefix}blk.{i}.{n}.weight"));
                    Layer {
                        attn_norm: t("attn_norm"),
                        q: t("attn_q"),
                        k: t("attn_k"),
                        v: t("attn_v"),
                        o: t("attn_output"),
                        ffn_norm: t("ffn_norm"),
                        gate: t("ffn_gate"),
                        up: t("ffn_up"),
                        down: t("ffn_down"),
                    }
                })
                .collect(),
            norm: get(&format!("{prefix}output_norm.weight")),
            rope,
        };
        let model = Model {
            embed: get("token_embd.weight"),
            base: stack("", &config.base_lm, true),
            residual: stack("residual_lm.", &config.residual_lm, !config.residual_lm_no_rope),
            encoder: stack("locenc.", &config.encoder, true),
            flow: stack("locdit.", &config.flow, true),
            encoder_in: linear("locenc.in_proj"),
            special: get("locenc.special_token"),
            flow_in: linear("locdit.in_proj"),
            flow_cond: linear("locdit.cond_proj"),
            flow_out: linear("locdit.out_proj"),
            time: [linear("locdit.time_mlp.linear_1"), linear("locdit.time_mlp.linear_2")],
            delta_time: [
                linear("locdit.delta_time_mlp.linear_1"),
                linear("locdit.delta_time_mlp.linear_2"),
            ],
            enc_to_lm: linear("proj.enc_to_lm"),
            lm_to_dit: linear("proj.lm_to_dit"),
            res_to_dit: linear("proj.res_to_dit"),
            fusion: (config.version == Version::Two).then(|| linear("proj.fusion_concat")),
            fsq_in: linear("fsq.in_proj"),
            fsq_out: linear("fsq.out_proj"),
            stop_proj: linear("stop.stop_proj"),
            stop_head: get("stop.stop_head.weight"),
            be,
            ctx,
            buf,
            config,
        };
        // From here the model owns the context and the buffer, so an early return frees them.
        let mut bytes = Vec::new();
        for (name, t) in &made {
            let n = unsafe { g::ggml_nbytes(*t) };
            bytes.resize(n, 0);
            file.seek(SeekFrom::Start(layout.data_start + layout.tensors[name].offset))
                .and_then(|_| file.read_exact(&mut bytes))
                .map_err(|e| format!("{name}: the file ends before its {n} bytes ({e})"))?;
            unsafe { g::ggml_backend_tensor_set(*t, bytes.as_ptr().cast(), 0, n) };
        }
        Ok(model)
    }

    /// Read the text: both language models over `tokens`, filling their caches.
    /// Gives the base state, the residual state, the steering and the stop scores.
    fn read_text(&self, tokens: &[u32], base: &mut Cache, residual: &mut Cache) -> Result<[Vec<f32>; 4], String> {
        let n = tokens.len();
        let hidden = self.config.base_lm.hidden as usize;
        let mut gr = Graph::new(self)?;
        let ids: Vec<i32> = tokens.iter().map(|t| *t as i32).collect();
        let ids = gr.ids(&ids);
        let x = unsafe { g::ggml_get_rows(gr.ctx, self.embed, ids) };
        let read = gr.stack(&self.base, x, Some(base));
        // Text positions are not quantised, and carry no audio embedding.
        let into_residual = match self.fusion {
            None => read,
            Some(fusion) => {
                let silent = gr.input(&[hidden, n], &vec![0f32; hidden * n]);
                gr.linear(fusion, unsafe { g::ggml_concat(gr.ctx, read, silent, 0) })
            }
        };
        let detail = gr.stack(&self.residual, into_residual, Some(residual));
        let lm = gr.output(gr.column(read, n - 1));
        let res = gr.output(gr.column(detail, n - 1));
        let (steer, stop) = gr.heads(lm, res);
        let out = gr.run(&[lm, res, steer, stop])?;
        base.used += n;
        residual.used += n;
        out.try_into()
            .map_err(|_| "the text graph gave the wrong outputs".to_string())
    }

    /// One step of both language models on a finished patch's embedding.
    /// Gives the steering and the stop scores for the next patch, and the quantiser's levels before rounding.
    fn step(&self, embedding: &[f32], base: &mut Cache, residual: &mut Cache) -> Result<[Vec<f32>; 3], String> {
        let hidden = self.config.base_lm.hidden as usize;
        let mut gr = Graph::new(self)?;
        let x = gr.input(&[hidden, 1], embedding);
        let read = gr.stack(&self.base, x, Some(base));
        let (lm, levels) = gr.quantise(read);
        let into_residual = match self.fusion {
            None => unsafe { g::ggml_add(gr.ctx, lm, x) },
            Some(fusion) => gr.linear(fusion, unsafe { g::ggml_concat(gr.ctx, lm, x, 0) }),
        };
        let detail = gr.stack(&self.residual, into_residual, Some(residual));
        let (steer, stop) = gr.heads(lm, detail);
        let out = gr.run(&[steer, stop, levels])?;
        base.used += 1;
        residual.used += 1;
        out.try_into()
            .map_err(|_| "the step graph gave the wrong outputs".to_string())
    }

    /// The local encoder: a patch (`[feat_dim, patch_size]`, frame by frame) to one language-model embedding.
    fn encode(&self, patch: &[f32]) -> Result<Vec<f32>, String> {
        let c = &self.config;
        let mut gr = Graph::new(self)?;
        let x = gr.input(&[c.feat_dim as usize, c.patch_size as usize], patch);
        let x = gr.linear(self.encoder_in, x);
        let x = gr.beside(gr.as_column(self.special), x);
        let read = gr.stack(&self.encoder, x, None);
        let out = gr.output(gr.linear(self.enc_to_lm, gr.column(read, 0)));
        Ok(gr.run(&[out])?.remove(0))
    }

    /// The flow head's velocity for the noisy patch `x` at time `t`: with the steering, and when `both` also
    /// without it. Patches are `[feat_dim, patch_size]`, frame by frame.
    fn velocity(
        &self,
        x: &[f32],
        previous: &[f32],
        steer: &[f32],
        t: f32,
        both: bool,
    ) -> Result<Vec<Vec<f32>>, String> {
        let c = &self.config;
        let (feat, frames, width) = (c.feat_dim as usize, c.patch_size as usize, c.flow.hidden as usize);
        let mut gr = Graph::new(self)?;
        let ctx = gr.ctx;
        let x = gr.input(&[feat, frames], x);
        let previous = gr.input(&[feat, frames], previous);
        let embed = |gr: &mut Graph, t: f32, mlp: &[Linear; 2]| {
            let e = gr.input(&[width], &solver::time_embedding(t, width));
            let h = unsafe { g::ggml_silu(ctx, gr.linear(mlp[0], e)) };
            gr.linear(mlp[1], h)
        };
        // The second embedding is of a time difference the released models always leave at zero.
        let time = embed(&mut gr, t, &self.time);
        let delta = embed(&mut gr, 0.0, &self.delta_time);
        let time = unsafe { g::ggml_add(ctx, time, delta) };
        let tail = gr.beside(gr.linear(self.flow_cond, previous), gr.linear(self.flow_in, x));
        let mut outs = Vec::new();
        for with in [true, false].into_iter().take(if both { 2 } else { 1 }) {
            let head = match c.version {
                // One token: the steering and the time, added.
                Version::One => {
                    let token = match with {
                        true => {
                            let s = gr.input(&[width], steer);
                            unsafe { g::ggml_add(ctx, s, time) }
                        }
                        false => time,
                    };
                    gr.as_column(token)
                }
                // The steering's own tokens, then the time.
                Version::Two => {
                    let tokens = steer.len() / width;
                    let s = match with {
                        true => gr.input(&[width, tokens], steer),
                        false => gr.input(&[width, tokens], &vec![0f32; steer.len()]),
                    };
                    gr.beside(s, gr.as_column(time))
                }
            };
            let lead = unsafe { (*head).ne[1] } as usize + frames;
            let seq = gr.beside(head, tail);
            let read = gr.stack(&self.flow, seq, None);
            outs.push(gr.output(gr.linear(self.flow_out, gr.columns(read, lead, frames))));
        }
        gr.run(&outs)
    }

    /// Generate latent patches for `tokens` (a request: the text's tokens, then the audio-start token).
    ///
    /// `noise` supplies each patch's starting noise, and `cancel` is looked at before each patch. `on_patch` is
    /// called with each patch as it is finished (channel by channel, as in [`Output::latents`]); what it leaves
    /// in the patch is what is kept and what the model continues from.
    pub fn generate(
        &self,
        tokens: &[u32],
        settings: &Settings,
        noise: &mut dyn Noise,
        cancel: &CancelSignal,
        mut on_patch: impl FnMut(usize, &mut [f32]),
    ) -> Result<Output, String> {
        let c = &self.config;
        let (feat, frames) = (c.feat_dim as usize, c.patch_size as usize);
        if tokens.is_empty() {
            return Err("there is no text to speak".into());
        }
        if let Some(bad) = tokens.iter().find(|t| **t as u64 >= c.vocab) {
            return Err(format!("token {bad} is not in the model's vocabulary of {}", c.vocab));
        }
        if settings.steps == 0 || !settings.guidance.is_finite() || !settings.temperature.is_finite() {
            return Err("the flow needs at least one step, and finite guidance and temperature".into());
        }
        let room = c.max_length.min(c.max_positions);
        let positions = tokens.len() + settings.max_patches;
        if positions as u64 > room {
            return Err(format!(
                "{} text tokens and {} patches are more than the model's {room} positions",
                tokens.len(),
                settings.max_patches
            ));
        }
        let mut base = Cache::new(&self.be, &self.base, positions)?;
        let mut residual = Cache::new(&self.be, &self.residual, positions)?;

        let started = Instant::now();
        let [lm, res, mut steer, mut stop] = self.read_text(tokens, &mut base, &mut residual)?;
        let timings = Timings {
            prefill: started.elapsed(),
            ..Timings::default()
        };

        let schedule = solver::steps(settings.steps);
        let size = feat * frames;
        // Patches are kept frame by frame here, as the graphs read them. The first patch follows silence.
        let mut previous = vec![0f32; size];
        let mut drawn = vec![0f32; size];
        let mut velocity = vec![0f32; size];
        let mut out = Output {
            latents: Vec::new(),
            patches: 0,
            stop: Stop::Cap,
            timings,
            text_states: (lm, res),
            stop_scores: Vec::new(),
            quantiser_margins: Vec::new(),
        };
        for i in 0..settings.max_patches {
            if cancel.is_cancelled() {
                out.stop = Stop::Cancelled;
                break;
            }
            let started = Instant::now();
            noise.fill(i, &mut drawn);
            let mut x = by_frame(&drawn, feat, frames);
            x.iter_mut().for_each(|v| *v *= settings.temperature);
            for step in &schedule {
                let Some(t) = step.ask else { continue };
                // At guidance 1 the guided velocity is the steered one, so the unsteered half is not asked for.
                let asked = self.velocity(&x, &previous, &steer, t, settings.guidance != 1.0)?;
                match asked.as_slice() {
                    [with, without] => solver::guided(with, without, settings.guidance, &mut velocity),
                    [with] => velocity.copy_from_slice(with),
                    _ => return Err("the flow graph gave the wrong outputs".into()),
                }
                for (x, v) in x.iter_mut().zip(&velocity) {
                    *x -= step.dt * v;
                }
            }
            out.timings.flow += started.elapsed();
            let mut patch = by_channel(&x, feat, frames);
            on_patch(i, &mut patch);
            let x = by_frame(&patch, feat, frames);
            out.latents.extend_from_slice(&patch);
            out.patches += 1;
            out.stop_scores.push([stop[0], stop[1]]);
            // The stop head's answer came with the state this patch was made from.
            if i > settings.min_patches && stop[1] > stop[0] {
                out.stop = Stop::Model;
                break;
            }
            if i + 1 == settings.max_patches {
                break;
            }
            let started = Instant::now();
            let embedding = self.encode(&x)?;
            out.timings.encoder += started.elapsed();
            let started = Instant::now();
            let levels;
            [steer, stop, levels] = self.step(&embedding, &mut base, &mut residual)?;
            let margin = levels.iter().map(|v| ((v - v.floor()) - 0.5).abs()).fold(0.5, f32::min);
            out.quantiser_margins.push(margin);
            out.timings.lm_step += started.elapsed();
            previous = x;
        }
        Ok(out)
    }
}

/// Channel-by-channel (`c * frames + f`) to frame-by-frame (`f * feat + c`).
fn by_frame(x: &[f32], feat: usize, frames: usize) -> Vec<f32> {
    let mut out = vec![0f32; x.len()];
    for c in 0..feat {
        for f in 0..frames {
            out[f * feat + c] = x[c * frames + f];
        }
    }
    out
}

/// Frame-by-frame to channel-by-channel.
fn by_channel(x: &[f32], feat: usize, frames: usize) -> Vec<f32> {
    let mut out = vec![0f32; x.len()];
    for c in 0..feat {
        for f in 0..frames {
            out[c * frames + f] = x[f * feat + c];
        }
    }
    out
}
