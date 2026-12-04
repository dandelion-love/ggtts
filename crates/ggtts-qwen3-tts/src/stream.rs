//! Frame-level streaming for the codec decoder: samples out every `N` frames while frames are still arriving.
//!
//! The decoder is causal end to end (see [`codec`](crate::codec)): every conv pads on the left only, the
//! pre-transformer's mask is causal with a 72-frame window, every transposed conv trims its overhang from the right,
//! and the norm, snake and pointwise layers act per time step. So decoding the prefix `codes[0..e)` gives, in exact
//! arithmetic, the full decode's samples for every frame before `e`. [`IncrementalDecoder`] re-decodes the growing
//! prefix every `N` frames and emits the samples of the frames it has not emitted, up to `e - hold`.
//!
//! Why the whole prefix rather than the last 72 frames: the window bounds one attention layer, and the 8 layers and the
//! convs stack to a receptive field of about 45 s, longer than any story chunk. A shorter context would change
//! the samples.
//!
//! Why a hold-back: in floating point the prefix decode is not identical to the batch decode for its newest frames.
//! The expected reason was that ggml's softmax and key-value dot products reduce over `e` keys instead of the full
//! length, in aligned blocks of up to 32, so frames one block behind the decode end would reduce identically. The
//! measurement does not pin that down (`tests/stream_identity.rs`, `records/stream-timing-cpu.log`, the 8 CPU
//! fixtures, 38 to 144 frames):
//!
//! | hold | result |
//! |---|---|
//! | 32 | bit-identical on 8 of 8, at `every` = 1, 4 and 12 |
//! | 31 | bit-identical on 8 of 8 (`every` = 12) |
//! | 16 | differs on 3 of 8: 1, 3 and 206 LSB at 16 bits |
//! | 0 | differs on 8 of 8, up to 458 LSB |
//!
//! So the exact threshold on these fixtures lies between 17 and 31, and 32 is a margin above it, not a measured
//! boundary. Nothing longer than 144 frames has been measured. The last call, [`finish`](IncrementalDecoder::finish),
//! decodes the whole utterance, so the tail is always exact.
//!
//! **The carried stream** ([`Context::Carried`], [`CarriedDecoder`], #597) decodes each frame once instead: each
//! block of new frames carries in each causal conv's last input rows, each transposed conv's overhang and each
//! attention layer's last 71 keys and values, so its work is the batch decode's plus a per-block overhead (1.0 to 1.15
//! times the batch decode's time on the 8 CPU fixtures, against 2 to 8 times for the prefix stream). Its identity
//! class is **unmeasured**: on those fixtures, at blocks of 1, 4 and 12, it differs from the batch decode by up to 505
//! LSB at 16 bits (`tests/carried_stream.rs`). The difference is in the attention, by its reduction length: on every
//! fixture its first differing frame is exactly where the prefix stream with no hold first differs, the softmax and
//! key-value products reducing over a block's keys rather than the whole utterance's. One block of the whole
//! utterance is bit-identical, and a reset at every seam differs by 7,389 LSB and up. How large the effect is depends
//! on the codes: on the one-layer tiny model's (CI, `tests/tiny_model.rs`) the carried stream reaches 6,375 LSB, and
//! the prefix stream without its hold, which also reduces over other key lengths, reaches the same 6,375 on the same
//! codes and the same maximum on 5 of the 8 texts (smaller on the other 3: dinner 169 against the carried 2,003). So
//! the size of the effect on those codes belongs to the reduction, not to the carried state
//! (`records/carried-stream-identity-cpu.log`); CI re-measures the control beside the carried rows. So [`Context::Prefix`] stays the
//! default, and the carried stream becomes it only after a listening check passes (contract C8 in
//! `docs/render-pipeline.md`).
//!
//! The cost: every step re-decodes the prefix from frame 0, so the work grows with the square of the utterance's
//! length. A story chunk is bounded by the profile's ceiling (45 characters, at most about 150 frames on the
//! fixtures), so the cost is bounded in practice: at `every = 12, hold = 32` the decoder did 3 to 7 times the batch
//! decode's work on CPU over the fixtures (`records/stream-timing-cpu.log`). An utterance much longer than a
//! chunk should not be streamed this way.

use ggtts_core::engine::EngineError;

