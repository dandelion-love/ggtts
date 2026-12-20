//! VoxCPM2's audio decoder on Google's LiteRT runtime (#1232): `load.codec_runtime` `litert-cpu`, `litert-gpu` or
//! `litert-gpu-fp16`, from the decoder's export that `load.codec_litert` names.
//!
//! The export is `scripts/litert/voxcpm_vae_export.py`'s: one `.tflite` file with a signature `b<frames>` for each
//! block size, sharing one set of weights. Each takes a block of latent frames, `args_0` (`1 x channels x frames`),
//! and the decoder's carried state, `args_1` to `args_<n>`, and gives the block's audio, `output_0`
//! (`1 x 1 x frames * samples_per_frame`), and the state for the next block, `output_1` to `output_<n>`, each
//! `output_<i>` the next value of `args_<i>`. All zeros starts a chunk.
//!
//! A run of frames is decoded in the largest blocks the file has, then the smaller ones. What no sum of the file's
//! block sizes makes is decoded as the smallest block padded with zero frames, its audio cut to the frames given:
//! the decoder is causal, so what follows a frame never changes its samples. Padding does change the state, so that
//! has to be a chunk's last block, and a block handed after it is refused. The state is this decoder's own, one value per element of each state input in the export's layout: it is not
//! the ggml decoder's, and a chunk is decoded on one decoder from its start.
//!
//! The binding is `ggtts-litert`'s; this module only knows the export's signatures. Whether the decoder is used at
//! all is the runtime rule's ([`crate::runtime`]), which holds it to the ggml decoder before a read uses it.
#![cfg(unix)]

use std::path::Path;

use ggtts_litert::{Accel, Compiled, Signature};

/// One block size of the export: its signature, and the names of its state inputs and outputs in order.
struct Block {
    frames: usize,
    sig: Signature,
    states: Vec<(String, String)>,
}

/// VoxCPM2's audio decoder on LiteRT, as the runtime rule's [`crate::runtime::BlockDecoder`].
pub struct LiteRtVae {
    rt: Compiled,
    /// By frames, largest first.
    blocks: Vec<Block>,
    channels: usize,
    samples_per_frame: usize,
    /// The element count of each state part, in order.
    state_sizes: Vec<usize>,
}

fn named_index(name: &str, prefix: &str) -> Option<usize> {
    name.strip_prefix(prefix).and_then(|n| n.parse().ok())
}

impl LiteRtVae {
    /// Opens LiteRT's runtime ([`ggtts_litert::LIBRARY`]) and compiles the export `tflite` for `accel`, on the CPU
    /// with `threads` threads. Refuses a file whose signatures are not the export's.
    pub fn load(tflite: &Path, accel: Accel, threads: i32) -> Result<Self, String> {
        Self::load_from(ggtts_litert::LIBRARY, tflite, accel, threads)
    }

    /// [`load`](Self::load) with the runtime library named: for a check that a missing library is refused.
    pub fn load_from(library: &str, tflite: &Path, accel: Accel, threads: i32) -> Result<Self, String> {
        Self::load_with(library, tflite, accel, threads, None)
    }

    /// [`load_from`](Self::load_from) with a weight cache: on the CPU, XNNPACK's packed weights are kept in a file in
    /// the folder `cache` between loads ([`ggtts_litert::cache_file`]), so a later load maps them instead of packing
    /// them again. The GPU uses none. The samples do not depend on it.
    pub fn load_with(
        library: &str,
        tflite: &Path,
        accel: Accel,
        threads: i32,
        cache: Option<&Path>,
    ) -> Result<Self, String> {
        Self::load_inner(library, tflite, accel, threads, cache).map_err(|e| accel.reword(e).0)
    }

