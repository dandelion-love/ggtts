//! Without a carried-state signature, a chunk longer than a fixed-size decoder holds decodes on ggml.
//!
//! A regular LiteRT decoder file holds decode sizes up to its largest signature (192 frames, about 16 s, in the default
//! export), and that file cannot run a longer one. A file with a carried-state signature can decode longer chunks. A story chunk can be longer: a 154-character line on a Galaxy Tab S9
//! made a chunk of 241 frames, and the whole read failed. Decoding it in 192-frame windows would not give the same
//! samples: the codec's attention and causal convs reach back about 45 s ([`crate::stream`]), so a window that drops
//! the earlier frames changes every sample after its seam. So a chunk that does not fit decodes on ggml's decoder,
//! loaded the first time one is needed and kept for the rest of the engine's life, and the load says so once through
//! `tracing`. Every other chunk decodes on the fixed-size decoder as before.
//!
//! The fallback decodes the chunk through ggml's carried stream ([`Context::Carried`], every
//! [`DEFAULT_EVERY`](crate::stream::DEFAULT_EVERY) frames), not in one whole-chunk graph. The whole graph's memory
//! grows with the chunk, about 5.8 MB a frame: a 416-frame chunk peaked at 2.73 GB of resident memory on a desktop
//! CPU, and on a Galaxy Z Fold5 the system killed the app. The carried stream keeps every frame's context (nothing is
//! dropped at a seam) and peaked at 0.50 GB on the same chunk, flat in its length. It is not bit-identical to the
//! whole decode: on two real 410- and 416-frame chunks it differed by at most 670 LSB at 16 bits, 4 to 5 LSB on
//! average, against signal peaks near 17,500, the attention's reduction-length difference [`crate::stream`]
//! describes. A fallback decoder that cannot stream with carried state decodes the chunk whole, as before.

use ggtts_core::engine::{EngineError, Pcm};

use crate::codec::{CodecDecoder, Config};
use crate::stream::{Context, FrameDecoder, IncrementalDecoder, DEFAULT_EVERY};

/// Loads the decoder a chunk that does not fit falls back to.
pub type LoadFallback = Box<dyn FnMut() -> Result<Box<dyn CodecDecoder>, EngineError> + Send>;

/// A decoder that holds chunks of at most `max_frames` frames, with a fallback for longer ones.
pub struct LongChunks {
    inner: Box<dyn CodecDecoder>,
    max_frames: usize,
    load: LoadFallback,
    fallback: Option<Box<dyn CodecDecoder>>,
    said: bool,
}

impl LongChunks {
    /// `inner`, decoding chunks of up to `max_frames` frames; a longer one goes to the decoder `load` gives.
    pub fn new(inner: Box<dyn CodecDecoder>, max_frames: usize, load: LoadFallback) -> Self {
        Self {
            inner,
            max_frames,
            load,
            fallback: None,
            said: false,
        }
    }

    fn fallback(&mut self, frames: usize) -> Result<&mut Box<dyn CodecDecoder>, EngineError> {
        if !self.said {
            self.said = true;
            tracing::warn!(
                target: "ggtts",
                component = "codec",
                event = "long_chunk_fallback",
                "a chunk of {frames} frames is longer than the codec decoder file's largest decode size ({} frames); \
                 it and any other such chunk decode with ggml",
                self.max_frames
            );
        }
        if self.fallback.is_none() {
            self.fallback = Some((self.load)().map_err(|e| {
                EngineError(format!(
                    "a chunk of {frames} frames is longer than the codec decoder file's largest decode size ({} \
                     frames), and ggml's decoder for it did not load: {}",
                    self.max_frames, e.0
                ))
            })?);
        }
        Ok(self.fallback.as_mut().expect("loaded above"))
    }
}