use crate::codec::{Carry, CodecDecoder, Decoder};

/// Frames from the decode end that are held back by default: exact on every fixture measured (31 was too, 16 was
/// not), with a margin above the measured threshold.
///
/// The exactness depends on the ggml build's SIMD width, not only on the codec. ggml's f32/f16 dot product takes its
/// vector loop in steps of `GGML_F32_STEP` elements and adds the remainder in a scalar tail, and the attention's
/// value product runs that dot over the frame axis. So the last `GGML_F32_STEP - 1` frames of a prefix decode can be
/// summed in another order than in the longer batch decode. A hold covers that tail only when it is at least the
/// step: 32 elements on AVX/AVX2 (and SSE), 16 on NEON, but 64 on an AVX-512 build. So the exact claim (contract C8)
/// holds for builds without AVX-512, which includes `GGML_PORTABLE` builds (ggml's `GGML_NATIVE=OFF` enables AVX2 and
/// leaves AVX-512 off); a native build on an AVX-512 CPU differed by up to about 2,000 LSB at 16 bits on a hosted runner (#654).
pub const DEFAULT_HOLD: usize = 32;
/// Frames between decodes by default: about a second at 12.5 frames per second.
pub const DEFAULT_EVERY: usize = 12;

/// What each step decodes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Context {
    /// The whole prefix: exact. The default.
    #[default]
    Prefix,
    /// Only the new block of frames, with each layer's left context carried from the block before ([`CarriedDecoder`],
    /// #597): every frame decoded once. Opt-in until it is shown exact or passes a listening check (contract C8). A
    /// decoder that carries no state refuses it ([`CodecDecoder::stream_in`]).
    Carried,
    /// A deliberate defect, for showing that the identity check can fail: only the frames not yet emitted, with no
    /// left context, so every seam loses the overlap the convs and the attention need. Only with the test-only
    /// `plant` feature.
    #[cfg(feature = "plant")]
    NewFramesOnly,
    /// A deliberate defect for [`Carried`](Self::Carried): the carried state is reset at every seam. Only with the
    /// test-only `plant` feature.
    #[cfg(feature = "plant")]
    CarriedReset,
}

impl Context {
    /// Whether this stream carries state from block to block rather than re-decoding a prefix.
    pub fn carries_state(self) -> bool {
        match self {
            Context::Carried => true,
            #[cfg(feature = "plant")]
            Context::CarriedReset => true,
            _ => false,
        }
    }
}

/// The streaming half of [`CodecDecoder`]: one utterance's frames in as they arrive, samples out as they are ready.
/// The concatenation of every [`push`](Self::push) result and the [`finish`](Self::finish) result is the stream.
pub trait FrameDecoder {
    /// Add one frame (`codebooks` codes); `Some` with the samples newly ready when this frame triggered a decode,
    /// which may be empty.
    fn push(&mut self, frame: &[i32]) -> Result<Option<Vec<f32>>, EngineError>;

    /// The utterance is complete: every sample not yet handed back.
    fn finish(&mut self) -> Result<Vec<f32>, EngineError>;

    /// Frames received so far.
    fn frames(&self) -> usize;
}

/// Decodes a growing utterance every `every` frames and hands back the samples ready so far: today's
/// [`FrameDecoder`], over any [`CodecDecoder`]'s batch decode.
pub struct IncrementalDecoder<'d> {
    dec: &'d mut dyn CodecDecoder,
    every: usize,
    hold: usize,
    context: Context,
    codebooks: usize,
    codes: Vec<i32>,
    since: usize,
    emitted: usize,
    samples_per_frame: Option<usize>,
    /// Prefix decodes run so far.
    pub decodes: usize,
    /// Frames decoded in total, over every prefix decode: the cost against the batch decode's `n`.
    pub frames_decoded: usize,
}

impl<'d> IncrementalDecoder<'d> {
    pub fn new(dec: &'d mut dyn CodecDecoder, every: usize, hold: usize) -> Self {
        Self::with_context(dec, every, hold, Context::Prefix)
    }

    pub fn with_context(dec: &'d mut dyn CodecDecoder, every: usize, hold: usize, context: Context) -> Self {
        let codebooks = dec.config().n_codebooks as usize;
        Self {
            dec,
            every: every.max(1),
            hold,
            context,
            codebooks,
            codes: Vec::new(),
            since: 0,
            emitted: 0,
            samples_per_frame: None,
            decodes: 0,
            frames_decoded: 0,
        }
    }

