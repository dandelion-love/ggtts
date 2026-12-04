//! An early-output assertion only; it deliberately does not run later pushes or finish.
use ggtts_core::engine::EngineError;
use ggtts_qwen3_tts::stream::FrameDecoder;

pub fn emits_before_finish(
    stream: &mut dyn FrameDecoder,
    codes: &[i32],
    codebooks: usize,
) -> Result<bool, EngineError> {
    if codebooks == 0 || codes.len() % codebooks != 0 {
        return Err(EngineError("invalid frame-major codes".into()));
    }
    for frame in codes.chunks_exact(codebooks) {
        if stream.push(frame)?.is_some_and(|pcm| !pcm.is_empty()) {
            return Ok(true);
        }
    }
    Ok(false)
}
