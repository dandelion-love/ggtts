//! Several chunks in one batched pass (#353): the talker step and the code predictor's passes run once for up to
//! `rows` chunks, so each weight is read once for all of them. On a phone's repacked kernels a 4-row product costs
//! about 1.4x a 1-row one (the talker) to 1.7x (a code-predictor pass), where 2 and 3 rows cost nearly 2x and 3x:
//! ggml runs a GEMM per block of 4 rows and a GEMV for each row left over. So a batch is padded to `rows` with dead
//! rows rather than shrunk.
//!
//! **Layout.** One talker cache and one code-predictor cache hold every row, interleaved: row `b`'s position `p` is
//! cache row `p * rows + b`. The attention mask lets each row see only its own positions, so rows never mix, and a
//! dead row sees only the slot it writes. Each chunk is prefilled alone into its lane when it takes the row: at the start,
//! or, under [`Talker::generate_refilled`], when the row's previous chunk stops (#811). Its positions overwrite the
//! previous chunk's from 0, and the mask never shows it one it has not written.
//!
//! **What is the same as one chunk alone, and what is not.** Each chunk keeps its own seed and its own sampler
//! stream, drawn in the order one chunk draws (codebook 0, then 1 to 15, per frame), and a dead row draws nothing.
//! A row's result in a 4-row product does not depend on the other rows, so a chunk gives the same tokens in any
//! batch of the same `rows`, dead rows included: a batch of one real row is the exactness control. It is not
//! promised the tokens [`Talker::generate`] gives: where a multi-row product takes another kernel than one row (a GEMM
//! summing in another order than the GEMV, as on a phone's repacked kernels), the draw can move, so the promise is the
//! same distribution. Where the kernels agree it is the same draw: on an x86 desktop a 4-row batch gave the same codes
//! and the same audio as one chunk at a time.
//!
//! **Not batched here.** Speculative codebooks (`speculate` above 1) are refused by the engine: a batch runs the plain
//! predictor.
use super::*;

/// One chunk of a batch.
#[derive(Debug, Clone, Copy)]
pub struct BatchChunk<'a> {
    pub text: &'a str,
    pub instruction: Option<&'a str>,
    pub seed: u64,
}

/// The rows a batch runs at unless told otherwise: the repacked kernels' GEMM block.
pub const BATCH_ROWS: usize = 4;

/// The largest batch [`Talker::generate_batch`] takes.
pub const MAX_BATCH_ROWS: usize = ggtts_core::components::MAX_TIMED_BATCH_ROWS;

/// The talker and code-predictor caches a batch runs over, kept across calls while they are large enough.
pub(crate) struct BatchCaches {
    talker: Cache,
    cp: Cache,
    rows: usize,
}

/// A row's chunk state inside [`Talker::generate_batch`].
struct Lane {
    /// The chunk's index in the call.
    index: usize,
    row: usize,
    /// Whether its row has been offered to the next waiting chunk (once it stopped).
    freed: bool,
    prompt: Prompt,
    rng: Philox,
    history: Vec<i32>,
    out: Vec<i32>,
    stop: Option<Stop>,
    logits: Vec<f32>,
    hidden: Vec<f32>,
    n_past: i64,
    /// The frame a planted end of speech lands on ([`Plant::BatchStaggeredEos`]); `None` unplanted.
    eos_at: Option<i32>,
}

/// The f16 attention mask for `visible[r]`, the cache rows query row `r` may see, `n_kv` wide.
fn mask_rows(n_kv: i64, visible: &[Vec<i64>]) -> Vec<u16> {
    // SAFETY: plain conversions.
    let (zero, neg) = unsafe { (g::ggml_fp32_to_fp16(0.0), g::ggml_fp32_to_fp16(f32::NEG_INFINITY)) };
    let mut m = vec![neg; visible.len() * n_kv as usize];
    for (r, v) in visible.iter().enumerate() {
        for &k in v {
            if k < n_kv {
                m[r * n_kv as usize + k as usize] = zero;
            }
        }
    }
    m
}

impl TalkerModel {
    /// Caches for `rows` lanes of `positions` each, reused when the last ones were made for as many rows and are
    /// large enough.
    fn batch_caches(&mut self, rows: usize, positions: i64) -> Result<(), EngineError> {
        let need = positions * rows as i64;
        if self.batch.as_ref().is_some_and(|b| {
            b.rows == rows && b.talker.n_ctx >= need && b.talker.n_ctx <= (need * 2).max(512 * rows as i64)
        }) {
            return Ok(());
        }
        self.batch = None;
        let c = self.config.clone();
        let talker = self.new_cache(
            g::GGML_TYPE_F16,
            [c.head_dim as i64, c.n_kv_heads as i64, need],
            c.n_layers as usize,
            need,
        )?;
        let cp_ctx = CODE_PRED_CTX * rows as i64;
        let cp = self.new_cache(
            g::GGML_TYPE_F16,
            [c.cp_head_dim as i64, cp_ctx, c.cp_n_kv_heads as i64],
            c.cp_layers as usize,
            cp_ctx,
        )?;
        self.batch = Some(BatchCaches { talker, cp, rows });
        Ok(())
    }

