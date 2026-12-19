#!/usr/bin/env python3
"""Fail on an `eprintln!` in an engine crate's library code (#865).

The engine logs through `tracing`, so each front end's log (logcat, Python's `logging`, ggtts-render's stderr) shows
its events at one level setting. An `eprintln!` bypasses the level and is lost on Android. Front ends (ggtts-cli,
ggtts-book, ggtts-ffi, ggtts-py) and binaries (`src/bin/`) write to their own stderr and are not checked; neither are
`#[cfg(test)]` modules. A line that must stay (a notice for the person running a command, not a diagnostic) carries
`allow-eprintln: <reason>` on the same line or the line before.

    python3 scripts/check_eprintln.py              # check the tree
    python3 scripts/check_eprintln.py --self-test  # show that each rule fires
"""
import argparse
import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
ENGINE_CRATES = ("ggtts-core", "ggtts-ggml-sys", "ggtts-qwen3-tts", "ggtts-kitten", "ggtts-models", "ggtts-load",
                 "ggtts-fake", "ggtts-voxcpm")
CALL = re.compile(r"\beprintln!\s*\(")
TEST_ATTR = re.compile(r"^\s*#\[cfg\((?:test|all\(test\b[^\]]*)\)\]\s*$")
MARK = "allow-eprintln:"


def findings(text):
    """(line number, line) for each unmarked `eprintln!` outside a `#[cfg(test)]` item."""
    lines = text.splitlines()
    out = []
    i = 0
    while i < len(lines):
        if TEST_ATTR.match(lines[i]):
            # Skip the item the attribute marks: up to its first `{`, then until the braces balance.
            depth, opened = 0, False
            i += 1
            while i < len(lines):
                code = lines[i].split("//", 1)[0]
                depth += code.count("{") - code.count("}")
                opened = opened or "{" in code
                i += 1
                if opened and depth <= 0:
                    break
                if not opened and code.rstrip().endswith(";"):
                    break
            continue
        line = lines[i]
        if CALL.search(line.split("//", 1)[0]):
            before = lines[i - 1] if i else ""
            if MARK not in line and MARK not in before:
                out.append((i + 1, line.strip()))
        i += 1
    return out


def scan(root):
    hits = []
    for crate in ENGINE_CRATES:
        src = root / "crates" / crate / "src"
        for path in sorted(src.rglob("*.rs")):
            rel = path.relative_to(src)
            if rel.parts[0] == "bin" or rel.parts[0] == "bindings":
                continue
            for n, line in findings(path.read_text(encoding="utf-8")):
                hits.append(f"{path.relative_to(root).as_posix()}:{n}: {line}")
    return hits


def self_test():
    cases = [
        ("fn f() {\n    eprintln!(\"x\");\n}\n", 1, "a bare call is found"),
        ("fn f() {\n    eprintln!(\"x\"); // allow-eprintln: a notice\n}\n", 0, "a marked call passes"),
        ("fn f() {\n    // allow-eprintln: a notice\n    eprintln!(\n        \"x\"\n    );\n}\n", 0,
         "a mark on the line before passes"),
        ("#[cfg(test)]\nmod tests {\n    fn t() {\n        eprintln!(\"skip\");\n    }\n}\n", 0,
         "a test module is skipped"),
        ("#[cfg(all(test, unix))]\nmod tests {\n    fn t() { eprintln!(\"skip\"); }\n}\nfn g() { eprintln!(\"y\"); }\n",
         1, "code after a test module is still checked"),
        ("fn f() {\n    // eprintln!(\"commented\");\n}\n", 0, "a comment is not a call"),
        ("fn f() {\n    tracing::info!(\"x\");\n}\n", 0, "a tracing event passes"),
    ]
    failed = 0
    for text, want, name in cases:
        got = len(findings(text))
        if got != want:
            print(f"self-test FAILED: {name}: {got} findings, wanted {want}", file=sys.stderr)
            failed += 1
    if failed:
        return 1
    print(f"self-test: {len(cases)} cases pass")
    return 0


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--self-test", action="store_true", help="show that each rule fires, then exit")
    args = ap.parse_args()
    if args.self_test:
        return self_test()
    hits = scan(ROOT)
    for hit in hits:
        print(hit, file=sys.stderr)
    if hits:
        print(f"{len(hits)} eprintln! in engine library code: log through tracing (target \"ggtts\"), or mark a "
              f"user-facing notice with `{MARK} <reason>`", file=sys.stderr)
        return 1
    print("no eprintln! in engine library code")
    return 0


if __name__ == "__main__":
    sys.exit(main())
