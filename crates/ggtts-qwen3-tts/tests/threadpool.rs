//! The persistent CPU threadpool (#593, `load.cpu_threadpool` `persistent`).
//!
//! * The CPU code this build loads offers the threadpool's functions through its registry: on arm64 Android that is
//!   the CPU variant loaded at run time, so running this test on a phone checks the variant build.
//! * A pool's size is fixed when it is made: zero and more than ggml's 512 threads are refused, a second request keeps
//!   the first pool, and a compute asking for more threads than the pool has runs on the pool's and gives the same
//!   result as one thread without a pool.
//! * On the tiny fixture, the codes (alone and in a batch) and the decoded samples are the same with the pool as
//!   without, at the same seed.
//!
//! ```text
//! cargo test --release -p ggtts-qwen3-tts --features ggml --test threadpool
//! eval "$(scripts/tiny_fixture.sh)"
//! cargo test --release -p ggtts-qwen3-tts --features ggml --test threadpool -- --ignored --nocapture
//! ```
#![cfg(feature = "ggml")]

use std::path::PathBuf;

use ggtts_core::cancel::CancelOutcome;
use ggtts_ggml_sys as g;
use ggtts_qwen3_tts::codec::Decoder;
use ggtts_qwen3_tts::cpu::{Cpu, Meta};
use ggtts_qwen3_tts::talker::{language_id, BatchChunk, Sampling, Talker, BATCH_ROWS};
use sha2::{Digest, Sha256};

#[test]
fn the_cpu_code_offers_the_threadpool() {
    // SAFETY: registry lookups only.
    unsafe { g::threadpool_available() }.expect("the CPU backend's registry offers the threadpool functions");
    // SAFETY: as above; the pool is freed on drop with nothing attached.
    let pool = unsafe { g::ThreadPool::new(2) }.unwrap();
    assert_eq!(pool.threads(), 2);
}

#[test]
fn a_pool_of_no_threads_or_more_than_ggml_allows_is_refused() {
    for n in [0, -1, 513] {
        // SAFETY: refused before any registry call.
        let e = unsafe { g::ThreadPool::new(n) }
            .err()
            .unwrap_or_else(|| panic!("{n} threads were accepted"));
        assert!(e.contains(&n.to_string()), "{n}: {e}");
    }
}

/// A 64x64 by 64x8 product on `cpu`'s scheduler, with the threads it asks for now.
fn product(cpu: &Cpu) -> Vec<f32> {
    let a: Vec<f32> = (0..64 * 64).map(|i| ((i * 7919) % 97) as f32 / 97.0 - 0.5).collect();
    let b: Vec<f32> = (0..64 * 8).map(|i| ((i * 104729) % 89) as f32 / 89.0 - 0.5).collect();
    let mut meta = Meta::new(16);
    // SAFETY: the context and graph live until the compute's result is read; the scheduler is `cpu`'s.
    unsafe {
        let ctx = meta.context();
        let ta = g::ggml_new_tensor_2d(ctx, g::GGML_TYPE_F32, 64, 64);
        let tb = g::ggml_new_tensor_2d(ctx, g::GGML_TYPE_F32, 64, 8);
        let tc = g::ggml_mul_mat(ctx, ta, tb);
        g::ggml_set_input(ta);
        g::ggml_set_input(tb);
        g::ggml_set_output(tc);
        let gf = g::ggml_new_graph_custom(ctx, 16, false);
        g::ggml_build_forward_expand(gf, tc);
        g::ggml_backend_sched_reset(cpu.sched);
        assert!(g::ggml_backend_sched_alloc_graph(cpu.sched, gf));
        g::ggml_backend_tensor_set(ta, a.as_ptr().cast(), 0, a.len() * 4);
        g::ggml_backend_tensor_set(tb, b.as_ptr().cast(), 0, b.len() * 4);
        cpu.cap_threads();
        assert_eq!(
            g::ggml_backend_sched_graph_compute(cpu.sched, gf),
            g::GGML_STATUS_SUCCESS
        );
        let mut out = vec![0f32; 64 * 8];
        g::ggml_backend_tensor_get(tc, out.as_mut_ptr().cast(), 0, out.len() * 4);
        g::ggml_free(ctx);
        out
    }
}