    /// The talker inputs for `n` query rows at rope positions `rope`, writing cache rows `slots`: (pos, slots,
    /// M-RoPE pos or null, mask).
    unsafe fn batch_inputs(&self, ctx: Ctx, n: i64, n_kv: i64) -> (T, T, T, T) {
        let (pos, mrope_pos, mask) = self.talker_inputs(ctx, n, n_kv);
        let slots = g::ggml_new_tensor_1d(ctx, g::GGML_TYPE_I32, n);
        g::ggml_set_input(slots);
        (pos, slots, mrope_pos, mask)
    }

    unsafe fn set_batch_inputs(
        &self,
        (pos, slots, mrope_pos, mask): (T, T, T, T),
        rope: &[i32],
        slot: &[i32],
        n_kv: i64,
        visible: &[Vec<i64>],
    ) {
        let n = rope.len();
        // Under M-RoPE the plain positions feed nothing (the slots index the cache), so ggml gave them no buffer.
        if !(*pos).buffer.is_null() {
            g::ggml_backend_tensor_set(pos, rope.as_ptr().cast(), 0, n * 4);
        }
        g::ggml_backend_tensor_set(slots, slot.as_ptr().cast(), 0, n * 4);
        if !mrope_pos.is_null() {
            let mut m = vec![0i32; 4 * n];
            for (i, &v) in rope.iter().enumerate() {
                m[i] = v;
                m[i + n] = v;
                m[i + 2 * n] = v;
            }
            g::ggml_backend_tensor_set(mrope_pos, m.as_ptr().cast(), 0, m.len() * 4);
        }
        let mk = mask_rows(n_kv, visible);
        g::ggml_backend_tensor_set(mask, mk.as_ptr().cast(), 0, mk.len() * 2);
    }

    /// The batch's talker cache width to attend over, covering every cache row up to `max_slot`.
    fn batch_kv(&self, max_slot: i64) -> i64 {
        let n_ctx = self.batch.as_ref().unwrap().talker.n_ctx;
        n_ctx.min(ggtts_ggml_sys::pad_to(max_slot + 1, 256))
    }

    /// Prefills lane `lane` of `rows` with `embd` (`n` prompt rows) from position 0: the last row's logits and
    /// hidden state, as [`talker_prefill`](Self::talker_prefill) returns them.
    fn batch_prefill(
        &mut self,
        lane: usize,
        rows: usize,
        embd: &[f32],
        n: i64,
    ) -> Result<(Vec<f32>, Vec<f32>), EngineError> {
        let h = self.config.hidden_size as i64;
        let vocab = self.config.codec_vocab_size as usize;
        let b = rows as i64;
        let rope: Vec<i32> = (0..n as i32).collect();
        let slot: Vec<i32> = (0..n).map(|p| (p * b + lane as i64) as i32).collect();
        let n_kv = self.batch_kv(*slot.last().unwrap() as i64);
        let visible: Vec<Vec<i64>> = (0..n).map(|q| (0..=q).map(|p| p * b + lane as i64).collect()).collect();
        // SAFETY: as in talker_prefill_rows.
        unsafe {
            let ctx = self.meta.context();
            let gf = g::ggml_new_graph_custom(ctx, MAX_NODES, false);
            let inp = g::ggml_new_tensor_2d(ctx, g::GGML_TYPE_F32, h, n);
            g::ggml_set_input(inp);
            let ins = self.batch_inputs(ctx, n, n_kv);
            let cache = &self.batch.as_ref().unwrap().talker;
            let hidden = self.talker_layers_on(
                ctx,
                gf,
                cache,
                inp,
                n,
                n_kv,
                ins.0,
                ins.1,
                ins.2,
                ins.3,
                true,
                &[],
                &[],
                &mut Vec::new(),
            );
            g::ggml_set_output(hidden);
            let logits = g::ggml_mul_mat(ctx, self.codec_head, hidden);
            g::ggml_set_output(logits);
            g::ggml_build_forward_expand(gf, logits);
            self.run(
                ctx,
                gf,
                || {
                    g::ggml_backend_tensor_set(inp, embd.as_ptr().cast(), 0, embd.len() * 4);
                    self.set_batch_inputs(ins, &rope, &slot, n_kv, &visible);
                },
                || {
                    let last = n as usize - 1;
                    let mut l = vec![0f32; vocab];
                    g::ggml_backend_tensor_get(logits, l.as_mut_ptr().cast(), last * vocab * 4, vocab * 4);
                    let mut hid = vec![0f32; h as usize];
                    g::ggml_backend_tensor_get(hidden, hid.as_mut_ptr().cast(), last * h as usize * 4, h as usize * 4);
                    (l, hid)
                },
            )
        }
    }

