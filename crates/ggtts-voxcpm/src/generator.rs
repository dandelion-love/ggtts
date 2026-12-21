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

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::ffi::CString;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;
use std::ptr;
use std::rc::Rc;
use std::time::{Duration, Instant};

use ggtts_core::cancel::CancelSignal;
use ggtts_ggml_sys as g;

use crate::backend::{Backend, Device, GRAPH_SIZE};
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
    /// The weights placed in ggml's CPU repack buffer ([`alloc_repacked`]); null when none are.
    repacked: g::ggml_backend_buffer_t,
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
    flow_trace: RefCell<Option<Vec<FlowCall>>>,
    /// The flow head of another runtime, when a load chose one ([`Self::set_flow_head`]); `None` is ggml's.
    flow_head: Option<Box<dyn crate::runtime::FlowHead>>,
}

/// One call of the flow head while generating, kept by [`Model::trace_flow`]: what went in and what came out, as
/// [`Model::velocity`] takes and gives them.
#[derive(Debug, Clone, PartialEq)]
pub struct FlowCall {
    pub x: Vec<f32>,
    pub previous: Vec<f32>,
    pub steers: Vec<Vec<f32>>,
    pub t: f32,
    pub both: bool,
    pub velocities: Vec<Vec<f32>>,
}

/// Whether ggml repacks a weight of `type_` with `rows` rows on an ARM CPU with `features`: q4_K and q5_K, when the
/// rows are a multiple of 8, with NEON and int8 matrix multiply (`8x8`) or dot product (`8x4`)
/// (`ggml_repack_get_optimal_repack_type`). x86 keeps its plain path.
fn repacks_k<S: AsRef<str>>(type_: g::ggml_type, rows: i64, features: &[S]) -> bool {
    let has = |f: &str| features.iter().any(|x| x.as_ref() == f);
    matches!(type_, g::GGML_TYPE_Q4_K | g::GGML_TYPE_Q5_K)
        && rows > 0
        && rows % 8 == 0
        && has("NEON")
        && (has("MATMUL_INT8") || has("DOTPROD"))
}

/// Whether only `mul_mat` reads the weight `name` of a model whose tensors are `names`: a layer's projections and
/// feed-forward weights (`Layer`), and a linear layer's weight, the `.weight` that has a `.bias` beside it
/// (`Linear`). The embedding, the norms and the stop head are read otherwise and stay on the plain buffer.
fn read_by_mul_mat_only(name: &str, has: impl Fn(&str) -> bool) -> bool {
    const LAYER: [&str; 7] = [
        "attn_q",
        "attn_k",
        "attn_v",
        "attn_output",
        "ffn_gate",
        "ffn_up",
        "ffn_down",
    ];
    let Some(stem) = name.strip_suffix(".weight") else {
        return false;
    };
    if let Some(at) = stem.find("blk.") {
        let rest = &stem[at + 4..];
        return rest.split_once('.').is_some_and(|(_, n)| LAYER.contains(&n));
    }
    has(&format!("{stem}.bias"))
}

/// Whether the weights for a backend on `device` go to ggml's CPU repack buffer: on the CPU only. A CUDA backend
/// keeps every weight in its own buffer, since a weight left in the CPU's repack buffer would run its `mul_mat` on
/// the CPU fallback (Qwen3-TTS's loader keeps the same rule).
pub(crate) fn repacks_on(device: Device) -> bool {
    device == Device::Cpu
}

/// Place the weights ggml can repack on this CPU in one CPU_REPACK buffer, before the rest are allocated, so ggml's
/// blocked kernels run their `mul_mat`s. `GGTTS_CPU_REPACK=0` turns it off; `GGTTS_CPU_REPACK_PREFIX` limits it to
/// weights whose names start with it. Null when nothing is repacked.
///
/// # Safety
/// Every tensor in `made` belongs to a live no-alloc context and is not yet allocated.
unsafe fn alloc_repacked(made: &BTreeMap<String, T>) -> Result<g::ggml_backend_buffer_t, String> {
    if std::env::var("GGTTS_CPU_REPACK").as_deref() == Ok("0") {
        return Ok(ptr::null_mut());
    }
    // SAFETY: registry calls, and allocation of tensors the caller owns.
    unsafe {
        let buft = g::cpu_repack_buffer_type();
        if buft.is_null() {
            return Ok(ptr::null_mut());
        }
        let features = g::cpu_features();
        let prefix = std::env::var("GGTTS_CPU_REPACK_PREFIX").ok();
        let chosen: Vec<(&String, T)> = made
            .iter()
            .filter(|(name, t)| {
                read_by_mul_mat_only(name, |n| made.contains_key(n))
                    && repacks_k((***t).type_, (***t).ne[1], &features)
                    && prefix.as_deref().is_none_or(|p| name.starts_with(p))
            })
            .map(|(n, t)| (n, *t))
            .collect();
        if chosen.is_empty() {
            return Ok(ptr::null_mut());
        }
        let align = g::ggml_backend_buft_get_alignment(buft);
        let total: usize = chosen
            .iter()
            .map(|(_, t)| g::ggml_backend_buft_get_alloc_size(buft, *t).div_ceil(align) * align)
            .sum();
        let buffer = g::ggml_backend_buft_alloc_buffer(buft, total);
        if buffer.is_null() {
            return Err("failed to allocate the CPU repack buffer".into());
        }
        g::ggml_backend_buffer_set_usage(buffer, g::GGML_BACKEND_BUFFER_USAGE_WEIGHTS);
        let mut talloc = g::ggml_tallocr_new(buffer);
        for (name, t) in &chosen {
            if g::ggml_tallocr_alloc(&mut talloc, *t) != g::GGML_STATUS_SUCCESS {
                g::ggml_backend_buffer_free(buffer);
                return Err(format!("failed to place {name} in the CPU repack buffer"));
            }
        }
        tracing::info!(
            target: "ggtts",
            component = "voxcpm",
            event = "cpu_repack",
            "{} weights ({:.0} MB) repacked for ggml's ARM kernels (GGTTS_CPU_REPACK=0 turns it off)",
            chosen.len(),
            total as f64 / 1e6
        );
        Ok(buffer)
    }
}

