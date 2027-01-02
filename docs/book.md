# EPUB books and offline export

The Android and Windows readers use the native book library for EPUB playback and offline export.
[Choose a format and destination](journeys/export.md) to make a FLAC or chaptered M4B. The standalone
book executable has been removed.

Android renders in app-private storage and copies the finished file into the selected folder. A notification
shows background progress. **Continue export** reopens the most recent unfinished job with its book,
language, format and destination. See the [Android export implementation](../apps/flutter/lib/android_book_export.dart).

On Windows, choose **Export audiobook** in the menu (⋮) beside the title, an EPUB and a new output file.
The app retains a work directory beside the output so a cancelled or interrupted
render can resume. Completed work is reused only when its recorded input,
language and model identity match. A render interrupted before all chapters finish cannot be
exported until it is resumed. A work directory made by another build of ggtts is
rendered again from the start, because the recorded model identity includes the build. Render and
export hold an exclusive work-directory lock while they run. Export publishes a
new file without replacing an existing one. It uses a hard link. Where the system refuses one, as Android
does, it claims the name and renames the file over it. M4B output includes
chapter markers. Rendering plans one chapter at a time, although the EPUB is
currently parsed in full within the limits below. Offline scheduling can overlap
generation and decoding where the engine supports it; it falls back to exact
sequential rendering when required for a sparse resume.

The native `ggtts-book` library implements EPUB parsing and resumable rendering;
it does not require a separate executable. The native FFI exposes inspection,
rendering, export and cancellation for frontends.

## What it reads

1. **The container.** The file must be a zip. `META-INF/container.xml` names the package document (the OPF).
2. **The package.** Metadata (title, creators, language, and the identifier the package names as its unique
   identifier), the manifest and the spine, which gives the reading order.
3. **The table of contents.** The chapter source, in this order of preference:
   * the EPUB 3 navigation document's `toc` nav (nested lists keep their depth);
   * the EPUB 2 NCX (nested `navPoint`s keep their depth);
   * neither: one chapter per spine file.
   A table of contents that cannot be read, or lists nothing, is a warning, and the next source is used.
4. **The content.** Each spine file's XHTML, turned into headings and paragraphs.

## Chapters

* A table-of-contents entry starts a chapter where it points: at the start of a file, or at an element id inside one.
  Two chapters can share a file, as `part2.xhtml#c3` and `part2.xhtml#c4` do.
* A file the spine lists more than once (through two manifest ids) is read once; each repeat is a warning.
* A spine file the table of contents does not name **continues the chapter before it**, so a chapter split across two
  files is one chapter. The exceptions: the first file in the spine always starts a chapter, and an unnamed file that
  is itself front or back matter (below) starts its own.
* A chapter's `id` is the spine item's id, plus `#fragment` when it starts inside a file. It is the same on every read
  of the same book.
* A chapter's `title` is its table-of-contents label, else its first heading, else empty.
* A chapter with no text (an image-only cover, say) is dropped. If it came from a table-of-contents entry, a warning
  says so.

### Front and back matter are marked, not dropped

A chapter is `skippable` when the place it starts is marked as one of the `SKIPPABLE_TYPES`: cover, title page,
copyright page, table of contents, index, colophon, imprint, errata and the like. The mark can come from:

* the structural semantics (`epub:type`) on `html`, `body`, the wrappers that open the body (`section`, `div`, ...),
  or the element a fragment points at;
* a landmark in the navigation document, or a reference in the EPUB 2 `guide`;
* the navigation document itself;
* `linear="no"` on the spine item.

`skip_reason` names the first mark found, for example `epub:type copyright-page` or `guide title-page`.

### Where the body starts

`start` is the index of the chapter where the book says its body starts: its `bodymatter` landmark, else the `text` or
`start` reference of the EPUB 2 `guide`. It is null where the book says nothing. The Flutter reader opens a book there.

## Text