    /// One talker step for every row: `codes` codebook-major (`codes[cb * rows + r]`), one overlay row each, row `r`
    /// at rope position `rope[r]` writing cache row `slot[r]` and seeing `visible[r]`. Every row's logits and hidden
    /// state, row-major.
    fn batch_step(
        &mut self,
        codes: &[i32],
        overlay: &[f32],
        rope: &[i32],
        slot: &[i32],
        visible: &[Vec<i64>],
    ) -> Result<(Vec<f32>, Vec<f32>), EngineError> {
        let h = self.config.hidden_size as i64;
        let vocab = self.config.codec_vocab_size as usize;
        let ncb = self.config.n_codebooks as usize;
        let n = rope.len() as i64;
        let n_kv = self.batch_kv(*slot.iter().max().unwrap() as i64);
        // SAFETY: as in talker_step.
        unsafe {
            let ctx = self.meta.context();
            let gf = g::ggml_new_graph_custom(ctx, MAX_NODES, false);
            let inp_codes = g::ggml_new_tensor_1d(ctx, g::GGML_TYPE_I32, ncb as i64 * n);
            g::ggml_set_input(inp_codes);
            let inp_overlay = g::ggml_new_tensor_2d(ctx, g::GGML_TYPE_F32, h, n);
            g::ggml_set_input(inp_overlay);
            let idx = g::ggml_view_1d(ctx, inp_codes, n, 0);
            let mut cur = g::ggml_get_rows(ctx, self.codec_embd, idx);
            for cb in 1..ncb {
                let idx = g::ggml_view_1d(ctx, inp_codes, n, cb * n as usize * 4);
                cur = g::ggml_add(ctx, cur, g::ggml_get_rows(ctx, self.cp_embd[cb - 1], idx));
            }
            cur = g::ggml_add(ctx, cur, inp_overlay);
            let ins = self.batch_inputs(ctx, n, n_kv);
            let cache = &self.batch.as_ref().unwrap().talker;
            let hidden = self.talker_layers_on(
                ctx,
                gf,
                cache,
                cur,
                n,
                n_kv,
                ins.0,
                ins.1,
                ins.2,
                ins.3,
                false,
                &[],
                &[],
                &mut Vec::new(),
            );
            g::ggml_set_output(hidden);
            let logits = g::ggml_mul_mat(ctx, self.codec_head, hidden);
            g::ggml_set_output(logits);
            g::ggml_build_forward_expand(gf, logits);
            self.run(
                ctx,
                gf,
                || {
                    g::ggml_backend_tensor_set(inp_codes, codes.as_ptr().cast(), 0, codes.len() * 4);
                    g::ggml_backend_tensor_set(inp_overlay, overlay.as_ptr().cast(), 0, overlay.len() * 4);
                    self.set_batch_inputs(ins, rope, slot, n_kv, visible);
                },
                || {
                    let mut l = vec![0f32; vocab * n as usize];
                    g::ggml_backend_tensor_get(logits, l.as_mut_ptr().cast(), 0, l.len() * 4);
                    let mut hid = vec![0f32; h as usize * n as usize];
                    g::ggml_backend_tensor_get(hidden, hid.as_mut_ptr().cast(), 0, hid.len() * 4);
                    (l, hid)
                },
            )
        }
    }

    /// Codebooks 1 to 15 for every row ([`predict_codes`](Self::predict_codes) per row): `hidden` row-major, `cb0`
    /// per row. A live row draws from its own stream in codebook order; a dead row draws nothing and returns zeros.
    fn batch_predict(
        &mut self,
        hidden: &[f32],
        cb0: &[i32],
        sampling: Sampling,
        rngs: &mut [Option<&mut Philox>],
    ) -> Result<Vec<Vec<i32>>, EngineError> {
        let Some(t) = self.cp_threads else {
            return self.batch_predict_on_threads(hidden, cb0, sampling, rngs);
        };
        let load = self.cpu.threads;
        self.cpu.threads = t.min(load);
        let r = self.batch_predict_on_threads(hidden, cb0, sampling, rngs);
        self.cpu.threads = load;
        r
    }