impl Drop for Model {
    fn drop(&mut self) {
        // SAFETY: owned by this model; nothing else holds them once it is dropped.
        unsafe {
            if !self.buf.is_null() {
                g::ggml_backend_buffer_free(self.buf);
            }
            if !self.repacked.is_null() {
                g::ggml_backend_buffer_free(self.repacked);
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
    /// The bytes one position's keys (or values) take in a layer.
    fn position_bytes(&self) -> usize {
        // SAFETY: the tensors are this cache's own, alive as long as it is.
        unsafe { ((*self.k[0]).ne[0] * (*self.k[0]).ne[1]) as usize * 4 }
    }

    /// The keys and values of the positions read so far.
    fn snapshot(&self) -> Snapshot {
        let n = self.used * self.position_bytes();
        let take = |t: &T| {
            let mut bytes = vec![0u8; n];
            // SAFETY: `n` bytes are within the tensor, whose last dimension holds at least `used` positions.
            unsafe { g::ggml_backend_tensor_get(*t, bytes.as_mut_ptr().cast(), 0, n) };
            bytes
        };
        Snapshot {
            used: self.used,
            k: self.k.iter().map(take).collect(),
            v: self.v.iter().map(take).collect(),
        }
    }

    /// Put back what another cache of the same model had read. This cache must be empty and hold as many
    /// positions.
    fn restore(&mut self, from: &Snapshot) -> Result<(), String> {
        let capacity = unsafe { (*self.k[0]).ne[2] } as usize;
        if self.used != 0 || from.used > capacity || from.k.len() != self.k.len() {
            return Err("a primed voice does not fit the cache it is put back into".into());
        }
        let n = from.used * self.position_bytes();
        for (t, bytes) in self.k.iter().zip(&from.k).chain(self.v.iter().zip(&from.v)) {
            if bytes.len() != n {
                return Err("a primed voice was read by another model".into());
            }
            // SAFETY: `n` bytes are within the tensor, checked against its capacity above.
            unsafe { g::ggml_backend_tensor_set(*t, bytes.as_ptr().cast(), 0, n) };
        }
        self.used = from.used;
        Ok(())
    }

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

// One fixed batch for the duration of one patch. The backend scheduler is shared:
// do not run another graph between the allocation and the final Euler step.
struct PatchGraph<'m> {
    graph: Graph<'m>,
    outputs: Vec<T>,
    noisy: usize,
    time: usize,
}

impl PatchGraph<'_> {
    fn refresh(&mut self, x: &[f32], t: f32) -> Result<Vec<Vec<f32>>, String> {
        let width = self.graph.model.config.flow.hidden as usize;
        let embedding = solver::time_embedding(t, width);
        for (slot, data) in [(self.noisy, x), (self.time, embedding.as_slice())] {
            let bytes = &mut self.graph.inputs[slot].1;
            if bytes.len() != std::mem::size_of_val(data) {
                return Err("flow input changed shape within one patch".into());
            }
            // SAFETY: a slice of initialized f32 values covers exactly this many bytes.
            bytes.copy_from_slice(unsafe {
                std::slice::from_raw_parts(data.as_ptr().cast(), std::mem::size_of_val(data))
            });
        }
        self.graph.compute(&self.outputs)
    }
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
        unsafe { g::ggml_add(self.ctx, self.mm(l.w, x), l.b) }
    }

    /// `a` times `b`, held to f32 on CUDA ([`crate::backend::mul_mat`]).
    fn mm(&self, a: T, b: T) -> T {
        // SAFETY: both are tensors of this graph's context.
        unsafe { crate::backend::mul_mat(self.model.be.device, self.ctx, a, b) }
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

    /// Run a stack over `x` and give its normed output, the same shape. `x` holds one sequence for each entry of
    /// `rows`, side by side: `[hidden, n * rows]`, every sequence `n` positions.
    ///
    /// The weights are read once for all rows: each matrix product takes every row's columns together. Only
    /// attention is per row, since a position sees its own row alone.
    ///
    /// A row with a cache is causal: its positions follow the cache's, their keys and values are written to it, and
    /// each position sees the cache up to itself. A row without one sees all of its own positions.
    fn stack(&mut self, w: &Weights, mut x: T, rows: &[Option<&Cache>]) -> T {
        let s = &w.shape;
        let r = rows.len();
        let n = unsafe { (*x).ne[1] } as usize / r;
        let (hd, nh, nkv, ni) = (s.head_dim as i64, s.heads as i64, s.kv_heads as i64, n as i64);
        // Each row's place: where its positions start, its rotary table and its mask.
        let mut tables: Vec<(usize, (T, T))> = Vec::new();
        let mut places = Vec::with_capacity(r);
        for cache in rows {
            let from = cache.map_or(0, |c| c.used);
            let seen = from + n;
            let rot = w.rope.then(|| match tables.iter().find(|(f, _)| *f == from) {
                Some((_, table)) => *table,
                None => {
                    let table = self.rotary(from, n);
                    tables.push((from, table));
                    table
                }
            });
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
            places.push((from, seen, rot, mask));
        }
        let scale = 1.0 / (s.head_dim as f32).sqrt();
        let c = self.ctx;
        unsafe {
            // Row `ri`'s columns of a product over every row, as `[head_dim, heads, n]`.
            let part = |all: T, heads: i64, ri: usize| {
                let own = match r {
                    1 => all,
                    _ => g::ggml_view_2d(c, all, (*all).ne[0], ni, (*all).nb[1], ri * n * (*all).nb[1]),
                };
                g::ggml_reshape_3d(c, own, hd, heads, ni)
            };
            for (l, ly) in w.layers.iter().enumerate() {
                let h = self.norm(x, ly.attn_norm);
                let q_all = self.mm(ly.q, h);
                let k_all = self.mm(ly.k, h);
                let v_all = self.mm(ly.v, h);
                let mut att_all: T = ptr::null_mut();
                for (ri, (cache, (from, seen, rot, mask))) in rows.iter().zip(&places).enumerate() {
                    let mut q = part(q_all, nh, ri);
                    let mut k = part(k_all, nkv, ri);
                    let v = part(v_all, nkv, ri);
                    if let Some((cos, sin)) = *rot {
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
                                g::ggml_view_3d(c, ck, hd, nkv, *seen as i64, nb1, nb2, 0),
                                g::ggml_view_3d(c, cv, hd, nkv, *seen as i64, nb1, nb2, 0),
                            )
                        }
                        None => (k, v),
                    };
                    // A query head reads the key-value head it shares: head h reads h / (heads / kv_heads).
                    let qp = g::ggml_permute(c, q, 0, 2, 1, 3); // [hd, n, heads]
                    let kp = g::ggml_permute(c, keys, 0, 2, 1, 3); // [hd, seen, kv]
                    let kq = self.mm(kp, qp); // [seen, n, heads]
                    let kq = g::ggml_soft_max_ext(c, kq, *mask, scale, 0.0);
                    let vt = g::ggml_cont(c, g::ggml_permute(c, values, 1, 2, 0, 3)); // [seen, hd, kv]
                    let kqv = self.mm(vt, kq); // [hd, n, heads]
                    let att = g::ggml_cont(c, g::ggml_permute(c, kqv, 0, 2, 1, 3)); // [hd, heads, n]
                    let att = g::ggml_reshape_2d(c, att, hd * nh, ni);
                    att_all = match att_all.is_null() {
                        true => att,
                        false => g::ggml_concat(c, att_all, att, 1),
                    };
                }
                x = g::ggml_add(c, x, self.mm(ly.o, att_all));
                let h = self.norm(x, ly.ffn_norm);
                let gate = g::ggml_silu(c, self.mm(ly.gate, h));
                let a = g::ggml_mul(c, gate, self.mm(ly.up, h));
                x = g::ggml_add(c, x, self.mm(ly.down, a));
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
            let stop = self.mm(m.stop_head, g::ggml_silu(c, self.linear(m.stop_proj, lm)));
            (self.output(steer), self.output(stop))
        }
    }

    /// Allocate, set the inputs, compute, and read `outputs` back.
    fn run(self, outputs: &[T]) -> Result<Vec<Vec<f32>>, String> {
        self.allocate()?;
        self.compute(outputs)
    }

    fn allocate(&self) -> Result<(), String> {
        let be = &self.model.be;
        unsafe {
            g::ggml_backend_sched_reset(be.sched);
            if !g::ggml_backend_sched_alloc_graph(be.sched, self.gf) {
                return Err("ggml_backend_sched_alloc_graph failed".into());
            }
        }
        Ok(())
    }

    // ggml may recycle even input storage after its last reader. Restore every input.
    fn compute(&self, outputs: &[T]) -> Result<Vec<Vec<f32>>, String> {
        let be = &self.model.be;
        unsafe {
            for (x, bytes) in &self.inputs {
                g::ggml_backend_tensor_set(*x, bytes.as_ptr().cast(), 0, bytes.len());
            }
            g::cap_sched_threads(be.sched, be.compute_threads());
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

/// How many prompt patches the local encoder reads in one graph while a prefix is read.
const PREFIX_ENCODE_ROWS: usize = 8;

/// What is done once for a voice and taken by every draw in it ([`Model::prime`]): the prompt, each of its
/// patches as the language models hear it, and the models' state after a reference clip, which comes ahead of any
/// text. A clip that is continued follows the text, so the models read it again for each text; only the hearing
/// of its patches is kept.
#[derive(Debug)]
pub struct Primed {
    prompt: Prompt,
    embedded: Vec<f32>,
    lead: Option<(Snapshot, Snapshot)>,
    /// How long priming took.
    pub took: std::time::Duration,
}

impl Primed {
    pub fn prompt(&self) -> &Prompt {
        &self.prompt
    }

    /// How many positions of a reference the language models need not read again.
    pub fn positions_kept(&self) -> usize {
        self.lead.as_ref().map_or(0, |(b, _)| b.used)
    }
}

/// A cache's keys and values for the positions it had read.
#[derive(Debug)]
struct Snapshot {
    used: usize,
    k: Vec<Vec<u8>>,
    v: Vec<Vec<u8>>,
}

/// One request of a batch ([`Model::generate_rows`]): the text's tokens, then the audio-start token, and how the
/// draw is steered and capped.
#[derive(Debug, Clone, Copy)]
pub struct Request<'a> {
    pub tokens: &'a [u32],
    pub settings: &'a Settings,
    /// The voice the draw takes, when it clones one.
    pub prompt: Option<&'a Prompt>,
    /// The same voice, primed: when given it is used, and `prompt` is not read.
    pub primed: Option<&'a Primed>,
}

/// A voice to clone, as latent patches (each `[feat_dim, patch_size]`, channel by channel, as
/// [`Output::latents`] holds them; either may be empty).
///
/// * `reference` is a clip the model hears ahead of the text, between two marker tokens, and takes the voice of.
///   It needs no transcript. VoxCPM2 only.
/// * `continuation` is a clip the draw continues: its patches follow the text as if the model had just made them,
///   so the request's tokens must be the clip's transcript followed by the text to speak.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Prompt {
    pub reference: Vec<f32>,
    pub continuation: Vec<f32>,
}

impl Prompt {
    /// How many positions of the model's context the prompt takes: its patches, and the two markers round a
    /// reference.
    pub fn positions(&self, patch: usize) -> usize {
        let (r, c) = (self.reference.len() / patch, self.continuation.len() / patch);
        r + c + if r > 0 { 2 } else { 0 }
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
    /// Steered and, when requested, unsteered estimator rows evaluated for this draw.
    pub flow_rows: u64,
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
        let mut file = ggtts_core::fdpath::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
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
        let repacked = match repacks_on(be.device) {
            // SAFETY: every tensor in `made` belongs to `ctx`, a live no-alloc context, and none is allocated yet.
            true => unsafe { alloc_repacked(&made) },
            false => Ok(ptr::null_mut()),
        };
        let repacked = match repacked {
            Ok(r) => r,
            Err(e) => {
                unsafe { g::ggml_free(ctx) };
                return Err(e);
            }
        };
        let buf = match be.alloc(ctx) {
            Ok(buf) => buf,
            Err(e) => {
                unsafe {
                    if !repacked.is_null() {
                        g::ggml_backend_buffer_free(repacked);
                    }
                    g::ggml_free(ctx)
                };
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
            flow_trace: RefCell::new(None),
            flow_head: None,
            be,
            ctx,
            buf,
            repacked,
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
        let read = gr.stack(&self.base, x, &[Some(&*base)]);
        // Text positions are not quantised, and carry no audio embedding.
        let into_residual = match self.fusion {
            None => read,
            Some(fusion) => {
                let silent = gr.input(&[hidden, n], &vec![0f32; hidden * n]);
                gr.linear(fusion, unsafe { g::ggml_concat(gr.ctx, read, silent, 0) })
            }
        };
        let detail = gr.stack(&self.residual, into_residual, &[Some(&*residual)]);
        let lm = gr.output(gr.column(read, n - 1));
        let res = gr.output(gr.column(detail, n - 1));
        let (steer, stop) = gr.heads(lm, res);
        let out = gr.run(&[lm, res, steer, stop])?;
        base.used += n;
        residual.used += n;
        out.try_into()
            .map_err(|_| "the text graph gave the wrong outputs".to_string())
    }

    /// Read a request's whole prefix: [`Self::read_text`] when it is text alone, and otherwise the positions of the
    /// reference (marker, patches, marker), the text, and the clip being continued. A patch's position carries the
    /// local encoder's embedding of it in place of a token's, and is quantised as a generated patch's is.
    /// Gives what [`Self::read_text`] gives, and the last patch of the prefix, frame by frame: what the first
    /// generated patch is conditioned on (silence when the prefix ends in text).
    /// The prompt's patches through the local encoder: one embedding for each, the reference's and then the
    /// continuation's. A few at a time, so a long clip is not one large graph.
    fn embed_prompt(&self, prompt: &Prompt) -> Result<Vec<f32>, String> {
        let c = &self.config;
        let (feat, frames) = (c.feat_dim as usize, c.patch_size as usize);
        let size = feat * frames;
        let patches: Vec<f32> = prompt
            .reference
            .chunks_exact(size)
            .chain(prompt.continuation.chunks_exact(size))
            .flat_map(|p| by_frame(p, feat, frames))
            .collect();
        let mut embedded = Vec::with_capacity(patches.len() / size * c.base_lm.hidden as usize);
        for group in patches.chunks(PREFIX_ENCODE_ROWS * size) {
            embedded.extend(self.encode(group, group.len() / size)?);
        }
        Ok(embedded)
    }

    /// Read the next positions of a prefix into both language models, after whatever their caches hold. A
    /// position is a token (`ids`) or, where `audio` says so, a patch the model hears: `embedded` holds one
    /// embedding for each of those, in order. Gives the states at the last position, and the heads' reading of it.
    fn read_span(
        &self,
        ids: &[i32],
        audio: &[bool],
        embedded: &[f32],
        base: &mut Cache,
        residual: &mut Cache,
    ) -> Result<[Vec<f32>; 4], String> {
        let hidden = self.config.base_lm.hidden as usize;
        let n = ids.len();
        let mut heard = vec![0f32; hidden * n];
        let (mut text_mask, mut audio_mask) = (vec![1f32; n], vec![0f32; n]);
        let mut next = embedded.chunks_exact(hidden);
        for i in (0..n).filter(|i| audio[*i]) {
            let e = next.next().ok_or("the prefix has more patches than embeddings")?;
            heard[i * hidden..(i + 1) * hidden].copy_from_slice(e);
            (text_mask[i], audio_mask[i]) = (0.0, 1.0);
        }

        let mut gr = Graph::new(self)?;
        let ids = gr.ids(ids);
        let heard = gr.input(&[hidden, n], &heard);
        let text_mask = gr.input(&[1, n], &text_mask);
        let audio_mask = gr.input(&[1, n], &audio_mask);
        let (read, into_residual) = unsafe {
            let ctx = gr.ctx;
            let text = g::ggml_get_rows(ctx, self.embed, ids);
            let x = g::ggml_add(ctx, g::ggml_mul(ctx, text, text_mask), heard);
            let read = gr.stack(&self.base, x, &[Some(&*base)]);
            // A patch's position is quantised, a token's is not.
            let (quantised, _) = gr.quantise(read);
            let read = g::ggml_add(
                ctx,
                g::ggml_mul(ctx, quantised, audio_mask),
                g::ggml_mul(ctx, read, text_mask),
            );
            let into_residual = match self.fusion {
                None => g::ggml_add(ctx, read, heard),
                Some(fusion) => gr.linear(fusion, g::ggml_concat(ctx, read, heard, 0)),
            };
            (read, into_residual)
        };
        let detail = gr.stack(&self.residual, into_residual, &[Some(&*residual)]);
        let lm = gr.output(gr.column(read, n - 1));
        let res = gr.output(gr.column(detail, n - 1));
        let (steer, stop) = gr.heads(lm, res);
        let out = gr.run(&[lm, res, steer, stop])?;
        base.used += n;
        residual.used += n;
        out.try_into()
            .map_err(|_| "the prefix graph gave the wrong outputs".to_string())
    }

    /// Do once what every draw in a voice would do again ([`Primed`]): hear the prompt's patches, and read a
    /// reference clip, which comes ahead of any text, into both language models.
    pub fn prime(&self, prompt: &Prompt) -> Result<Primed, String> {
        let c = &self.config;
        let size = (c.feat_dim * c.patch_size) as usize;
        self.check_prompt(prompt)?;
        let started = Instant::now();
        let hidden = c.base_lm.hidden as usize;
        let nr = prompt.reference.len() / size;
        let embedded = self.embed_prompt(prompt)?;
        let lead = match nr {
            0 => None,
            _ => {
                let n = nr + 2;
                let mut ids = vec![0i32; n];
                let mut audio = vec![true; n];
                (ids[0], ids[n - 1]) = (
                    crate::tokenizer::REF_AUDIO_START as i32,
                    crate::tokenizer::REF_AUDIO_END as i32,
                );
                (audio[0], audio[n - 1]) = (false, false);
                let mut base = Cache::new(&self.be, &self.base, n)?;
                let mut residual = Cache::new(&self.be, &self.residual, n)?;
                self.read_span(&ids, &audio, &embedded[..nr * hidden], &mut base, &mut residual)?;
                Some((base.snapshot(), residual.snapshot()))
            }
        };
        Ok(Primed {
            prompt: prompt.clone(),
            embedded,
            lead,
            took: started.elapsed(),
        })
    }

    /// What a prompt must be for this model, or why it is not.
    fn check_prompt(&self, prompt: &Prompt) -> Result<(), String> {
        let c = &self.config;
        let size = (c.feat_dim * c.patch_size) as usize;
        if prompt.reference.len() % size != 0 || prompt.continuation.len() % size != 0 {
            return Err(format!(
                "a prompt of {} and {} values is not whole patches of {size}",
                prompt.reference.len(),
                prompt.continuation.len()
            ));
        }
        if !prompt.reference.is_empty() {
            if c.version == Version::One {
                return Err("VoxCPM 1.5 takes a clip to continue, with its transcript, and no reference clip".into());
            }
            if c.vocab <= u64::from(crate::tokenizer::REF_AUDIO_END) {
                return Err(format!(
                    "the model's vocabulary of {} has no tokens to mark a reference clip with",
                    c.vocab
                ));
            }
        }
        if prompt
            .reference
            .iter()
            .chain(&prompt.continuation)
            .any(|x| !x.is_finite())
        {
            return Err("a prompt holds a value that is not a number".into());
        }
        Ok(())
    }

    /// Read a request's prefix into both language models: a reference clip between its markers, the text's
    /// tokens, then a clip to continue. Gives the states and heads at its last position, and the patch the first
    /// one drawn follows. With `primed`, what was done once for the voice is taken and not done again.
    fn read_prefix(
        &self,
        tokens: &[u32],
        prompt: Option<&Prompt>,
        primed: Option<&Primed>,
        base: &mut Cache,
        residual: &mut Cache,
    ) -> Result<([Vec<f32>; 4], Vec<f32>), String> {
        let c = &self.config;
        let (feat, frames) = (c.feat_dim as usize, c.patch_size as usize);
        let size = feat * frames;
        let none = Prompt::default();
        let prompt = primed.map(|p| &p.prompt).or(prompt).unwrap_or(&none);
        let (nr, nc) = (prompt.reference.len() / size, prompt.continuation.len() / size);
        if nr + nc == 0 {
            return Ok((self.read_text(tokens, base, residual)?, vec![0f32; size]));
        }
        let hidden = c.base_lm.hidden as usize;
        let lead = if nr > 0 { nr + 2 } else { 0 };
        let n = lead + tokens.len() + nc;
        // Which positions hold a patch, and the token of each that does not.
        let mut ids = vec![0i32; n];
        let mut audio = vec![false; n];
        if nr > 0 {
            ids[0] = crate::tokenizer::REF_AUDIO_START as i32;
            ids[nr + 1] = crate::tokenizer::REF_AUDIO_END as i32;
            audio[1..=nr].fill(true);
        }
        for (i, t) in tokens.iter().enumerate() {
            ids[lead + i] = *t as i32;
        }
        audio[lead + tokens.len()..].fill(true);
        let computed;
        let embedded = match primed {
            Some(p) => &p.embedded,
            None => {
                computed = self.embed_prompt(prompt)?;
                &computed
            }
        };
        // A reference already read is put back as it was left, and the read goes on from the text.
        let from = match primed.and_then(|p| p.lead.as_ref()) {
            Some((b, r)) => {
                base.restore(b)?;
                residual.restore(r)?;
                lead
            }
            None => 0,
        };
        let skipped = if from > 0 { nr * hidden } else { 0 };
        let out = self.read_span(&ids[from..], &audio[from..], &embedded[skipped..], base, residual)?;
        let previous = match nc {
            0 => vec![0f32; size],
            _ => by_frame(&prompt.continuation[prompt.continuation.len() - size..], feat, frames),
        };
        Ok((out, previous))
    }

    /// One step of both language models for every row, on each row's finished patch's embedding (`embeddings` holds
    /// them one after another). Each row has its own caches, at its own position.
    /// Gives, for each row, the steering and the stop scores for its next patch, and the quantiser's levels before
    /// rounding.
    fn step(&self, embeddings: &[f32], caches: &mut [(&mut Cache, &mut Cache)]) -> Result<Vec<[Vec<f32>; 3]>, String> {
        let hidden = self.config.base_lm.hidden as usize;
        let r = caches.len();
        let mut gr = Graph::new(self)?;
        let x = gr.input(&[hidden, r], embeddings);
        let base: Vec<Option<&Cache>> = caches.iter().map(|(b, _)| Some(&**b)).collect();
        let read = gr.stack(&self.base, x, &base);
        let (lm, levels) = gr.quantise(read);
        let into_residual = match self.fusion {
            None => unsafe { g::ggml_add(gr.ctx, lm, x) },
            Some(fusion) => gr.linear(fusion, unsafe { g::ggml_concat(gr.ctx, lm, x, 0) }),
        };
        let residual: Vec<Option<&Cache>> = caches.iter().map(|(_, d)| Some(&**d)).collect();
        let detail = gr.stack(&self.residual, into_residual, &residual);
        let mut outs = Vec::with_capacity(2 * r + 1);
        for ri in 0..r {
            let (steer, stop) = match r {
                1 => gr.heads(lm, detail),
                _ => gr.heads(gr.column(lm, ri), gr.column(detail, ri)),
            };
            outs.extend([steer, stop]);
        }
        outs.push(levels);
        let mut out = gr.run(&outs)?;
        let levels = out.pop().ok_or("the step graph gave no outputs")?;
        let width = levels.len() / r;
        for (b, d) in caches.iter_mut() {
            b.used += 1;
            d.used += 1;
        }
        let mut out = out.into_iter();
        Ok((0..r)
            .map(|ri| {
                let steer = out.next().unwrap_or_default();
                let stop = out.next().unwrap_or_default();
                [steer, stop, levels[ri * width..(ri + 1) * width].to_vec()]
            })
            .collect())
    }

    /// The local encoder: each row's patch (`[feat_dim, patch_size]`, frame by frame, one after another in
    /// `patches`) to one language-model embedding, given one after another.
    fn encode(&self, patches: &[f32], r: usize) -> Result<Vec<f32>, String> {
        let c = &self.config;
        let frames = c.patch_size as usize;
        let mut gr = Graph::new(self)?;
        let x = gr.input(&[c.feat_dim as usize, frames * r], patches);
        let x = gr.linear(self.encoder_in, x);
        let mut seq: T = ptr::null_mut();
        for ri in 0..r {
            let own = match r {
                1 => x,
                _ => gr.columns(x, ri * frames, frames),
            };
            let one = gr.beside(gr.as_column(self.special), own);
            seq = match seq.is_null() {
                true => one,
                false => gr.beside(seq, one),
            };
        }
        let read = gr.stack(&self.encoder, seq, &vec![None; r]);
        let outs: Vec<T> = (0..r)
            .map(|ri| gr.output(gr.linear(self.enc_to_lm, gr.column(read, ri * (frames + 1)))))
            .collect();
        Ok(gr.run(&outs)?.concat())
    }

    /// Start keeping every call generation makes of the flow head, for checking another runtime's flow head against
    /// this one on the inputs a render really gives it. Nothing is kept until this is called.
    pub fn trace_flow(&self) {
        *self.flow_trace.borrow_mut() = Some(Vec::new());
    }

    /// The calls kept since [`Self::trace_flow`], and stop keeping them.
    pub fn take_flow_trace(&self) -> Vec<FlowCall> {
        self.flow_trace.borrow_mut().take().unwrap_or_default()
    }

    /// The flow head's velocity for every row's noisy patch at time `t`: with the row's steering, and when `both`
    /// also without it. `x` and `previous` hold the rows' patches one after another, each `[feat_dim, patch_size]`,
    /// frame by frame. Gives, for each row in turn, the steered velocity and then (when `both`) the unsteered one.
    ///
    /// It runs on the flow head a load chose ([`Self::set_flow_head`]), or on ggml's ([`Self::velocity_ggml`]).
    pub fn velocity(
        &self,
        x: &[f32],
        previous: &[f32],
        steers: &[&[f32]],
        t: f32,
        both: bool,
    ) -> Result<Vec<Vec<f32>>, String> {
        match &self.flow_head {
            Some(head) => head.velocity(x, previous, steers, t, both),
            None => self.velocity_ggml(x, previous, steers, t, both),
        }
    }

    /// Run the flow head on `head` from now on, or on ggml's with `None`. The load's runtime rule holds `head` to
    /// ggml's before it is set ([`crate::runtime::check_flow`]).
    pub fn set_flow_head(&mut self, head: Option<Box<dyn crate::runtime::FlowHead>>) {
        self.flow_head = head;
    }

    /// Whether the flow head runs on another runtime than ggml.
    pub fn flow_head_is_ggml(&self) -> bool {
        self.flow_head.is_none()
    }

    /// [`Self::velocity`] on ggml's flow head, the CPU reference.
    ///
    /// Every row, steered and unsteered, is one sequence of a single pass over the flow head: `rows` sequences, or
    /// twice that under guidance.
    pub fn velocity_ggml(
        &self,
        x: &[f32],
        previous: &[f32],
        steers: &[&[f32]],
        t: f32,
        both: bool,
    ) -> Result<Vec<Vec<f32>>, String> {
        let patch = self.patch_graph(x, previous, steers, t, both)?;
        patch.graph.run(&patch.outputs)
    }

    fn patch_graph(
        &self,
        x: &[f32],
        previous: &[f32],
        steers: &[&[f32]],
        t: f32,
        both: bool,
    ) -> Result<PatchGraph<'_>, String> {
        let c = &self.config;
        let (feat, frames, width) = (c.feat_dim as usize, c.patch_size as usize, c.flow.hidden as usize);
        let r = steers.len();
        let mut gr = Graph::new(self)?;
        let ctx = gr.ctx;
        let noisy_slot = gr.inputs.len();
        let x = gr.input(&[feat, frames * r], x);
        let previous = gr.input(&[feat, frames * r], previous);
        let embed = |gr: &mut Graph, t: f32, mlp: &[Linear; 2]| {
            let e = gr.input(&[width], &solver::time_embedding(t, width));
            let h = unsafe { g::ggml_silu(ctx, gr.linear(mlp[0], e)) };
            gr.linear(mlp[1], h)
        };
        // The second embedding is of a time difference the released models always leave at zero.
        let time_slot = gr.inputs.len();
        let time = embed(&mut gr, t, &self.time);
        let delta = embed(&mut gr, 0.0, &self.delta_time);
        let time = unsafe { g::ggml_add(ctx, time, delta) };
        let cond = gr.linear(self.flow_cond, previous);
        let noisy = gr.linear(self.flow_in, x);
        let mut seq: T = ptr::null_mut();
        let mut lead = 0;
        for (ri, steer) in steers.iter().enumerate() {
            let tail = match r {
                1 => gr.beside(cond, noisy),
                _ => gr.beside(
                    gr.columns(cond, ri * frames, frames),
                    gr.columns(noisy, ri * frames, frames),
                ),
            };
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
                lead = unsafe { (*head).ne[1] } as usize + frames;
                let one = gr.beside(head, tail);
                seq = match seq.is_null() {
                    true => one,
                    false => gr.beside(seq, one),
                };
            }
        }
        let sequences = r * if both { 2 } else { 1 };
        let read = gr.stack(&self.flow, seq, &vec![None; sequences]);
        let n = lead + frames;
        let outs: Vec<T> = (0..sequences)
            .map(|si| gr.output(gr.linear(self.flow_out, gr.columns(read, si * n + lead, frames))))
            .collect();
        Ok(PatchGraph {
            graph: gr,
            outputs: outs,
            noisy: noisy_slot,
            time: time_slot,
        })
    }

    /// Generate latent patches for `tokens` (a request: the text's tokens, then the audio-start token).
    ///
    /// `noise` supplies each patch's starting noise, and `cancel` is looked at before each patch. `on_patch` is
    /// called with each patch as it is finished (channel by channel, as in [`Output::latents`]); what it leaves
    /// in the patch is what is kept and what the model continues from.
    ///
    /// It is [`Self::generate_rows`] with one request in one row.
    pub fn generate(
        &self,
        tokens: &[u32],
        settings: &Settings,
        noise: &mut dyn Noise,
        cancel: &CancelSignal,
        on_patch: impl FnMut(usize, &mut [f32]),
    ) -> Result<Output, String> {
        let request = Request {
            tokens,
            settings,
            prompt: None,
            primed: None,
        };
        self.generate_one(request, noise, cancel, on_patch)
    }

    /// One request drawn alone: [`Self::generate`] for a request that may be in a voice.
    pub fn generate_one(
        &self,
        request: Request<'_>,
        noise: &mut dyn Noise,
        cancel: &CancelSignal,
        mut on_patch: impl FnMut(usize, &mut [f32]),
    ) -> Result<Output, String> {
        let mut kept = None;
        let cancelled = self
            .generate_rows(
                &[request],
                1,
                &mut [noise],
                cancel,
                &mut |_, i, patch| on_patch(i, patch),
                &mut |_, out| kept = Some(out.clone()),
            )?
            .is_none();
        debug_assert!(cancelled == kept.as_ref().is_some_and(|o| o.stop == Stop::Cancelled));
        kept.ok_or_else(|| "the draw gave no output".to_string())
    }

    /// Generate latent patches for several requests together, `rows` of them at a time.
    ///
    /// Each pass makes one patch for every row: the flow head and the local encoder read every row's patch in one
    /// graph, and so do the two language models, each row at its own position in its own caches. A request keeps
    /// its own noise (`noises[i]`) and its own cap, so its patches are those it gives alone, to within the
    /// arithmetic's last bits. The flow's steps, guidance and temperature are those of the first request, and a
    /// request that asks for others is refused.
    ///
    /// When a request stops, `on_end(i, output)` is called at once and the next request not yet started takes its
    /// row: its text is read alone, and it joins the next pass. `on_patch(i, patch_index, patch)` is called with
    /// each patch as it is finished, as in [`Self::generate`].
    ///
    /// `cancel` is looked at before each pass. A cancelled call ends every request still being drawn with
    /// [`Stop::Cancelled`] (through `on_end`) and gives `None`; requests that had already stopped keep the
    /// outputs `on_end` was given. Otherwise it gives one output a request, in order.
    pub fn generate_rows(
        &self,
        requests: &[Request<'_>],
        rows: usize,
        noises: &mut [&mut dyn Noise],
        cancel: &CancelSignal,
        on_patch: &mut dyn FnMut(usize, usize, &mut [f32]),
        on_end: &mut dyn FnMut(usize, &Output),
    ) -> Result<Option<Vec<Output>>, String> {
        let c = &self.config;
        let (feat, frames) = (c.feat_dim as usize, c.patch_size as usize);
        if rows == 0 {
            return Err("a batch needs at least one row".into());
        }
        if noises.len() != requests.len() {
            return Err(format!(
                "{} requests were given {} noise sources",
                requests.len(),
                noises.len()
            ));
        }
        let Some(first) = requests.first().map(|r| r.settings) else {
            return Ok(Some(Vec::new()));
        };
        let room = c.max_length.min(c.max_positions);
        for request in requests {
            let (tokens, settings) = (request.tokens, request.settings);
            if tokens.is_empty() {
                return Err("there is no text to speak".into());
            }
            if let Some(bad) = tokens.iter().find(|t| **t as u64 >= c.vocab) {
                return Err(format!("token {bad} is not in the model's vocabulary of {}", c.vocab));
            }
            if settings.steps < crate::engine::FLOW.steps.0 as usize {
                return Err("the VoxCPM flow needs at least two solver steps: its first step is idle".into());
            }
            if !settings.guidance.is_finite() || !settings.temperature.is_finite() {
                return Err("the flow needs finite guidance and temperature".into());
            }
            if (settings.steps, settings.guidance, settings.temperature)
                != (first.steps, first.guidance, first.temperature)
            {
                return Err("the requests of one batch share the flow's steps, guidance and temperature".into());
            }
            let prompt = request.primed.map(|p| p.prompt()).or(request.prompt);
            let held = prompt.map_or(0, |p| p.positions(feat * frames));
            if let Some(p) = prompt {
                self.check_prompt(p)?;
            }
            if (held + tokens.len() + settings.max_patches) as u64 > room {
                return Err(format!(
                    "{} text tokens, {held} positions of prompt and {} patches are more than the model's {room} \
                     positions",
                    tokens.len(),
                    settings.max_patches
                ));
            }
        }
        let schedule = solver::steps(first.steps);
        let both = first.guidance != 1.0;
        let size = feat * frames;

        // One request being drawn, in its row.
        struct Lane {
            request: usize,
            base: Cache,
            residual: Cache,
            steer: Vec<f32>,
            stop: Vec<f32>,
            // The last finished patch, frame by frame; silence before the first.
            previous: Vec<f32>,
            // The patch being solved, frame by frame.
            x: Vec<f32>,
            out: Output,
        }
        let start = |request: usize| -> Result<Lane, String> {
            let (tokens, settings, primed) = (
                requests[request].tokens,
                requests[request].settings,
                requests[request].primed,
            );
            let prompt = primed.map(|p| p.prompt()).or(requests[request].prompt);
            let positions = prompt.map_or(0, |p| p.positions(size)) + tokens.len() + settings.max_patches;
            let mut base = Cache::new(&self.be, &self.base, positions)?;
            let mut residual = Cache::new(&self.be, &self.residual, positions)?;
            let started = Instant::now();
            let ([lm, res, steer, stop], previous) =
                self.read_prefix(tokens, prompt, primed, &mut base, &mut residual)?;
            Ok(Lane {
                request,
                base,
                residual,
                steer,
                stop,
                previous,
                x: vec![0f32; size],
                out: Output {
                    latents: Vec::new(),
                    patches: 0,
                    stop: Stop::Cap,
                    timings: Timings {
                        prefill: started.elapsed(),
                        ..Timings::default()
                    },
                    text_states: (lm, res),
                    stop_scores: Vec::new(),
                    quantiser_margins: Vec::new(),
                },
            })
        };

        let mut done: Vec<Option<Output>> = requests.iter().map(|_| None).collect();
        let mut next = 0;
        let mut lanes: Vec<Lane> = Vec::with_capacity(rows);
        let mut drawn = vec![0f32; size];
        let mut velocity = vec![0f32; size];
        loop {
            // A request with a cap of no patches ends as it starts.
            while lanes.len() < rows && next < requests.len() {
                let lane = start(next)?;
                next += 1;
                match requests[lane.request].settings.max_patches {
                    0 => {
                        on_end(lane.request, &lane.out);
                        done[lane.request] = Some(lane.out);
                    }
                    _ => lanes.push(lane),
                }
            }
            if lanes.is_empty() {
                break;
            }
            if cancel.is_cancelled() {
                for mut lane in lanes {
                    lane.out.stop = Stop::Cancelled;
                    on_end(lane.request, &lane.out);
                }
                return Ok(None);
            }
            let live = lanes.len();
            let share = |d: Duration| d / live as u32;

            let started = Instant::now();
            for lane in lanes.iter_mut() {
                noises[lane.request].fill(lane.out.patches, &mut drawn);
                lane.x = by_frame(&drawn, feat, frames);
                lane.x.iter_mut().for_each(|v| *v *= first.temperature);
            }
            let mut flow_rows = 0;
            let mut patch: Option<PatchGraph<'_>> = None;
            for step in &schedule {
                let Some(t) = step.ask else { continue };
                let xs: Vec<f32> = lanes.iter().flat_map(|l| l.x.iter().copied()).collect();
                let previous: Vec<f32> = lanes.iter().flat_map(|l| l.previous.iter().copied()).collect();
                let steers: Vec<&[f32]> = lanes.iter().map(|l| l.steer.as_slice()).collect();
                // At guidance 1 the guided velocity is the steered one, so the unsteered half is not asked for.
                let asked = if self.be.device != Device::Cpu || self.flow_head.is_some() {
                    self.velocity(&xs, &previous, &steers, t, both)?
                } else if let Some(graph) = patch.as_mut() {
                    graph.refresh(&xs, t)?
                } else {
                    let graph = self.patch_graph(&xs, &previous, &steers, t, both)?;
                    graph.graph.allocate()?;
                    let result = graph.graph.compute(&graph.outputs)?;
                    patch = Some(graph);
                    result
                };
                if asked.len() != live * if both { 2 } else { 1 } {
                    return Err("the flow graph gave the wrong outputs".into());
                }
                flow_rows += (asked.len() / live) as u64;
                if let Some(trace) = self.flow_trace.borrow_mut().as_mut() {
                    trace.push(FlowCall {
                        x: xs.clone(),
                        previous: previous.clone(),
                        steers: steers.iter().map(|s| s.to_vec()).collect(),
                        t,
                        both,
                        velocities: asked.clone(),
                    });
                }
                for (ri, lane) in lanes.iter_mut().enumerate() {
                    match both {
                        true => solver::guided(&asked[2 * ri], &asked[2 * ri + 1], first.guidance, &mut velocity),
                        false => velocity.copy_from_slice(&asked[ri]),
                    }
                    for (x, v) in lane.x.iter_mut().zip(&velocity) {
                        *x -= step.dt * v;
                    }
                }
            }
            drop(patch);
            let flow = share(started.elapsed());

            // Each row's patch is finished: hand it out, and see which rows go on.
            let mut going = Vec::with_capacity(live);
            for mut lane in std::mem::take(&mut lanes) {
                let settings = requests[lane.request].settings;
                lane.out.timings.flow += flow;
                lane.out.timings.flow_rows += flow_rows;
                let i = lane.out.patches;
                let mut patch = by_channel(&lane.x, feat, frames);
                on_patch(lane.request, i, &mut patch);
                lane.x = by_frame(&patch, feat, frames);
                lane.out.latents.extend_from_slice(&patch);
                lane.out.patches += 1;
                lane.out.stop_scores.push([lane.stop[0], lane.stop[1]]);
                // The stop head's answer came with the state this patch was made from.
                let stopped = i > settings.min_patches && lane.stop[1] > lane.stop[0];
                if stopped || i + 1 == settings.max_patches {
                    lane.out.stop = if stopped { Stop::Model } else { Stop::Cap };
                    on_end(lane.request, &lane.out);
                    done[lane.request] = Some(lane.out);
                } else {
                    going.push(lane);
                }
            }
            lanes = going;
            if lanes.is_empty() {
                continue;
            }
            let live = lanes.len();
            let share = |d: Duration| d / live as u32;

            let started = Instant::now();
            let patches: Vec<f32> = lanes.iter().flat_map(|l| l.x.iter().copied()).collect();
            let embeddings = self.encode(&patches, live)?;
            let encoder = share(started.elapsed());
            let started = Instant::now();
            let stepped = {
                let mut caches: Vec<(&mut Cache, &mut Cache)> =
                    lanes.iter_mut().map(|l| (&mut l.base, &mut l.residual)).collect();
                self.step(&embeddings, &mut caches)?
            };
            let lm_step = share(started.elapsed());
            for (lane, [steer, stop, levels]) in lanes.iter_mut().zip(stepped) {
                let margin = levels.iter().map(|v| ((v - v.floor()) - 0.5).abs()).fold(0.5, f32::min);
                lane.out.quantiser_margins.push(margin);
                lane.out.timings.encoder += encoder;
                lane.out.timings.lm_step += lm_step;
                lane.steer = steer;
                lane.stop = stop;
                lane.previous = std::mem::take(&mut lane.x);
            }
        }
        done.into_iter()
            .map(|o| o.ok_or_else(|| "a request was never drawn".to_string()))
            .collect::<Result<Vec<_>, _>>()
            .map(Some)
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

/// ggml's flow head is the CPU reference the others are held to.
impl crate::runtime::FlowHead for Model {
    fn velocity(
        &self,
        x: &[f32],
        previous: &[f32],
        steers: &[&[f32]],
        t: f32,
        both: bool,
    ) -> Result<Vec<Vec<f32>>, String> {
        self.velocity_ggml(x, previous, steers, t, both)
    }
}

#[cfg(test)]
mod repack_tests {
    use super::*;

    /// On CUDA nothing goes to the CPU repack buffer, or those weights' products would run on the CPU fallback.
    #[test]
    fn weights_are_repacked_on_the_cpu_and_never_on_cuda() {
        assert!(repacks_on(Device::Cpu));
        assert!(!repacks_on(Device::Cuda));
        assert!(repacks_on(Device::default()));
    }

    #[test]
    fn only_weights_mul_mat_alone_reads_are_repacked() {
        let names = ["locdit.in_proj.weight", "locdit.in_proj.bias", "stop.stop_head.weight"];
        let has = |n: &str| names.contains(&n);
        for yes in [
            "locdit.blk.0.attn_q.weight",
            "blk.11.ffn_down.weight",
            "residual_lm.blk.3.attn_output.weight",
            "locdit.in_proj.weight",
        ] {
            assert!(read_by_mul_mat_only(yes, has), "{yes}");
        }
        for no in [
            "locdit.blk.0.attn_norm.weight",
            "blk.0.ffn_norm.weight",
            "output_norm.weight",
            "token_embd.weight",
            "stop.stop_head.weight",
            "locenc.special_token",
            "locdit.in_proj.bias",
        ] {
            assert!(!read_by_mul_mat_only(no, has), "{no}");
        }
    }

    #[test]
    fn q4_k_and_q5_k_repack_only_on_arm_with_dot_product_and_rows_of_eight() {
        let dot = ["NEON", "DOTPROD"];
        let i8mm = ["NEON", "MATMUL_INT8"];
        let x86 = ["AVX2", "FMA", "F16C"];
        let neon = ["NEON"];
        for ty in [g::GGML_TYPE_Q4_K, g::GGML_TYPE_Q5_K] {
            assert!(repacks_k(ty, 1024, &dot));
            assert!(repacks_k(ty, 1024, &i8mm));
            assert!(!repacks_k(ty, 1024, &x86), "x86 keeps the plain path");
            assert!(!repacks_k(ty, 1024, &neon), "no dot product");
            assert!(!repacks_k(ty, 1020, &dot), "rows not a multiple of 8");
            assert!(!repacks_k(ty, 0, &dot));
        }
        for ty in [g::GGML_TYPE_Q8_0, g::GGML_TYPE_Q6_K, g::GGML_TYPE_F16, g::GGML_TYPE_F32] {
            assert!(!repacks_k(ty, 1024, &dot));
        }
    }
}
