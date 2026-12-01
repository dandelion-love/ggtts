#!/usr/bin/env python3
"""Every repository path a checked page names must exist.

A page opts in with a line of its own, `<!-- check-paths -->`. On such a page every inline code span that reads as a
repository path, and every relative link, must name a file or directory in the tree:

* an inline code span (`crates/ggtts-core/src/pipeline.rs`) is a path when it has a `/`, no spaces, and its first
  segment is a top-level entry of the repository (`crates`, `docs`, `scripts`, ...). A trailing `:123` line number is
  dropped. Spans such as `ggtts-timing/1` or `ggtts_core::pipeline` are not paths and are not checked;
* a Markdown link whose target is not a URL or an anchor (`[the direction](architecture-direction.md#the-rule)`) is
  resolved against the page's own directory, with its `#anchor` dropped.

A page that names a deleted or misspelt file is refused, with the line. Pages without the marker are not read.

    python3 scripts/check_doc_paths.py [PAGE ...]   # default: every docs/**/*.md carrying the marker
    python3 scripts/check_doc_paths.py --self-test  # a planted bad path and a planted bad link are each refused

`scripts/check_doc_examples.py` runs this check and its self-test, so the CI step that runs that script runs this too.
"""
import re
import sys
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
MARKER = "<!-- check-paths -->"
SPAN = re.compile(r"`([^`\s]+)`")
LINK = re.compile(r"\]\(([^)\s]+)\)")
LINE_SUFFIX = re.compile(r":\d+(?:-\d+)?$")
FENCE = re.compile(r"^\s*```")


def names(text):
    """(line number, kind, name) for every candidate on the page, outside fenced blocks."""
    fenced = False
    for n, line in enumerate(text.split("\n"), 1):
        if FENCE.match(line):
            fenced = not fenced
            continue
        if fenced:
            continue
        for m in SPAN.finditer(line):
            yield n, "path", m.group(1)
        for m in LINK.finditer(line):
            yield n, "link", m.group(1)


def check_page(page, root):
    page, root = Path(page), Path(root)
    text = page.read_text(encoding="utf-8")
    if MARKER not in text.split("\n"):
        return [f"{page}: no '{MARKER}' line, so nothing on it is checked"]
    top = {p.name for p in root.iterdir()}
    try:
        shown = page.resolve().relative_to(root.resolve())
    except ValueError:
        shown = page
    problems, seen = [], 0
    for n, kind, name in names(text):
        if kind == "path":
            name = LINE_SUFFIX.sub("", name).rstrip("/")
            if "/" not in name or name.split("/")[0] not in top:
                continue
            target = root / name
        else:
            if re.match(r"^[a-z][a-z0-9+.-]*:", name) or name.startswith("#"):
                continue
            name = name.split("#")[0]
            if not name:
                continue
            target = page.parent / name
        seen += 1
        if not target.exists():
            problems.append(f"{shown}:{n}: {name} does not exist")
    if seen == 0:
        problems.append(f"{shown}: carries '{MARKER}' but names no path, so the check would prove nothing")
    return problems


def default_pages(root):
    return sorted(p for p in (Path(root) / "docs").rglob("*.md")
                  if MARKER in p.read_text(encoding="utf-8").split("\n"))


def check(pages, root=ROOT):
    problems = []
    for page in pages:
        problems += check_page(page, root)
    return problems


def self_test():
    ok = True

    def expect(name, page_text, fragment):
        nonlocal ok
        with tempfile.TemporaryDirectory() as d:
            root = Path(d)
            (root / "crates" / "core" / "src").mkdir(parents=True)
            (root / "crates" / "core" / "src" / "pipeline.rs").write_text("", encoding="utf-8")
            (root / "docs").mkdir()
            (root / "docs" / "other.md").write_text("# other\n", encoding="utf-8")
            page = root / "docs" / "page.md"
            page.write_text(page_text, encoding="utf-8")
            got = check([page], root)
        if fragment is None and got:
            print(f"self-test FAILED: {name}: refused a good page: {got}", file=sys.stderr)
            ok = False
        elif fragment is not None and not any(fragment in g for g in got):
            print(f"self-test FAILED: {name}: expected a refusal with {fragment!r}, got {got}", file=sys.stderr)
            ok = False
        else:
            print(f"self-test ok: {name}", file=sys.stderr)

    good = (f"# Page\n\n{MARKER}\n\nThe loop is in `crates/core/src/pipeline.rs:42`, see [other](other.md#top).\n"
            "`ggtts-timing/1` and `core::pipeline` are not paths; [a site](https://example.org) is not checked.\n"
            "```\nnot/checked/in/a/fence.rs\n```\n")
    expect("a page whose paths and links exist passes", good, None)
    expect("a planted bad path is refused", good.replace("pipeline.rs:42", "pipeline_gone.rs:42"),
           "crates/core/src/pipeline_gone.rs does not exist")
    expect("a planted bad link is refused", good.replace("(other.md#top)", "(missing.md#top)"),
           "missing.md does not exist")
    expect("a page without the marker is refused", good.replace(MARKER + "\n", ""), "no '<!-- check-paths -->' line")
    expect("a marked page that names no path is refused", f"# Page\n\n{MARKER}\n\nNo paths here.\n",
           "names no path")
    return ok


def main(argv):
    if argv == ["--self-test"]:
        return 0 if self_test() else 1
    pages = [Path(a) for a in argv] or default_pages(ROOT)
    if not pages:
        print(f"check_doc_paths: no page under docs/ carries '{MARKER}'", file=sys.stderr)
        return 1
    problems = check(pages)
    for p in problems:
        print(f"check_doc_paths: {p}", file=sys.stderr)
    if problems:
        return 1
    print(f"check_doc_paths: every repository path on {len(pages)} checked page(s) exists", file=sys.stderr)
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
