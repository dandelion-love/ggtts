//! Fixed-block LiteRT codec with explicit per-utterance state.
use super::*;

struct Tensor {
    name: String,
    ty: RankedTensorType,
    buffer: Handle,
    elements: usize,
}
fn get<'a>(v: &'a [Tensor], name: &str) -> Result<&'a Tensor, EngineError> {
    v.iter()
        .find(|t| t.name == name)
        .ok_or_else(|| err(format!("missing stateful tensor {name}")))
}
fn find<'a>(v: &'a [Tensor], name: &str) -> &'a Tensor {
    get(v, name).unwrap()
}

/// Lock a nonempty managed tensor and refuse a successful lock with no mapped address.
unsafe fn lock_nonnull(a: &Api, buffer: Handle, mode: c_int) -> Result<*mut c_void, EngineError> {
    let mut host = ptr::null_mut();
    unsafe {
        check((a.lock)(buffer, &mut host, mode), "LockTensorBuffer")?;
        if host.is_null() {
            let _ = (a.unlock)(buffer);
            return Err(err("LiteRT returned a null stateful tensor mapping"));
        }
    }
    Ok(host)
}

/// Validate the complete named signature before running it. LiteRT orders tensor names
/// lexicographically, so state input/output pairs must be matched by name, not position.
fn validate_signature(
    inputs: &[Tensor],
    outputs: &[Tensor],
    frames: usize,
    codebooks: i32,
) -> Result<usize, EngineError> {
    let frame_dim = i32::try_from(frames)
        .ok()
        .filter(|n| *n > 0)
        .ok_or_else(|| err("invalid stateful block frame count"))?;
    if inputs.len() < 3 || outputs.len().checked_add(1) != Some(inputs.len()) {
        return Err(err("invalid stateful signature tensor counts"));
    }
    let codes = get(inputs, "args_0")?;
    let position = get(inputs, "args_1")?;
    let audio = get(outputs, "output_0")?;
    if codes.ty.element_type != ELEMENT_INT32
        || codes.ty.dims() != [1, codebooks, frame_dim]
        || position.ty.element_type != ELEMENT_INT32
        || position.elements != 1
    {
        return Err(err("invalid stateful codes or position"));
    }
    if audio.ty.element_type != ELEMENT_FLOAT32
        || audio.ty.dims().len() != 3
        || audio.ty.dims()[..2] != [1, 1]
        || audio.elements == 0
        || audio.elements % frames != 0
    {
        return Err(err("invalid stateful audio shape"));
    }
    for i in 2..inputs.len() {
        let x = get(inputs, &format!("args_{i}"))?;
        let y = get(outputs, &format!("output_{}", i - 1))?;
        if x.ty.element_type != ELEMENT_FLOAT32 || y.ty.element_type != ELEMENT_FLOAT32 || x.ty.dims() != y.ty.dims() {
            return Err(err(format!("invalid state tensor pair {i}")));
        }
    }
    Ok(audio.elements / frames)
}

pub(super) struct StatefulWindow {
    index: usize,
    pub(super) frames: usize,
    samples_per_frame: usize,
    inputs: Vec<Tensor>,
    outputs: Vec<Tensor>,
}

impl StatefulWindow {
    pub(super) fn position_limit(&self, config: &Config) -> usize {
        (i32::MAX as usize).saturating_sub(
            self.frames
                .saturating_add(config.sliding_window.max(0) as usize)
                .saturating_add(1),
        )
    }
    pub(super) unsafe fn release(&mut self, api: &Api) {
        for t in self.inputs.iter().chain(self.outputs.iter()) {
            if !t.buffer.is_null() {
                unsafe { (api.destroy_buffer)(t.buffer) };
            }
        }
    }

