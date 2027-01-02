//! The chapter model: a book's metadata and its chapters in reading order.

use std::collections::hash_map::Entry;
use std::collections::{HashMap, HashSet};
use std::path::Path;

use ggtts_core::seed::{hex, sha256};
use serde_json::{json, Value};

use crate::archive::{Archive, Limits};
use crate::error::BookError;
use crate::package::{check_drm, container, package, Pointer};
use crate::toc::{self, TocSource};
use crate::xhtml::{extract, Block, Item};

/// The structural types that mark front or back matter a listener usually skips.
pub const SKIPPABLE_TYPES: &[&str] = &[
    "cover",
    "titlepage",
    "title-page",
    "halftitlepage",
    "copyright-page",
    "copyright",
    "toc",
    "contents",
    "loi",
    "lot",
    "index",
    "colophon",
    "imprint",
    "errata",
    "landmarks",
    "page-list",
];

/// A book read for speaking.
#[derive(Debug, Clone, PartialEq)]
pub struct Book {
    /// The package's unique identifier (`dc:identifier` named by `unique-identifier`), if it has one.
    pub identifier: Option<String>,
    /// The SHA-256 of the package document's bytes, lower-case hex: the book's id when it has no identifier.
    pub package_sha256: String,
    pub title: String,
    pub authors: Vec<String>,
    pub language: Option<String>,
    /// Where the chapters came from.
    pub toc_source: TocSource,
    pub chapters: Vec<Chapter>,
    /// The chapter where the book says its body starts, after any cover and contents: its `bodymatter` landmark, else
    /// its guide's `text` or `start`. Null where it says nothing.
    pub start: Option<usize>,
    /// Things that were odd but not fatal: a table-of-contents entry that points nowhere, say.
    pub warnings: Vec<String>,
}

/// One chapter, in reading order.
#[derive(Debug, Clone, PartialEq)]
pub struct Chapter {
    /// Stable across reads of the same book: the spine item's id, plus `#fragment` when the chapter starts inside
    /// a file.
    pub id: String,
    /// The table of contents' title, else the chapter's first heading, else empty.
    pub title: String,
    /// 0 for a top-level table-of-contents entry, 1 for its children, and so on.
    pub depth: usize,
    /// Front or back matter: kept, but marked so a renderer can leave it out.
    pub skippable: bool,
    /// Why it is skippable, for example `epub:type copyright-page` or `spine linear=no`.
    pub skip_reason: Option<String>,
    /// The content files the chapter reads from, in spine order.
    pub files: Vec<String>,
    pub blocks: Vec<Block>,
}

impl Book {
    /// The id the seed key uses: the package's unique identifier, else `sha256:` and the package document's hash.
    pub fn book_id(&self) -> String {
        match &self.identifier {
            Some(id) => id.clone(),
            None => format!("sha256:{}", self.package_sha256),
        }
    }

    /// Read an EPUB file.
    pub fn open(path: &Path) -> Result<Book, BookError> {
        let bytes = std::fs::read(path).map_err(|e| BookError::Io(format!("{}: {e}", path.display())))?;
        Book::read(bytes)
    }

    /// Read an EPUB from its bytes, under the default [`Limits`].
    ///
    /// The checks run in this order: zip, DRM, `container.xml`, the package, the spine, then the content.
    pub fn read(bytes: Vec<u8>) -> Result<Book, BookError> {
        Book::read_with_limits(bytes, Limits::default())
    }

    /// [`read`](Self::read) under the given resource limits: per entry, for the whole book, and nesting depth.
    pub fn read_with_limits(bytes: Vec<u8>, limits: Limits) -> Result<Book, BookError> {
        let mut zip = Archive::new(bytes, limits)?;
        let read = Book::read_archive(&mut zip);
        // A document whose expanded text ran past the budget is refused as the budget refusal, whichever document
        // it was and however its caller reported the parse error.
        if zip.over_budget {
            return Err(BookError::BookTooLarge {
                limit: limits.book_bytes,
            });
        }
        read
    }

