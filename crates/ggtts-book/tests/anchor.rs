//! #1318: a book on an engine that anchors its voice (the latent fake declaring the chunk reference, as VoxCPM2 with
//! no voice) keeps the narrator its first chunk set: stored in the work directory the moment it is set, carried by
//! every later chunk and chapter, and given back on a resume, so a killed render resumes to the same chapters, on
//! both the per-chunk path and the kept-chunk scheduler path. A stored anchor whose chunk is not saved is dropped.

mod common;

use std::path::{Path, PathBuf};

use common::*;
use ggtts_book::anchor::{self, Stored};
use ggtts_book::plan::{plan_book, ChapterPlan, DEFAULT_SEED_ROOT};
use ggtts_book::render::{render_book, render_book_lazy_cancellable, BookRender, ChapterOutcome, ChapterReport};
use ggtts_book::Book;
use ggtts_core::capabilities::Capabilities;
use ggtts_core::engine::{ChunkRequest, DecodeRequest, Engine, EngineError, EngineInfo, Generated, Pcm, UnitFormat};
use ggtts_core::pipeline::{Anchor, DurationJudge};
use ggtts_core::profile::Profile;
use ggtts_core::trace::NullEvents;
use ggtts_fake::latent::LatentFake;
use ggtts_qwen3_tts::PROFILE;