    pub(super) unsafe fn find(dec: &LiteRtDecoder) -> Result<Option<Self>, EngineError> {
        let a = &dec.rt.api;
        unsafe {
            let mut n = 0;
            check((a.num_signatures)(dec.rt.model, &mut n), "GetNumModelSignatures")?;
            let mut selected: Option<(usize, Handle, usize)> = None;
            for index in 0..n {
                let mut sig = ptr::null_mut();
                check((a.signature)(dec.rt.model, index, &mut sig), "GetModelSignature")?;
                if sig.is_null() {
                    return Err(err("null stateful model signature"));
                }
                let mut key = ptr::null();
                check((a.signature_key)(sig, &mut key), "GetSignatureKey")?;
                if key.is_null() {
                    return Err(err("null model signature key"));
                }
                let key = CStr::from_ptr(key).to_string_lossy();
                let Some(frames) = key
                    .strip_prefix('b')
                    .and_then(|s| s.parse::<usize>().ok())
                    .filter(|n| *n > 0)
                else {
                    continue;
                };
                if i32::try_from(frames).is_err() {
                    return Err(err("stateful block frame count exceeds int32"));
                }
                if selected.replace((index, sig, frames)).is_some() {
                    return Err(err("more than one stateful b<frames> signature"));
                }
            }
            let Some((index, sig, frames)) = selected else {
                return Ok(None);
            };
            let mut w = Self {
                index,
                frames,
                samples_per_frame: 0,
                inputs: Vec::new(),
                outputs: Vec::new(),
            };
            let result = (|| {
                let mut ni = 0;
                let mut no = 0;
                check((a.num_signature_inputs)(sig, &mut ni), "GetNumSignatureInputs")?;
                check((a.num_signature_outputs)(sig, &mut no), "GetNumSignatureOutputs")?;
                if ni < 3 || no.checked_add(1) != Some(ni) {
                    return Err(err("invalid stateful signature tensor counts"));
                }
                for (input, count) in [(true, ni), (false, no)] {
                    for i in 0..count {
                        let mut name = ptr::null();
                        let mut tensor = ptr::null_mut();
                        if input {
                            check((a.signature_input_name)(sig, i, &mut name), "GetSignatureInputName")?;
                            check(
                                (a.signature_input)(sig, i, &mut tensor),
                                "GetSignatureInputTensorByIndex",
                            )?;
                        } else {
                            check((a.signature_output_name)(sig, i, &mut name), "GetSignatureOutputName")?;
                            check(
                                (a.signature_output)(sig, i, &mut tensor),
                                "GetSignatureOutputTensorByIndex",
                            )?;
                        }
                        if tensor.is_null() {
                            return Err(err("null stateful tensor"));
                        }
                        if name.is_null() {
                            return Err(err("null stateful tensor name"));
                        }
                        let name = CStr::from_ptr(name).to_string_lossy().into_owned();
                        let mut ty = std::mem::zeroed();
                        check((a.ranked_tensor_type)(tensor, &mut ty), "GetRankedTensorType")?;
                        if ty.rank_bits & !0x7f != 0 || ty.rank_bits > 8 {
                            return Err(err("unsupported stateful tensor layout"));
                        }
                        let elements = ty
                            .dims()
                            .iter()
                            .try_fold(1usize, |v, d| {
                                usize::try_from(*d)
                                    .ok()
                                    .filter(|x| *x > 0)
                                    .and_then(|x| v.checked_mul(x))
                            })
                            .ok_or_else(|| err("invalid stateful tensor dimensions"))?;
                        if elements > (isize::MAX as usize) / std::mem::size_of::<f32>() {
                            return Err(err("stateful tensor is too large to map"));
                        }
                        let mut req = ptr::null_mut();
                        if input {
                            check(
                                (a.input_requirements)(dec.rt.compiled, index, i, &mut req),
                                "InputBufferRequirements",
                            )?;
                        } else {
                            check(
                                (a.output_requirements)(dec.rt.compiled, index, i, &mut req),
                                "OutputBufferRequirements",
                            )?;
                        }
                        let mut buffer = ptr::null_mut();
                        check(
                            (a.create_buffer)(dec.rt.env, &ty, req, &mut buffer),
                            "CreateManagedTensorBuffer",
                        )?;
                        if buffer.is_null() {
                            return Err(err("null stateful tensor buffer"));
                        }
                        let t = Tensor {
                            name,
                            ty,
                            buffer,
                            elements,
                        };
                        if input {
                            w.inputs.push(t);
                        } else {
                            w.outputs.push(t);
                        }
                    }
                }

                w.samples_per_frame = validate_signature(&w.inputs, &w.outputs, frames, dec.config.n_codebooks)?;
                Ok(())
            })();
            if let Err(e) = result {
                w.release(a);
                return Err(e);
            }
            Ok(Some(w))
        }
    }

