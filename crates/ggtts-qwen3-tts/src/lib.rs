//! The Qwen3-TTS engine.
//!
//! Always present: the engine's protocol profile, [`PROFILE`], the numbers the story path renders Qwen3-TTS output
//! with. They are the reference implementation's `story-v1` defaults, and the pipeline cases in `fixtures/pipeline/`
//! were recorded with them.
//!
//! With the `ggml` feature: the model over ggml, ported from qwen3-tts.cpp at `16bb5af` op for op, so that on the
//! CPU backend its outputs are bit-identical to the reference's. Each module names the reference file and lines it
//! follows. [`codec::Decoder`] turns codec tokens into samples, and [`stream::IncrementalDecoder`] does it frame by
//! frame as the codes arrive.

use ggtts_core::profile::Profile;

#[cfg(feature = "ggml")]
pub mod codec;
#[cfg(feature = "ggml")]
pub mod cpu;
#[cfg(feature = "ggml")]
pub mod decoder_thread;
#[cfg(feature = "ggml")]
pub mod engine;
pub mod fixtures;
#[cfg(feature = "ggml")]
pub mod gguf;
pub mod instruct;
#[cfg(all(feature = "litert", unix))]
pub mod litert;
#[cfg(feature = "ggml")]
pub mod long_chunks;
#[cfg(feature = "ggml")]
pub mod native_logging;
pub mod opencl;
#[cfg(feature = "ggml")]
pub mod stream;
#[cfg(feature = "ggml")]
pub mod talker;
pub mod timers;
pub mod tokenizer;

/// The cost model a live batched read is planned against (#672,
/// [`Profile::stream_rate`](ggtts_core::profile::Profile::stream_rate)), fitted to a Galaxy Z Fold5 running the 1.7B
/// model at the default settings (`docs/android/knowledge/research/cost-model.md`). A faster device or model only
/// finds the plan cautious: its early pieces are shorter than it needs.
///
/// What each constant was fitted from; `crates/ggtts-core/tests/cost_model_fit.rs` checks the fit, and the frame terms
/// against 24 held-out texts.
pub const BATCH_STREAM_RATE: ggtts_core::planning::StreamRate = ggtts_core::planning::StreamRate {
    // CLI frame counts of the device ladder's six sizes on a Galaxy Tab S9 (frames follow the model and seed, not the
    // device).
    edge_frames: 16.0,
    frames_per_char: 3.5,
    // The codec's frame: 12.5 frames a second.
    frame_s: 0.08,
    // The 15-character line split into one and two chunks over five seeds on the Fold5: the edge silence the trim
    // keeps.
    kept_edge_s: 0.48,
    // Folded into the edge frames.
    chunk_s: 0.0,
    // One row: the whole frame (talker, code predictor and decode), refitted in #1003 from the Fold5's one-row bench
    // (`bench1-phone-onerow`: about 85 ms a frame in a read's first round, 111 to 121 ms warm) and the app's one-chunk
    // 19-character read at RTF 1.25. The earlier 61 ms was the talker step alone. 85 ms is the early figure; the warm
    // one is what plans are also scored at (`ggtts_core::planning::PESSIMISM`, 1.4 times as long).
    // Batched: Fold5 CLI step times, two rows 110 to 117 ms, four rows about 139 ms. Checked against whole-frame
    // timings in #1003 and kept: `batch_bench` on the Fold5 times a four-row pass at 164 ms a step and a padded single
    // at 156 ms in its first round, but costing passes at those (pass 153 ms + 2.7 ms a row) predicts the app ladder's
    // RTF 11 to 47% high (mean 28%) and the 15-character line's first audio at 5.9 s against 4.8 s, where these
    // constants fit the app within 14% (mean 8%). The app's batched read runs faster than the bench. A pass was costed
    // 90 + 12 ms a live row (114 ms at two, 138 ms at four) until #1022, below; a padded graph steps every row, so its
    // last live row is costed at a pass step.
    solo_step_s: 0.085,
    // Refitted in #1022 on the Fold5's own live reads of the 24 `hk-sizes.json` texts (two cold runs, 186 piece
    // arrivals from the engine log), cross-validated by holding out a third of the texts at a time: 102 ms a pass step
    // + 6 ms a live row, + 0.48 ms a step for each frame the live rows have already made. The 90 + 12 ms pass came from
    // the old app ladder and predicted these arrivals 8% early on average, and early for 52% of pieces by more than 10%;
    // its later pieces came a median 1.27 times later after the first than predicted. Held out, the refit is within
    // 8 to 12% (median) and 19 to 29% (90th percentile) per fold; see `docs/android/knowledge/research/cost-model.md`.
    // The one-row step is not refitted, and the context term does not apply to it: no read in those runs drew a
    // chunk alone. Fitted on one run and checked on the other, the context term came out at 0.29 and 0.69 ms.
    pass_step_s: 0.102,
    row_step_s: 0.006,
    kv_step_s: 0.00048,
};

