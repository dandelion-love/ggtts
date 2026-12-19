//! The frame stream a decoder's contract describes ([`DecodeContract`]): one draw's frames decoded as they arrive,
//! by carried-state blocks or by windows of whole decodes, for a decoder with no stream of its own.

use crate::engine::{
    CarriedState, ChunkDecoder, DecodeContract, DecodeRequest, EngineError, FrameStream, Units, UnitsRef,
};

/// The stream of one draw's frames through `decoder`, for `render.stream_unit` `frame`: the decoder's own
/// ([`ChunkDecoder::native_frame_stream`]) where it has one, else the stream its contract describes
/// ([`ContractStream`]). A decoder whose contract does not stream by frame is refused.
pub fn frame_stream(decoder: &mut dyn ChunkDecoder, seed: u64) -> Result<Box<dyn FrameStream + '_>, EngineError> {
    let contract = decoder.contract();
    contract.check()?;
    if !contract.streams_by_frame() {
        return Err(EngineError(
            "this decoder takes a whole chunk at once; it has no frame stream".into(),
        ));
    }
    if decoder.has_native_frame_stream() {
        return decoder.native_frame_stream(seed).unwrap_or_else(|| {
            Err(EngineError(
                "this decoder says it has a frame stream of its own and gave none".into(),
            ))
        });
    }
    Ok(Box::new(ContractStream::new(decoder, contract, seed)))
}

/// One draw's frames decoded as they arrive by a decoder's contract alone, through [`ChunkDecoder::carried_block`]
/// (carried state) or windows of [`ChunkDecoder::decode`] (left context and lookahead). The samples it hands out,
/// joined, are the draw's whole-chunk decode for a decoder whose contract is true.
pub struct ContractStream<'d> {
    decoder: &'d mut dyn ChunkDecoder,
    contract: DecodeContract,
    seed: u64,
    /// Every frame pushed so far.
    units: Units,
    /// Frames whose samples were handed out.
    emitted: usize,
    state: CarriedState,
    rate: u32,
}

impl<'d> ContractStream<'d> {
    pub fn new(decoder: &'d mut dyn ChunkDecoder, contract: DecodeContract, seed: u64) -> Self {
        Self {
            decoder,
            contract,
            seed,
            units: Units::empty(),
            emitted: 0,
            state: CarriedState::new(),
            rate: contract.sample_rate,
        }
    }

    /// The samples of frames `[emitted, upto)`; `last` when the draw is complete.
    fn emit(&mut self, upto: usize, last: bool) -> Result<Vec<f32>, EngineError> {
        let units = &self.units;
        if upto <= self.emitted {
            return Ok(Vec::new());
        }
        let n = units.n_frames();
        if self.contract.carried_state {
            let block = units.slice(self.emitted..upto);
            let samples = self.decoder.carried_block(&mut self.state, &block, self.emitted)?;
            self.emitted = upto;
            return Ok(samples);
        }
        // A window: the block with its left context, and its lookahead where the draw goes on.
        let first = self.emitted.saturating_sub(self.contract.left_context_frames);
        let end = if last {
            n
        } else {
            upto.saturating_add(self.contract.lookahead_frames).min(n)
        };
        let window = units.slice(first..end);
        let pcm = self.decoder.decode(&DecodeRequest::new(&window, self.seed))?;
        let decoded = end - first;
        if pcm.samples.len() % decoded != 0 {
            return Err(EngineError(format!(
                "{} samples for {decoded} frames is not a whole number per frame",
                pcm.samples.len()
            )));
        }
        let per_frame = pcm.samples.len() / decoded;
        self.rate = pcm.sample_rate;
        let out = pcm.samples[(self.emitted - first) * per_frame..(upto - first) * per_frame].to_vec();
        self.emitted = upto;
        Ok(out)
    }
}

impl FrameStream for ContractStream<'_> {
    fn sample_rate(&self) -> u32 {
        self.rate
    }

    fn push(&mut self, frame: UnitsRef<'_>) -> Result<Vec<f32>, EngineError> {
        self.units.push(frame)?;
        let n = self.units.n_frames();
        // Frames whose lookahead has arrived, in whole blocks where the contract names a block.
        let ready = n.saturating_sub(self.contract.lookahead_frames);
        let mut out = Vec::new();
        match self.contract.block_frames {
            0 => out = self.emit(ready, false)?,
            block => {
                while ready - self.emitted.min(ready) >= block {
                    out.extend(self.emit(self.emitted + block, false)?);
                }
            }
        }
        Ok(out)
    }

    fn finish(&mut self) -> Result<Vec<f32>, EngineError> {
        let n = self.units.n_frames();
        let mut out = Vec::new();
        // A carried decode takes its blocks one at a time, the last one short.
        if self.contract.carried_state && self.contract.block_frames > 0 {
            while n - self.emitted > self.contract.block_frames {
                out.extend(self.emit(self.emitted + self.contract.block_frames, false)?);
            }
        }
        out.extend(self.emit(n, true)?);
        Ok(out)
    }
}

/// Decodes a kept draw's units as a render decodes them: whole, with the draw's seed. What a units file is decoded
/// through ([`crate::units_file`]). The engine must make the kind of unit it is handed, which the caller checks.
pub fn decode_kept(
    engine: &mut dyn crate::engine::Engine,
    units: &crate::engine::Units,
    seed: u64,
) -> Result<crate::engine::Pcm, EngineError> {
    engine.decode(&DecodeRequest::new(units, seed))
}