    unsafe fn reset(&self, dec: &LiteRtDecoder) -> Result<(), EngineError> {
        let a = &dec.rt.api;
        unsafe {
            for t in self.inputs.iter().filter(|t| t.name != "args_0" && t.name != "args_1") {
                let p = lock_nonnull(a, t.buffer, LOCK_WRITE)?;
                std::slice::from_raw_parts_mut(p.cast::<f32>(), t.elements).fill(0.0);
                check((a.unlock)(t.buffer), "UnlockTensorBuffer")?;
            }
        }
        Ok(())
    }

    unsafe fn block(&self, dec: &LiteRtDecoder, codes: &[i32], pos: usize) -> Result<Vec<f32>, EngineError> {
        let a = &dec.rt.api;
        let nq = dec.config.n_codebooks as usize;
        let n = codes.len() / nq;
        if n == 0 || n > self.frames || codes.len() % nq != 0 {
            return Err(err("invalid stateful block length"));
        }
        let position_value = i32::try_from(pos).map_err(|_| err("stateful position exceeds int32"))?;
        let mut ins: Vec<_> = self.inputs.iter().map(|t| t.buffer).collect();
        let mut outs: Vec<_> = self.outputs.iter().map(|t| t.buffer).collect();
        unsafe {
            let input = find(&self.inputs, "args_0");
            let mut p = lock_nonnull(a, input.buffer, LOCK_WRITE)?;
            let dst = std::slice::from_raw_parts_mut(p.cast::<i32>(), input.elements);
            dst.fill(0);
            for f in 0..n {
                for c in 0..nq {
                    dst[c * self.frames + f] = codes[f * nq + c];
                }
            }
            check((a.unlock)(input.buffer), "UnlockTensorBuffer")?;
            let position = find(&self.inputs, "args_1");
            p = lock_nonnull(a, position.buffer, LOCK_WRITE)?;
            *p.cast::<i32>() = position_value;
            check((a.unlock)(position.buffer), "UnlockTensorBuffer")?;
            check(
                (a.run)(
                    dec.rt.compiled,
                    self.index,
                    ins.len(),
                    ins.as_mut_ptr(),
                    outs.len(),
                    outs.as_mut_ptr(),
                ),
                "RunCompiledModel",
            )?;
            let audio = find(&self.outputs, "output_0");
            p = lock_nonnull(a, audio.buffer, LOCK_READ)?;
            let samples = std::slice::from_raw_parts(p.cast::<f32>(), n * self.samples_per_frame).to_vec();
            check((a.unlock)(audio.buffer), "UnlockTensorBuffer")?;
            // A short block is terminal: padding must never enter the state of another block.
            if n == self.frames {
                for i in 2..self.inputs.len() {
                    let input = find(&self.inputs, &format!("args_{i}"));
                    let output = find(&self.outputs, &format!("output_{}", i - 1));
                    let src = lock_nonnull(a, output.buffer, LOCK_READ)?;
                    let data = std::slice::from_raw_parts(src.cast::<f32>(), input.elements).to_vec();
                    check((a.unlock)(output.buffer), "UnlockTensorBuffer")?;
                    let dst = lock_nonnull(a, input.buffer, LOCK_WRITE)?;
                    std::slice::from_raw_parts_mut(dst.cast::<f32>(), input.elements).copy_from_slice(&data);
                    check((a.unlock)(input.buffer), "UnlockTensorBuffer")?;
                }
            }
            Ok(samples)
        }
    }

    /// The state tensors' values: what the next block reads (#977).
    unsafe fn save(&self, dec: &LiteRtDecoder) -> Result<Vec<Vec<f32>>, EngineError> {
        let a = &dec.rt.api;
        let mut out = Vec::with_capacity(self.inputs.len().saturating_sub(2));
        for i in 2..self.inputs.len() {
            let t = find(&self.inputs, &format!("args_{i}"));
            unsafe {
                let p = lock_nonnull(a, t.buffer, LOCK_READ)?;
                out.push(std::slice::from_raw_parts(p.cast::<f32>(), t.elements).to_vec());
                check((a.unlock)(t.buffer), "UnlockTensorBuffer")?;
            }
        }
        Ok(out)
    }

