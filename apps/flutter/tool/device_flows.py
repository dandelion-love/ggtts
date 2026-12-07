#!/usr/bin/env python3
"""Run the app's common reads on a connected Android phone and write one JSON report.

    python apps/flutter/tool/device_flows.py --serial SERIAL --out DIR [--fresh] [--flows a,b] [--flutter PATH]

It runs integration_test/app_flows_test.dart with `flutter test` on the phone, as its own app
(dev.ggtts.ggtts_app.uiflows, built with GGTTS_UI_FLOWS=1), so the installed app and its model folder are never
replaced or removed. While the test runs it answers the two system pickers the flows open, through adb and
uiautomator: the model folder picker (fresh-install) and the EPUB picker (epub-chapter). The test's own report is
pulled from the app's files and written to DIR/report.json with the phone, the commit and the exit code.

--fresh uninstalls the test app and empties its model folder first, so fresh-install downloads the default model as a
new user would. Without it the flows reuse the model a previous run installed, and fresh-install is left out.

The texts are the repository's public story fixture (crates/ggtts-qwen3-tts/fixtures/story/outing.txt):
  story-154    paragraphs 1 to 3, the 154 characters whose read failed v1.0.0's release build on a Galaxy Tab S9
  story-46s    the whole story, about 46 s of audio
  long-chunks  the story as one paragraph with render.chunk_ceiling 120, so every chunk is about 20 s, past the
               default LiteRT decoder file's 192-frame (16 s) signature

Exit status: 0 when every selected flow passed, 1 when any failed or the report is missing, 2 on a usage or device
problem before the run.
"""

from __future__ import annotations

import argparse
import base64
import datetime as dt
import hashlib
import json
import os
import re
import shutil
import subprocess
import sys
import tempfile
import threading
import time
import xml.etree.ElementTree as ET
import zipfile
from pathlib import Path

APP = Path(__file__).resolve().parents[1]
ROOT = APP.parents[1]
PACKAGE = "dev.ggtts.ggtts_app.uiflows"
FOLDER = "ggtts-uiflows"  # under the phone's Documents: the model folder and the EPUB
EPUB = "ggtts-uiflows-story.epub"
STORY = ROOT / "crates/ggtts-qwen3-tts/fixtures/story/outing.txt"
SHORT = "今日天氣幾好，我哋出去行下啦。"  # the app's own default text
LONG_CEILING = 120
FLOWS = [
    "fresh-install",
    "short-line",
    "ui-benchmark",
    "story-154",
    "story-46s",
    "long-chunks",
    "replay",
    "stop-and-speak-again",
    "voice-and-decoder",
    "epub-chapter",
]
PICKERS = ("com.google.android.documentsui", "com.android.documentsui")


def say(msg: str) -> None:
    print(f"device_flows: {msg}", file=sys.stderr, flush=True)


class Adb:
    def __init__(self, adb: str, serial: str):
        self.adb, self.serial = adb, serial

    def run(self, *args: str, check: bool = True, timeout: float = 120) -> str:
        p = subprocess.run(
            [self.adb, "-s", self.serial, *args],
            capture_output=True,
            timeout=timeout,
        )
        out = p.stdout.decode("utf-8", "replace")
        if check and p.returncode != 0:
            raise RuntimeError(f"adb {' '.join(args)}: {p.returncode} {p.stderr.decode('utf-8', 'replace').strip()}")
        return out

    def shell(self, cmd: str, check: bool = True, timeout: float = 120) -> str:
        return self.run("shell", cmd, check=check, timeout=timeout)

    def prop(self, name: str) -> str:
        return self.shell(f"getprop {name}").strip()

    def top_package(self) -> str | None:
        out = self.shell("dumpsys activity activities | grep -m1 topResumedActivity", check=False)
        m = re.search(r" ([a-zA-Z0-9_.]+)/", out)
        return m.group(1) if m else None

    def ui(self) -> list[dict[str, object]]:
        """The visible nodes: text, description, resource id and centre."""
        xml = self.shell("uiautomator dump /sdcard/window_dump.xml >/dev/null && cat /sdcard/window_dump.xml", check=False)
        start = xml.find("<?xml")
        if start < 0:
            return []
        try:
            tree = ET.fromstring(xml[start:].strip())
        except ET.ParseError:
            return []
        nodes = []
        for n in tree.iter("node"):
            m = re.match(r"\[(\d+),(\d+)\]\[(\d+),(\d+)\]", n.get("bounds", ""))
            if not m:
                continue
            x1, y1, x2, y2 = map(int, m.groups())
            nodes.append(
                {
                    "text": n.get("text", ""),
                    "desc": n.get("content-desc", ""),
                    "id": n.get("resource-id", ""),
                    "enabled": n.get("enabled") == "true",
                    "x": (x1 + x2) // 2,
                    "y": (y1 + y2) // 2,
                }
            )
        return nodes

    def tap(self, node: dict[str, object]) -> None:
        self.shell(f"input tap {node['x']} {node['y']}")


