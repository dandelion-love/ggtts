//! Story 3, AC1: the walking skeleton. A fixture book rendered end to end through the fake engine: chapters,
//! seeds, manifests, resume, one FLAC per chapter. No model is needed.

mod common;

use std::path::{Path, PathBuf};

use common::*;
use ggtts_book::manifest::{Manifest, MANIFEST_FILE};
use ggtts_book::plan::{plan_book, DEFAULT_SEED_ROOT};
use ggtts_book::render::{render_book, ChapterOutcome, ChapterReport};
use ggtts_book::Book;
use ggtts_core::engine::{ChunkRequest, Engine, EngineError, EngineInfo, Generated, Pcm};
use ggtts_core::profile::Profile;
use ggtts_fake::FakeEngine;
use ggtts_qwen3_tts::PROFILE;

fn dir(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("ggtts-book-render-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    d
}

/// The fake engine, counting generate calls and failing at the `fail_at`-th one (counted from 0), as a killed
/// process would stop.
///
/// Each chunk is rendered by a fresh fake engine, so a chunk's audio does not depend on what was rendered before it in
/// the same process. `ggtts-fake` alone keeps history (its output alternates with the number of texts it has seen),
/// which made a resume compare equal only at even kill points (review finding 212-A). Resuming to identical chapters
/// holds for an engine without such history; the docs say so.
struct Counting {
    shown: FakeEngine,
    pending: Option<FakeEngine>,
    calls: usize,
    fail_at: Option<usize>,
    /// Every request's (text, seed), in order.
    requests: Vec<(String, u64)>,
}

impl Counting {
    fn new(fail_at: Option<usize>) -> Self {
        Counting {
            shown: FakeEngine::default(),
            pending: None,
            calls: 0,
            fail_at,
            requests: Vec::new(),
        }
    }
}

impl Engine for Counting {
    fn info(&self) -> &EngineInfo {
        self.shown.info()
    }
    fn profile(&self) -> &Profile {
        self.shown.profile()
    }
    fn generate(&mut self, req: &ChunkRequest<'_>) -> Result<Generated, EngineError> {
        let n = self.calls;
        self.calls += 1;
        self.requests.push((req.text.to_string(), req.seed));
        if self.fail_at == Some(n) {
            return Err(EngineError("killed".into()));
        }
        let mut fresh = FakeEngine::default();
        let generated = fresh.generate(req)?;
        self.pending = Some(fresh);
        Ok(generated)
    }
    fn decode(&mut self, req: &ggtts_core::engine::DecodeRequest<'_>) -> Result<Pcm, EngineError> {
        self.pending.take().expect("decode follows generate").decode(req)
    }
}

fn render(engine: &mut dyn Engine, out: &Path) -> Result<Vec<ChapterReport>, String> {
    let book = Book::read(nested().bytes()).unwrap();
    let plans = plan_book(&PROFILE, &book, DEFAULT_SEED_ROOT).unwrap();
    render_book(engine, &book, &plans, out)
}

/// Each written chapter's id and the SHA-256 of its FLAC's bytes.
fn chapter_files(reports: &[ChapterReport]) -> Vec<(String, String)> {
    use ggtts_core::seed::{hex, sha256};
    reports
        .iter()
        .filter_map(|r| match &r.outcome {
            ChapterOutcome::Written { file, .. } => Some((r.id.clone(), hex(&sha256(&std::fs::read(file).unwrap())))),
            ChapterOutcome::Skipped { .. } => None,
        })
        .collect()
}

fn total_chunks() -> usize {
    let book = Book::read(nested().bytes()).unwrap();
    let plans = plan_book(&PROFILE, &book, DEFAULT_SEED_ROOT).unwrap();
    book.chapters
        .iter()
        .zip(&plans)
        .filter(|(c, _)| !c.skippable)
        .map(|(_, p)| p.chunks.len())
        .sum()
}

/// The skeleton: every chapter that is not front or back matter becomes one FLAC that decodes, with a manifest
/// whose every chunk is done; front and back matter is left out and says why.
#[test]
fn a_book_renders_end_to_end_through_the_fake_engine() {
    let out = dir("skeleton");
    let mut engine = Counting::new(None);
    let reports = render(&mut engine, &out).unwrap();
    let written: Vec<&str> = reports
        .iter()
        .filter(|r| matches!(r.outcome, ChapterOutcome::Written { .. }))
        .map(|r| r.id.as_str())
        .collect();
    assert_eq!(written, ["part1", "ch1", "ch2a", "part2", "part2#c3", "part2#c4"]);
    let skipped: Vec<(&str, &str)> = reports
        .iter()
        .filter_map(|r| match &r.outcome {
            ChapterOutcome::Skipped { reason } => Some((r.id.as_str(), reason.as_str())),
            ChapterOutcome::Written { .. } => None,
        })
        .collect();
    assert_eq!(
        skipped,
        [
            ("titlepage", "epub:type titlepage"),
            ("copyright", "epub:type copyright-page"),
            ("nav", "epub:type toc"),
            ("colophon", "epub:type colophon")
        ]
    );
    // One engine for the whole book, one generate per chunk.
    assert_eq!(engine.calls, total_chunks());
    for r in &reports {
        if let ChapterOutcome::Written {
            file,
            rendered,
            resumed,
            refused,
            ..
        } = &r.outcome
        {
            assert_eq!(*resumed, 0);
            assert!(refused.is_none());
            assert!(!rendered.is_empty());
            let mut flac = claxon::FlacReader::open(file).unwrap();
            assert_eq!(flac.streaminfo().channels, 1);
            let n = flac.samples().count();
            assert!(n > 0, "{} is empty", file.display());
            let stem = file.file_stem().unwrap().to_string_lossy().into_owned();
            let book = Book::read(nested().bytes()).unwrap();
            let plans = plan_book(&PROFILE, &book, DEFAULT_SEED_ROOT).unwrap();
            let plan = plans.iter().find(|p| p.chapter_id == r.id).unwrap();
            let m = Manifest::load(&out.join(&stem), plan).unwrap();
            assert!(m.done.iter().all(Option::is_some), "{} not finished", r.id);
            assert!(out.join(&stem).join(MANIFEST_FILE).exists());
        }
    }
    std::fs::remove_dir_all(&out).ok();
}

/// The same book and seed root give byte-identical chapters.
#[test]
fn the_same_seed_root_gives_identical_chapters() {
    let (a, b) = (dir("same-a"), dir("same-b"));
    let first = chapter_files(&render(&mut Counting::new(None), &a).unwrap());
    let second = chapter_files(&render(&mut Counting::new(None), &b).unwrap());
    assert_eq!(first.len(), 6);
    assert_eq!(first, second);
    std::fs::remove_dir_all(&a).ok();
    std::fs::remove_dir_all(&b).ok();
}

/// The engine is asked for every spoken chunk, in reading order, at exactly its planned first-draw seed; another seed
/// root changes every seed it is asked for. (The fake engine's tone does not depend on the seed, so this is checked
/// at the request, not in the audio.)
#[test]
fn the_planned_seed_reaches_the_engine() {
    let book = Book::read(nested().bytes()).unwrap();
    for (root, name) in [(DEFAULT_SEED_ROOT, "seed-a"), ("another root", "seed-b")] {
        let out = dir(name);
        let plans = plan_book(&PROFILE, &book, root).unwrap();
        let mut engine = Counting::new(None);
        render_book(&mut engine, &book, &plans, &out).unwrap();
        let expected: Vec<(String, u64)> = book
            .chapters
            .iter()
            .zip(&plans)
            .filter(|(c, _)| !c.skippable)
            .flat_map(|(_, p)| p.chunks.iter().map(|c| (c.text.clone(), u64::from(c.seed))))
            .collect();
        assert_eq!(engine.requests, expected, "seed root {root}");
        std::fs::remove_dir_all(&out).ok();
    }
    let a = plan_book(&PROFILE, &book, DEFAULT_SEED_ROOT).unwrap();
    let b = plan_book(&PROFILE, &book, "another root").unwrap();
    let seeds = |plans: &[ggtts_book::plan::ChapterPlan]| -> Vec<u32> {
        plans.iter().flat_map(|p| p.chunks.iter().map(|c| c.seed)).collect()
    };
    assert!(seeds(&a).iter().zip(seeds(&b)).all(|(x, y)| *x != y));
}

/// A render killed partway resumes, renders only what was left, and ends byte-identical to an uninterrupted one, at
/// every kill point: the first chunk, odd and even points, either side of the middle, and the last chunk.
#[test]
fn a_killed_render_resumes_to_the_same_chapters() {
    let clean = dir("clean");
    let expected = chapter_files(&render(&mut Counting::new(None), &clean).unwrap());
    let total = total_chunks();
    assert!(total >= 6, "the fixture should have several chunks, has {total}");

    for kill_at in [0, 1, 2, 3, total / 2 - 1, total / 2, total / 2 + 1, total - 1] {
        let out = dir(&format!("killed-{kill_at}"));
        let err = render(&mut Counting::new(Some(kill_at)), &out).unwrap_err();
        assert!(err.contains("killed"), "{err}");

        let mut engine = Counting::new(None);
        let reports = render(&mut engine, &out).unwrap();
        // Exactly the chunks the killed run did not finish: a resume that renders a finished chunk again fails here.
        assert_eq!(engine.calls, total - kill_at, "kill at {kill_at}");
        let resumed: usize = reports
            .iter()
            .map(|r| match &r.outcome {
                ChapterOutcome::Written { resumed, .. } => *resumed,
                ChapterOutcome::Skipped { .. } => 0,
            })
            .sum();
        assert_eq!(resumed, kill_at, "kill at {kill_at}");
        assert_eq!(chapter_files(&reports), expected, "kill at {kill_at}");
        std::fs::remove_dir_all(&out).ok();
    }
    std::fs::remove_dir_all(&clean).ok();
}

/// A chunk rendered alone (a fresh engine, nothing rendered before it) is the same file as that chunk rendered in a
/// full run, for every chunk of a chapter.
#[test]
fn a_chunk_rendered_alone_equals_it_in_a_full_run() {
    let clean = dir("alone");
    render(&mut Counting::new(None), &clean).unwrap();
    let book = Book::read(nested().bytes()).unwrap();
    let plans = plan_book(&PROFILE, &book, DEFAULT_SEED_ROOT).unwrap();
    let (i, plan) = book
        .chapters
        .iter()
        .zip(&plans)
        .enumerate()
        .find(|(_, (c, _))| c.id == "ch1")
        .map(|(i, (_, p))| (i, p))
        .unwrap();
    let stem = ggtts_book::render::chapter_stem(i, &book.chapters[i]);
    for index in (0..plan.chunks.len()).rev() {
        let mut engine = Counting::new(None);
        let opts = ggtts_book::render::BookRender::for_profile(engine.profile()).opts;
        let mut hooks = ggtts_core::hooks::Hooks::new();
        let mut events = ggtts_core::trace::NullEvents;
        let mut obs = ggtts_core::pipeline::Observers::new(&mut events, &mut hooks);
        let alone = ggtts_book::render::render_chunk(&mut engine, plan, index, &opts, &mut obs)
            .unwrap()
            .bytes;
        let in_run = std::fs::read(clean.join(&stem).join(ggtts_book::manifest::chunk_file(index))).unwrap();
        assert!(
            alone == in_run,
            "chunk {index} rendered alone differs from the full run"
        );
    }
    std::fs::remove_dir_all(&clean).ok();
}

#[test]
fn cancelled_offline_render_resumes_completed_chunks() {
    use ggtts_book::render::{render_book_judged_cancellable, BookRender};
    use ggtts_core::cancel::{CancelOutcome, CancelSignal};
    use ggtts_core::pipeline::DurationJudge;
    use ggtts_core::trace::NullEvents;
    struct CancelAfterOne {
        inner: Counting,
        calls: usize,
    }
    impl Engine for CancelAfterOne {
        fn info(&self) -> &EngineInfo {
            self.inner.info()
        }
        fn profile(&self) -> &Profile {
            self.inner.profile()
        }
        fn generate(&mut self, req: &ChunkRequest<'_>) -> Result<Generated, EngineError> {
            self.inner.generate(req)
        }
        fn supports_cancellation(&self) -> bool {
            true
        }
        fn generate_cancellable(
            &mut self,
            req: &ChunkRequest<'_>,
            signal: &CancelSignal,
        ) -> Result<CancelOutcome<Generated>, EngineError> {
            if self.calls == 1 {
                signal.cancel();
                return Ok(CancelOutcome::Stopped);
            }
            self.calls += 1;
            self.inner.generate(req).map(CancelOutcome::Completed)
        }
        fn decode(&mut self, req: &ggtts_core::engine::DecodeRequest<'_>) -> Result<Pcm, EngineError> {
            self.inner.decode(req)
        }
    }
    let out = dir("cancellable-resume");
    let book = Book::read(nested().bytes()).unwrap();
    let plans = plan_book(&PROFILE, &book, DEFAULT_SEED_ROOT).unwrap();
    let signal = CancelSignal::new();
    let mut engine = CancelAfterOne {
        inner: Counting::new(None),
        calls: 0,
    };
    let settings = BookRender::for_profile(&PROFILE);
    let stopped = render_book_judged_cancellable(
        &mut engine,
        &book,
        &plans,
        &out,
        &settings,
        &mut DurationJudge,
        &mut NullEvents,
        Some(&signal),
    );
    assert!(stopped.is_err());
    assert!(signal.is_cancelled());
    let resumed = render_book(&mut Counting::new(None), &book, &plans, &out).unwrap();
    assert!(resumed
        .iter()
        .any(|r| matches!(&r.outcome, ChapterOutcome::Written { resumed, .. } if *resumed > 0)));
    std::fs::remove_dir_all(out).unwrap();
}

#[test]
fn lazy_chapter_planning_preserves_audio_and_resume() {
    use ggtts_book::render::{render_book_lazy_cancellable, BookRender};
    use ggtts_core::pipeline::DurationJudge;
    use ggtts_core::trace::NullEvents;
    let book = Book::read(nested().bytes()).unwrap();
    let eager_dir = dir("lazy-eager");
    let lazy_dir = dir("lazy-resume");
    let eager = render(&mut Counting::new(None), &eager_dir).unwrap();
    let settings = BookRender::for_profile(&PROFILE);
    let run = |engine: &mut Counting| {
        render_book_lazy_cancellable(
            engine,
            &book,
            &PROFILE,
            &serde_json::Value::Null,
            &serde_json::Value::Null,
            DEFAULT_SEED_ROOT,
            &lazy_dir,
            &settings,
            &mut DurationJudge,
            &mut NullEvents,
            None,
        )
    };
    assert!(run(&mut Counting::new(Some(1))).is_err());
    // The marker names the whole intended book even when an early chapter fails.
    assert!(ggtts_book::export::export(&lazy_dir, &lazy_dir.join("partial.flac")).is_err());
    let resumed = run(&mut Counting::new(None)).unwrap();
    assert!(resumed.iter().any(|r| matches!(&r.outcome,
        ChapterOutcome::Written { resumed, .. } if *resumed > 0)));
    assert_eq!(chapter_files(&eager), chapter_files(&resumed));
    std::fs::remove_dir_all(eager_dir).unwrap();
    std::fs::remove_dir_all(lazy_dir).unwrap();
}

#[test]
fn lazy_render_refuses_tracing_before_creating_output() {
    use ggtts_book::render::{render_book_lazy_cancellable, BookRender};
    use ggtts_core::pipeline::DurationJudge;
    use ggtts_core::trace::Recorder;
    let book = Book::read(nested().bytes()).unwrap();
    let out = dir("lazy-trace-refusal");
    let result = render_book_lazy_cancellable(
        &mut Counting::new(None),
        &book,
        &PROFILE,
        &serde_json::Value::Null,
        &serde_json::Value::Null,
        DEFAULT_SEED_ROOT,
        &out,
        &BookRender::for_profile(&PROFILE),
        &mut DurationJudge,
        &mut Recorder::new(1),
        None,
    );
    assert!(result.unwrap_err().contains("tracing"));
    assert!(!out.exists());
}

#[test]
fn lazy_render_refuses_inexact_scheduler_before_creating_output() {
    use ggtts_book::render::{render_book_lazy_cancellable, BookRender};
    use ggtts_core::pipeline::DurationJudge;
    use ggtts_core::trace::NullEvents;
    let book = Book::read(nested().bytes()).unwrap();
    let out = dir("lazy-batch-refusal");
    let mut settings = BookRender::for_profile(&PROFILE);
    settings.opts.scheduler = "batched".into();
    let result = render_book_lazy_cancellable(
        &mut Counting::new(None),
        &book,
        &PROFILE,
        &serde_json::Value::Null,
        &serde_json::Value::Null,
        DEFAULT_SEED_ROOT,
        &out,
        &settings,
        &mut DurationJudge,
        &mut NullEvents,
        None,
    );
    assert!(result.unwrap_err().contains("exact schedulers"));
    assert!(!out.exists());
}

/// A work directory rendered under one seed root, then rendered again under another (a reader whose narrator was
/// rolled again, or exported a second time with other settings): the second run does not refuse the work it finds or
/// keep any chunk drawn under the old root. It renders every chunk again at the new root's seeds and ends with the
/// chapters a fresh render under that root gives, whether the first run finished or stopped partway.
#[test]
fn another_seed_root_over_an_existing_work_directory_renders_again() {
    use ggtts_book::render::{render_book_lazy_cancellable, BookRender};
    use ggtts_core::pipeline::DurationJudge;
    use ggtts_core::trace::NullEvents;
    let book = Book::read(nested().bytes()).unwrap();
    let settings = BookRender::for_profile(&PROFILE);
    let run = |engine: &mut Counting, root: &str, out: &Path| {
        render_book_lazy_cancellable(
            engine,
            &book,
            &PROFILE,
            &serde_json::Value::Null,
            &serde_json::Value::Null,
            root,
            out,
            &settings,
            &mut DurationJudge,
            &mut NullEvents,
            None,
        )
    };
    let fresh_dir = dir("root-fresh");
    let mut fresh_engine = Counting::new(None);
    let fresh = chapter_files(&run(&mut fresh_engine, "another root", &fresh_dir).unwrap());
    let total = fresh_engine.calls;
    assert_eq!(total, total_chunks());

    for first_run_stops_at in [None, Some(total / 2)] {
        let out = dir(&format!("root-change-{first_run_stops_at:?}"));
        let first = run(&mut Counting::new(first_run_stops_at), DEFAULT_SEED_ROOT, &out);
        assert_eq!(first.is_err(), first_run_stops_at.is_some());
        let mut engine = Counting::new(None);
        let again = run(&mut engine, "another root", &out).unwrap();
        // Every chunk is drawn again, at the new root's seeds, in reading order.
        assert_eq!(engine.calls, total, "first run stopped at {first_run_stops_at:?}");
        assert_eq!(
            engine.requests, fresh_engine.requests,
            "first run stopped at {first_run_stops_at:?}"
        );
        let resumed: usize = again
            .iter()
            .map(|r| match &r.outcome {
                ChapterOutcome::Written { resumed, .. } => *resumed,
                ChapterOutcome::Skipped { .. } => 0,
            })
            .sum();
        assert_eq!(resumed, 0, "no chunk drawn under the old root is kept");
        assert_eq!(chapter_files(&again), fresh);
        // And back again: the old root's chapters come back exactly, from the same directory.
        let back = run(&mut Counting::new(None), DEFAULT_SEED_ROOT, &out).unwrap();
        let default_dir = dir(&format!("root-default-{first_run_stops_at:?}"));
        let default = chapter_files(&run(&mut Counting::new(None), DEFAULT_SEED_ROOT, &default_dir).unwrap());
        assert_eq!(chapter_files(&back), default);
        std::fs::remove_dir_all(&out).ok();
        std::fs::remove_dir_all(&default_dir).ok();
    }
    std::fs::remove_dir_all(&fresh_dir).ok();
}