    /// Set the state tensors to `state` ([`save`](Self::save)'s values), or to zeros (an utterance's start) when
    /// `state` is empty.
    unsafe fn load(&self, dec: &LiteRtDecoder, state: &[Vec<f32>]) -> Result<(), EngineError> {
        if state.is_empty() {
            return unsafe { self.reset(dec) };
        }
        let a = &dec.rt.api;
        if state.len() + 2 != self.inputs.len() {
            return Err(err("carried state does not match the decoder's state tensors"));
        }
        for (k, values) in state.iter().enumerate() {
            let t = find(&self.inputs, &format!("args_{}", k + 2));
            if values.len() != t.elements {
                return Err(err("carried state tensor has the wrong size"));
            }
            unsafe {
                let p = lock_nonnull(a, t.buffer, LOCK_WRITE)?;
                std::slice::from_raw_parts_mut(p.cast::<f32>(), t.elements).copy_from_slice(values);
                check((a.unlock)(t.buffer), "UnlockTensorBuffer")?;
            }
        }
        Ok(())
    }

    /// One block of an utterance whose state the caller holds (#977): load `state`, run the block at `pos`, and
    /// after a full block save the carried state back into `state`. The same blocks as [`decode`](Self::decode),
    /// so the same samples, whichever other utterances ran between them.
    pub(super) unsafe fn carried_block(
        &self,
        dec: &LiteRtDecoder,
        state: &mut Vec<Vec<f32>>,
        codes: &[i32],
        pos: usize,
    ) -> Result<Vec<f32>, EngineError> {
        if pos > 0 && state.is_empty() {
            return Err(err("a carried block past the start needs its state"));
        }
        let nq = dec.config.n_codebooks as usize;
        let full = codes.len() / nq.max(1) == self.frames;
        unsafe {
            self.load(dec, state)?;
            let samples = self.block(dec, codes, pos)?;
            if full {
                *state = self.save(dec)?;
            }
            Ok(samples)
        }
    }

    pub(super) unsafe fn decode(&self, dec: &LiteRtDecoder, codes: &[i32]) -> Result<Pcm, EngineError> {
        unsafe {
            self.reset(dec)?;
        }
        let nq = dec.config.n_codebooks as usize;
        let mut samples = Vec::new();
        for (i, chunk) in codes.chunks(self.frames * nq).enumerate() {
            samples.extend(unsafe { self.block(dec, chunk, i * self.frames)? });
        }
        Ok(Pcm {
            samples,
            sample_rate: dec.config.sample_rate as u32,
        })
    }
}

pub(super) struct StatefulStream<'a> {
    dec: &'a mut LiteRtDecoder,
    pending: Vec<i32>,
    frames: usize,
    finished: bool,
    failed: bool,
    reset_each: bool,
}

impl<'a> StatefulStream<'a> {
    pub(super) fn new(dec: &'a mut LiteRtDecoder, reset_each: bool) -> Result<Self, EngineError> {
        unsafe {
            dec.stateful.as_ref().expect("checked by caller").reset(dec)?;
        }
        Ok(Self {
            dec,
            pending: Vec::new(),
            frames: 0,
            finished: false,
            failed: false,
            reset_each,
        })
    }
    fn flush(&mut self) -> Result<Vec<f32>, EngineError> {
        if self.pending.is_empty() {
            return Ok(Vec::new());
        }
        let nq = self.dec.config.n_codebooks as usize;
        let pos = self.frames - self.pending.len() / nq;
        let result = unsafe {
            if self.reset_each && pos > 0 {
                self.dec.stateful.as_ref().expect("checked by caller").reset(self.dec)?;
            }
            self.dec
                .stateful
                .as_ref()
                .expect("checked by caller")
                .block(self.dec, &self.pending, pos)
        };
        match result {
            Ok(audio) => {
                self.pending.clear();
                Ok(audio)
            }
            Err(e) => {
                self.failed = true;
                Err(e)
            }
        }
    }
}