def find(nodes, *labels: str, exact: bool = True):
    want = [l.lower() for l in labels]
    for n in nodes:
        for field in ("text", "desc"):
            v = str(n[field]).lower()
            if v and (v in want if exact else any(w in v for w in want)):
                return n
    return None


class PickerHelper(threading.Thread):
    """Answers the system document pickers the flows open: chooses FOLDER for the model folder, EPUB for a book.

    It acts only while a DocumentsUI activity is in front, and records each step, so a flow that fails in a picker
    says what the picker showed."""

    def __init__(self, adb: Adb):
        super().__init__(daemon=True)
        self.adb = adb
        self.stop = threading.Event()
        self.log: list[str] = []

    def note(self, msg: str) -> None:
        self.log.append(f"{dt.datetime.now().strftime('%H:%M:%S')} {msg}")
        say(f"picker: {msg}")

    def run(self) -> None:
        while not self.stop.is_set():
            try:
                if self.adb.top_package() in PICKERS:
                    self.step()
            except Exception as e:  # a failed step is retried; the flow's own timeout ends it
                self.note(f"step failed: {e}")
            self.stop.wait(1.5)

    def step(self) -> None:
        nodes = self.adb.ui()
        if not nodes:
            return
        allow = find(nodes, "allow")
        if allow:
            if find(nodes, FOLDER, exact=False):
                self.note("allow access to the folder")
                self.adb.tap(allow)
            else:
                # Access asked for some other folder: refuse it, and the tree picker comes back to be navigated.
                cancel = find(nodes, "cancel")
                self.note("refuse access to another folder")
                if cancel:
                    self.adb.tap(cancel)
            return
        use = find(nodes, "use this folder")
        if use:
            # The tree picker: open FOLDER, then use it.
            # The open folder is the last breadcrumb; a folder's tile in the grid is an android:id/title.
            crumbs = [n for n in nodes if str(n["id"]).endswith("breadcrumb_text")]
            inside = bool(crumbs) and str(max(crumbs, key=lambda n: n["x"])["text"]) == FOLDER
            title = [n for n in nodes if str(n["text"]) == FOLDER and not str(n["id"]).endswith("breadcrumb_text")]
            if inside and use["enabled"]:
                self.note(f"use folder {FOLDER}")
                self.adb.tap(use)
            elif title:
                self.note(f"open folder {FOLDER}")
                self.adb.tap(title[-1])
            else:
                self.navigate(nodes, "Documents")
            return
        book = find(nodes, EPUB)
        if book:
            self.note(f"pick {EPUB}")
            self.adb.tap(book)
            return
        folder = find(nodes, FOLDER)
        if folder:
            self.note(f"open folder {FOLDER}")
            self.adb.tap(folder)
            return
        self.navigate(nodes, "Documents")

    def navigate(self, nodes, name: str) -> None:
        target = find(nodes, name)
        if target:
            self.note(f"open {name}")
            self.adb.tap(target)
            return
        # Not in view: from the roots drawer, the phone's own storage.
        roots = find(nodes, "show roots")
        if roots:
            self.note("open the roots drawer")
            self.adb.tap(roots)
            return
        storage = find(nodes, self.adb.prop("ro.product.model"), "internal storage", exact=False)
        if storage:
            self.note("open the phone's storage")
            self.adb.tap(storage)