    fn load_inner(
        library: &str,
        tflite: &Path,
        accel: Accel,
        threads: i32,
        cache: Option<&Path>,
    ) -> Result<Self, ggtts_core::engine::EngineError> {
        use ggtts_litert::err;
        if !tflite.is_file() {
            return Err(err(format!(
                "the LiteRT decoder file {} does not exist (load.codec_litert)",
                tflite.display()
            )));
        }
        let cache = match accel {
            Accel::Cpu => cache.and_then(|dir| ggtts_litert::cache_file(dir, tflite)),
            _ => None,
        };
        let rt = Compiled::load(library, tflite, accel, threads, cache.as_deref(), |_| Ok(()))?;
        // SAFETY: the model is loaded.
        let keys = unsafe { rt.signature_keys()? };
        let mut v = Self {
            rt,
            blocks: Vec::new(),
            channels: 0,
            samples_per_frame: 0,
            state_sizes: Vec::new(),
        };
        for key in keys {
            let Some(frames) = key
                .strip_prefix('b')
                .and_then(|n| n.parse::<usize>().ok())
                .filter(|n| *n > 0)
            else {
                continue;
            };
            let sig = v.rt.signature(&key)?;
            let block = v.block(frames, sig, tflite)?;
            v.blocks.push(block);
        }
        if v.blocks.is_empty() {
            return Err(err(format!(
                "{} has no b<frames> signature: it is not VoxCPM's decoder export (scripts/litert/voxcpm_vae_export.py)",
                tflite.display()
            )));
        }
        v.blocks.sort_by(|a, b| b.frames.cmp(&a.frames));
        Ok(v)
    }

    /// Checks one signature against the export's layout, and against the signatures before it.
    fn block(&mut self, frames: usize, sig: Signature, file: &Path) -> Result<Block, ggtts_core::engine::EngineError> {
        use ggtts_litert::err;
        let key = sig.key.clone();
        let bad = |what: String| err(format!("{}: signature {key}: {what}", file.display()));
        let checked = (|| {
            let z = sig.input("args_0")?;
            let audio = sig.output("output_0")?;
            let (zd, ad) = (z.ty.dims().to_vec(), audio.ty.dims().to_vec());
            if zd.len() != 3 || zd[0] != 1 || zd[2] as usize != frames || zd[1] <= 0 {
                return Err(bad(format!("takes latents {zd:?}, not [1, channels, {frames}]")));
            }
            if ad.len() != 3 || ad[0] != 1 || ad[1] != 1 || ad[2] <= 0 || ad[2] as usize % frames != 0 {
                return Err(bad(format!("gives audio {ad:?}, not [1, 1, {frames} * samples]")));
            }
            let (channels, spf) = (zd[1] as usize, ad[2] as usize / frames);
            let mut states = Vec::new();
            let mut sizes = Vec::new();
            let mut i = 1;
            while let Ok(input) = sig.input(&format!("args_{i}")) {
                let output = sig.output(&format!("output_{i}"))?;
                if input.ty.dims() != output.ty.dims() {
                    return Err(bad(format!(
                        "state {i} goes in as {:?} and comes back as {:?}",
                        input.ty.dims(),
                        output.ty.dims()
                    )));
                }
                states.push((input.name.clone(), output.name.clone()));
                sizes.push(input.len());
                i += 1;
            }
            let extra = sig
                .inputs
                .iter()
                .filter_map(|p| named_index(&p.name, "args_"))
                .filter(|n| *n >= i)
                .count()
                + sig
                    .outputs
                    .iter()
                    .filter_map(|p| named_index(&p.name, "output_"))
                    .filter(|n| *n >= i)
                    .count();
            if states.is_empty() || extra > 0 || sig.inputs.len() != i || sig.outputs.len() != i {
                return Err(bad(format!(
                    "has {} inputs and {} outputs, not latents and {} state parts numbered without a gap",
                    sig.inputs.len(),
                    sig.outputs.len(),
                    states.len()
                )));
            }
            if self.blocks.is_empty() {
                (self.channels, self.samples_per_frame, self.state_sizes) = (channels, spf, sizes);
            } else if (channels, spf) != (self.channels, self.samples_per_frame) || sizes != self.state_sizes {
                return Err(bad(
                    "disagrees with the file's other signatures on the latents, audio or state".into(),
                ));
            }
            Ok(states)
        })();
        match checked {
            Ok(states) => Ok(Block { frames, sig, states }),
            Err(e) => {
                self.rt.release(sig);
                Err(e)
            }
        }
    }

    /// The values of one latent frame.
    pub fn latent_dim(&self) -> usize {
        self.channels
    }

    /// The samples one latent frame decodes to.
    pub fn samples_per_frame(&self) -> usize {
        self.samples_per_frame
    }

    /// The block sizes the file has, largest first.
    pub fn block_sizes(&self) -> Vec<usize> {
        self.blocks.iter().map(|b| b.frames).collect()
    }

