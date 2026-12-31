#!/usr/bin/env python3
"""Check a benchmark report that a user shared, before anyone uses its numbers.

    python3 scripts/check_benchmark_report.py FILE     # the report, or the text of the issue that holds it
    gh api repos/dandelion-love/ggtts/issues/N --jq .body | python3 scripts/check_benchmark_report.py -

The input comes from anyone on the internet. It is parsed as JSON and compared with fixed rules, and is never run,
never put in a command and never used as a path. The size is limited, every field must be one the report format has
(schemas/ggtts-benchmark-1.schema.json), and text fields are one short line of plain characters.

A report that passes has the right shape and plausible, consistent numbers. That does not show that they are true: a
user's report never sets a default and never passes a release gate (docs/share-a-benchmark.md).

Prints a Markdown table row and exits 0, or prints what is wrong and exits 1.
"""
import json
import math
import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
SIZES = ROOT / "crates/ggtts-qwen3-tts/fixtures/sizes/hk-sizes.json"
LIMIT = 16 * 1024  # bytes of input: a report is about 2 KB
LINE = re.compile(r"[ !#-;=?-\[\]-_a-~]{1,80}")
NAME = re.compile(r"[a-z0-9][a-z0-9._-]{0,63}")
SHA256 = re.compile(r"[0-9a-f]{64}")
COMMIT = re.compile(r"[0-9a-f]{40}")
ENGINES = {"qwen3-tts", "kitten-tts-2", "voxcpm"}
FENCE = re.compile(r"^```json[ \t]*\r?\n(.*?)^```[ \t]*\r?$", re.M | re.S)


class Refused(Exception):
    """Why a report is not used."""


def need(ok, why):
    if not ok:
        raise Refused(why)


def keys(value, where, names):
    need(isinstance(value, dict), f"{where} is not an object")
    # A name from the input is not printed: only how many there are.
    need(not set(value) - set(names), f"{where} has {len(set(value) - set(names))} unknown field(s)")
    missing = [n for n in names if n not in value]
    need(not missing, f"{where} has no {', '.join(missing)}")
    return value


def text(value, where, pattern=LINE, null=False):
    if null and value is None:
        return
    need(isinstance(value, str) and pattern.fullmatch(value), f"{where} is not a value this field can have")


def number(value, where, low, high, whole=False, null=False):
    if null and value is None:
        return
    kind = int if whole else (int, float)
    # An int is finite, and one too large for a float has no answer from isfinite.
    need(isinstance(value, kind) and not isinstance(value, bool) and (isinstance(value, int) or math.isfinite(value)),
         f"{where} is not a number")
    need(low <= value <= high, f"{where} is outside {low} to {high}")


def unique(pairs):
    found = dict(pairs)
    need(len(found) == len(pairs), "a field is given twice")
    return found


def read(raw):
    """The report in `raw` bytes: the whole input, or the one ```json block of an issue."""
    need(len(raw) <= LIMIT, f"the input is over {LIMIT} bytes")
    try:
        body = raw.decode("utf-8")
    except UnicodeDecodeError:
        raise Refused("the input is not UTF-8") from None
    found = FENCE.findall(body)
    need(len(found) <= 1, "the issue holds more than one report")
    try:
        return json.loads(found[0] if found else body, object_pairs_hook=unique)
    except (ValueError, RecursionError):
        raise Refused("the report is not JSON") from None


def near(got, want, places):
    """Whether `got` is `want`, given that both were rounded."""
    return abs(got - want) <= max(2 * 10**-places, want * 0.02)