* A block element (`p`, `div`, `li`, `h1` to `h6`, `blockquote`, table cells, the sectioning elements) is a block;
  `h1` to `h6` are headings with their level. `<br/>` ends a block, so each line of verse is its own paragraph.
* Not read: `head`, `script`, `style`, `noscript`, `template`, `svg`, `math`, ruby annotations (`rt`, `rp`), note
  references and the notes themselves (`epub:type` noteref, footnote, endnote, rearnote, or the `doc-*` roles),
  page-break markers, and a `<sup>` holding only a marker such as `12` or `*`.
* Character references, the HTML5 named entities (`&nbsp;`, `&mdash;`) and the internal entities a document's DTD
  declares (`<!ENTITY c "Company">`) are decoded. A DTD entity's value is taken as written, never expanded again,
  so nested entities cannot multiply; external (`SYSTEM`, `PUBLIC`) and parameter entities are never fetched or
  used. An entity nothing declares is left out, and the rest of the paragraph is read. The text entities expand to
  counts against the book's budget (see Limits).
* A `<sup>` is a note marker, and not read, when it links somewhere (an `<a href>` inside) or holds only digits or
  note symbols and does not follow a letter or digit directly (`wool.<sup>2</sup>`). Digits right after a letter
  or digit with no link are an exponent and are read: `mc<sup>2</sup>` reads as `mc2`. After a digit the exponent
  is marked with `^`, so `10<sup>6</sup>` reads as `10^6` rather than running into the number as `106`.
  The price: a note marker without a link straight after a word (`shown<sup>3</sup>`) is read too.
* Whitespace runs become one space. A run holding a line break between two CJK characters or full-width
  punctuation is dropped, so a line break in the middle of Chinese text does not become a pause; a space the
  author wrote there (`第一章 退潮`) is kept. Soft hyphens and zero-width spaces are removed.
* Content files must be UTF-8 and well-formed XML, nested no deeper than 256 elements.

## Limits

The Windows app limits an EPUB file to 32 MiB, and limits both a single inflated entry and the total expanded book to 16 MiB. The native library defaults below are higher (`Limits`, with `Book::read_with_limits` for other values):

| Limit | Default | Refusal |
|---|---|---|
| one entry, inflated | 64 MiB | `too-large` |
| every read of the book together, inflated, plus the text its entities expand to | 256 MiB | `book-too-large` |
| element nesting in any XML document | 256 levels | the document's own code (`content`, `package`, `container`), naming the depth |

Inflation stops at whatever the budget has left, whatever an entry's header claims. The depth limit keeps every
walk over a document's tree far from the end of the stack, on a 1 MiB Windows main thread too: a deeper document
is refused with a named error instead of crashing the process.

## Refusals

Each has its own error and a stable code, printed first:

| Code | When |
|---|---|
| `drm-protected` | `META-INF/encryption.xml` encrypts any file with an algorithm other than font obfuscation, or cannot be read; or a content file is encrypted with a zip password. The book is never decrypted or stripped. |
| `container` | `META-INF/container.xml` is missing or malformed, names no package document, or names one that is not in the book. |
| `package` | The package document is malformed, or has no spine or an empty one. |
| `missing-spine-item` | A spine item names an id the manifest does not list, or a file that is not in the book. |
| `content` | A spine file is not well-formed UTF-8 XHTML. |
| `not-zip` | The file is not a zip archive. |
| `too-large` | An entry is over 64 MiB uncompressed. |
| `book-too-large` | The book's reads together, with the text its entities expand to, pass 256 MiB: a zip bomb, an entity bomb, or one file read many times. |
| `zip`, `io` | The archive or the file cannot be read. |

Font obfuscation (`http://www.idpf.org/2008/embedding` and Adobe's) scrambles embedded fonts, not the text, so it
is not DRM and the book reads. It is accepted only on a font (`.otf`, `.ttf`, `.woff`, `.woff2`, `.ttc`, `.otc`):
the same algorithm on any other file is refused as `drm-protected`, because that file cannot be read as written.
