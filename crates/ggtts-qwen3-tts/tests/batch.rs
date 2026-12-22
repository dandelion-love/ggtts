//! Several chunks in one batched pass (`Talker::generate_batch`) on the tiny fixture (`fixtures/tiny/`: the
//! published v0.0.1 talker cut to one talker layer). A model that small cannot speak; these checks are about tokens.
//!
//! * The exactness control: a chunk alone in a padded batch (one real row, the rest dead) gives the same codes as the
//!   same chunk in the same row of a full batch, at the same seed, in every row, each call on a fresh talker. Rows
//!   never see each other: also with prompts of different lengths, and (with the `plant` feature) with rows that end
//!   on different frames.
//! * Every chunk of a full batch finishes with frames, and the frames streamed per chunk are its codes.
//! * Each chunk's end is reported once, with what the call returns for it, and no frame of it arrives after.
//! * The same batch twice gives the same codes.
//! * A batch the call cannot take is refused before anything is generated.
//! * Chunks refilled through the rows (more chunks than rows) give what each gives alone (with `plant`).
//!
//! ```text
//! eval "$(scripts/tiny_fixture.sh)"
//! cargo test --release -p ggtts-qwen3-tts --features ggml,plant --test batch -- --ignored --nocapture
//! ```
#![cfg(feature = "ggml")]

use std::path::PathBuf;

use ggtts_core::cancel::CancelOutcome;
use ggtts_core::engine::{ChunkRequest, Engine};
use ggtts_qwen3_tts::engine::{Qwen3Tts, Voice};
use ggtts_qwen3_tts::talker::{language_id, BatchChunk, Generation, Sampling, Talker, BATCH_ROWS};
use sha2::{Digest, Sha256};

const FRAMES: i32 = 24;
const SEED: u64 = 20260905;

fn here() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn source(key: &str) -> String {
    let text = std::fs::read_to_string(here().join("fixtures/tiny/SOURCE")).unwrap();
    text.lines()
        .find_map(|l| l.strip_prefix(&format!("{key}=")))
        .unwrap_or_else(|| panic!("fixtures/tiny/SOURCE has no {key}"))
        .trim()
        .to_string()
}

/// The tiny talker, refused unless it is the pinned file.
fn tiny() -> PathBuf {
    let p = PathBuf::from(std::env::var("GGTTS_TINY_TALKER").expect("set GGTTS_TINY_TALKER (scripts/tiny_fixture.sh)"));
    let got: String = Sha256::digest(std::fs::read(&p).unwrap())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    assert_eq!(got, source("CUT_SHA256"), "GGTTS_TINY_TALKER is not the pinned file");
    p
}

fn codec() -> PathBuf {
    let p = PathBuf::from(std::env::var("GGTTS_CODEC").expect("set GGTTS_CODEC (scripts/tiny_fixture.sh)"));
    let got: String = Sha256::digest(std::fs::read(&p).unwrap())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    assert_eq!(got, source("CODEC_SHA256"), "GGTTS_CODEC is not the pinned file");
    p
}

fn texts() -> Vec<String> {
    std::fs::read_to_string(here().join("fixtures/cpu/texts.tsv"))
        .unwrap()
        .lines()
        .filter_map(|l| l.split_once('\t'))
        .map(|(_, t)| t.to_string())
        .take(BATCH_ROWS)
        .collect()
}

fn run(t: &mut Talker, chunks: &[BatchChunk<'_>], rows: usize) -> (Vec<Generation>, Vec<Vec<i32>>) {
    let speaker = t.default_speaker().unwrap();
    let streamed = std::cell::RefCell::new(vec![Vec::new(); chunks.len()]);
    let mut ended: Vec<Option<Generation>> = vec![None; chunks.len()];
    let out = t
        .generate_batch(
            chunks,
            &speaker,
            language_id("chinese").unwrap(),
            FRAMES,
            Sampling::default(),
            rows,
            &mut |i, codes| streamed.borrow_mut()[i].extend_from_slice(codes),
            &mut |i, g| {
                assert!(ended[i].is_none(), "chunk {i}'s end was reported twice");
                assert_eq!(
                    streamed.borrow()[i],
                    g.codes,
                    "chunk {i} ended with codes it did not stream"
                );
                ended[i] = Some(g.clone());
            },
            None,
        )
        .unwrap();
    let CancelOutcome::Completed(g) = out else {
        panic!("not cancelled, yet stopped")
    };
    let streamed = streamed.into_inner();
    for (i, e) in ended.iter().enumerate() {
        assert_eq!(
            e.as_ref(),
            Some(&g[i]),
            "chunk {i}'s reported end is not what the call returned"
        );
        // Frames after the end would make the streamed codes longer than the reported ones.
        assert_eq!(streamed[i], g[i].codes, "chunk {i} streamed a frame after its end");
    }
    (g, streamed)
}

fn chunks(texts: &[String]) -> Vec<BatchChunk<'_>> {
    texts
        .iter()
        .enumerate()
        .map(|(i, t)| BatchChunk {
            text: t,
            instruction: None,
            seed: SEED + i as u64,
        })
        .collect()
}