    fn read_archive(zip: &mut Archive) -> Result<Book, BookError> {
        check_drm(zip)?;
        let opf_path = container(zip)?;
        let opf = zip.read(&opf_path)?.unwrap_or_default();
        let pkg = package(&opf_path, &opf, zip)?;
        let mut warnings = Vec::new();

        struct SpineFile {
            idref: String,
            path: String,
            linear: bool,
            is_nav: bool,
        }
        let mut spine = Vec::new();
        let mut seen: HashSet<String> = HashSet::new();
        for r in &pkg.spine {
            let item = pkg
                .manifest
                .iter()
                .find(|m| m.id == r.idref)
                .ok_or_else(|| BookError::MissingSpineItem {
                    idref: r.idref.clone(),
                    href: None,
                })?;
            let path = item
                .path
                .clone()
                .filter(|p| zip.has(p))
                .ok_or_else(|| BookError::MissingSpineItem {
                    idref: r.idref.clone(),
                    href: Some(item.path.clone().unwrap_or_else(|| item.href.clone())),
                })?;
            if !seen.insert(path.clone()) {
                // One file is read once: a spine that lists it again (through another manifest id) would otherwise
                // read and speak it again, and many such items inflate a small zip into a huge book.
                warnings.push(format!(
                    "spine item {:?} names {path}, which the spine already lists; read once",
                    r.idref
                ));
                continue;
            }
            spine.push(SpineFile {
                idref: r.idref.clone(),
                path,
                linear: r.linear,
                is_nav: item.properties.iter().any(|p| p == "nav"),
            });
        }

        let toc = toc::load(zip, &pkg, &mut warnings)?;
        let in_spine: HashSet<&str> = spine.iter().map(|s| s.path.as_str()).collect();
        let mut starts: HashMap<(String, Option<String>), usize> = HashMap::new();
        for (i, entry) in toc.entries.iter().enumerate() {
            let key = (entry.file.clone(), entry.fragment.clone());
            if !in_spine.contains(entry.file.as_str()) {
                warnings.push(format!(
                    "table of contents entry {:?} points at {}, which is not in the spine",
                    entry.title, entry.file
                ));
            } else if let Entry::Vacant(slot) = starts.entry(key) {
                slot.insert(i);
            } else {
                warnings.push(format!(
                    "table of contents entry {:?} points at the same place as an earlier entry",
                    entry.title
                ));
            }
        }
        let pointers: Vec<&Pointer> = toc.landmarks.iter().chain(pkg.guide.iter()).collect();

        let mut chapters: Vec<Chapter> = Vec::new();
        let mut from_toc: Vec<Option<usize>> = Vec::new();
        let mut opened: HashSet<usize> = HashSet::new();
        let body = body_start(&toc.landmarks, &["bodymatter"]).or_else(|| body_start(&pkg.guide, &["text", "start"]));
        // The body is reached in the files read so far; the first block from there says which chapter it is in.
        let mut reached = false;
        let mut start: Option<usize> = None;
        for sf in &spine {
            let bytes = zip.read(&sf.path)?.unwrap_or_default();
            let root = zip.parse(&bytes).map_err(|reason| BookError::Content {
                file: sf.path.clone(),
                reason,
            })?;
            let doc = extract(&root);
            let own = skip_reason(&doc.start_types, &pointers, &sf.path, None, sf.linear, sf.is_nav);
            let file_start = starts.get(&(sf.path.clone(), None)).copied();
            let every_file = toc.source == TocSource::Spine;
            if file_start.is_some() || every_file || chapters.is_empty() || own.is_some() {
                // A file the table of contents names starts a chapter. So does the first file, and an unnamed file
                // that is itself front or back matter. Any other unnamed file continues the chapter before it: the
                // second half of a chapter split across two files. With no table of contents, every file is a
                // chapter.
                chapters.push(new_chapter(&toc.entries, file_start, sf.idref.clone(), own));
                from_toc.push(file_start);
                opened.extend(file_start);
            }
            reached |= body.is_some_and(|p| p.file == sf.path && p.fragment.is_none());
            for item in doc.items {
                match item {
                    Item::Anchor { id, types } => {
                        reached |=
                            body.is_some_and(|p| p.file == sf.path && p.fragment.as_deref() == Some(id.as_str()));
                        let Some(&entry) = starts.get(&(sf.path.clone(), Some(id.clone()))) else {
                            continue;
                        };
                        let reason = skip_reason(&types, &pointers, &sf.path, Some(&id), sf.linear, false);
                        chapters.push(new_chapter(
                            &toc.entries,
                            Some(entry),
                            format!("{}#{id}", sf.idref),
                            reason,
                        ));
                        from_toc.push(Some(entry));
                        opened.insert(entry);
                    }
                    Item::Block(block) => {
                        if reached && start.is_none() {
                            start = Some(chapters.len() - 1);
                        }
                        let current = chapters.last_mut().expect("a chapter is open before any block");
                        current.blocks.push(block);
                    }
                }
                let current = chapters.last_mut().expect("a chapter is open");
                if current.files.last() != Some(&sf.path) {
                    current.files.push(sf.path.clone());
                }
            }
            let current = chapters.last_mut().expect("a chapter is open");
            if current.files.last() != Some(&sf.path) {
                current.files.push(sf.path.clone());
            }
        }

        for (i, entry) in toc.entries.iter().enumerate() {
            if starts.values().any(|&s| s == i) && !opened.contains(&i) {
                warnings.push(format!(
                    "table of contents entry {:?} points at #{} in {}, which that file does not have",
                    entry.title,
                    entry.fragment.as_deref().unwrap_or(""),
                    entry.file
                ));
            }
        }
        // A chapter with no text is left out, so the chapters after it move up. The start has text.
        let start = start.map(|at| chapters[..at].iter().filter(|c| !c.blocks.is_empty()).count());
        let mut kept = Vec::new();
        for (mut chapter, entry) in chapters.into_iter().zip(from_toc) {
            if chapter.blocks.is_empty() {
                if let Some(i) = entry {
                    warnings.push(format!(
                        "table of contents entry {:?} has no text of its own before the next chapter starts",
                        toc.entries[i].title
                    ));
                }
                continue;
            }
            if chapter.title.is_empty() {
                if let Some(Block::Heading { text, .. }) =
                    chapter.blocks.iter().find(|b| matches!(b, Block::Heading { .. }))
                {
                    chapter.title = text.clone();
                }
            }
            kept.push(chapter);
        }

        Ok(Book {
            identifier: pkg.identifier,
            package_sha256: hex(&sha256(&opf)),
            title: pkg.title,
            authors: pkg.authors,
            language: pkg.language,
            toc_source: toc.source,
            chapters: kept,
            start,
            warnings,
        })
    }