#[test]
fn a_pool_never_grows_and_a_compute_asking_for_more_runs_on_it() {
    let alone = product(&Cpu::new(1, 64).unwrap());
    let mut cpu = Cpu::new(2, 64).unwrap();
    cpu.set_persistent_pool(true).unwrap();
    assert_eq!(cpu.pool_threads(), Some(2));
    assert_eq!(product(&cpu), alone, "two threads on the pool");
    // More threads asked for after the pool is made: the pool keeps its two, and the compute runs on them.
    cpu.threads = 4;
    cpu.set_persistent_pool(true).unwrap();
    assert_eq!(cpu.pool_threads(), Some(2), "the pool grew");
    assert_eq!(product(&cpu), alone, "four threads asked of a pool of two");
    // Off again: a disposable pool per compute, as before.
    cpu.set_persistent_pool(false).unwrap();
    assert_eq!(cpu.pool_threads(), None);
    assert_eq!(product(&cpu), alone, "after the pool is detached");
}

fn here() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn pinned(var: &str, key: &str) -> PathBuf {
    let p = PathBuf::from(std::env::var(var).unwrap_or_else(|_| panic!("set {var} (scripts/tiny_fixture.sh)")));
    let text = std::fs::read_to_string(here().join("fixtures/tiny/SOURCE")).unwrap();
    let want = text
        .lines()
        .find_map(|l| l.strip_prefix(&format!("{key}=")))
        .unwrap_or_else(|| panic!("fixtures/tiny/SOURCE has no {key}"))
        .trim()
        .to_string();
    let got: String = Sha256::digest(std::fs::read(&p).unwrap())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    assert_eq!(got, want, "{var} is not the pinned file");
    p
}

const TEXTS: [&str; BATCH_ROWS] = ["你好。", "今日天氣好好。", "我哋一齊去飲茶啦。", "多謝晒。"];
const SEED: u64 = 20260905;
const FRAMES: i32 = 24;

/// The codes of [`TEXTS`] one at a time and then as one batch, and the first chunk decoded, on a fresh talker and
/// decoder with the pool on or off.
fn render(pool: bool, threads: i32) -> (Vec<Vec<i32>>, Vec<Vec<i32>>, Vec<f32>) {
    let mut t = Talker::load(&pinned("GGTTS_TINY_TALKER", "CUT_SHA256"), threads).unwrap();
    t.set_persistent_pool(pool).unwrap();
    assert_eq!(t.pool_threads(), pool.then_some(threads));
    let speaker = t.default_speaker().unwrap();
    let lang = language_id("zh").unwrap();
    let alone: Vec<Vec<i32>> = TEXTS
        .iter()
        .enumerate()
        .map(|(i, text)| {
            t.generate(text, None, &speaker, lang, SEED + i as u64, FRAMES, Sampling::default())
                .unwrap()
                .codes
        })
        .collect();
    let chunks: Vec<BatchChunk<'_>> = TEXTS
        .iter()
        .enumerate()
        .map(|(i, text)| BatchChunk {
            text,
            instruction: None,
            seed: SEED + i as u64,
        })
        .collect();
    let out = t
        .generate_batch(
            &chunks,
            &speaker,
            lang,
            FRAMES,
            Sampling::default(),
            BATCH_ROWS,
            &mut |_, _| {},
            &mut |_, _| {},
            None,
        )
        .unwrap();
    let CancelOutcome::Completed(gs) = out else {
        panic!("not cancelled, yet stopped")
    };
    let batched = gs.into_iter().map(|g| g.codes).collect();
    let mut d = Decoder::load(&pinned("GGTTS_CODEC", "CODEC_SHA256"), threads).unwrap();
    d.set_persistent_pool(pool).unwrap();
    let pcm = d.decode(&alone[0]).unwrap().samples;
    (alone, batched, pcm)
}

#[test]
#[ignore = "needs GGTTS_TINY_TALKER and GGTTS_CODEC (scripts/tiny_fixture.sh)"]
fn the_pool_changes_no_code_and_no_sample() {
    for threads in [1, 4] {
        let (alone, batched, pcm) = render(false, threads);
        assert!(alone.iter().all(|c| !c.is_empty()), "{threads}: a chunk with no frames");
        let (alone_p, batched_p, pcm_p) = render(true, threads);
        assert_eq!(alone_p, alone, "{threads} threads: codes one at a time");
        assert_eq!(batched_p, batched, "{threads} threads: codes in a batch");
        assert_eq!(pcm_p, pcm, "{threads} threads: decoded samples");
        println!(
            "{threads} threads: {} chunks, {} samples, the same with the pool",
            alone.len(),
            pcm.len()
        );
    }
}
