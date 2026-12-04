//! Deterministic prefix-stream scheduling and context checks; no model files required.
#![cfg(feature = "ggml")]

use ggtts_core::engine::{EngineError, Pcm};
use ggtts_qwen3_tts::codec::{CodecDecoder, Config};
use ggtts_qwen3_tts::stream::{stream_codes, Context, FrameDecoder, IncrementalDecoder};
#[path = "support/early_prefix.rs"]
mod early_prefix;

use std::cell::RefCell;
use std::rc::Rc;

struct CausalCodec {
    config: Config,
    calls: Rc<RefCell<Vec<Vec<i32>>>>,
}
impl CausalCodec {
    fn new(calls: Rc<RefCell<Vec<Vec<i32>>>>) -> Self {
        Self {
            calls,
            config: Config {
                sample_rate: 24000,
                n_codebooks: 1,
                codebook_size: 100,
                codebook_dim: 1,
                latent_dim: 1,
                hidden_dim: 1,
                n_pre_tfm_layers: 1,
                n_heads: 1,
                sliding_window: 1,
                decoder_dim: 1,
                upsample_rates: [1; 4],
                rms_norm_eps: 0.0,
                rope_theta: 1.0,
            },
        }
    }
}
impl CodecDecoder for CausalCodec {
    fn config(&self) -> &Config {
        &self.config
    }
    fn decode(&mut self, codes: &[i32]) -> Result<Pcm, EngineError> {
        self.calls.borrow_mut().push(codes.to_vec());
        let mut sum = 0i32;
        Ok(Pcm {
            samples: codes
                .iter()
                .map(|v| {
                    sum += v;
                    sum as f32
                })
                .collect(),
            sample_rate: 24000,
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
        Ok(Box::new(IncrementalDecoder::with_context(self, every, hold, context)))
    }
}

#[test]
fn growing_prefix_holds_ranges_and_emits_tail_once() {
    let calls = Rc::new(RefCell::new(Vec::new()));
    let mut codec = CausalCodec::new(calls.clone());
    let codes: Vec<i32> = (1..=8).collect();
    let (got, steps) = stream_codes(&mut codec, &codes, 2, 2, Context::Prefix).unwrap();
    assert_eq!(steps, [0, 2, 2, 2, 2]);
    assert_eq!(got, [1., 3., 6., 10., 15., 21., 28., 36.]);
    assert_eq!(
        *calls.borrow(),
        [
            codes[..4].to_vec(),
            codes[..6].to_vec(),
            codes[..8].to_vec(),
            codes.clone()
        ]
    );
}

#[cfg(feature = "plant")]
#[test]
fn dropping_prefix_context_is_detected_by_causal_codec() {
    let calls = Rc::new(RefCell::new(Vec::new()));
    let mut codec = CausalCodec::new(calls.clone());
    let codes: Vec<i32> = (1..=8).collect();
    let (got, _) = stream_codes(&mut codec, &codes, 2, 2, Context::NewFramesOnly).unwrap();
    assert_ne!(got, [1., 3., 6., 10., 15., 21., 28., 36.]);
    assert!(calls.borrow().iter().any(|input| input.first() != Some(&1)));
}

#[test]
fn no_hold_control_blocks_emit_before_finish_with_full_context() {
    for block in [1, 4] {
        let calls = Rc::new(RefCell::new(Vec::new()));
        let mut codec = CausalCodec::new(calls.clone());
        let codes: Vec<i32> = (1..=8).collect();
        let (got, steps) = stream_codes(&mut codec, &codes, block, 0, Context::Prefix).unwrap();
        assert!(steps[..steps.len() - 1].iter().sum::<usize>() > 0);
        assert_eq!(got, [1., 3., 6., 10., 15., 21., 28., 36.]);
        assert!(calls.borrow().iter().all(|input| input.first() == Some(&1)));
    }
}

#[test]
fn early_probe_rejects_suppressed_output_without_calling_finish() {
    struct Suppressed;
    impl FrameDecoder for Suppressed {
        fn push(&mut self, _frame: &[i32]) -> Result<Option<Vec<f32>>, EngineError> {
            Ok(None)
        }
        fn finish(&mut self) -> Result<Vec<f32>, EngineError> {
            panic!("must not call finish")
        }
        fn frames(&self) -> usize {
            0
        }
    }
    assert!(!early_prefix::emits_before_finish(&mut Suppressed, &[1, 2, 3, 4], 1).unwrap());
    let mut codec = CausalCodec::new(Rc::new(RefCell::new(Vec::new())));
    let mut stream = codec.stream(4, 0);
    assert!(early_prefix::emits_before_finish(stream.as_mut(), &[1, 2, 3, 4, 5], 1).unwrap());
}

#[test]
fn early_probe_propagates_decoder_errors_and_rejects_partial_frames() {
    struct Fails;
    impl FrameDecoder for Fails {
        fn push(&mut self, _frame: &[i32]) -> Result<Option<Vec<f32>>, EngineError> {
            Err(EngineError("planted".into()))
        }
        fn finish(&mut self) -> Result<Vec<f32>, EngineError> {
            panic!("must not finish")
        }
        fn frames(&self) -> usize {
            0
        }
    }
    assert!(early_prefix::emits_before_finish(&mut Fails, &[1, 2], 1).is_err());
    assert!(early_prefix::emits_before_finish(&mut Fails, &[1, 2, 3], 2).is_err());
    assert!(early_prefix::emits_before_finish(&mut Fails, &[1], 0).is_err());
}