    fn batch_predict_on_threads(
        &mut self,
        hidden: &[f32],
        cb0: &[i32],
        sampling: Sampling,
        rngs: &mut [Option<&mut Philox>],
    ) -> Result<Vec<Vec<i32>>, EngineError> {
        let c = self.config.clone();
        let h = c.hidden_size as i64;
        let vocab = c.cp_vocab_size as usize;
        let n = cb0.len();
        let b = n as i64;
        let n_view = CODE_PRED_CTX * b;
        let mut out = vec![vec![0i32; (c.n_codebooks - 1) as usize]; n];
        let draw = |logits: &mut [f32], out: &mut [Vec<i32>], rngs: &mut [Option<&mut Philox>], step: usize| {
            for r in 0..n {
                if let Some(rng) = rngs[r].as_deref_mut() {
                    let row = &mut logits[r * vocab..(r + 1) * vocab];
                    out[r][step] = sample_top_k_p(row, sampling.subtalker(), rng);
                }
            }
        };
        // Prefill: rows 0..n are the hidden states at position 0, rows n..2n codebook 0's embeddings at position 1.
        let prefill_watch = crate::timers::Stopwatch::start();
        let rope: Vec<i32> = (0..2 * n).map(|i| (i / n) as i32).collect();
        let slot: Vec<i32> = (0..2 * n as i32).collect();
        let visible: Vec<Vec<i64>> = (0..2 * n)
            .map(|i| {
                let (p, r) = ((i / n) as i64, (i % n) as i64);
                (0..=p).map(|k| k * b + r).collect()
            })
            .collect();
        // SAFETY: as in predict_codes_on_threads.
        let mut logits = unsafe {
            let ctx = self.cp_meta.context();
            let gf = g::ggml_new_graph_custom(ctx, CODE_PRED_MAX_NODES, false);
            let inp_hidden = g::ggml_new_tensor_2d(ctx, g::GGML_TYPE_F32, h, b);
            g::ggml_set_input(inp_hidden);
            let inp_cb0 = g::ggml_new_tensor_1d(ctx, g::GGML_TYPE_I32, b);
            g::ggml_set_input(inp_cb0);
            let pos = g::ggml_new_tensor_1d(ctx, g::GGML_TYPE_I32, 2 * b);
            g::ggml_set_input(pos);
            let slots = g::ggml_new_tensor_1d(ctx, g::GGML_TYPE_I32, 2 * b);
            g::ggml_set_input(slots);
            let mask = g::ggml_new_tensor_2d(ctx, g::GGML_TYPE_F16, n_view, 2 * b);
            g::ggml_set_input(mask);
            let e = g::ggml_get_rows(ctx, self.codec_embd, inp_cb0);
            let cur = g::ggml_concat(ctx, inp_hidden, e, 1);
            let cur = self.small_to_mtp(ctx, cur);
            let cache = &self.batch.as_ref().unwrap().cp;
            let cur = self.cp_layers_on(ctx, gf, cache, cur, 2 * b, pos, slots, n_view, mask);
            let hs = c.cp_hidden_size as i64;
            let last = g::ggml_view_2d(ctx, cur, hs, b, (*cur).nb[1], b as usize * (*cur).nb[1]);
            let logits = g::ggml_mul_mat(ctx, self.cp_head[0], last);
            g::ggml_set_output(logits);
            g::ggml_build_forward_expand(gf, logits);
            let m = mask_rows(n_view, &visible);
            self.run(
                ctx,
                gf,
                || {
                    g::ggml_backend_tensor_set(inp_hidden, hidden.as_ptr().cast(), 0, hidden.len() * 4);
                    g::ggml_backend_tensor_set(inp_cb0, cb0.as_ptr().cast(), 0, n * 4);
                    g::ggml_backend_tensor_set(pos, rope.as_ptr().cast(), 0, rope.len() * 4);
                    g::ggml_backend_tensor_set(slots, slot.as_ptr().cast(), 0, slot.len() * 4);
                    g::ggml_backend_tensor_set(mask, m.as_ptr().cast(), 0, m.len() * 2);
                },
                || {
                    let mut l = vec![0f32; vocab * n];
                    g::ggml_backend_tensor_get(logits, l.as_mut_ptr().cast(), 0, l.len() * 4);
                    l
                },
            )?
        };
        // The pass's prefill time, as predict_codes reports one row's (#814).
        self.cp_prefill_ns = Some(prefill_watch.ns());
        draw(&mut logits, &mut out, rngs, 0);
        for step in 1..(c.n_codebooks - 1) as usize {
            let p = step as i64 + 1;
            let rope = vec![p as i32; n];
            let slot: Vec<i32> = (0..n).map(|r| (p * b + r as i64) as i32).collect();
            let visible: Vec<Vec<i64>> = (0..n).map(|r| (0..=p).map(|k| k * b + r as i64).collect()).collect();
            let prev: Vec<i32> = out.iter().map(|o| o[step - 1]).collect();
            // SAFETY: as above.
            let mut logits = unsafe {
                let ctx = self.cp_meta.context();
                let gf = g::ggml_new_graph_custom(ctx, CODE_PRED_MAX_NODES, false);
                let inp_code = g::ggml_new_tensor_1d(ctx, g::GGML_TYPE_I32, b);
                g::ggml_set_input(inp_code);
                let pos = g::ggml_new_tensor_1d(ctx, g::GGML_TYPE_I32, b);
                g::ggml_set_input(pos);
                let slots = g::ggml_new_tensor_1d(ctx, g::GGML_TYPE_I32, b);
                g::ggml_set_input(slots);
                let mask = g::ggml_new_tensor_2d(ctx, g::GGML_TYPE_F16, n_view, b);
                g::ggml_set_input(mask);
                let cur = g::ggml_get_rows(ctx, self.cp_embd[step - 1], inp_code);
                let cur = self.small_to_mtp(ctx, cur);
                let cache = &self.batch.as_ref().unwrap().cp;
                let cur = self.cp_layers_on(ctx, gf, cache, cur, b, pos, slots, n_view, mask);
                let logits = g::ggml_mul_mat(ctx, self.cp_head[step], cur);
                g::ggml_set_output(logits);
                g::ggml_build_forward_expand(gf, logits);
                let m = mask_rows(n_view, &visible);
                self.run(
                    ctx,
                    gf,
                    || {
                        g::ggml_backend_tensor_set(inp_code, prev.as_ptr().cast(), 0, n * 4);
                        g::ggml_backend_tensor_set(pos, rope.as_ptr().cast(), 0, n * 4);
                        g::ggml_backend_tensor_set(slots, slot.as_ptr().cast(), 0, n * 4);
                        g::ggml_backend_tensor_set(mask, m.as_ptr().cast(), 0, m.len() * 2);
                    },
                    || {
                        let mut l = vec![0f32; vocab * n];
                        g::ggml_backend_tensor_get(logits, l.as_mut_ptr().cast(), 0, l.len() * 4);
                        l
                    },
                )?
            };
            draw(&mut logits, &mut out, rngs, step);
        }
        Ok(out)
    }
}