/// Decodes `codes` through `decoder`'s carried stream, whose memory does not grow with the chunk, or whole if the
/// decoder has no carried stream.
fn decode_bounded(decoder: &mut dyn CodecDecoder, codes: &[i32], nq: usize) -> Result<Pcm, EngineError> {
    let sample_rate = decoder.config().sample_rate as u32;
    let streamed = match decoder.stream_in(DEFAULT_EVERY, 0, Context::Carried) {
        Ok(mut stream) => {
            let mut samples = Vec::new();
            for frame in codes.chunks(nq) {
                if let Some(ready) = stream.push(frame)? {
                    samples.extend(ready);
                }
            }
            samples.extend(stream.finish()?);
            Some(samples)
        }
        Err(_) => None,
    };
    let Some(samples) = streamed else {
        return decoder.decode(codes);
    };
    Ok(Pcm { samples, sample_rate })
}

impl CodecDecoder for LongChunks {
    fn config(&self) -> &Config {
        self.inner.config()
    }

    fn decode(&mut self, codes: &[i32]) -> Result<Pcm, EngineError> {
        let nq = (self.inner.config().n_codebooks as usize).max(1);
        let frames = codes.len() / nq;
        if frames > self.max_frames {
            return decode_bounded(self.fallback(frames)?.as_mut(), codes, nq);
        }
        self.inner.decode(codes)
    }