    /// Frames received so far.
    pub fn frames(&self) -> usize {
        self.codes.len() / self.codebooks
    }

    /// Frames whose samples have been handed back.
    pub fn emitted_frames(&self) -> usize {
        self.emitted
    }

    /// Add one frame (`codebooks` codes). Every `every` frames this decodes and returns the newly ready samples,
    /// which may be empty while fewer than `hold` frames have arrived.
    pub fn push(&mut self, frame: &[i32]) -> Result<Option<Vec<f32>>, EngineError> {
        if frame.len() != self.codebooks {
            return Err(EngineError(format!(
                "a frame has {} codes, not {}",
                frame.len(),
                self.codebooks
            )));
        }
        self.codes.extend_from_slice(frame);
        self.since += 1;
        if self.since < self.every {
            return Ok(None);
        }
        self.since = 0;
        let upto = self.frames().saturating_sub(self.hold);
        self.emit(upto).map(Some)
    }

    /// Decode the whole utterance and return every sample not yet handed back. The concatenation of every
    /// [`push`](Self::push) result and this one is the stream.
    pub fn finish(&mut self) -> Result<Vec<f32>, EngineError> {
        let n = self.frames();
        if n == 0 {
            return Ok(Vec::new());
        }
        self.emit(n)
    }

    /// Decode and return the samples of frames `[emitted, upto)`.
    fn emit(&mut self, upto: usize) -> Result<Vec<f32>, EngineError> {
        if upto <= self.emitted {
            return Ok(Vec::new());
        }
        let n = self.frames();
        let first = match self.context {
            #[cfg(feature = "plant")]
            Context::NewFramesOnly => self.emitted,
            // A carried context is never handed here (`CodecDecoder::stream_in` routes it to `CarriedDecoder`); if a
            // caller does, it is decoded as the exact prefix.
            _ => 0,
        };
        let pcm = self
            .dec
            .decode(&self.codes[first * self.codebooks..n * self.codebooks])?;
        self.decodes += 1;
        self.frames_decoded += n - first;
        let decoded = n - first;
        if pcm.samples.len() % decoded != 0 {
            return Err(EngineError(format!(
                "{} samples for {decoded} frames is not a whole number per frame",
                pcm.samples.len()
            )));
        }
        let spf = pcm.samples.len() / decoded;
        if *self.samples_per_frame.get_or_insert(spf) != spf {
            return Err(EngineError("the samples per frame changed between decodes".into()));
        }
        let out = pcm.samples[(self.emitted - first) * spf..(upto - first) * spf].to_vec();
        self.emitted = upto;
        Ok(out)
    }
}

impl FrameDecoder for IncrementalDecoder<'_> {
    fn push(&mut self, frame: &[i32]) -> Result<Option<Vec<f32>>, EngineError> {
        IncrementalDecoder::push(self, frame)
    }

    fn finish(&mut self) -> Result<Vec<f32>, EngineError> {
        IncrementalDecoder::finish(self)
    }

    fn frames(&self) -> usize {
        IncrementalDecoder::frames(self)
    }
}

/// Decodes a growing utterance one block at a time, carrying each layer's left context from block to block
/// ([`Decoder::decode_block`]): every frame is decoded once, so the work is the batch decode's plus a per-block
/// overhead, not the square of the length. Each block's samples are final when they are handed back, so there is no
/// hold. Opt-in: how far its samples are from the batch decode's is measured by `tests/carried_stream.rs` (the golden
/// fixtures, run by hand) and `tests/tiny_model.rs` (in CI: the tiny model's codes, and the golden fixtures held to
/// 1,024 LSB), and the default stream stays [`IncrementalDecoder`] until it is shown exact or passes a listening check
/// (contract C8).
pub struct CarriedDecoder<'d> {
    dec: &'d mut Decoder,
    every: usize,
    codebooks: usize,
    pending: Vec<i32>,
    carry: Carry,
    #[cfg(feature = "plant")]
    forget: bool,
    /// Block decodes run so far.
    pub decodes: usize,
    /// Frames decoded in total, over every block: each frame once, so it ends equal to the frame count.
    pub frames_decoded: usize,
}