    /// The blocks, largest first, that make `frames` frames, or None when no sum of the file's sizes does.
    fn plan(&self, frames: usize) -> Option<Vec<usize>> {
        // Fewest blocks first: by largest size greedily, which is exact for sizes that divide each other (4 and 16),
        // with a search behind it for any other set.
        fn go(sizes: &[usize], left: usize, out: &mut Vec<usize>) -> bool {
            if left == 0 {
                return true;
            }
            for (i, &s) in sizes.iter().enumerate() {
                if s <= left {
                    out.push(s);
                    if go(&sizes[i..], left - s, out) {
                        return true;
                    }
                    out.pop();
                }
            }
            false
        }
        let sizes = self.block_sizes();
        let mut out = Vec::new();
        go(&sizes, frames, &mut out).then_some(out)
    }

    /// Decode the next frames of a chunk (`latents[f * channels + c]`) and update `state`, empty at a chunk's start.
    pub fn decode_block(&mut self, latents: &[f32], state: &mut Vec<Vec<f32>>) -> Result<Vec<f32>, String> {
        let c = self.channels;
        if latents.is_empty() {
            return Ok(Vec::new());
        }
        if latents.len() % c != 0 {
            return Err(format!(
                "the decoder reads latent frames of {c} values and was handed {} values, which is not a whole \
                 number of frames",
                latents.len()
            ));
        }
        let frames = latents.len() / c;
        // Whole blocks for as much as they make, and the rest padded to the smallest block.
        let smallest = *self.block_sizes().last().expect("a file has a block size");
        let (mut plan, mut tail) = (None, 0);
        for t in 0..frames.min(smallest) + 1 {
            if let Some(p) = self.plan(frames - t) {
                (plan, tail) = (Some(p), t);
                break;
            }
        }
        let mut plan = plan.expect("no frames is always a sum");
        if tail > 0 {
            plan.push(smallest);
        }
        if state.is_empty() {
            *state = self.state_sizes.iter().map(|n| vec![0.0; *n]).collect();
        }
        if state.len() != self.state_sizes.len() || state.iter().zip(&self.state_sizes).any(|(s, n)| s.len() != *n) {
            return Err(
                "the carried state is not this decoder's, or a padded last block has already been decoded".into(),
            );
        }
        let mut audio = Vec::with_capacity(frames * self.samples_per_frame);
        let mut at = 0;
        for n in plan {
            let block = self
                .blocks
                .iter()
                .find(|b| b.frames == n)
                .expect("planned from the file's sizes");
            // The engine's frames are frame-major; the export's latents are channel-major. Frames past the end are
            // the padding, zero.
            let mut z = vec![0f32; c * n];
            for f in 0..n.min(frames - at) {
                for ch in 0..c {
                    z[ch * n + f] = latents[(at + f) * c + ch];
                }
            }
            let mut run = || -> Result<Vec<f32>, ggtts_core::engine::EngineError> {
                self.rt.write_f32(block.sig.input("args_0")?, &z)?;
                for ((input, _), part) in block.states.iter().zip(state.iter()) {
                    self.rt.write_f32(block.sig.input(input)?, part)?;
                }
                self.rt.run(&block.sig)?;
                for ((_, output), part) in block.states.iter().zip(state.iter_mut()) {
                    *part = self.rt.read_f32(block.sig.output(output)?)?;
                }
                self.rt.read_f32(block.sig.output("output_0")?)
            };
            audio.extend(run().map_err(|e| e.0)?);
            at += n;
        }
        if at > frames {
            // The padded block's state is not the state after the frames given: a further block is refused.
            audio.truncate(frames * self.samples_per_frame);
            state.push(Vec::new());
        }
        Ok(audio)
    }
}

impl Drop for LiteRtVae {
    fn drop(&mut self) {
        // Every signature's buffers go before the compiled model, which `rt` releases after this.
        for b in self.blocks.drain(..) {
            self.rt.release(b.sig);
        }
    }
}

impl crate::runtime::BlockDecoder for LiteRtVae {
    fn decode_block(&mut self, latents: &[f32], state: &mut Vec<Vec<f32>>) -> Result<Vec<f32>, String> {
        LiteRtVae::decode_block(self, latents, state)
    }
}