def native_libs() -> dict[str, str]:
    """SHA-256 of each arm64 library the test app packs."""
    libs = APP / "android" / "app" / "src" / "main" / "jniLibs" / "arm64-v8a"
    return {p.name: hashlib.sha256(p.read_bytes()).hexdigest() for p in sorted(libs.glob("*.so"))}


def texts() -> dict[str, object]:
    lines = STORY.read_text(encoding="utf-8").strip().split("\n")
    body = [l for l in lines[1:] if l.strip()]
    start = "\n".join(body[:3])
    count = len(start.replace("\n", ""))
    if count != 154:
        raise SystemExit(f"device_flows: {STORY} paragraphs 1 to 3 are {count} characters, not 154")
    return {
        "short": SHORT,
        "story_start": start,
        "story": "\n".join(lines),
        "long": "".join(body),
        "long_ceiling": LONG_CEILING,
        "epub": EPUB,
    }


def make_epub(path: Path) -> None:
    """A two-chapter EPUB 3 from the story fixture."""
    lines = STORY.read_text(encoding="utf-8").strip().split("\n")
    title, body = lines[0], [l for l in lines[1:] if l.strip()]
    chapters = [("第一章", body[:3]), ("第二章", body[3:])]

    def xhtml(name, paras):
        ps = "".join(f"<p>{p}</p>" for p in paras)
        return (
            '<?xml version="1.0" encoding="utf-8"?><html xmlns="http://www.w3.org/1999/xhtml" lang="yue">'
            f"<head><title>{name}</title></head><body><h1>{name}</h1>{ps}</body></html>"
        )

    manifest = "".join(
        f'<item id="c{i}" href="c{i}.xhtml" media-type="application/xhtml+xml"/>' for i in range(len(chapters))
    )
    spine = "".join(f'<itemref idref="c{i}"/>' for i in range(len(chapters)))
    nav_items = "".join(f'<li><a href="c{i}.xhtml">{n}</a></li>' for i, (n, _) in enumerate(chapters))
    with zipfile.ZipFile(path, "w") as z:
        z.writestr(zipfile.ZipInfo("mimetype"), "application/epub+zip", compress_type=zipfile.ZIP_STORED)
        z.writestr(
            "META-INF/container.xml",
            '<?xml version="1.0"?><container version="1.0" xmlns="urn:oasis:names:tc:opendocument:xmlns:container">'
            '<rootfiles><rootfile full-path="OEBPS/content.opf" media-type="application/oebps-package+xml"/>'
            "</rootfiles></container>",
        )
        z.writestr(
            "OEBPS/content.opf",
            '<?xml version="1.0" encoding="utf-8"?><package xmlns="http://www.idpf.org/2007/opf" version="3.0" '
            'unique-identifier="id"><metadata xmlns:dc="http://purl.org/dc/elements/1.1/">'
            f'<dc:identifier id="id">ggtts-uiflows-story</dc:identifier><dc:title>{title}</dc:title>'
            "<dc:language>yue</dc:language></metadata><manifest>"
            '<item id="nav" href="nav.xhtml" media-type="application/xhtml+xml" properties="nav"/>'
            f"{manifest}</manifest><spine>{spine}</spine></package>",
        )
        z.writestr(
            "OEBPS/nav.xhtml",
            '<?xml version="1.0" encoding="utf-8"?><html xmlns="http://www.w3.org/1999/xhtml" '
            'xmlns:epub="http://www.idpf.org/2007/ops"><head><title>nav</title></head><body>'
            f'<nav epub:type="toc"><ol>{nav_items}</ol></nav></body></html>',
        )
        for i, (name, paras) in enumerate(chapters):
            z.writestr(f"OEBPS/c{i}.xhtml", xhtml(name, paras))