fn dir(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("ggtts-book-anchor-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    d
}

/// The anchored latent fake (a draw is a function of its text, seed and reference, so a resumed chunk draws as the
/// first pass did), failing at the `fail_at`-th generation, as a killed process stops.
struct Killable {
    inner: LatentFake,
    calls: usize,
    fail_at: Option<usize>,
}

impl Killable {
    fn new(anchored: bool, fail_at: Option<usize>) -> Self {
        let inner = if anchored {
            LatentFake::new(1).anchored()
        } else {
            LatentFake::new(1)
        };
        Killable {
            inner,
            calls: 0,
            fail_at,
        }
    }
    fn references(&self) -> &[Option<(Vec<f32>, u32)>] {
        &self.inner.generator.references
    }
}

impl Engine for Killable {
    fn info(&self) -> &EngineInfo {
        self.inner.info()
    }
    fn profile(&self) -> &Profile {
        self.inner.profile()
    }
    fn capabilities(&self) -> Capabilities {
        self.inner.capabilities()
    }
    fn unit_format(&self) -> Option<UnitFormat> {
        self.inner.unit_format()
    }
    fn generate(&mut self, req: &ChunkRequest<'_>) -> Result<Generated, EngineError> {
        let n = self.calls;
        self.calls += 1;
        if self.fail_at == Some(n) {
            return Err(EngineError("killed".into()));
        }
        self.inner.generate(req)
    }
    fn decode(&mut self, req: &DecodeRequest<'_>) -> Result<Pcm, EngineError> {
        self.inner.decode(req)
    }
}

fn book() -> (Book, Vec<ChapterPlan>) {
    let book = Book::read(spoken().bytes()).unwrap();
    let plans = plan_book(&PROFILE, &book, DEFAULT_SEED_ROOT).unwrap();
    (book, plans)
}

/// The per-chunk path (`render_book`) or the kept-chunk scheduler path (lazily planned, `auto`).
fn render(engine: &mut Killable, out: &Path, scheduled: bool) -> Result<Vec<ChapterReport>, String> {
    let (book, plans) = book();
    if !scheduled {
        return render_book(engine, &book, &plans, out);
    }
    let settings = BookRender::for_profile(&PROFILE);
    render_book_lazy_cancellable(
        engine,
        &book,
        &PROFILE,
        &serde_json::Value::Null,
        &serde_json::Value::Null,
        DEFAULT_SEED_ROOT,
        out,
        &settings,
        &mut DurationJudge,
        &mut NullEvents,
        None,
    )
}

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

fn as_pair(a: &Anchor) -> Option<(Vec<f32>, u32)> {
    Some((a.samples.clone(), a.sample_rate))
}

#[test]
fn a_book_keeps_the_narrator_its_first_chunk_set_across_chapters_and_resumes() {
    for scheduled in [false, true] {
        let clean = dir(&format!("clean-{scheduled}"));
        let mut engine = Killable::new(true, None);
        let reports = render(&mut engine, &clean, scheduled).unwrap();
        let expected = chapter_files(&reports);
        let total = engine.calls;
        assert!(
            expected.len() >= 2,
            "the fixture renders several chapters: {expected:?}"
        );

        // Stored the moment it was set and carried by every request after it: the rest of that chapter and every
        // later one. The part title before chapter 1 and chapter 1's own title are too short to take a voice from, so
        // chapter 1's first paragraph sets it.
        let stored = anchor::load(&clean).expect("the anchor is stored");
        let (book, plans) = book();
        let before: usize = book.chapters[..stored.chapter]
            .iter()
            .zip(&plans)
            .filter(|(c, _)| !c.skippable)
            .map(|(_, p)| p.chunks.len())
            .sum();
        let at = before + stored.chunk;
        assert!(
            at >= 2,
            "{scheduled}: the short chunks before it are kept as they are, at {at}"
        );
        let refs = engine.references().to_vec();
        assert!(
            refs[..=at].iter().all(Option::is_none),
            "{scheduled}: the chunks up to the one that sets it are drawn on their own"
        );
        assert!(
            refs[at + 1..].iter().all(|r| *r == as_pair(&stored.anchor)),
            "{scheduled}: every later chunk, in every chapter, carries the stored anchor"
        );
        assert!(
            refs.len() - at >= 4,
            "{scheduled}: several chunks after it, in later chapters"
        );

        // Killed anywhere, a resume gives the same chapters, with the stored anchor given back.
        for kill_at in [0, at, at + 1, at + 2, total - 1] {
            let out = dir(&format!("killed-{scheduled}-{kill_at}"));
            let err = render(&mut Killable::new(true, Some(kill_at)), &out, scheduled).unwrap_err();
            assert!(err.contains("killed"), "{err}");
            assert_eq!(
                anchor::load(&out).is_some(),
                kill_at > at,
                "{scheduled} kill at {kill_at}"
            );
            let mut resumed = Killable::new(true, None);
            let reports = render(&mut resumed, &out, scheduled).unwrap();
            assert_eq!(resumed.calls, total - kill_at, "{scheduled} kill at {kill_at}");
            assert_eq!(chapter_files(&reports), expected, "{scheduled} kill at {kill_at}");
            assert_eq!(
                anchor::load(&out),
                Some(stored.clone()),
                "{scheduled} kill at {kill_at}"
            );
            std::fs::remove_dir_all(&out).ok();
        }

        // A stored anchor whose chunk is not saved is dropped: the chunk sets it again, and the book is the same.
        // Planted here as a kill between the anchor's write and its chunk's would leave it.
        let out = dir(&format!("stale-{scheduled}"));
        assert!(render(&mut Killable::new(true, Some(at)), &out, scheduled).is_err());
        let stale = Stored {
            chapter: stored.chapter,
            chunk: stored.chunk,
            anchor: Anchor {
                samples: vec![0.25; 24_000 * 2],
                sample_rate: 24_000,
            },
        };
        anchor::save(&out, &stale).unwrap();
        let mut resumed = Killable::new(true, None);
        let reports = render(&mut resumed, &out, scheduled).unwrap();
        assert_eq!(
            chapter_files(&reports),
            expected,
            "{scheduled}: a stale anchor is not used"
        );
        assert!(resumed.references().iter().all(|r| *r != as_pair(&stale.anchor)));
        assert_eq!(anchor::load(&out), Some(stored.clone()));
        std::fs::remove_dir_all(&out).ok();
        std::fs::remove_dir_all(&clean).ok();
    }
}

#[test]
fn a_book_on_an_engine_that_does_not_anchor_stores_nothing_and_carries_nothing() {
    let out = dir("plain");
    let mut engine = Killable::new(false, None);
    render(&mut engine, &out, false).unwrap();
    assert!(engine.references().iter().all(Option::is_none));
    assert!(anchor::load(&out).is_none());
    assert!(!out.join(anchor::ANCHOR_JSON).exists());
    std::fs::remove_dir_all(&out).ok();
}
