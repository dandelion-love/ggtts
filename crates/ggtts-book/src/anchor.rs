//! The book's voice anchor, kept in its work directory so later chapters and a resumed render keep the narrator.
//!
//! On an engine that anchors a read ([`ggtts_core::pipeline::anchors`]: VoxCPM2 with no voice), the first chunk of
//! the book long enough sets the anchor ([`ggtts_core::pipeline::anchor_of`]). It is stored the moment it is set, as
//! `anchor.f32` (the samples, little-endian f32, exactly as the pipeline used them) and `anchor.json` (the rate, the
//! sample count, their SHA-256, and the chapter and chunk that set it), written in that order, each atomically. Every
//! chapter from that one on is given it ([`ggtts_core::pipeline::RenderOptions::anchor_clip`]).
//!
//! A stored anchor is used only while the chunk that set it is still saved under its chapter's plan: when that chunk
//! is to be rendered again (a new plan, a refused manifest, a kill before it was saved), the anchor is dropped and the
//! chunk sets a new one. Chapters before the one that set it are drawn as they were, unanchored.
//!
//! A book can instead be given its narrator (`render.anchor_clip`, such as the one a reader kept for the book). The
//! clip is then stored as the anchor from the first chapter on, `anchor.json` names its hash as `given`, and no chunk
//! sets one. A render with no clip drops an anchor that was given, so the book anchors on its own chunk again; the clip's
//! hash is in every chapter's render identity ([`crate::render::render_identity`]), so each chapter drawn under another
//! clip, or none, is drawn again.

use std::path::{Path, PathBuf};

use ggtts_core::pipeline::Anchor;
use sha2::{Digest, Sha256};

/// The anchor's metadata file in the book's work directory.
pub const ANCHOR_JSON: &str = "anchor.json";
/// The anchor's samples in the book's work directory.
pub const ANCHOR_SAMPLES: &str = "anchor.f32";

/// A stored anchor and where it came from.
#[derive(Debug, Clone, PartialEq)]
pub struct Stored {
    /// The chapter's index in the book.
    pub chapter: usize,
    /// The chunk's index in that chapter's plan.
    pub chunk: usize,
    pub anchor: Anchor,
    /// The SHA-256 of the given clip's samples when the book was given its narrator, rather than a chunk setting it.
    pub given: Option<String>,
}

impl Stored {
    /// The anchor for a book given `anchor` as its narrator: every chapter from the first takes it.
    pub fn given(anchor: Anchor) -> Self {
        let given = Some(sha256(&bytes_of(&anchor.samples)));
        Self {
            chapter: 0,
            chunk: 0,
            anchor,
            given,
        }
    }
}

fn bytes_of(samples: &[f32]) -> Vec<u8> {
    samples.iter().flat_map(|x| x.to_le_bytes()).collect()
}

fn sha256(bytes: &[u8]) -> String {
    Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect()
}

fn write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let tmp: PathBuf = path.with_extension("tmp");
    std::fs::write(&tmp, bytes)?;
    std::fs::rename(&tmp, path)
}

/// Store `stored` in `out`: the samples first, then the metadata that names their hash, so a kill between the two
/// leaves no metadata that matches.
pub fn save(out: &Path, stored: &Stored) -> Result<(), String> {
    let bytes = bytes_of(&stored.anchor.samples);
    let meta = serde_json::json!({
        "format": "ggtts-book-anchor/1",
        "chapter": stored.chapter,
        "chunk": stored.chunk,
        "sample_rate": stored.anchor.sample_rate,
        "samples": stored.anchor.samples.len(),
        "sha256": sha256(&bytes),
        "given": stored.given,
    });
    write_atomic(&out.join(ANCHOR_SAMPLES), &bytes).map_err(|e| format!("{ANCHOR_SAMPLES}: {e}"))?;
    write_atomic(&out.join(ANCHOR_JSON), meta.to_string().as_bytes()).map_err(|e| format!("{ANCHOR_JSON}: {e}"))
}

/// The anchor stored in `out`, if both files are there and agree; anything else is no anchor.
pub fn load(out: &Path) -> Option<Stored> {
    let meta: serde_json::Value = serde_json::from_slice(&std::fs::read(out.join(ANCHOR_JSON)).ok()?).ok()?;
    if meta["format"] != "ggtts-book-anchor/1" {
        return None;
    }
    let bytes = std::fs::read(out.join(ANCHOR_SAMPLES)).ok()?;
    let n = usize::try_from(meta["samples"].as_u64()?).ok()?;
    if bytes.len() != n * 4 || meta["sha256"].as_str()? != sha256(&bytes) {
        return None;
    }
    let samples = bytes
        .chunks_exact(4)
        .map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]]))
        .collect();
    Some(Stored {
        chapter: usize::try_from(meta["chapter"].as_u64()?).ok()?,
        chunk: usize::try_from(meta["chunk"].as_u64()?).ok()?,
        anchor: Anchor {
            samples,
            sample_rate: u32::try_from(meta["sample_rate"].as_u64()?).ok()?,
        },
        given: meta["given"].as_str().map(str::to_string),
    })
}

/// Remove a stored anchor from `out`.
pub fn discard(out: &Path) -> Result<(), String> {
    for name in [ANCHOR_JSON, ANCHOR_SAMPLES] {
        match std::fs::remove_file(out.join(name)) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(format!("{name}: {e}")),
        }
    }
    Ok(())
}
