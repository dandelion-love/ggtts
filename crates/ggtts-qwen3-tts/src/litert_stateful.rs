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

pub(super) struct StatefulWindow {
    index: usize,
    frames: usize,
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
        let a = &dec.api;
        unsafe {
            let mut n = 0;
            check((a.num_signatures)(dec.model, &mut n), "GetNumModelSignatures")?;
            let mut selected: Option<Self> = None;
            for index in 0..n {
                let mut sig = ptr::null_mut();
                check((a.signature)(dec.model, index, &mut sig), "GetModelSignature")?;
                let mut key = ptr::null();
                check((a.signature_key)(sig, &mut key), "GetSignatureKey")?;
                let key = CStr::from_ptr(key).to_string_lossy();
                let Some(frames) = key
                    .strip_prefix('b')
                    .and_then(|s| s.parse::<usize>().ok())
                    .filter(|n| *n > 0)
                else {
                    continue;
                };
                if let Some(mut previous) = selected.take() {
                    previous.release(a);
                    return Err(err("more than one stateful b<frames> signature"));
                }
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
                    if ni < 3 || no + 1 != ni {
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
                            let mut req = ptr::null_mut();
                            if input {
                                check(
                                    (a.input_requirements)(dec.compiled, index, i, &mut req),
                                    "InputBufferRequirements",
                                )?;
                            } else {
                                check(
                                    (a.output_requirements)(dec.compiled, index, i, &mut req),
                                    "OutputBufferRequirements",
                                )?;
                            }
                            let mut buffer = ptr::null_mut();
                            check(
                                (a.create_buffer)(dec.env, &ty, req, &mut buffer),
                                "CreateManagedTensorBuffer",
                            )?;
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

                    let codes = get(&w.inputs, "args_0")?;
                    let position = get(&w.inputs, "args_1")?;
                    let audio = get(&w.outputs, "output_0")?;
                    if codes.ty.element_type != ELEMENT_INT32
                        || codes.ty.dims() != [1, dec.config.n_codebooks, frames as i32]
                        || position.ty.element_type != ELEMENT_INT32
                        || position.elements != 1
                    {
                        return Err(err("invalid stateful codes or position"));
                    }
                    if audio.ty.element_type != ELEMENT_FLOAT32
                        || audio.ty.dims().len() != 3
                        || audio.ty.dims()[..2] != [1, 1]
                        || audio.elements % frames != 0
                    {
                        return Err(err("invalid stateful audio shape"));
                    }
                    w.samples_per_frame = audio.elements / frames;
                    for i in 2..ni {
                        let x = get(&w.inputs, &format!("args_{i}"))?;
                        let y = get(&w.outputs, &format!("output_{}", i - 1))?;
                        if x.ty.element_type != ELEMENT_FLOAT32
                            || y.ty.element_type != ELEMENT_FLOAT32
                            || x.ty.dims() != y.ty.dims()
                        {
                            return Err(err(format!("invalid state tensor pair {i}")));
                        }
                    }
                    Ok(())
                })();
                if let Err(e) = result {
                    w.release(a);
                    return Err(e);
                }
                selected = Some(w);
            }
            Ok(selected)
        }
    }

    unsafe fn reset(&self, dec: &LiteRtDecoder) -> Result<(), EngineError> {
        let a = &dec.api;
        unsafe {
            for t in self.inputs.iter().filter(|t| t.name != "args_0" && t.name != "args_1") {
                let mut p = ptr::null_mut();
                check((a.lock)(t.buffer, &mut p, LOCK_WRITE), "LockTensorBuffer")?;
                std::slice::from_raw_parts_mut(p.cast::<f32>(), t.elements).fill(0.0);
                check((a.unlock)(t.buffer), "UnlockTensorBuffer")?;
            }
        }
        Ok(())
    }

    unsafe fn block(&self, dec: &LiteRtDecoder, codes: &[i32], pos: usize) -> Result<Vec<f32>, EngineError> {
        let a = &dec.api;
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
            let mut p = ptr::null_mut();
            check((a.lock)(input.buffer, &mut p, LOCK_WRITE), "LockTensorBuffer")?;
            let dst = std::slice::from_raw_parts_mut(p.cast::<i32>(), input.elements);
            dst.fill(0);
            for f in 0..n {
                for c in 0..nq {
                    dst[c * self.frames + f] = codes[f * nq + c];
                }
            }
            check((a.unlock)(input.buffer), "UnlockTensorBuffer")?;
            let position = find(&self.inputs, "args_1");
            check((a.lock)(position.buffer, &mut p, LOCK_WRITE), "LockTensorBuffer")?;
            *p.cast::<i32>() = position_value;
            check((a.unlock)(position.buffer), "UnlockTensorBuffer")?;
            check(
                (a.run)(
                    dec.compiled,
                    self.index,
                    ins.len(),
                    ins.as_mut_ptr(),
                    outs.len(),
                    outs.as_mut_ptr(),
                ),
                "RunCompiledModel",
            )?;
            let audio = find(&self.outputs, "output_0");
            check((a.lock)(audio.buffer, &mut p, LOCK_READ), "LockTensorBuffer")?;
            let samples = std::slice::from_raw_parts(p.cast::<f32>(), n * self.samples_per_frame).to_vec();
            check((a.unlock)(audio.buffer), "UnlockTensorBuffer")?;
            // A short block is terminal: padding must never enter the state of another block.
            if n == self.frames {
                for i in 2..self.inputs.len() {
                    let input = find(&self.inputs, &format!("args_{i}"));
                    let output = find(&self.outputs, &format!("output_{}", i - 1));
                    let (mut src, mut dst) = (ptr::null_mut(), ptr::null_mut());
                    check((a.lock)(output.buffer, &mut src, LOCK_READ), "LockTensorBuffer")?;
                    let data = std::slice::from_raw_parts(src.cast::<f32>(), input.elements).to_vec();
                    check((a.unlock)(output.buffer), "UnlockTensorBuffer")?;
                    check((a.lock)(input.buffer, &mut dst, LOCK_WRITE), "LockTensorBuffer")?;
                    std::slice::from_raw_parts_mut(dst.cast::<f32>(), input.elements).copy_from_slice(&data);
                    check((a.unlock)(input.buffer), "UnlockTensorBuffer")?;
                }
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
}

impl<'a> StatefulStream<'a> {
    pub(super) fn new(dec: &'a mut LiteRtDecoder) -> Result<Self, EngineError> {
        unsafe {
            dec.stateful.as_ref().expect("checked by caller").reset(dec)?;
        }
        Ok(Self {
            dec,
            pending: Vec::new(),
            frames: 0,
            finished: false,
            failed: false,
        })
    }
    fn flush(&mut self) -> Result<Vec<f32>, EngineError> {
        if self.pending.is_empty() {
            return Ok(Vec::new());
        }
        let nq = self.dec.config.n_codebooks as usize;
        let pos = self.frames - self.pending.len() / nq;
        let result = unsafe {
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