impl FrameDecoder for StatefulStream<'_> {
    fn push(&mut self, frame: &[i32]) -> Result<Option<Vec<f32>>, EngineError> {
        if self.finished || self.failed {
            return Err(err("stateful stream is finished or failed"));
        }
        let nq = self.dec.config.n_codebooks as usize;
        if frame.len() != nq {
            return Err(err(format!("a frame has {} codes, not {nq}", frame.len())));
        }
        let limit = self.dec.config.codebook_size;
        if let Some(bad) = frame.iter().find(|&&c| c < 0 || c >= limit) {
            return Err(err(format!("codec token {bad} is outside 0..{limit}")));
        }
        if self.frames >= self.dec.max_frames() {
            return Err(err("stateful position exceeds its limit"));
        }
        self.pending.extend_from_slice(frame);
        self.frames += 1;
        if self.pending.len() / nq == self.dec.stateful.as_ref().unwrap().frames {
            self.flush().map(Some)
        } else {
            Ok(None)
        }
    }
    fn finish(&mut self) -> Result<Vec<f32>, EngineError> {
        if self.failed {
            return Err(err("stateful stream has failed"));
        }
        if self.finished {
            return Ok(Vec::new());
        }
        self.finished = true;
        self.flush()
    }
    fn frames(&self) -> usize {
        self.frames
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tensor(name: &str, element_type: c_int, dims: &[i32]) -> Tensor {
        let mut ty: RankedTensorType = unsafe { std::mem::zeroed() };
        ty.element_type = element_type;
        ty.rank_bits = dims.len() as u32;
        ty.dimensions[..dims.len()].copy_from_slice(dims);
        let elements = dims.iter().map(|n| *n as usize).product();
        Tensor {
            name: name.to_string(),
            ty,
            buffer: ptr::null_mut(),
            elements,
        }
    }
    fn valid() -> (Vec<Tensor>, Vec<Tensor>) {
        // Deliberately reordered: LiteRT's name ordering is not numeric.
        (
            vec![
                tensor("args_2", ELEMENT_FLOAT32, &[1, 2, 3]),
                tensor("args_1", ELEMENT_INT32, &[]),
                tensor("args_0", ELEMENT_INT32, &[1, 16, 8]),
            ],
            vec![
                tensor("output_1", ELEMENT_FLOAT32, &[1, 2, 3]),
                tensor("output_0", ELEMENT_FLOAT32, &[1, 1, 8 * 1920]),
            ],
        )
    }
    #[test]
    fn named_state_pairs_are_validated_independently_of_order() {
        let (i, o) = valid();
        assert_eq!(validate_signature(&i, &o, 8, 16).unwrap(), 1920);
    }
    #[test]
    fn rejects_wrapping_frame_counts_and_bad_state_pairs() {
        let (i, mut o) = valid();
        assert!(validate_signature(&i, &o, 0, 16).is_err());
        if let Ok(wrapped) = usize::try_from(u64::from(u32::MAX) + 9) {
            assert!(validate_signature(&i, &o, wrapped, 16).is_err());
        }
        o[0].ty.dimensions[2] = 4;
        assert!(validate_signature(&i, &o, 8, 16).is_err());
        o[0].ty.dimensions[2] = 3;
        o[0].ty.element_type = ELEMENT_INT32;
        assert!(validate_signature(&i, &o, 8, 16).is_err());
    }
    #[test]
    fn rejects_missing_or_duplicated_named_state() {
        let (i, mut o) = valid();
        o[0].name = "output_0".into();
        assert!(validate_signature(&i, &o, 8, 16).is_err());
        o.pop();
        assert!(validate_signature(&i, &o, 8, 16).is_err());
    }
    #[test]
    #[ignore = "needs GGTTS_STATEFUL_WINDOWS and the LiteRT CPU library"]
    fn oversized_block_is_refused_without_changing_state() {
        let path = std::env::var("GGTTS_STATEFUL_WINDOWS").unwrap();
        let dec = LiteRtDecoder::load(
            std::path::Path::new(&path),
            crate::codec::Config::of_defaults(),
            Accel::Cpu,
            4,
            None,
        )
        .unwrap();
        let window = dec.stateful.as_ref().unwrap();
        let frames = window.frames;
        let nq = dec.config.n_codebooks as usize;
        let codes =
            crate::fixtures::Golden::load_all(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/cpu"))
                .unwrap()
                .remove(0)
                .codes;
        assert!(codes.len() >= (2 * frames + 1) * nq);
        let first = &codes[..frames * nq];
        let second = &codes[frames * nq..2 * frames * nq];
        unsafe {
            window.reset(&dec).unwrap();
            window.block(&dec, first, 0).unwrap();
            let expected = window.block(&dec, second, frames).unwrap();
            window.reset(&dec).unwrap();
            window.block(&dec, first, 0).unwrap();
            let error = window.block(&dec, &codes[..(frames + 1) * nq], frames).unwrap_err();
            assert!(error.0.contains("load.codec_runtime"));
            assert!(error.0.contains("invalid stateful block length"));
            let actual = window.block(&dec, second, frames).unwrap();
            assert_eq!(expected, actual, "a rejected block changed decoder state");
        }
    }
}