    /// The prefix stream re-decodes the growing chunk through [`decode`](Self::decode), so a chunk that outgrows the
    /// decoder file falls back there too.
    fn stream(&mut self, every: usize, hold: usize) -> Box<dyn FrameDecoder + '_> {
        Box::new(IncrementalDecoder::new(self, every, hold))
    }

    fn stream_in(
        &mut self,
        every: usize,
        hold: usize,
        context: Context,
    ) -> Result<Box<dyn FrameDecoder + '_>, EngineError> {
        if context.carries_state() {
            return self.inner.stream_in(every, hold, context);
        }
        Ok(Box::new(IncrementalDecoder::with_context(self, every, hold, context)))
    }

    fn carried_block_frames(&mut self) -> Option<usize> {
        self.inner.carried_block_frames()
    }

    fn carried_block(
        &mut self,
        state: &mut crate::codec::CarriedState,
        codes: &[i32],
        pos: usize,
    ) -> Result<Vec<f32>, EngineError> {
        self.inner.carried_block(state, codes, pos)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    /// A decoder that holds up to `max` frames, like a LiteRT file, and marks its samples with `mark`; with
    /// `carried`, it also has a carried stream, which marks its samples with that value instead.
    struct Fixed {
        config: Config,
        max: Option<usize>,
        mark: f32,
        carried: Option<f32>,
    }

    /// A carried stream that emits `mark` for each frame, `every` frames at a time.
    struct Marked {
        mark: f32,
        every: usize,
        pending: usize,
    }

    impl FrameDecoder for Marked {
        fn push(&mut self, _frame: &[i32]) -> Result<Option<Vec<f32>>, EngineError> {
            self.pending += 1;
            if self.pending < self.every {
                return Ok(None);
            }
            Ok(Some(vec![self.mark; std::mem::take(&mut self.pending)]))
        }
        fn finish(&mut self) -> Result<Vec<f32>, EngineError> {
            Ok(vec![self.mark; std::mem::take(&mut self.pending)])
        }
        fn frames(&self) -> usize {
            self.pending
        }
    }

    impl CodecDecoder for Fixed {
        fn config(&self) -> &Config {
            &self.config
        }
        fn decode(&mut self, codes: &[i32]) -> Result<Pcm, EngineError> {
            let frames = codes.len() / self.config.n_codebooks as usize;
            if self.max.is_some_and(|m| frames > m) {
                return Err(EngineError(format!("a chunk of {frames} frames is too long")));
            }
            Ok(Pcm {
                samples: vec![self.mark; frames],
                sample_rate: self.config.sample_rate as u32,
            })
        }
        fn stream(&mut self, every: usize, hold: usize) -> Box<dyn FrameDecoder + '_> {
            Box::new(IncrementalDecoder::new(self, every, hold))
        }
        fn stream_in(
            &mut self,
            every: usize,
            hold: usize,
            context: Context,
        ) -> Result<Box<dyn FrameDecoder + '_>, EngineError> {
            if context.carries_state() {
                return match self.carried {
                    Some(mark) => Ok(Box::new(Marked {
                        mark,
                        every,
                        pending: 0,
                    })),
                    None => Err(EngineError("no carried stream".into())),
                };
            }
            Ok(Box::new(IncrementalDecoder::with_context(self, every, hold, context)))
        }
    }

    fn wrapped(loads: Arc<AtomicUsize>) -> LongChunks {
        wrapped_with(loads, Some(3.0))
    }

    /// The fallback marks a whole decode 2.0 and, given `carried`, a carried-stream decode with that value.
    fn wrapped_with(loads: Arc<AtomicUsize>, carried: Option<f32>) -> LongChunks {
        let config = Config::of_defaults();
        let inner = Fixed {
            config: config.clone(),
            max: Some(192),
            mark: 1.0,
            carried: None,
        };
        LongChunks::new(
            Box::new(inner),
            192,
            Box::new(move || {
                loads.fetch_add(1, Ordering::SeqCst);
                Ok(Box::new(Fixed {
                    config: config.clone(),
                    max: None,
                    mark: 2.0,
                    carried,
                }) as Box<dyn CodecDecoder>)
            }),
        )
    }

    fn codes(frames: usize) -> Vec<i32> {
        vec![0; frames * Config::of_defaults().n_codebooks as usize]
    }

    /// A 241-frame chunk, longer than the 192-frame file, decodes (on the fallback's carried stream, #869) instead of
    /// failing; a chunk that fits stays on the fixed-size decoder; the fallback loads once, on the first long chunk,
    /// and is kept.
    #[test]
    fn a_chunk_longer_than_the_file_decodes_on_the_fallback() {
        let loads = Arc::new(AtomicUsize::new(0));
        let mut d = wrapped(loads.clone());
        let short = d.decode(&codes(192)).unwrap();
        assert!(
            short.samples.iter().all(|&s| s == 1.0),
            "a chunk that fits stays on the file"
        );
        assert_eq!(loads.load(Ordering::SeqCst), 0, "nothing loaded for a chunk that fits");
        let long = d.decode(&codes(241)).unwrap();
        assert_eq!(long.samples.len(), 241);
        assert!(
            long.samples.iter().all(|&s| s == 3.0),
            "a long chunk decodes through the fallback's carried stream, not in one whole graph"
        );
        d.decode(&codes(300)).unwrap();
        assert_eq!(loads.load(Ordering::SeqCst), 1, "the fallback loads once and is kept");
        assert!(d.decode(&codes(10)).unwrap().samples.iter().all(|&s| s == 1.0));
    }

    /// A prefix stream over a chunk that outgrows the file falls back too, rather than failing mid-stream.
    #[test]
    fn a_stream_that_outgrows_the_file_falls_back() {
        let loads = Arc::new(AtomicUsize::new(0));
        let mut d = wrapped(loads.clone());
        let nq = Config::of_defaults().n_codebooks as usize;
        let mut s = d.stream(8, 0);
        let mut out = 0;
        for _ in 0..241 {
            if let Some(ready) = s.push(&vec![0; nq]).unwrap() {
                out += ready.len();
            }
        }
        out += s.finish().unwrap().len();
        drop(s);
        assert_eq!(out, 241);
        assert_eq!(loads.load(Ordering::SeqCst), 1);
    }

    /// A fallback with no carried stream still decodes the long chunk, whole.
    #[test]
    fn a_fallback_without_a_carried_stream_decodes_whole() {
        let mut d = wrapped_with(Arc::new(AtomicUsize::new(0)), None);
        let long = d.decode(&codes(241)).unwrap();
        assert_eq!(long.samples.len(), 241);
        assert!(long.samples.iter().all(|&s| s == 2.0));
    }

    /// A fallback that cannot load fails the long chunk with both reasons, never silently.
    #[test]
    fn a_fallback_that_does_not_load_says_why() {
        let config = Config::of_defaults();
        let inner = Fixed {
            config,
            max: Some(192),
            mark: 1.0,
            carried: None,
        };
        let mut d = LongChunks::new(Box::new(inner), 192, Box::new(|| Err(EngineError("no codec".into()))));
        let e = d.decode(&codes(241)).unwrap_err();
        assert!(
            e.0.contains("241 frames") && e.0.contains("192 frames") && e.0.contains("no codec"),
            "{}",
            e.0
        );
    }
}