impl Talker {
    /// Generates `chunks` together, `rows` rows per pass (at least the chunk count; [`BATCH_ROWS`] is the phone's
    /// best), padding with dead rows. One [`Generation`] per chunk, in order. `on_frame(i, codes)` gets chunk `i`'s
    /// kept frames as they are drawn: per step, the live chunks in index order. A chunk that stops (end of speech,
    /// or `max_len` frames) drops out and its row goes dead; the call returns when the last one stops. `cancel` is
    /// polled once per step. See the module's notes for what matches a chunk rendered alone.
    ///
    /// Each chunk's `seed` is used as given, so a request's chunk and draw (which its seed is made from) are honoured.
    /// A chunk that reaches `max_len` comes back with its frames and [`Stop::Cap`].
    ///
    /// `on_row_end(i, generation)` is called once for each chunk, as soon as it stops, with what the call will return
    /// for it, so its codes can be decoded while the longer chunks are still drawn. After it, `on_frame` is never
    /// called for that chunk again. A cancelled call returns [`Stopped`](ggtts_core::cancel::CancelOutcome::Stopped)
    /// and the chunks it ended are discarded with it.
    #[allow(clippy::too_many_arguments)]
    pub fn generate_batch(
        &mut self,
        chunks: &[BatchChunk<'_>],
        speaker: &str,
        language_id: i32,
        max_len: i32,
        sampling: Sampling,
        rows: usize,
        on_frame: &mut dyn FnMut(usize, &[i32]),
        on_row_end: &mut dyn FnMut(usize, &Generation),
        cancel: Option<&ggtts_core::cancel::CancelSignal>,
    ) -> Result<ggtts_core::cancel::CancelOutcome<Vec<Generation>>, EngineError> {
        let at: Vec<usize> = (0..chunks.len()).collect();
        self.generate_batch_at(
            chunks,
            &at,
            speaker,
            language_id,
            max_len,
            sampling,
            rows,
            on_frame,
            on_row_end,
            cancel,
        )
    }

    /// [`generate_batch`](Self::generate_batch) with chunk `i` in row `at[i]` and every other row dead: the
    /// exactness control places one real chunk in any row of a padded batch.
    #[allow(clippy::too_many_arguments)]
    pub fn generate_batch_at(
        &mut self,
        chunks: &[BatchChunk<'_>],
        at: &[usize],
        speaker: &str,
        language_id: i32,
        max_len: i32,
        sampling: Sampling,
        rows: usize,
        on_frame: &mut dyn FnMut(usize, &[i32]),
        on_row_end: &mut dyn FnMut(usize, &Generation),
        cancel: Option<&ggtts_core::cancel::CancelSignal>,
    ) -> Result<ggtts_core::cancel::CancelOutcome<Vec<Generation>>, EngineError> {
        if cancel.is_some_and(|s| s.is_cancelled()) {
            return Ok(ggtts_core::cancel::CancelOutcome::Stopped);
        }
        if chunks.is_empty() || rows < chunks.len() {
            return Err(err(format!(
                "a batch takes 1 to {rows} chunks in {rows} rows (at most {MAX_BATCH_ROWS}), not {}",
                chunks.len()
            )));
        }
        if at.len() != chunks.len() {
            return Err(err(format!(
                "rows {at:?} are not {} distinct rows below {rows}",
                chunks.len()
            )));
        }
        self.generate_lanes(
            chunks,
            at,
            speaker,
            language_id,
            max_len,
            sampling,
            rows,
            on_frame,
            on_row_end,
            cancel,
        )
    }

    /// Generates any number of `chunks` through `rows` rows (#811): the first `rows` start at once, and each later
    /// chunk, in order, takes the row of the first chunk to stop, prefilled into that row's lane from position 0 while
    /// the other rows carry on. So no pass runs a dead row while a chunk waits, where batches of `rows` run each
    /// batch as long as its longest chunk. A chunk's tokens are the ones it gives in any batch of `rows` (see the
    /// module's notes): its row's lane sees only its own positions, and its seed and sampler stream are its own. With
    /// no more chunks than rows it is [`generate_batch`](Self::generate_batch). `on_frame` and `on_row_end` name a
    /// chunk by its index in `chunks`.
    #[allow(clippy::too_many_arguments)]
    pub fn generate_refilled(
        &mut self,
        chunks: &[BatchChunk<'_>],
        speaker: &str,
        language_id: i32,
        max_len: i32,
        sampling: Sampling,
        rows: usize,
        on_frame: &mut dyn FnMut(usize, &[i32]),
        on_row_end: &mut dyn FnMut(usize, &Generation),
        cancel: Option<&ggtts_core::cancel::CancelSignal>,
    ) -> Result<ggtts_core::cancel::CancelOutcome<Vec<Generation>>, EngineError> {
        if cancel.is_some_and(|s| s.is_cancelled()) {
            return Ok(ggtts_core::cancel::CancelOutcome::Stopped);
        }
        if chunks.is_empty() || rows == 0 {
            return Err(err(format!(
                "a refilled batch takes at least 1 chunk in 1 to {MAX_BATCH_ROWS} rows, not {} in {rows}",
                chunks.len()
            )));
        }
        let at: Vec<usize> = (0..chunks.len().min(rows)).collect();
        self.generate_lanes(
            chunks,
            &at,
            speaker,
            language_id,
            max_len,
            sampling,
            rows,
            on_frame,
            on_row_end,
            cancel,
        )
    }

    /// The batch loop: chunk `i < at.len()` starts in row `at[i]`, and each later chunk takes the row of the first
    /// chunk to stop once it has stopped (before the next pass's codebook 0).
    #[allow(clippy::too_many_arguments)]
    fn generate_lanes(
        &mut self,
        chunks: &[BatchChunk<'_>],
        at: &[usize],
        speaker: &str,
        language_id: i32,
        max_len: i32,
        sampling: Sampling,
        rows: usize,
        on_frame: &mut dyn FnMut(usize, &[i32]),
        on_row_end: &mut dyn FnMut(usize, &Generation),
        cancel: Option<&ggtts_core::cancel::CancelSignal>,
    ) -> Result<ggtts_core::cancel::CancelOutcome<Vec<Generation>>, EngineError> {
        use ggtts_core::cancel::CancelOutcome;
        self.place_cpu_workers();
        let stopped = || cancel.is_some_and(|s| s.is_cancelled());
        if stopped() {
            return Ok(CancelOutcome::Stopped);
        }
        sampling.check()?;
        if rows > MAX_BATCH_ROWS {
            return Err(err(format!("a batch has at most {MAX_BATCH_ROWS} rows, not {rows}")));
        }
        let mut taken = vec![false; rows];
        if at.is_empty()
            || at.len() > chunks.len()
            || at.iter().any(|&r| r >= rows || std::mem::replace(&mut taken[r], true))
        {
            return Err(err(format!(
                "rows {at:?} are not {} distinct rows below {rows}",
                chunks.len().min(rows)
            )));
        }
        let c = self.config.clone();
        let h = c.hidden_size as usize;
        let vocab = c.codec_vocab_size as usize;
        let ncb = c.n_codebooks as usize;
        // Every chunk's prompt is built before anything is generated, so a chunk the talker cannot take is refused
        // first, as before.
        let mut prompts = Vec::with_capacity(chunks.len());
        for ch in chunks {
            self.check_instruction(ch.instruction)?;
            let (spk, tokens) = self.prompt_tokens(ch.text, speaker)?;
            if max_len > 0 {
                prompts.push(Some(self.prompt_rows(spk, &tokens, ch.instruction, language_id)?));
            }
        }
        if max_len <= 0 {
            let empty = Generation {
                codes: Vec::new(),
                stop: Stop::Cap,
            };
            for i in 0..chunks.len() {
                on_row_end(i, &empty);
            }
            return Ok(CancelOutcome::Completed(vec![empty; chunks.len()]));
        }
        let positions = prompts.iter().flatten().map(|p| p.prefill_len).max().unwrap() + max_len as i64 + 8;
        self.model.batch_caches(rows, positions)?;
        let plant = self.plant;
        let lane_of = |index: usize, row: usize, prompts: &mut [Option<Prompt>]| -> Lane {
            let ch = &chunks[index];
            let prompt = prompts[index].take().expect("each chunk is placed once");
            Lane {
                index,
                row,
                freed: false,
                n_past: prompt.prefill_len,
                prompt,
                rng: Philox {
                    seed: ch.seed as i64,
                    subseq: if plant == Plant::SamplerOffByOne { 1 } else { 0 },
                },
                history: Vec::new(),
                out: Vec::new(),
                stop: None,
                logits: Vec::new(),
                hidden: Vec::new(),
                eos_at: (plant == Plant::BatchStaggeredEos).then(|| 3 + (ch.seed % 8) as i32),
            }
        };
        let mut lanes: Vec<Lane> = at
            .iter()
            .enumerate()
            .map(|(i, &row)| lane_of(i, row, &mut prompts))
            .collect();
        let mut next = at.len();

        let watch = crate::timers::Stopwatch::start();
        for lane in lanes.iter_mut() {
            let (l, hid) = self
                .model
                .batch_prefill(lane.row, rows, &lane.prompt.prefill, lane.prompt.prefill_len)?;
            lane.logits = l;
            lane.hidden = hid;
        }
        self.times.talker_prefill_ns += watch.ns();

        let suppress_start = c.cp_vocab_size.min(c.codec_vocab_size);
        let bi = rows as i64;
        if crate::timers::ENABLED {
            self.times.batch_by_live_rows.get_or_insert_with(Default::default);
        }
        // The frame a lane is on: its talker steps since its prefill.
        let frame_of = |l: &Lane| (l.n_past - l.prompt.prefill_len) as i32;
        let mut ended = vec![false; chunks.len()];
        loop {
            if stopped() {
                return Ok(CancelOutcome::Stopped);
            }
            // A stopped chunk's row takes the next waiting chunk, prefilled alone into its lane.
            if next < chunks.len() {
                let free: Vec<usize> = lanes
                    .iter_mut()
                    .filter(|l| l.stop.is_some() && !l.freed)
                    .map(|l| {
                        l.freed = true;
                        l.row
                    })
                    .collect();
                for row in free {
                    if next >= chunks.len() {
                        break;
                    }
                    let mut lane = lane_of(next, row, &mut prompts);
                    next += 1;
                    let watch = crate::timers::Stopwatch::start();
                    let (l, hid) =
                        self.model
                            .batch_prefill(row, rows, &lane.prompt.prefill, lane.prompt.prefill_len)?;
                    self.times.talker_prefill_ns += watch.ns();
                    lane.logits = l;
                    lane.hidden = hid;
                    lanes.push(lane);
                }
            }
            // Codebook 0 for each live row, from its own stream.
            let mut cb0 = vec![0i32; rows];
            for lane in lanes.iter_mut().filter(|l| l.stop.is_none()) {
                let frame = frame_of(lane);
                let logits = &mut lane.logits;
                for i in suppress_start..c.codec_vocab_size {
                    if i != c.codec_eos_id {
                        logits[i as usize] = f32::NEG_INFINITY;
                    }
                }
                repetition_penalty(logits, &lane.history, sampling.repetition_penalty);
                let token = if sampling.temperature <= 0.0 {
                    argmax(logits)
                } else {
                    sample_top_k_p(logits, sampling, &mut lane.rng)
                };
                if token == c.codec_eos_id || lane.eos_at.is_some_and(|f| frame >= f) {
                    lane.stop = Some(Stop::Eos);
                } else {
                    lane.history.push(token);
                }
            }
            for lane in &lanes {
                if lane.stop.is_none() {
                    cb0[lane.row] = *lane.history.last().unwrap();
                }
            }
            for lane in &lanes {
                if let (Some(stop), false) = (lane.stop, ended[lane.index]) {
                    ended[lane.index] = true;
                    on_row_end(
                        lane.index,
                        &Generation {
                            codes: lane.out.clone(),
                            stop,
                        },
                    );
                }
            }
            if lanes.iter().all(|l| l.stop.is_some()) {
                if next >= chunks.len() {
                    break;
                }
                continue;
            }
            // Codebooks 1 to 15 for every row; dead rows draw nothing.
            let mut hidden = vec![0f32; rows * h];
            for lane in &lanes {
                if lane.stop.is_none() {
                    hidden[lane.row * h..(lane.row + 1) * h].copy_from_slice(&lane.hidden);
                }
            }
            let predictor_live = lanes.iter().filter(|l| l.stop.is_none()).count();
            self.model.cp_prefill_ns = None;
            let watch = crate::timers::Stopwatch::start();
            let rest = {
                let mut rngs: Vec<Option<&mut Philox>> = (0..rows).map(|_| None).collect();
                for l in lanes.iter_mut().filter(|l| l.stop.is_none()) {
                    rngs[l.row] = Some(&mut l.rng);
                }
                self.model.batch_predict(&hidden, &cb0, sampling, &mut rngs)?
            };
            if crate::timers::ENABLED {
                let ns = watch.ns();
                self.times.code_predictor_ns += ns;
                self.times.code_predictor_calls += 1;
                let bin = &mut self.times.batch_by_live_rows.as_mut().unwrap()[predictor_live - 1];
                bin.code_predictor_ns += ns;
                bin.code_predictor_calls += 1;
            }
            // The prefill is reported only when every predictor pass has one (take_component_times).
            if let Some(ns) = self.model.cp_prefill_ns.take() {
                self.cp_prefill_ns += ns;
                self.cp_prefill_reports += 1;
            }
            if stopped() {
                return Ok(CancelOutcome::Stopped);
            }
            let mut codes = vec![0i32; ncb * rows];
            for lane in lanes.iter_mut() {
                if lane.stop.is_some() {
                    continue;
                }
                let b = lane.row;
                let mut frame_codes = vec![cb0[b]; ncb];
                frame_codes[1..].copy_from_slice(&rest[b]);
                let thinking = cb0[b] >= c.codec_think_id && cb0[b] <= c.codec_think_eos_id;
                if !thinking {
                    lane.out.extend_from_slice(&frame_codes);
                    on_frame(lane.index, &frame_codes);
                }
                for (cb, &v) in frame_codes.iter().enumerate() {
                    codes[cb * rows + b] = v;
                }
                if frame_of(lane) + 1 >= max_len {
                    lane.stop = Some(Stop::Cap);
                }
            }
            for lane in &lanes {
                if let (Some(stop), false) = (lane.stop, ended[lane.index]) {
                    ended[lane.index] = true;
                    on_row_end(
                        lane.index,
                        &Generation {
                            codes: lane.out.clone(),
                            stop,
                        },
                    );
                }
            }
            if lanes.iter().all(|l| l.stop.is_some()) {
                if next >= chunks.len() {
                    break;
                }
                continue;
            }
            // The talker step for every row. A dead row (stopped, or padding) writes its next slot and sees only it.
            // A row's occupant is the last chunk placed in it.
            let mut overlay = vec![0f32; rows * h];
            let mut rope = vec![0i32; rows];
            let mut slot = vec![0i32; rows];
            let mut visible = vec![Vec::new(); rows];
            let mut talker_live = 0;
            for b in 0..rows {
                match lanes.iter().rev().find(|l| l.row == b) {
                    Some(l) if l.stop.is_none() => {
                        talker_live += 1;
                        let frame = frame_of(l) as usize;
                        let row = if frame < l.prompt.trailing_len {
                            &l.prompt.trailing[frame * h..(frame + 1) * h]
                        } else {
                            &l.prompt.tts_pad[..]
                        };
                        overlay[b * h..(b + 1) * h].copy_from_slice(row);
                        rope[b] = l.n_past as i32;
                        slot[b] = (l.n_past * bi + b as i64) as i32;
                        visible[b] = (0..=l.n_past).map(|p| p * bi + b as i64).collect();
                    }
                    Some(l) => {
                        // Its lane is not read again until another chunk is prefilled into it from position 0; the
                        // next slot is inside the cache.
                        let s = l.n_past.min(positions - 1) * bi + b as i64;
                        slot[b] = s as i32;
                        visible[b] = vec![s];
                    }
                    None => {
                        slot[b] = b as i32;
                        visible[b] = vec![b as i64];
                    }
                }
            }
            let watch = crate::timers::Stopwatch::start();
            let (l, hid) = self.model.batch_step(&codes, &overlay, &rope, &slot, &visible)?;
            if crate::timers::ENABLED {
                let ns = watch.ns();
                self.times.talker_step_ns += ns;
                self.times.talker_steps += 1;
                let bin = &mut self.times.batch_by_live_rows.as_mut().unwrap()[talker_live - 1];
                bin.talker_step_ns += ns;
                bin.talker_steps += 1;
            }
            for lane in lanes.iter_mut() {
                let b = lane.row;
                if lane.stop.is_none() {
                    lane.logits = l[b * vocab..(b + 1) * vocab].to_vec();
                    lane.hidden = hid[b * h..(b + 1) * h].to_vec();
                    lane.n_past += 1;
                }
            }
        }
        if stopped() {
            return Ok(CancelOutcome::Stopped);
        }
        lanes.sort_by_key(|l| l.index);
        Ok(CancelOutcome::Completed(
            lanes
                .into_iter()
                .map(|l| Generation {
                    codes: l.out,
                    stop: l.stop.unwrap_or(Stop::Cap),
                })
                .collect(),
        ))
    }
}