impl<'d> CarriedDecoder<'d> {
    /// Decodes every `every` frames (at least 1).
    pub fn new(dec: &'d mut Decoder, every: usize) -> Self {
        let codebooks = dec.config.n_codebooks as usize;
        Self {
            dec,
            every: every.max(1),
            codebooks,
            pending: Vec::new(),
            carry: Carry::default(),
            #[cfg(feature = "plant")]
            forget: false,
            decodes: 0,
            frames_decoded: 0,
        }
    }

    /// A deliberate defect, for showing that the identity check can fail ([`Context::CarriedReset`]): the carried
    /// state is reset at every seam, so each block is decoded with no left context. Only with the test-only `plant`
    /// feature.
    #[cfg(feature = "plant")]
    pub fn forgetting(dec: &'d mut Decoder, every: usize) -> Self {
        Self {
            forget: true,
            ..Self::new(dec, every)
        }
    }

    /// The carried stream `context` names over `dec`: [`Context::Carried`], or the planted reset.
    pub fn in_context(dec: &'d mut Decoder, every: usize, context: Context) -> Self {
        #[cfg(feature = "plant")]
        if context == Context::CarriedReset {
            return Self::forgetting(dec, every);
        }
        let _ = context;
        Self::new(dec, every)
    }

    fn decode_pending(&mut self) -> Result<Vec<f32>, EngineError> {
        if self.pending.is_empty() {
            return Ok(Vec::new());
        }
        #[cfg(feature = "plant")]
        if self.forget {
            self.carry.forget();
        }
        let pcm = self.dec.decode_block(&self.pending, &mut self.carry)?;
        self.decodes += 1;
        self.frames_decoded += self.pending.len() / self.codebooks;
        self.pending.clear();
        Ok(pcm.samples)
    }
}

impl FrameDecoder for CarriedDecoder<'_> {
    /// Refuses a frame of the wrong length, or one holding a code outside the codebook, before it is taken: in the
    /// words [`IncrementalDecoder`] and the batch decode use, and with the stream's state as it was.
    fn push(&mut self, frame: &[i32]) -> Result<Option<Vec<f32>>, EngineError> {
        if frame.len() != self.codebooks {
            return Err(EngineError(format!(
                "a frame has {} codes, not {}",
                frame.len(),
                self.codebooks
            )));
        }
        let limit = self.dec.config.codebook_size;
        if let Some(bad) = frame.iter().find(|&&c| c < 0 || c >= limit) {
            return Err(EngineError(format!("codec token {bad} is outside 0..{limit}")));
        }
        self.pending.extend_from_slice(frame);
        if self.pending.len() / self.codebooks < self.every {
            return Ok(None);
        }
        self.decode_pending().map(Some)
    }

    fn finish(&mut self) -> Result<Vec<f32>, EngineError> {
        self.decode_pending()
    }

    fn frames(&self) -> usize {
        self.carry.frames() + self.pending.len() / self.codebooks
    }
}

/// Stream `codes` (frame-major) through any [`FrameDecoder`] and return the concatenated stream, plus the number of
/// samples handed back at each step.
pub fn stream_through(
    stream: &mut dyn FrameDecoder,
    codes: &[i32],
    codebooks: usize,
) -> Result<(Vec<f32>, Vec<usize>), EngineError> {
    let mut out = Vec::new();
    let mut steps = Vec::new();
    for frame in codes.chunks_exact(codebooks) {
        if let Some(s) = stream.push(frame)? {
            steps.push(s.len());
            out.extend(s);
        }
    }
    let tail = stream.finish()?;
    steps.push(tail.len());
    out.extend(tail);
    Ok((out, steps))
}

/// Stream `codes` (frame-major) through the frame decoder `context` names on `dec` ([`CodecDecoder::stream_in`]) and
/// return the concatenated stream, plus the number of samples handed back at each step.
pub fn stream_codes(
    dec: &mut dyn CodecDecoder,
    codes: &[i32],
    every: usize,
    hold: usize,
    context: Context,
) -> Result<(Vec<f32>, Vec<usize>), EngineError> {
    let nc = dec.config().n_codebooks as usize;
    let mut stream = dec.stream_in(every, hold, context)?;
    stream_through(stream.as_mut(), codes, nc)
}