/// The exactness control in every row. Every call gets a freshly loaded talker from `load`, so nothing a full batch
/// left in the batch caches can carry into the padded single that is compared with it: a planted write into another
/// lane's slots stays green when one talker is reused, and goes red here.
fn exact_in_every_row(load: &dyn Fn() -> Talker, all: &[BatchChunk<'_>]) -> Vec<Generation> {
    assert_eq!(all.len(), BATCH_ROWS);
    let (full, _) = run(&mut load(), all, BATCH_ROWS);
    let ncb = load().config.n_codebooks as usize;
    for (i, g) in full.iter().enumerate() {
        println!("chunk {i}: {} frames, stop {:?}", g.codes.len() / ncb, g.stop);
        assert!(!g.codes.is_empty(), "chunk {i} produced no frames");
    }
    for (k, chunk) in all.iter().enumerate() {
        let mut t = load();
        let speaker = t.default_speaker().unwrap();
        let out = t
            .generate_batch_at(
                std::slice::from_ref(chunk),
                &[k],
                &speaker,
                language_id("chinese").unwrap(),
                FRAMES,
                Sampling::default(),
                BATCH_ROWS,
                &mut |_, _| {},
                &mut |_, _| {},
                None,
            )
            .unwrap();
        let CancelOutcome::Completed(alone) = out else {
            panic!("not cancelled, yet stopped")
        };
        assert_eq!(
            alone[0], full[k],
            "chunk {k} alone in row {k} differs from its row in a full batch"
        );
    }
    let (again, _) = run(&mut load(), all, BATCH_ROWS);
    assert_eq!(again, full, "the same batch twice differs");
    full
}

#[test]
#[ignore = "needs GGTTS_TINY_TALKER (scripts/tiny_fixture.sh)"]
fn a_chunk_alone_in_a_padded_batch_matches_its_row_in_a_full_one() {
    let path = tiny();
    let texts = texts();
    assert_eq!(texts.len(), BATCH_ROWS);
    exact_in_every_row(&|| Talker::load(&path, 4).unwrap(), &chunks(&texts));
}

/// Rows whose prompts differ in length (two carry a style instruction, of different lengths), so each lane's rope
/// positions and cache slots run at their own offsets: a row reading another's position would show here.
#[test]
#[ignore = "needs GGTTS_TINY_TALKER (scripts/tiny_fixture.sh)"]
fn rows_with_prompts_of_different_lengths_keep_their_own_positions() {
    let path = tiny();
    let texts = texts();
    let instructions = [
        None,
        Some("用輕快嘅語氣講"),
        None,
        Some("慢慢講，好似講故事咁，語氣溫柔啲"),
    ];
    let all: Vec<BatchChunk<'_>> = chunks(&texts)
        .into_iter()
        .zip(instructions)
        .map(|(c, instruction)| BatchChunk { instruction, ..c })
        .collect();
    exact_in_every_row(&|| Talker::load(&path, 4).unwrap(), &all);
}

/// Rows that end on different frames, out of index order (a planted end of speech at frame `3 + seed % 8`, alone as
/// in the batch): the live rows after a row goes dead are unchanged, and each end is reported when its row stops,
/// while the longest row is still being drawn.
#[cfg(feature = "plant")]
#[test]
#[ignore = "needs GGTTS_TINY_TALKER (scripts/tiny_fixture.sh)"]
fn rows_that_end_on_different_frames_leave_the_others_unchanged() {
    use ggtts_qwen3_tts::talker::Plant;
    let path = tiny();
    let texts = texts();
    // Seeds permuted so the rows end out of index order (frame 3 + seed % 8, and SEED % 8 is 1): chunk 0 ends on
    // frame 7, chunk 1 on 4, chunk 2 on 6, chunk 3 on 5. Ends fired late, in index order, could not pass the order
    // check below.
    let all: Vec<BatchChunk<'_>> = chunks(&texts)
        .into_iter()
        .zip([3u64, 0, 2, 1])
        .map(|(c, k)| BatchChunk { seed: SEED + k, ..c })
        .collect();
    let load = || Talker::load_planted(&path, 4, Default::default(), Plant::BatchStaggeredEos).unwrap();
    let full = exact_in_every_row(&load, &all);
    let ncb = load().config.n_codebooks as usize;
    let lens: Vec<usize> = full.iter().map(|g| g.codes.len() / ncb).collect();
    assert_eq!(
        lens,
        [7, 4, 6, 5],
        "the planted ends did not land where the seeds put them"
    );
    // Each end arrives as its row stops: in the order of the frames they end on, and while the longest row is still
    // being drawn (its streamed frames short of its final count).
    let longest = (0..lens.len()).max_by_key(|&i| lens[i]).unwrap();
    let mut t = load();
    let speaker = t.default_speaker().unwrap();
    let streamed = std::cell::RefCell::new(vec![0usize; all.len()]);
    let mut order = Vec::new();
    t.generate_batch(
        &all,
        &speaker,
        language_id("chinese").unwrap(),
        FRAMES,
        Sampling::default(),
        BATCH_ROWS,
        &mut |i, _| streamed.borrow_mut()[i] += 1,
        &mut |i, g| {
            let longest_so_far = streamed.borrow()[longest];
            order.push((g.codes.len() / ncb, i, longest_so_far));
        },
        None,
    )
    .unwrap();
    println!("row ends (frames, chunk, longest row's frames by then): {order:?}");
    let got: Vec<usize> = order.iter().map(|&(_, i, _)| i).collect();
    assert_eq!(got, [1, 3, 2, 0], "row ends were not reported as their rows stopped");
    for &(frames, i, by_then) in &order {
        if i != longest {
            assert!(
                by_then < lens[longest],
                "chunk {i} (ended at frame {frames}) was reported after the longest row finished"
            );
        }
    }
}

/// #811: six chunks refilled through four rows, with planted ends at frame `3 + seed % 8` (4 to 9 here), so rows
/// stop on different frames and chunks 4 and 5 start in freed rows while the others are still drawn. Each chunk gives
/// the codes it gives alone in a padded batch, its frames stream under its own index, its end is reported once with
/// what the call returns, and a later chunk's first frame arrives while an earlier chunk is still live.
#[cfg(feature = "plant")]
#[test]
#[ignore = "needs GGTTS_TINY_TALKER (scripts/tiny_fixture.sh)"]
fn refilled_chunks_give_what_each_gives_alone() {
    use ggtts_qwen3_tts::talker::Plant;
    let path = tiny();
    let texts: Vec<String> = std::fs::read_to_string(here().join("fixtures/cpu/texts.tsv"))
        .unwrap()
        .lines()
        .filter_map(|l| l.split_once('\t'))
        .map(|(_, t)| t.to_string())
        .take(6)
        .collect();
    assert_eq!(texts.len(), 6);
    let all = chunks(&texts);
    let load = || Talker::load_planted(&path, 4, Default::default(), Plant::BatchStaggeredEos).unwrap();
    let mut t = load();
    let ncb = t.config.n_codebooks as usize;
    let speaker = t.default_speaker().unwrap();
    let streamed = std::cell::RefCell::new(vec![Vec::new(); all.len()]);
    let events = std::cell::RefCell::new(Vec::new());
    let mut ended: Vec<Option<Generation>> = vec![None; all.len()];
    let out = t
        .generate_refilled(
            &all,
            &speaker,
            language_id("chinese").unwrap(),
            FRAMES,
            Sampling::default(),
            BATCH_ROWS,
            &mut |i, codes| {
                streamed.borrow_mut()[i].extend_from_slice(codes);
                events.borrow_mut().push(("frame", i));
            },
            &mut |i, g| {
                assert!(ended[i].is_none(), "chunk {i}'s end was reported twice");
                assert_eq!(
                    streamed.borrow()[i],
                    g.codes,
                    "chunk {i} ended with codes it did not stream"
                );
                ended[i] = Some(g.clone());
                events.borrow_mut().push(("end", i));
            },
            None,
        )
        .unwrap();
    let CancelOutcome::Completed(got) = out else {
        panic!("not cancelled, yet stopped")
    };
    assert_eq!(got.len(), all.len());
    let lens: Vec<usize> = got.iter().map(|g| g.codes.len() / ncb).collect();
    println!("refilled frames per chunk: {lens:?}");
    assert_eq!(
        lens,
        [4, 5, 6, 7, 8, 9],
        "the planted ends did not land where the seeds put them"
    );
    for (i, g) in got.iter().enumerate() {
        assert_eq!(
            ended[i].as_ref(),
            Some(g),
            "chunk {i}'s reported end is not what the call returned"
        );
        assert_eq!(
            streamed.borrow()[i],
            g.codes,
            "chunk {i} streamed a frame after its end"
        );
    }
    // Four physical rows stay allocated. Refill gives four passes at occupancy 4,
    // three at occupancy 3, six at occupancy 2 and two at occupancy 1.
    let times = t.take_component_times();
    if ggtts_qwen3_tts::timers::ENABLED {
        let times = times.unwrap();
        let bins = times.batch_by_live_rows.unwrap();
        let expected = [2, 6, 3, 4];
        assert_eq!(std::array::from_fn(|i| bins[i].talker_steps), expected);
        assert_eq!(std::array::from_fn(|i| bins[i].code_predictor_calls), expected);
        assert_eq!(times.talker_steps, expected.iter().sum::<u64>());
        assert_eq!(times.code_predictor_calls, times.talker_steps);
        assert_eq!(
            times.talker_step_ns,
            bins.iter().map(|b| b.talker_step_ns).sum::<u128>()
        );
        assert_eq!(
            times.code_predictor_ns,
            bins.iter().map(|b| b.code_predictor_ns).sum::<u128>()
        );
        assert!(times.code_predictor_prefill_ns.is_some());
    } else {
        assert_eq!(times, None);
    }
    // Chunk 4 starts in chunk 0's row while chunk 3 is still drawn.
    let events = events.into_inner();
    let first4 = events.iter().position(|&e| e == ("frame", 4)).unwrap();
    let end3 = events.iter().position(|&e| e == ("end", 3)).unwrap();
    assert!(first4 < end3, "chunk 4 did not start until chunk 3 ended: {events:?}");
    for (k, chunk) in all.iter().enumerate() {
        let mut t = load();
        let out = t
            .generate_batch_at(
                std::slice::from_ref(chunk),
                &[0],
                &speaker,
                language_id("chinese").unwrap(),
                FRAMES,
                Sampling::default(),
                BATCH_ROWS,
                &mut |_, _| {},
                &mut |_, _| {},
                None,
            )
            .unwrap();
        let CancelOutcome::Completed(alone) = out else {
            panic!("not cancelled, yet stopped")
        };
        assert_eq!(alone[0], got[k], "chunk {k} refilled differs from chunk {k} alone");
    }
}

#[test]
#[ignore = "needs GGTTS_TINY_TALKER (scripts/tiny_fixture.sh)"]
fn a_batch_it_cannot_take_is_refused() {
    let mut t = Talker::load(&tiny(), 4).unwrap();
    let texts = texts();
    let speaker = t.default_speaker().unwrap();
    let lang = language_id("chinese").unwrap();
    let all = chunks(&texts);
    let mut refused = |c: &[BatchChunk<'_>], rows: usize| {
        t.generate_batch(
            c,
            &speaker,
            lang,
            FRAMES,
            Sampling::default(),
            rows,
            &mut |_, _| {},
            &mut |_, _| {},
            None,
        )
        .err()
        .unwrap_or_else(|| panic!("{} chunks in {rows} rows were not refused", c.len()))
        .0
    };
    println!("{}", refused(&[], BATCH_ROWS));
    println!("{}", refused(&all, 2));
    println!("{}", refused(&all, 17));
    let e = t
        .generate_batch_at(
            &all[..2],
            &[1, 1],
            &speaker,
            lang,
            FRAMES,
            Sampling::default(),
            BATCH_ROWS,
            &mut |_, _| {},
            &mut |_, _| {},
            None,
        )
        .unwrap_err()
        .0;
    println!("{e}");
    assert!(e.contains("distinct rows"), "{e}");
}

#[test]
#[ignore = "needs GGTTS_TINY_TALKER and GGTTS_CODEC (scripts/tiny_fixture.sh)"]
fn the_engine_batches_four_chunks_and_refuses_a_steered_one() {
    let voice = Voice {
        max_frames: FRAMES,
        ..Default::default()
    };
    let mut e = Qwen3Tts::load(&tiny(), &codec(), 4, voice).unwrap();
    let h = Talker::load(&tiny(), 1).unwrap().config.hidden_size as usize;
    let texts = texts();
    let reqs: Vec<ChunkRequest<'_>> = texts
        .iter()
        .enumerate()
        .map(|(i, t)| ChunkRequest {
            text: t,
            seed: SEED + i as u64,
            chunk: i as u32,
            draw: 0,
            instruction: None,
            steer: None,
            reference: None,
        })
        .collect();
    let split = e.split().unwrap();
    assert_eq!(split.generator.batch_rows(), BATCH_ROWS);
    let frames = std::cell::RefCell::new(vec![0usize; reqs.len()]);
    let mut ends = vec![0usize; reqs.len()];
    let out = split
        .generator
        .generate_batch(
            &reqs,
            None,
            &mut |i, f| {
                assert_eq!(f.len(), 16);
                frames.borrow_mut()[i] += 1;
            },
            &mut |i, g| {
                ends[i] += 1;
                assert_eq!(
                    g.expect_codes().frames.len(),
                    frames.borrow()[i] * 16,
                    "chunk {i} ended before its frames"
                );
            },
        )
        .unwrap();
    let frames = frames.into_inner();
    assert_eq!(ends, vec![1; reqs.len()], "each chunk's end is reported once");
    let CancelOutcome::Completed(gs) = out else {
        panic!("not cancelled, yet stopped")
    };
    assert_eq!(gs.len(), reqs.len());
    for (i, g) in gs.iter().enumerate() {
        assert_eq!(
            g.expect_codes().frames.len(),
            frames[i] * 16,
            "chunk {i}'s streamed frames are not its codes"
        );
        assert!(frames[i] > 0, "chunk {i} produced no frames");
    }
    let v = vec![0.0f32; h];
    let file = ggtts_core::steer::write_safetensors(&[("talker.layer.0", v.as_slice())]);
    let steer = ggtts_core::steer::SteerFile::parse(&file)
        .unwrap()
        .select(None, 1.0)
        .unwrap();
    let mut steered = reqs.clone();
    steered[1].steer = Some(&steer);
    let e = split
        .generator
        .generate_batch(&steered, None, &mut |_, _| {}, &mut |_, _| {})
        .unwrap_err();
    println!("{}", e.0);
    assert!(e.0.contains("request 1 is steered"), "{}", e.0);
}

/// A voice that drafts speculative codebooks is not batched: it reports one row, and a batch asked of it is refused.
#[test]
#[ignore = "needs GGTTS_TINY_TALKER and GGTTS_CODEC (scripts/tiny_fixture.sh)"]
fn a_speculative_voice_is_not_batched() {
    let voice = Voice {
        max_frames: FRAMES,
        speculate: 2,
        ..Default::default()
    };
    let mut e = Qwen3Tts::load(&tiny(), &codec(), 4, voice).unwrap();
    let texts = texts();
    let reqs: Vec<ChunkRequest<'_>> = texts
        .iter()
        .take(2)
        .enumerate()
        .map(|(i, t)| ChunkRequest {
            text: t,
            seed: SEED + i as u64,
            chunk: i as u32,
            draw: 0,
            instruction: None,
            steer: None,
            reference: None,
        })
        .collect();
    let split = e.split().unwrap();
    assert_eq!(split.generator.batch_rows(), 1);
    let err = split
        .generator
        .generate_batch(&reqs, None, &mut |_, _| {}, &mut |_, _| {})
        .unwrap_err();
    println!("{}", err.0);
    assert!(err.0.contains("speculative codebooks"), "{}", err.0);
}

/// A single request runs on a graph of one row (#672: a live read draws its first chunks alone as passes of one row,
/// costed at one row's step). On the tiny model its codes on one row are the same as the chunk's in row 0 of the
/// padded four-row graph and as the plain one-chunk draw (`Talker::generate`).
#[test]
#[ignore = "needs GGTTS_TINY_TALKER (scripts/tiny_fixture.sh)"]
fn a_single_request_runs_on_one_row() {
    assert_eq!(ggtts_qwen3_tts::batch_graph_rows(1, BATCH_ROWS), 1);
    assert_eq!(ggtts_qwen3_tts::batch_graph_rows(2, BATCH_ROWS), BATCH_ROWS);
    let path = tiny();
    let texts = texts();
    let all = chunks(&texts);
    for chunk in &all {
        let (one, _) = run(&mut Talker::load(&path, 4).unwrap(), std::slice::from_ref(chunk), 1);
        let (padded, _) = run(
            &mut Talker::load(&path, 4).unwrap(),
            std::slice::from_ref(chunk),
            BATCH_ROWS,
        );
        let mut t = Talker::load(&path, 4).unwrap();
        let speaker = t.default_speaker().unwrap();
        let solo = t
            .generate(
                chunk.text,
                None,
                &speaker,
                language_id("chinese").unwrap(),
                chunk.seed,
                FRAMES,
                Sampling::default(),
            )
            .unwrap();
        assert!(!one[0].codes.is_empty());
        assert_eq!(one[0], padded[0], "one row against row 0 of the padded graph");
        assert_eq!(one[0].codes, solo.codes, "one row against the plain one-chunk draw");
    }
}