/// A live batched read's most hold at a clause mark between its chunks, and at a sentence or paragraph end, on top of
/// the pause, in seconds (#1003; [`Profile::hold_clause_s`](ggtts_core::profile::Profile::hold_clause_s)). A lone
/// piece runs at about RTF 1.1 to 1.25 on a Galaxy Z Fold5, so a read owes some silence; these caps spend it where a
/// listener expects a pause.
pub const BATCH_HOLDS: (f64, f64) = (0.4, 0.8);

/// The rows of the graph a batch of `requests` steps on, for an engine whose batches have `rows` rows: one for a single
/// request, so it costs one row's step, else `rows` (#672). A padded graph steps every row, so a single request on
/// four rows would cost a pass. Batches of two or three keep the padded graph, so their codes are unchanged.
pub fn batch_graph_rows(requests: usize, rows: usize) -> usize {
    if requests == 1 {
        1
    } else {
        rows
    }
}

/// `story-v1/qwen3-tts`: the story path's numbers for Qwen3-TTS (render spec sections 1 to 7).
///
/// Every number is part of the protocol. Changing one is a new protocol version, with a changed set of pipeline
/// cases.
pub const PROFILE: Profile = Profile {
    name: "story-v1/qwen3-tts",
    protocol: "story-v1",
    story_ceiling: 45,
    passage_ceiling: 26,
    min_chunk_chars: 4,
    // ASCII punctuation, quotes and `……` are not split points.
    split_marks: &['，', '。', '、', '；', '：', '！', '？'],
    unmarked_joiner: '，',
    // The 1.7B merges whole sentences up to the ceiling, as it always has.
    split_at_sentence_end: false,
    sentence_end_marks: &['。', '！', '？'],
    first_chunk_ceiling: 0,
    balance_rows: 0,
    balance_opening: 0,
    stream_rate: ggtts_core::planning::StreamRate::UNKNOWN,
    // Zero: every chunk is its first draw, defects and all.
    redraw: 0,
    edge_s: 0.12,
    top_db: 40.0,
    runaway_spc: 0.60,
    silent_spc: 0.07,
    pauses: &[
        ("，", 0.20),
        ("、", 0.16),
        ("：", 0.30),
        ("；", 0.32),
        ("。", 0.48),
        ("！", 0.48),
        ("？", 0.50),
    ],
    default_pause_s: 0.18,
    para_extra_s: 0.45,
    // Set with the stream rate where the voice batches ([`BATCH_HOLDS`]).
    hold_clause_s: 0.0,
    hold_sentence_s: 0.0,
    objectives: ggtts_core::planning::Objectives::DEFAULT,
    target_rms_db: -20.0,
    level_floor: 1e-3,
    clip: 0.999,
};

/// `story-v1/qwen3-tts-0b6`: the 0.6B's chunking. It is [`PROFILE`] with every sentence end closing its chunk: the
/// 0.6B skips words far more often than the 1.7B when several short sentences share one chunk. The ceiling stays
/// 45 until the skip-rate measurement on the published 0.6B sets it.
pub const PROFILE_0B6: Profile = Profile {
    name: "story-v1/qwen3-tts-0b6",
    split_at_sentence_end: true,
    ..PROFILE
};