    /// The chapter model as JSON, the shape `ggtts-book inspect` prints.
    pub fn to_json(&self) -> Value {
        json!({
            "format": crate::CHAPTERS_FORMAT,
            "book_id": self.book_id(),
            "identifier": self.identifier,
            "title": self.title,
            "authors": self.authors,
            "language": self.language,
            "toc_source": self.toc_source.as_str(),
            "start": self.start,
            "chapters": self.chapters.iter().enumerate().map(|(i, c)| json!({
                "index": i,
                "id": c.id,
                "title": c.title,
                "depth": c.depth,
                "skippable": c.skippable,
                "skip_reason": c.skip_reason,
                "files": c.files,
                "blocks": c.blocks.iter().map(|b| match b {
                    Block::Heading { level, text } => json!({"kind": "heading", "level": level, "text": text}),
                    Block::Paragraph { text } => json!({"kind": "paragraph", "text": text}),
                }).collect::<Vec<_>>(),
            })).collect::<Vec<_>>(),
            "warnings": self.warnings,
        })
    }
}

fn new_chapter(entries: &[toc::Entry], entry: Option<usize>, id: String, reason: Option<String>) -> Chapter {
    let (title, depth) = entry
        .map(|i| (entries[i].title.clone(), entries[i].depth))
        .unwrap_or_default();
    Chapter {
        id,
        title,
        depth,
        skippable: reason.is_some(),
        skip_reason: reason,
        files: Vec::new(),
        blocks: Vec::new(),
    }
}

/// The first of `pointers` that names one of `types`.
fn body_start<'a>(pointers: &'a [Pointer], types: &[&str]) -> Option<&'a Pointer> {
    pointers
        .iter()
        .find(|p| p.types.iter().any(|t| types.contains(&t.as_str())))
}

/// The first reason a chapter starting here is front or back matter, or `None`.
fn skip_reason(
    types: &[String],
    pointers: &[&Pointer],
    file: &str,
    fragment: Option<&str>,
    linear: bool,
    is_nav: bool,
) -> Option<String> {
    if let Some(t) = types.iter().find(|t| SKIPPABLE_TYPES.contains(&t.as_str())) {
        return Some(format!("epub:type {t}"));
    }
    for p in pointers
        .iter()
        .filter(|p| p.file == file && p.fragment.as_deref() == fragment)
    {
        if let Some(t) = p.types.iter().find(|t| SKIPPABLE_TYPES.contains(&t.as_str())) {
            return Some(format!("{} {t}", p.source));
        }
    }
    if is_nav {
        return Some("the navigation document".to_string());
    }
    if !linear {
        return Some("spine linear=no".to_string());
    }
    None
}