def git_dirty() -> bool | None:
    try:
        out = subprocess.run(
            ["git", "-C", str(ROOT), "status", "--porcelain", "--untracked-files=no"],
            capture_output=True, text=True, check=True,
        ).stdout
        return bool(out.strip())
    except Exception:
        return None


def git_head() -> str | None:
    try:
        return subprocess.run(
            ["git", "-C", str(ROOT), "rev-parse", "HEAD"], capture_output=True, text=True, check=True
        ).stdout.strip()
    except Exception:
        return None


def main(argv: list[str] | None = None) -> int:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--serial", required=True, help="adb serial of the phone")
    ap.add_argument("--out", required=True, type=Path, help="directory for report.json and screenshots")
    ap.add_argument("--fresh", action="store_true", help="start from a fresh install and download the model")
    ap.add_argument("--flows", default="", help=f"comma-separated subset of: {','.join(FLOWS)}")
    ap.add_argument("--flutter", default=shutil.which("flutter") or "flutter")
    ap.add_argument("--adb", default=shutil.which("adb") or "adb")
    ap.add_argument("--timeout-min", type=float, default=180, help="whole-run limit")
    args = ap.parse_args(argv)

    chosen = [f for f in (args.flows.split(",") if args.flows else FLOWS) if f]
    unknown = sorted(set(chosen) - set(FLOWS))
    if unknown:
        say(f"unknown flows: {unknown}")
        return 2
    if not args.fresh and "fresh-install" in chosen:
        if args.flows:
            say("fresh-install needs --fresh")
            return 2
        chosen.remove("fresh-install")

    adb = Adb(args.adb, args.serial)
    try:
        state = subprocess.run([args.adb, "-s", args.serial, "get-state"], capture_output=True, text=True).stdout
    except FileNotFoundError:
        say(f"adb not found: {args.adb}")
        return 2
    if state.strip() != "device":
        say(f"phone {args.serial} is not connected ({state.strip() or 'no state'})")
        return 2
    args.out.mkdir(parents=True, exist_ok=True)
    run_id = dt.datetime.now(dt.timezone.utc).strftime("%Y%m%dT%H%M%SZ")
    phone = {
        "serial": args.serial,
        "model": adb.prop("ro.product.model"),
        "android": adb.prop("ro.build.version.release"),
        "soc": adb.prop("ro.soc.model") or adb.prop("ro.board.platform"),
    }
    say(f"run {run_id} on {phone['model']} (Android {phone['android']}): {', '.join(chosen)}")

    # The test app's folder and book. The test app is the only thing removed, and only with --fresh.
    docs = f"/sdcard/Documents/{FOLDER}"
    if args.fresh:
        adb.run("uninstall", PACKAGE, check=False)
        adb.shell(f"rm -rf {docs}")
    adb.shell(f"mkdir -p {docs}")
    with tempfile.TemporaryDirectory() as tmp:
        epub = Path(tmp) / EPUB
        make_epub(epub)
        adb.run("push", str(epub), f"{docs}/{EPUB}")
        adb.shell(
            f"am broadcast -a android.intent.action.MEDIA_SCANNER_SCAN_FILE -d file://{docs}/{EPUB}",
            check=False,
        )
        defines = Path(tmp) / "flows.json"
        defines.write_text(
            json.dumps(
                {
                    # One ASCII value: a newline or CJK text in a define does not survive a Windows command line.
                    "FLOW_TEXTS": base64.b64encode(json.dumps(texts(), ensure_ascii=False).encode()).decode(),
                    "FLOW_RUN_ID": run_id,
                    "FLOW_ONLY": ",".join(chosen),
                }
            ),
            encoding="utf-8",
        )
        # Kotlin's incremental caches fail to close on a Windows build whose pub cache is on another drive; the flows
        # build is a one-off, so it compiles without them.
        opts = os.environ.get("GRADLE_OPTS", "")
        env = {**os.environ, "GGTTS_UI_FLOWS": "1",
               "GRADLE_OPTS": f"{opts} -Dorg.gradle.project.kotlin.incremental=false".strip()}
        cmd = [
            args.flutter,
            "test",
            "integration_test/app_flows_test.dart",
            "-d",
            args.serial,
            "--no-uninstall",
            f"--dart-define-from-file={defines}",
        ]
        say(" ".join(cmd))
        helper = PickerHelper(adb)
        helper.start()
        started = time.monotonic()
        log_path = args.out / "flutter-test.log"
        with open(log_path, "w", encoding="utf-8") as log:
            try:
                p = subprocess.run(
                    cmd,
                    cwd=APP,
                    env=env,
                    stdout=log,
                    stderr=subprocess.STDOUT,
                    timeout=args.timeout_min * 60,
                )
                code = p.returncode
            except subprocess.TimeoutExpired:
                code = "timeout"
        helper.stop.set()
        helper.join(5)
        seconds = round(time.monotonic() - started)

    # The test's own report, and any failure screenshots, from the app's files.
    raw = adb.run("exec-out", "run-as", PACKAGE, "cat", "files/ui-flows/report.json", check=False)
    try:
        app_report = json.loads(raw)
    except json.JSONDecodeError:
        app_report = None
    flows = []
    if app_report and app_report.get("run_id") == run_id:
        flows = app_report.get("flows", [])
        for f in flows:
            shot = f.get("screenshot")
            if shot and re.fullmatch(r"[A-Za-z0-9_.-]+\.png", shot):
                data = subprocess.run(
                    [args.adb, "-s", args.serial, "exec-out", "run-as", PACKAGE, "cat", f"files/ui-flows/{shot}"],
                    capture_output=True,
                ).stdout
                (args.out / shot).write_bytes(data)
    if code != 0:
        # A whole-screen capture as well: a failure may sit outside the app (a picker, a system dialog).
        # A foldable has more than one display, and screencap without -d then writes a warning before the PNG.
        ids = re.findall(r"Display (\d+)", subprocess.run(
            [args.adb, "-s", args.serial, "shell", "dumpsys", "SurfaceFlinger", "--display-id"],
            capture_output=True, text=True).stdout)
        for i, display in enumerate(ids or [None]):
            cmd = [args.adb, "-s", args.serial, "exec-out", "screencap", "-p"] + (["-d", display] if display else [])
            data = subprocess.run(cmd, capture_output=True).stdout
            name = "screen-at-end.png" if i == 0 else f"screen-at-end-{i}.png"
            start = data.find(bytes([0x89]) + b"PNG")
            (args.out / name).write_bytes(data[start:] if start >= 0 else data)
    missing = [f for f in chosen if f not in {x.get("name") for x in flows}]
    passed = code == 0 and not missing and all(f.get("passed") for f in flows)
    report = {
        "schema": "ggtts-device-flows/1",
        "run_id": run_id,
        "passed": passed,
        "commit": git_head(),
        "dirty": git_dirty(),
        # The native libraries are built outside git (tool/build_native.sh), so the commit alone does not say
        # which engine the app ran.
        "native": native_libs(),
        "phone": phone,
        "package": PACKAGE,
        "build": "debug (flutter test)",
        "selected": chosen,
        "missing": missing,
        "flutter_exit": code,
        "seconds": seconds,
        "flows": flows,
        "picker_steps": helper.log,
        "log": log_path.name,
    }
    (args.out / "report.json").write_text(json.dumps(report, ensure_ascii=False, indent=2), encoding="utf-8")
    for f in flows:
        reads = "; ".join(
            f"{r.get('label')}: {r.get('ended')}, {r.get('rtf_line')}, first audio {r.get('first_audio_s')} s, "
            f"UI empty transitions {r.get('ui_empty_transitions')}"
            for r in f.get("reads", [])
        )
        say(f"{'PASS' if f.get('passed') else 'FAIL'} {f.get('name')} ({f.get('seconds')} s) {reads} {f.get('error') or ''}")
    for m in missing:
        say(f"MISSING {m}: no entry in the app's report (see {log_path})")
    say(f"{'passed' if passed else 'FAILED'}: {args.out / 'report.json'}")
    return 0 if passed else 1


if __name__ == "__main__":
    sys.exit(main())