/// The GGUF header key that names a talker's model size, as Qwen-TTS Studio's converter writes it: `1b7` or `0b6`.
pub const MODEL_SIZE_KEY: &str = "qwen3-tts.model_size";

/// The chunking profile of a talker whose header declares `model_size`: [`PROFILE_0B6`] for `0b6`, and [`PROFILE`]
/// for `1b7` and for anything else, so a header without the key renders exactly as before.
pub fn profile_for(model_size: &str) -> Profile {
    match model_size {
        "0b6" => PROFILE_0B6,
        _ => PROFILE,
    }
}

/// The chunking profile of the talker GGUF at `path`, read from its header alone (no tensor is loaded), so a front
/// end can plan before it loads the model. A path of `/proc/self/fd/<n>` reads through that descriptor.
pub fn profile_of_file(path: &std::path::Path) -> std::io::Result<Profile> {
    let header = ggtts_core::gguf_meta::header(path)?;
    let size = header
        .kv
        .iter()
        .find(|kv| kv.key == MODEL_SIZE_KEY)
        .and_then(|kv| kv.as_str().map(str::to_string))
        .unwrap_or_default();
    Ok(profile_for(&size))
}

#[cfg(test)]
mod tests {
    use super::*;
    use ggtts_core::text::chunk;

    #[test]
    fn merge_keeps_the_first_clause_mark() {
        let got = chunk(&PROFILE, "今日好熱。我哋去游水！", PROFILE.story_ceiling).unwrap();
        assert_eq!(got, vec![("今日好熱。我哋去游水".to_string(), "！".to_string())]);
    }

    #[test]
    fn the_profile_follows_the_declared_model_size() {
        assert_eq!(profile_for("1b7"), PROFILE);
        assert_eq!(profile_for(""), PROFILE);
        assert_eq!(profile_for("0b6"), PROFILE_0B6);
        assert_ne!(PROFILE_0B6, PROFILE);
        // Only the chunking differs.
        assert_eq!(
            Profile {
                name: PROFILE.name,
                split_at_sentence_end: false,
                ..PROFILE_0B6
            },
            PROFILE
        );
    }

    /// A GGUF of one string key and no tensors: just enough header for [`profile_of_file`].
    fn header_only(dir: &std::path::Path, name: &str, kv: Option<(&str, &str)>) -> std::path::PathBuf {
        let mut b = b"GGUF".to_vec();
        b.extend_from_slice(&3u32.to_le_bytes());
        b.extend_from_slice(&0u64.to_le_bytes());
        b.extend_from_slice(&(kv.is_some() as u64).to_le_bytes());
        if let Some((k, v)) = kv {
            {
                let s = k;
                b.extend_from_slice(&(s.len() as u64).to_le_bytes());
                b.extend_from_slice(s.as_bytes());
            }
            b.extend_from_slice(&8u32.to_le_bytes());
            b.extend_from_slice(&(v.len() as u64).to_le_bytes());
            b.extend_from_slice(v.as_bytes());
        }
        let p = dir.join(name);
        std::fs::write(&p, b).unwrap();
        p
    }

    #[test]
    fn a_model_given_by_path_takes_the_profile_its_header_declares() {
        let dir = std::env::temp_dir().join(format!("ggtts-618-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let small = header_only(&dir, "small.gguf", Some((MODEL_SIZE_KEY, "0b6")));
        let large = header_only(&dir, "large.gguf", Some((MODEL_SIZE_KEY, "1b7")));
        let none = header_only(&dir, "none.gguf", None);
        assert_eq!(profile_of_file(&small).unwrap(), PROFILE_0B6);
        assert_eq!(profile_of_file(&large).unwrap(), PROFILE);
        assert_eq!(profile_of_file(&none).unwrap(), PROFILE);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn pause_table_reads_by_mark() {
        assert_eq!(PROFILE.pause_s("。"), 0.48);
        assert_eq!(PROFILE.pause_s("！"), 0.48);
        assert_eq!(PROFILE.pause_s("？"), 0.50);
        assert_eq!(PROFILE.pause_s(""), 0.18);
        assert_eq!(PROFILE.pause_s("."), 0.18);
    }
}