def check(report):
    keys(report, "the report", ["format", "ggtts", "machine", "run", "texts", "total"])
    need(report["format"] == "ggtts-benchmark/1", "the format is not ggtts-benchmark/1")
    g = keys(report["ggtts"], "ggtts", ["version", "commit", "ggml"])
    text(g["version"], "ggtts.version", re.compile(r"v?[0-9]{1,4}\.[0-9]{1,4}\.[0-9]{1,4}(-rc\.[0-9]{1,4})?"))
    text(g["commit"], "ggtts.commit", COMMIT)
    text(g["ggml"], "ggtts.ggml", COMMIT)

    m = keys(report["machine"], "machine",
             ["os", "os_version", "arch", "chip", "gpu", "cores", "performance_cores", "memory_gb"])
    need(m["os"] in ("linux", "macos", "windows"), "machine.os is not one ggtts is released for")
    need(m["arch"] in ("x86_64", "aarch64"), "machine.arch is not one ggtts is released for")
    for name in ("os_version", "chip", "gpu"):
        text(m[name], f"machine.{name}", null=True)
    for name in ("cores", "performance_cores"):
        number(m[name], f"machine.{name}", 1, 1024, whole=True, null=True)
    number(m["memory_gb"], "machine.memory_gb", 1, 65536, whole=True, null=True)

    r = keys(report["run"], "run", ["engine", "device", "threads", "profile", "scheduler", "model", "files"])
    need(isinstance(r["engine"], str) and r["engine"] in ENGINES, "run.engine is not a model engine")
    need(r["device"] in ("cpu", "cuda"), "run.device is not cpu or cuda")
    number(r["threads"], "run.threads", 1, 1024, whole=True, null=True)
    text(r["profile"], "run.profile", NAME, null=True)
    text(r["scheduler"], "run.scheduler", NAME, null=True)
    text(r["model"], "run.model", NAME)
    need(isinstance(r["files"], list) and 1 <= len(r["files"]) <= 8, "run.files is not a list of 1 to 8 files")
    for f in r["files"]:
        keys(f, "a file", ["role", "sha256"])
        text(f["role"], "a file's role", NAME)
        text(f["sha256"], "a file's sha256", SHA256)

    sizes = {t["id"]: t["chars"] for t in json.loads(SIZES.read_text(encoding="utf-8"))}
    want = [i for i in sizes if i.endswith("-a")]
    rows = report["texts"]
    need(isinstance(rows, list) and len(rows) == len(want), f"texts does not hold {len(want)} renders")
    for row, name in zip(rows, want):
        keys(row, "a text", ["id", "chars", "audio_s", "render_s", "rtf", "first_audio_s"])
        need(row["id"] == name and row["chars"] == sizes[name], "texts are not the benchmark's texts, in its order")
        # Cantonese is read at 3 to 7 characters a second; a fifth to five times that covers any voice.
        number(row["audio_s"], f"{name} audio_s", sizes[name] / 25, sizes[name] * 1.5 + 2)
        number(row["rtf"], f"{name} rtf", 0.005, 200)
        number(row["render_s"], f"{name} render_s", 0.001, 100_000)
        need(near(row["rtf"], row["render_s"] / row["audio_s"], 3), f"{name} rtf is not render_s / audio_s")
        number(row["first_audio_s"], f"{name} first_audio_s", 0, row["render_s"] + 0.01, null=True)

    total = keys(report["total"], "total", ["audio_s", "render_s", "rtf"])
    for name, places in (("audio_s", 2), ("render_s", 3)):
        number(total[name], f"total.{name}", 0.001, 1_000_000)
        need(near(total[name], sum(row[name] for row in rows), places), f"total.{name} is not the sum of the texts")
    number(total["rtf"], "total.rtf", 0.005, 200)
    need(near(total["rtf"], total["render_s"] / total["audio_s"], 3), "total.rtf is not render_s / audio_s")
    return report


def said(value):
    """What the user's system said, as inline code: a link, an image or a mention in it stays plain text."""
    return "not known" if value is None else "`" + value.replace("|", "/").strip() + "`"


HEADER = ("| Source | ggtts | Computer | Memory | Model | Device | Threads | RTF |\n"
          "|---|---|---|---|---|---|---|---|")


def row(report):
    m, r = report["machine"], report["run"]
    chip = m["gpu"] if r["device"] == "cuda" and m["gpu"] else m["chip"]
    memory = "not known" if m["memory_gb"] is None else f"{m['memory_gb']} GB"
    version = report["ggtts"]["version"]
    cells = ["reported by a user", version if version.startswith("v") else f"{version} (local build)",
             f"{said(chip)}, {m['os']} {said(m['os_version'])}", memory, r["model"], r["device"],
             "not known" if r["threads"] is None else r["threads"], report["total"]["rtf"]]
    return "| " + " | ".join(map(str, cells)) + " |"


def main(args):
    if len(args) != 1:
        print(__doc__, file=sys.stderr)
        return 2
    if args[0] == "-":
        raw = sys.stdin.buffer.read(LIMIT + 1)
    else:
        with open(args[0], "rb") as f:
            raw = f.read(LIMIT + 1)
    try:
        report = check(read(raw))
    except Refused as e:
        print(f"check_benchmark_report: refused: {e}", file=sys.stderr)
        return 1
    print(HEADER)
    print(row(report))
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
