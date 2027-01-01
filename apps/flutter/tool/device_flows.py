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
  story-adaptive    the same story with 10 s adaptive buffering
  long-chunks  the story as one paragraph with render.chunk_ceiling 120, so every chunk is about 20 s, past the
               default LiteRT decoder file's 192-frame (16 s) signature
  size-ladder  every text of the independent clip-size fixture (SIZES_FIXTURE: three texts at each size in LADDER,
               15 to 240 characters), in an order shuffled per run from the run id (#991)

Every size of MIN_GATED_CHARS or more must read under its bar, by the median of its three texts: its own bar in
SHORT_RTF_BARS below SHORT_READ_CHARS, RTF_BAR from there up (rtf_bar()). A report whose ladder comes from one source text is refused.
The silence a listener hears after first audio is measured on every ladder read, every gap and not only the first,
from the engine's own log (logcat, tag ggtts), and a size whose median silence is over GAP_BAR_S is a gap problem.
Gap problems are reported and do not fail the run until GAPS_BLOCK is set (v1.0.8's default plans leave 4-20 s gaps
on reads of 59 characters and more). Each read also records the engine's per-frame step times (talker step, code
predictor, decode), so a speed claim can say whether a gain is per step or per plan. Every read of every flow is
also compared with the
phone model's stored baseline (BASELINES) for the engine that read it and the same flow and read label (each engine
has its own; an engine other than DEFAULT_ENGINE with none stored is not measured,
exit 2): it fails when its RTF rises by more than
RTF_RISE_ABS or RTF_RISE_REL of the baseline, whichever is larger, or its first audio by more than
FIRST_AUDIO_SLACK_S. check_speed() is the one implementation: this runner writes its verdict into the report as
speed_check, and scripts/rc_gate.py loads this file from the gated commit and calls it again rather than trusting
that field.

    python apps/flutter/tool/device_flows.py --check-speed REPORT
    python apps/flutter/tool/device_flows.py --record-baseline REPORT --release vX.Y.Z

--check-speed prints the per-size and per-read table and the verdict for a report (exit 0 pass, 1 fail, 2 not
measured).
--record-baseline stores a report's RTF and first audio for every read as the baseline for its phone model and the
engine its reads ran on.

Exit status: 0 when every selected flow passed, 1 when any failed or the report is missing, 2 on a usage or device
problem before the run.
"""

from __future__ import annotations

import argparse
import datetime as dt
import hashlib
import json
import math
import os
import random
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
CLIP = "ggtts-uiflows-clip."  # clip-import writes ggtts-uiflows-clip.wav, then .flac, into FOLDER for the audio picker
STORY = ROOT / "crates/ggtts-qwen3-tts/fixtures/story/outing.txt"
SHORT = "今日天氣幾好，我哋出去行下啦。"  # the app's own default text
LONG_CEILING = 120
FLOWS = [
    "fresh-install",
    "short-line",
    "ui-benchmark",
    "story-154",
    "story-46s",
    "story-adaptive",
    "long-chunks",
    "size-ladder",
    "replay",
    "every-engine",
    "clip-import",
    "stop-and-speak-again",
    "voice-and-decoder",
    "epub-chapter",
]
# Run only when named in --flows, and never part of a gate: the app's live-read benchmark profile (#1017), whose
# report and details screenshots are written to DIR/live-benchmark.json and DIR/live-details-N.png.
OPT_IN_FLOWS = [
    "live-benchmark",
    "live-move",
    "live-controls",
    "live-move-end",
    "compact-player-shots",
    "plain-read-save",
    "live-stop-at-end",
    "live-leave-app",
    "pause-while-generating",
]
# Functional flows whose reads are never speed: every-engine reads with every engine in the catalog, one after another,
# so its reads are neither one engine's speed nor comparable with a baseline. check_speed leaves them out; they pass or
# fail on what they check.
FUNCTIONAL_FLOWS = {
    "every-engine",
    "clip-import",
    "live-move",
    "live-controls",
    "live-move-end",
    "compact-player-shots",
    "plain-read-save",
    "live-stop-at-end",
    "live-leave-app",
    "pause-while-generating",
}
PROFILE = APP / "assets/benchmark/live-read-1.json"
PICKERS = ("com.google.android.documentsui", "com.android.documentsui")
SCROLLS_EACH_WAY = 6  # picker swipes toward one end of a long file list before turning back

# The clip-size ladder (#972, #991): the independent fixture's target sizes in characters, three texts at each, all
# read by the size-ladder flow in an order shuffled per run.
SIZES_FIXTURE = ROOT / "crates/ggtts-qwen3-tts/fixtures/sizes/hk-sizes.json"
SIZES_FIXTURE_NAME = "crates/ggtts-qwen3-tts/fixtures/sizes/hk-sizes.json"
LADDER = [15, 20, 25, 30, 60, 100, 150, 240]
TEXTS_PER_SIZE = 3
LADDER_FLOW = "size-ladder"  # its reads are compared with the baseline per size, by median (check_regressions)
# The silence a listener hears after first audio (#991): a ladder size whose median read has more than GAP_BAR_S of
# silence, summed over every gap after the first piece, is a gap problem.
GAP_BAR_S = 1.0
# Report-only until a default plan passes it: v1.0.8's plans leave 4-20 s of silence on reads of 59+ characters.
# Set to True to make a gap problem fail the speed check (and the release gate).
GAPS_BLOCK = False
# The bars every ladder read is held to. They live here and nowhere else: the report states them, and the release gate
# loads them from this file at the gated commit.
RTF_BAR = 1.0  # a read of SHORT_READ_CHARS or more fails at RTF_BAR or above (slower than playback)
MIN_GATED_CHARS = 15
# Ladder sizes under SHORT_READ_CHARS are each held to their own bar in SHORT_RTF_BARS (#971, #991): a fixed opener and
# the first prefill dominate a read that short, and its whole audio is 3 to 8 s. The bars were set on the clip-size
# fixture's texts, on a Galaxy Z Fold5 at 7c65495c, from three cold runs (battery and processor at 33 C or below at
# the start): one with the live plan off and two with it on (the default). For each size the bar is the median of the
# nine cold reads plus a margin equal to the run-to-run spread, the largest minus the smallest of the three runs'
# medians:
#   size  cold median  run medians (off, on, on)  spread  bar
#   15    1.29         1.39, 1.24, 1.29           0.15    1.44
#   20    1.18         1.28, 1.15, 1.14           0.14    1.32
#   25    1.00         0.94, 1.12, 1.16           0.22    1.22
#   30    1.13         1.12, 1.13, 1.45           0.33    1.46
# The two short-only runs were dirty. Local FLOW_SIZES restricted the fixture to 15-30; FLOW_RENDER supplied
# renderFlags to app_flows_test.dart to switch render.live_plan off/on. Both filters are now restricted to the historical
# short-only comparison. The clean comparison in benchmarks/calibration/fold5-30.md uses all sizes unfiltered.
# The 1.15 bar below 20 characters that these replace was set on the earlier story-cut ladder, whose short texts read
# faster (1.07 at 15 characters on v1.0.8); every build read the fixture's 15 to 30 character texts above it.
SHORT_READ_CHARS = 60
SHORT_RTF_BARS = {15: 1.44, 20: 1.32, 25: 1.22, 30: 1.46}
# Against the phone's stored baseline, every read in every flow, keyed by flow and read label (size-ladder reads per
# size, by the median of the size's reads; check_regressions):
RTF_RISE_ABS = 0.10  # RTF may rise by this much, or by RTF_RISE_REL of the baseline, whichever is larger
RTF_RISE_REL = 0.15
FIRST_AUDIO_SLACK_S = 1.5  # first audio may rise by at most this much
BASELINES = APP / "tool" / "device_baselines.json"
BASELINES_SCHEMA = "ggtts-device-baselines/1"
# The engine family a phone's own entry in BASELINES is for, and the one a report from before reads named their
# engine ran on. Every other family's baseline is under the phone's `engines`, by family (engine_baseline).
DEFAULT_ENGINE = "qwen3-tts"
BENCHMARK_LABEL = "benchmark median"
UNJUDGED_RTF = ("stopped",)  # a stopped read's RTF depends on when the stop lands: reported, compared on first audio only  # the ui-benchmark flow's measured runs, as one read
CUT = "，。！？、；：,.!?;:"
SENTENCE_END = "。！？.!?"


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


COOL_WAIT, COOL_GO = "ui-flows/cool-wait.txt", "ui-flows/cool-go.txt"  # under the app's files folder
COOL_MIN_S = 120  # --cool-to: the least rest before a flow
COOL_MAX_S = 2400  # --cool-to: the longest wait before a flow; past it the flow starts and the wait is a timeout


def phone_temps(adb: Adb) -> dict[str, float | None]:
    """The battery temperature and, where the phone names one, the application processor's (AP) sensor, in C."""
    bat = re.search(r"^\s*temperature:\s*(-?\d+)", adb.shell("dumpsys battery", check=False), re.M)
    ap = re.search(r"mValue=(-?[\d.]+), mType=\d+, mName=AP\b", adb.shell("dumpsys thermalservice", check=False))
    return {"battery_c": int(bat.group(1)) / 10 if bat else None, "ap_c": float(ap.group(1)) if ap else None}


def cool_enough(temps: dict[str, float | None], target: float) -> bool:
    """At or under the target on every sensor the phone gave, and at least one sensor read."""
    seen = [v for v in temps.values() if v is not None]
    return bool(seen) and all(v <= target for v in seen)


class CoolHelper(threading.Thread):
    """With --cool-to: before each flow the test writes COOL_WAIT (the flow's name) and waits for COOL_GO. This rests
    the phone at least `min_s`, then until cool_enough() or `max_s`, then writes COOL_GO, and records each wait."""

    def __init__(self, adb: Adb, target: float, min_s: float = COOL_MIN_S, max_s: float = COOL_MAX_S,
                 poll_s: float = 10, clock=time.monotonic):
        super().__init__(daemon=True)
        self.adb, self.target, self.min_s, self.max_s, self.poll_s, self.clock = adb, target, min_s, max_s, poll_s, clock
        self.stop = threading.Event()
        self.waits: list[dict[str, object]] = []

    def app(self, cmd: str) -> str:
        return self.adb.shell(f"run-as {PACKAGE} {cmd}", check=False)

    def run(self) -> None:
        while not self.stop.is_set():
            try:
                flow = self.app(f"cat files/{COOL_WAIT}").strip()
                if flow and "No such file" not in flow:
                    self.cool(flow)
            except Exception as e:  # a failed poll is retried; the test's own wait limit ends a stuck run
                say(f"cool: poll failed: {e}")
            self.stop.wait(2)

    def cool(self, flow: str) -> dict[str, object]:
        start, before = self.clock(), phone_temps(self.adb)
        timed_out = False
        while not self.stop.is_set():
            waited = self.clock() - start
            if waited >= self.min_s and cool_enough(phone_temps(self.adb), self.target):
                break
            if waited >= self.max_s:
                timed_out = True
                break
            self.stop.wait(self.poll_s)
        wait = {"flow": flow, "waited_s": round(self.clock() - start), "start": before, "end": phone_temps(self.adb),
                "timed_out": timed_out}
        self.waits.append(wait)
        say(f"cool: {flow} after {wait['waited_s']} s, {wait['end']}" + (" (timed out)" if timed_out else ""))
        self.app(f"rm -f files/{COOL_WAIT}")
        self.app(f"touch files/{COOL_GO}")
        return wait


AWAY, BACK = "ui-flows/leave-app.txt", "ui-flows/left-app.txt"  # under the app's files folder
ACTIVITY = "dev.ggtts.ggtts_app.MainActivity"


class AwayHelper(threading.Thread):
    """A flow that needs the app to lose the foreground writes AWAY (the seconds to stay away). This presses Home,
    which neither sleeps nor locks the phone, waits, brings the test app back with `am start`, and writes BACK. Each
    trip records the resumed activity before, while away and after."""

    def __init__(self, adb: Adb):
        super().__init__(daemon=True)
        self.adb = adb
        self.stop = threading.Event()
        self.trips: list[dict[str, object]] = []

    def app(self, cmd: str) -> str:
        return self.adb.shell(f"run-as {PACKAGE} {cmd}", check=False)

    def resumed(self) -> str:
        out = self.adb.shell("dumpsys activity activities", check=False)
        m = re.search(r"(?:mResumedActivity|topResumedActivity)[=:].*?\{[^}]*?\s(\S+/\S+)", out)
        return m.group(1) if m else "unknown"

    def run(self) -> None:
        while not self.stop.is_set():
            try:
                away = self.app(f"cat files/{AWAY}").strip()
                if away and "No such file" not in away:
                    self.trip(float(away) if re.fullmatch(r"[\d.]+", away) else 5.0)
            except Exception as e:  # a failed poll is retried; the flow's own wait limit ends a stuck run
                say(f"away: poll failed: {e}")
            self.stop.wait(0.5)

    def trip(self, seconds: float) -> None:
        before = self.resumed()
        self.adb.shell("input keyevent KEYCODE_HOME", check=False)
        self.stop.wait(1)
        away = self.resumed()
        self.stop.wait(max(0.0, seconds - 1))
        self.adb.shell(f"am start -n {PACKAGE}/{ACTIVITY}", check=False)
        self.stop.wait(1)
        after = self.resumed()
        self.trips.append({"seconds": seconds, "before": before, "away": away, "after": after})
        say(f"away: {seconds} s; resumed {before} -> {away} -> {after}")
        self.app(f"rm -f files/{AWAY}")
        self.app(f"touch files/{BACK}")


class PickerHelper(threading.Thread):
    """Answers the system document pickers the flows open: chooses FOLDER for the model folder, EPUB for a book, and
    the CLIP file clip-import wrote (one at a time) for a voice clip.

    It acts only while a DocumentsUI activity is in front, and records each step, so a flow that fails in a picker
    says what the picker showed."""

    def __init__(self, adb: Adb):
        super().__init__(daemon=True)
        self.adb = adb
        self.stop = threading.Event()
        self.log: list[str] = []
        self.scrolls = 0
        self.notifications = False

    def note(self, msg: str) -> None:
        self.log.append(f"{dt.datetime.now().strftime('%H:%M:%S')} {msg}")
        say(f"picker: {msg}")

    def grant_notifications(self) -> None:
        """Grant the test app the notification permission as soon as flutter test has installed it. A fresh install
        otherwise asks "Allow ggtts to send notifications?" when a background download or export first starts
        (Android 13 and later), and no flow answers a system prompt, so the next flow waits under it until it times
        out. The prompt itself is the platform's, not the reader's; a person answers it once."""
        if self.notifications:
            return
        if PACKAGE not in self.adb.shell(f"pm list packages {PACKAGE}", check=False):
            return
        self.adb.shell(f"pm grant {PACKAGE} android.permission.POST_NOTIFICATIONS", check=False)
        self.notifications = True
        self.note("granted the notification permission to the test app")

    def run(self) -> None:
        while not self.stop.is_set():
            try:
                self.grant_notifications()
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
        # The clip first: the audio picker still lists the EPUB in the same folder (greyed out), and tapping it
        # does nothing, so checking the book first loops on it forever.
        clip = [n for n in nodes if str(n["text"]).startswith(CLIP)]
        if clip:
            self.note(f"pick {clip[0]['text']}")
            self.adb.tap(clip[0])
            return
        book = find(nodes, EPUB)
        if book:
            self.note(f"pick {EPUB}")
            self.adb.tap(book)
            return
        if find(nodes, f"files in {FOLDER}"):
            # Inside the folder already, with neither file in view: the model downloads share this folder and sort
            # before the clip and the book, so scroll for them. Tapping the folder's own name in the title again
            # (as this did before) loops forever once the folder holds more files than fit on the screen.
            self.scroll(nodes)
            return
        folder = find(nodes, FOLDER)
        if folder:
            self.note(f"open folder {FOLDER}")
            self.adb.tap(folder)
            return
        self.navigate(nodes, "Documents")

    def scroll(self, nodes) -> None:
        """Swipe the file list by most of its height: down to its end first, then back up, then down again."""
        self.scrolls += 1
        ys = [int(n["y"]) for n in nodes if str(n["text"]).startswith("ggtts-")]
        top, bottom = (min(ys), max(ys)) if len(ys) > 1 else (600, 1600)
        x = max(int(n["x"]) for n in nodes if str(n["text"]).startswith("ggtts-")) if ys else 500
        down = (self.scrolls - 1) // SCROLLS_EACH_WAY % 2 == 0
        a, b = (bottom, top) if down else (top, bottom)
        self.note(f"scroll the file list {'down' if down else 'up'} for {CLIP}* or {EPUB}")
        self.adb.shell(f"input swipe {x} {a} {x} {b} 400")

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


def characters(text: str) -> int:
    """A text's size as the ladder counts it: every character but line breaks."""
    return len(text.replace("\n", ""))


def cut_at_punctuation(text: str, target: int) -> str:
    """The prefix of `text` ending at the punctuation mark nearest `target` characters; a sentence end wins a tie."""
    ends = [i + 1 for i, c in enumerate(text) if c in CUT]
    if not ends:
        raise SystemExit(f"device_flows: no punctuation to cut at near {target} characters")
    best = min(ends, key=lambda e: (abs(e - target), text[e - 1] not in SENTENCE_END))
    return text[:best]


def ladder(run_id: str = "") -> list[dict[str, object]]:
    """Every text of the clip-size fixture (SIZES_FIXTURE), TEXTS_PER_SIZE at each LADDER size, in an order shuffled
    from `run_id`, so rounds differ in order and a run can be repeated in its own order. Each rung names its source
    (the fixture and the item id) and the label its read is reported under."""
    items = json.loads(SIZES_FIXTURE.read_text(encoding="utf-8"))
    by_size = {size: sorted((i for i in items if i.get("target") == size), key=lambda i: i["id"]) for size in LADDER}
    short = [size for size, got in by_size.items() if len(got) != TEXTS_PER_SIZE]
    if short:
        raise SystemExit(f"device_flows: {SIZES_FIXTURE_NAME} does not hold {TEXTS_PER_SIZE} texts at sizes {short}")
    rungs = [{"size": size, "id": i["id"], "label": ladder_label(size, i["id"]),
              "source": f"{SIZES_FIXTURE_NAME}#{i['id']}", "characters": characters(i["text"]), "text": i["text"]}
             for size in LADDER for i in by_size[size]]
    random.Random(f"size-ladder {run_id}").shuffle(rungs)
    for n, rung in enumerate(rungs):
        rung["position"] = n
    return rungs


def load_profile(path: Path = PROFILE) -> dict:
    """The app's live-read benchmark profile, refused unless its texts are the clip-size fixture's, byte for byte as
    the fixture holds them (its hash) and item for item (id, size, text), and its order reads each once. The app reads
    the same file (lib/live_benchmark.dart), so a profile that drifts from the fixture the ladder reads fails here."""
    profile = json.loads(path.read_text(encoding="utf-8"))
    if profile.get("schema") != "ggtts-benchmark-profile/1":
        raise SystemExit(f"device_flows: {path.name} is not a ggtts-benchmark-profile/1 file")
    raw = SIZES_FIXTURE.read_bytes()
    if profile.get("texts_sha256") != hashlib.sha256(raw).hexdigest():
        raise SystemExit(f"device_flows: {path.name} names another {SIZES_FIXTURE_NAME} (texts_sha256)")
    fixture = [{"id": i["id"], "size": i["target"], "text": i["text"]} for i in json.loads(raw)]
    if profile.get("texts") != fixture:
        raise SystemExit(f"device_flows: {path.name} texts differ from {SIZES_FIXTURE_NAME}")
    ids = [t["id"] for t in fixture]
    if sorted(profile.get("order", [])) != sorted(ids) or profile.get("warmup") not in ids:
        raise SystemExit(f"device_flows: {path.name} must read every text once and warm up on one of them")
    return profile


def live_benchmark(flow: dict, profile: dict) -> dict | None:
    """The live-benchmark flow's report from its notes, if it ran the profile this checkout holds."""
    for note in flow.get("notes") or []:
        if isinstance(note, str) and note.startswith("live "):
            try:
                report = json.loads(note[len("live "):])
            except ValueError:
                return None
            if report.get("profile_id") != profile["id"] or report.get("texts_sha256") != profile["texts_sha256"]:
                raise SystemExit("device_flows: the app ran another benchmark profile than this checkout's")
            return report
    return None


def _validate_timing_trace_jsonl(trace: str, read_number: int) -> None:
    forbidden = {"text", "transcript", "audio", "path", "serial", "device", "device_id"}
    lines = trace.splitlines()
    if not lines:
        raise SystemExit(f"device_flows: read {read_number} timing trace is empty")
    for line_number, line in enumerate(lines, start=1):
        try:
            event = json.loads(line)
        except ValueError as exc:
            raise SystemExit(
                f"device_flows: read {read_number} timing trace line {line_number} is invalid JSON"
            ) from exc
        if not isinstance(event, dict) or event.get("format") != "ggtts-read-timing/1":
            raise SystemExit(
                f"device_flows: read {read_number} timing trace line {line_number} has an unknown format"
            )

        def check_keys(value: object) -> None:
            if isinstance(value, dict):
                for key, child in value.items():
                    if str(key).lower() in forbidden:
                        raise SystemExit(
                            f"device_flows: read {read_number} timing trace contains forbidden field {key}"
                        )
                    check_keys(child)
            elif isinstance(value, list):
                for child in value:
                    check_keys(child)

        check_keys(event)


def export_timing_traces(report: dict, out: Path) -> None:
    """Copy text-free per-read timing events beside the benchmark report.

    Trace filenames use profile order, never a device path or input text. The
    raw event JSONL remains in the app report for inspection; this relative file
    link lets the release packager include the events as independent payloads.
    """
    reads = report.get("reads")
    if not isinstance(reads, list):
        return
    trace_dir = out / "timing-traces"
    for index, read in enumerate(reads, start=1):
        if not isinstance(read, dict):
            continue
        trace = read.get("timing_trace_jsonl")
        if trace is None or trace == "":
            continue
        if not isinstance(trace, str):
            raise SystemExit(
                f"device_flows: read {index} timing_trace_jsonl is not text"
            )
        _validate_timing_trace_jsonl(trace, index)
        filename = f"read-{index:03d}.jsonl"
        trace_dir.mkdir(parents=True, exist_ok=True)
        (trace_dir / filename).write_text(
            trace.rstrip("\n") + "\n", encoding="utf-8", newline="\n"
        )
        read["timing_trace_file"] = f"timing-traces/{filename}"
TEXTS_FILE = "flow_texts.json"  # in the app's external files folder; the test reads it (FLOW_TEXTS_FILE)
# The prepared Kitten-TTS 2 voice every-engine reads with, pushed beside the texts (FLOW_KITTEN_VOICE names it). It is
# not in the repository: make one with `ggtts-kitten prepare` (crates/ggtts-kitten) and give it as --kitten-voice or
# GGTTS_FLOW_KITTEN_VOICE. Without it every-engine fails on Kitten-TTS 2, saying so.
KITTEN_VOICE_FILE = "kitten-voice.json"
DEFINES_LIMIT = 1000  # characters of dart-define values, all of which Gradle gets on its command line


def calibration_filters(chosen: list[str]) -> dict[str, str]:
    """The two historical short runs are deliberately ineligible as full ladders."""
    sizes = os.environ.get("FLOW_SIZES")
    render = os.environ.get("FLOW_RENDER")
    if sizes is None and render is None:
        return {}
    if chosen != [LADDER_FLOW] or sizes != "15,20,25,30" or render not in ("on", "off"):
        raise SystemExit("calibration requires --flows size-ladder, FLOW_SIZES=15,20,25,30 and FLOW_RENDER=on or off")
    return {"FLOW_SIZES": sizes, "FLOW_RENDER": render}


def flow_defines(run_id: str, chosen: list[str], cool: bool = False, kitten_voice: bool = False) -> dict[str, str]:
    """The dart-defines the flows run with: short values only, since Flutter passes each to Gradle on its command
    line, and a Windows command line holds about 8,000 characters. The texts travel as a file (TEXTS_FILE). With
    `cool`, the test waits for the host's signal (CoolHelper) before each flow."""
    defines = {"FLOW_TEXTS_FILE": TEXTS_FILE, "FLOW_RUN_ID": run_id, "FLOW_ONLY": ",".join(chosen)}
    defines.update(calibration_filters(chosen))
    if cool:
        defines["FLOW_COOL_GATE"] = "true"  # bool.fromEnvironment reads only "true"
    if kitten_voice:
        defines["FLOW_KITTEN_VOICE"] = KITTEN_VOICE_FILE
    head = git_head()
    if head:
        defines["GGTTS_GIT_REV"] = head  # the app's reports (the live benchmark's app_revision) name the commit
    size = sum(len(k) + len(v) for k, v in defines.items())
    if size > DEFINES_LIMIT:
        raise SystemExit(f"device_flows: dart-defines are {size} characters, over {DEFINES_LIMIT}")
    return defines


def texts(run_id: str = "") -> dict[str, object]:
    lines = STORY.read_text(encoding="utf-8").strip().split("\n")
    body = [l for l in lines[1:] if l.strip()]
    start = "\n".join(body[:3])
    count = characters(start)
    if count != 154:
        raise SystemExit(f"device_flows: {STORY} paragraphs 1 to 3 are {count} characters, not 154")
    story = "\n".join(lines)
    return {
        "short": SHORT,
        "story_start": start,
        "story": story,
        "long": "".join(body),
        "long_ceiling": LONG_CEILING,
        "epub": EPUB,
        "ladder": ladder(run_id),
    }


def ladder_label(size: int, item: str | None = None) -> str:
    """The read label the size-ladder flow gives a rung: "size 60 hk-060-b". app_flows_test.dart takes it from the
    texts file. Reports from before #991 labelled one read per size "size 60"."""
    return f"size {size}" + (f" {item}" if item else "")


def parse_rtf(line: object) -> float | None:
    """The read's RTF from the timing panel's line ("RTF 0.62: generation time ...")."""
    m = re.match(r"RTF ([0-9]+(?:\.[0-9]+)?)\b", str(line or ""))
    return float(m.group(1)) if m else None


def silence_s(read: dict) -> float | None:
    """The silence a listener heard after first audio in one read, summed over every gap: from the engine log the
    runner attaches (`engine.silences_s`), or None when the read has none."""
    gaps = (read.get("engine") or {}).get("silences_s")
    return round(sum(gaps), 2) if isinstance(gaps, list) else None


def longest_gap_s(read: dict) -> float | None:
    """The longest single silence after first audio in one read (0 for a read of one piece or none late), or None
    when the read has no engine log to say."""
    gaps = (read.get("engine") or {}).get("silences_s")
    return round(max(gaps, default=0.0), 2) if isinstance(gaps, list) else None


def ladder_entries(report: dict) -> list[dict[str, object]]:
    """The rungs a report declares, in the order read. A report from before #991 declares one per size with no label or
    source; its reads were labelled "size N"."""
    rungs = [r for r in report.get("ladder", []) if isinstance(r, dict) and isinstance(r.get("size"), int)]
    return rungs or [{"size": size} for size in LADDER]


def size_rows(report: dict) -> list[dict[str, object]]:
    """Per ladder size: every text's read (RTF, first audio, silence after first audio, position in the run) and the
    medians over the texts, from the size-ladder flow's reads in a device report."""
    flow = next((f for f in report.get("flows", []) if isinstance(f, dict) and f.get("name") == "size-ladder"), None)
    reads = {r.get("label"): r for r in (flow or {}).get("reads", []) if isinstance(r, dict)}
    rows: dict[int, dict[str, object]] = {}
    for n, rung in enumerate(ladder_entries(report)):
        size = rung["size"]
        label = rung.get("label") or ladder_label(size)
        read = reads.get(label, {})
        row = rows.setdefault(size, {"size": size, "items": []})
        row["items"].append({
            "label": label,
            "source": rung.get("source"),
            "characters": rung.get("characters"),
            "position": rung.get("position", n),
            "ended": read.get("ended"),
            "rtf": parse_rtf(read.get("rtf_line")),
            "first_audio_s": read.get("first_audio_s"),
            "silence_s": silence_s(read),
            "longest_gap_s": longest_gap_s(read),
            "rtf_line": read.get("rtf_line"),
            "steps": (read.get("engine") or {}).get("steps"),
        })
    out = []
    for size in sorted(rows):
        row, items = rows[size], rows[size]["items"]
        done = [i for i in items if i["ended"] == "completed" and i["rtf"] is not None]
        rtfs = [i["rtf"] for i in done]
        chars = [i["characters"] for i in items if isinstance(i["characters"], int)]
        row.update({
            "characters": chars[0] if len(set(chars)) == 1 else (f"{min(chars)}-{max(chars)}" if chars else None),
            "measured": len(done),
            "ended": "completed" if items and len(done) == len(items) else next(
                (i["ended"] for i in items if i["ended"] != "completed"), None),
            "rtf": _median(rtfs),
            "rtf_range": [min(rtfs), max(rtfs)] if rtfs else None,
            "first_audio_s": _median([i["first_audio_s"] for i in done]),
            "silence_s": _median([i["silence_s"] for i in done]),
            "longest_gap_s": _median([i["longest_gap_s"] for i in done]),
            "silence_measured": sum(1 for i in done if i["silence_s"] is not None),
            "rtf_line": next((i["rtf_line"] for i in items if i["ended"] != "completed" or i["rtf"] is None), None),
        })
        out.append(row)
    return out


def ladder_sources(report: dict) -> set[str]:
    """The source texts a report's ladder came from: one per fixture item; one unnamed source for a pre-#991 ladder
    cut from the story."""
    return {str(r.get("source") or "the story fixture, cut by size") for r in ladder_entries(report)}


def order_effect(rows: list[dict[str, object]]) -> dict[str, object]:
    """Whether a read's place in the run moved its speed: Spearman's rank correlation between position and each read's
    RTF over its size's median (so size drops out), over every completed ladder read. Reported, not judged: near 0
    means order did not matter; rounds shuffle the order, so comparing rounds shows it too."""
    pairs = [(i["position"], i["rtf"] / r["rtf"]) for r in rows for i in r["items"]
             if isinstance(i["rtf"], (int, float)) and r["rtf"] and isinstance(i["position"], int)]
    if len(pairs) < 4:
        return {"reads": len(pairs), "spearman": None}

    def ranks(values):
        order = sorted(range(len(values)), key=lambda k: values[k])
        out = [0.0] * len(values)
        k = 0
        while k < len(order):
            j = k
            while j + 1 < len(order) and values[order[j + 1]] == values[order[k]]:
                j += 1
            for m in range(k, j + 1):
                out[order[m]] = (k + j) / 2
            k = j + 1
        return out

    x, y = ranks([p[0] for p in pairs]), ranks([p[1] for p in pairs])
    mx, my = sum(x) / len(x), sum(y) / len(y)
    sx = sum((a - mx) ** 2 for a in x) ** 0.5
    sy = sum((b - my) ** 2 for b in y) ** 0.5
    rho = None if not sx or not sy else sum((a - mx) * (b - my) for a, b in zip(x, y)) / (sx * sy)
    return {"reads": len(pairs), "spearman": None if rho is None else round(rho, 2)}


def load_baselines(path: Path = BASELINES) -> dict:
    try:
        data = json.loads(Path(path).read_text(encoding="utf-8"))
    except FileNotFoundError:
        return {"schema": BASELINES_SCHEMA, "devices": {}}
    if data.get("schema") != BASELINES_SCHEMA:
        raise ValueError(f"{path}: schema {data.get('schema')!r}, not {BASELINES_SCHEMA}")
    return data


def _median(values: list[float]) -> float | None:
    values = sorted(v for v in values if isinstance(v, (int, float)))
    if not values:
        return None
    mid = len(values) // 2
    return values[mid] if len(values) % 2 else (values[mid - 1] + values[mid]) / 2


def benchmark_read(flow: dict) -> dict[str, object] | None:
    """The ui-benchmark flow's measured runs as one read: the median render-wall RTF and first software output of the
    runs that are not warm-up, from the benchmark report the flow keeps in its notes."""
    for note in flow.get("notes") or []:
        if isinstance(note, str) and note.startswith("benchmark "):
            try:
                bench = json.loads(note[len("benchmark "):])
            except ValueError:
                return None
            runs = [r for r in bench.get("runs", []) if isinstance(r, dict) and not r.get("warmup")
                    and r.get("status") == "complete"]
            first = _median([r.get("first_software_output_ms") for r in runs])
            rtf = _median([r.get("render_wall_rtf") for r in runs])
            return {"label": BENCHMARK_LABEL, "ended": "completed" if runs else None,
                    "rtf": None if rtf is None else round(rtf, 3),
                    "first_audio_s": None if first is None else round(first / 1000, 2)}
    return None


ENGINE_LINE = re.compile(r"^\s*(\d+\.\d+)\s+\d+\s+\d+\s+[VDIWEF]\s+ggtts\s*:\s?(.*)$")


def _fields(text: str) -> dict:
    """The JSON a tracing event carries after `fields_json=` (it ends the line in logcat), or {}."""
    at = text.find("fields_json=")
    if at < 0:
        return {}
    try:
        value, _ = json.JSONDecoder().raw_decode(text[at + len("fields_json="):])
    except ValueError:
        return {}
    return value if isinstance(value, dict) else {}


def engine_reads(lines) -> list[dict[str, object]]:
    """The engine's reads in a logcat capture (`-v epoch`, tag ggtts): each read's start time on the phone's clock, its
    chunk plan, every piece (its wall time, audio and engine time) and the end event's totals and step times."""
    reads: list[dict[str, object]] = []
    for line in lines:
        m = ENGINE_LINE.match(line)
        if not m:
            continue
        t, text = float(m.group(1)), m.group(2)
        if "read start:" in text:
            plan = re.search(r"(\d+) chunks of \[([0-9, ]*)\]", text)
            chars = [int(c) for c in plan.group(2).split(",") if c.strip()] if plan else None
            family = (_fields(text).get("settings") or {}).get("engine")
            reads.append({"start_epoch_s": t, "chunk_chars": chars, "pieces": [], "end": None,
                          "family": family if isinstance(family, str) else None})
        elif reads and re.search(r"\bpiece \d+:", text):
            f = _fields(text)
            reads[-1]["pieces"].append({"wall_s": round(t - reads[-1]["start_epoch_s"], 3),
                                        "audio_s": f.get("audio_s"), "at_s": f.get("at_s")})
        elif reads and re.search(r"\bread (done|cancelled|failed|stopped)\b", text):
            reads[-1]["end"] = _fields(text)
    return reads


def silences(pieces: list[dict[str, object]], *, digits: int = 2) -> list[float] | None:
    """The silence before each piece after the first, as a listener hears it: playback starts when piece 1 arrives and
    each later piece plays at its arrival or when the one before it ends, whichever is later. Arrival is the piece's
    wall time on the phone (logcat), so time the engine spent waiting for playback counts as it did for the listener."""
    if not pieces or any(not isinstance(p.get(k), (int, float)) for p in pieces for k in ("wall_s", "audio_s")):
        return None
    end = pieces[0]["wall_s"] + pieces[0]["audio_s"]
    gaps = []
    for p in pieces[1:]:
        gaps.append(round(max(0.0, p["wall_s"] - end), digits))
        end = max(end, p["wall_s"]) + p["audio_s"]
    return gaps


# How far before the app's tap an engine read may start and still be that read's (the two times come from one clock;
# this covers rounding only). There is no slack at the end: an engine read that starts after the app read ended is a
# later read's.
ENGINE_LEAD_S = 0.2
# How far the chunk plan's character total may differ from the app's count before the pairing is refused: the app
# counts every rune and the plan counts what the engine reads, so whitespace and line breaks may differ.
PLAN_CHARS_SLACK = 2
PLAN_CHARS_SLACK_REL = 0.05


def read_chars(read: dict) -> int | None:
    """The app's character count for a read ("238 characters", or a number), or None."""
    value = read.get("characters")
    if isinstance(value, int):
        return value
    m = re.match(r"\s*(\d+)", value) if isinstance(value, str) else None
    return int(m.group(1)) if m else None


def attach_engine(flows: list[dict], reads: list[dict[str, object]]) -> int:
    """Gives each app read the engine read that started inside its window (from ENGINE_LEAD_S before its
    `started_epoch_ms` to its `ended_epoch_ms`, both on the phone's clock, as app_flows_test.dart records them): its chunk
    plan, piece count, the silence after each piece and its per-frame step times, under `engine`. App reads are taken in
    the order they started, and each engine read goes to one app read at most, the first whose window holds it. A read
    the engine did not render (a replay) holds no engine start, so it gets none. When the plan's character total does
    not match the app's count, the pairing is refused: the read gets `engine.mismatch` and no gaps, so its silence reads
    as not measured rather than as another read's. Returns how many reads got an engine record they can be judged on."""
    app = sorted((read for flow in flows for read in flow.get("reads") or []
                  if isinstance(read.get("started_epoch_ms"), (int, float))
                  and isinstance(read.get("ended_epoch_ms"), (int, float))),
                 key=lambda read: read["started_epoch_ms"])
    used: set[int] = set()
    attached = 0
    for read in app:
        a, b = read["started_epoch_ms"] / 1000, read["ended_epoch_ms"] / 1000
        k = next((k for k, r in enumerate(reads) if k not in used and a - ENGINE_LEAD_S <= r["start_epoch_s"] <= b),
                 None)
        if k is None:
            continue
        used.add(k)
        r = reads[k]
        chars, plan = read_chars(read), r["chunk_chars"]
        total = sum(plan) if plan else None
        if chars is not None and (total is None
                                  or abs(total - chars) > max(PLAN_CHARS_SLACK, PLAN_CHARS_SLACK_REL * chars)):
            read["engine"] = {"mismatch": f"the engine read in this window planned {total} characters, the app counted "
                                          f"{chars}", "chunk_chars": plan, "silences_s": None, "steps": None}
            continue
        end = r["end"] or {}
        read["engine"] = {
            "chunk_chars": plan,
            "pieces": len(r["pieces"]),
            "reported_pieces": end.get("pieces"),
            "piece_wall_s": [p["wall_s"] for p in r["pieces"]],
            "piece_audio_s": [p["audio_s"] for p in r["pieces"]],
            "silences_s": silences(r["pieces"]),
            "rtf": end.get("rtf"),
            "steps": end.get("steps"),
            "family": r.get("family"),
        }
        attached += 1
    return attached


def check_leave_app(flows: list[dict]) -> None:
    """Fails a passed live-leave-app flow unless the engine log shows its read stopped generating early: fewer pieces
    than its chunk plan. Leaving the app interrupts the output, so a read that generated everything did so for nobody.
    Needs the engine record attach_engine() gave the read; without one the flow cannot be judged and fails."""
    for flow in flows:
        if flow.get("name") != "live-leave-app" or not flow.get("passed"):
            continue
        reads = [r for r in flow.get("reads") or [] if isinstance(r, dict)]
        engine = reads[0].get("engine") if reads else None
        plan = engine.get("chunk_chars") if isinstance(engine, dict) else None
        pieces = engine.get("pieces") if isinstance(engine, dict) else None
        if not isinstance(plan, list) or not isinstance(pieces, int):
            why = "no engine record for its read, so early stopping could not be checked"
        elif pieces >= len(plan):
            why = f"the engine made {pieces} of {len(plan)} planned pieces after the app left the screen"
        else:
            flow.setdefault("notes", []).append(f"leave the app: {pieces} of {len(plan)} planned pieces made")
            continue
        flow["passed"] = False
        flow.setdefault("notes", []).append(f"leave the app: {why}")
        say(f"FAIL live-leave-app: {why}")


def flow_reads(report: dict) -> dict[tuple[str, str], dict[str, object]]:
    """Every read in a device report, keyed by (flow, read label): how it ended, its RTF and its first audio. A label
    repeated inside one flow gets " #2", " #3"; the ui-benchmark flow contributes its median as one read."""
    out: dict[tuple[str, str], dict[str, object]] = {}
    for flow in report.get("flows", []):
        if not isinstance(flow, dict) or not flow.get("name") or flow["name"] in FUNCTIONAL_FLOWS:
            continue
        reads = [r for r in flow.get("reads") or [] if isinstance(r, dict)]
        rows = [{"label": r.get("label"), "ended": r.get("ended"), "rtf": parse_rtf(r.get("rtf_line")),
                 "first_audio_s": r.get("first_audio_s"), "rtf_line": r.get("rtf_line")} for r in reads]
        bench = benchmark_read(flow)
        if bench:
            rows.append(bench)
        for row in rows:
            label, n = str(row["label"]), 2
            while (flow["name"], label) in out:
                label, n = f"{row['label']} #{n}", n + 1
            out[(flow["name"], label)] = {k: row.get(k) for k in ("ended", "rtf", "first_audio_s", "rtf_line")}
    return out


def rtf_allowance(base: float) -> float:
    """How far a read's RTF may rise over its baseline: RTF_RISE_ABS or RTF_RISE_REL of the baseline, the larger."""
    return max(RTF_RISE_ABS, RTF_RISE_REL * base)


def report_engine(report: dict) -> tuple[str | None, str | None]:
    """The engine family a report's reads ran on, and why not when it cannot be said. It is the family the engine's own
    log named at each read's start (`engine.family`, from attach_engine). A report none of whose reads names one is
    from before the log did, and is DEFAULT_ENGINE's. Reads on more than one family are no one engine's speed, so
    such a report is compared with no baseline."""
    families = sorted({f for flow in report.get("flows") or []
                       if isinstance(flow, dict) and flow.get("name") not in FUNCTIONAL_FLOWS
                       for read in flow.get("reads") or [] if isinstance(read, dict)
                       for f in [(read.get("engine") or {}).get("family")] if isinstance(f, str) and f})
    if len(families) > 1:
        return None, "the reads ran on more than one engine (" + ", ".join(families) + ")"
    return (families[0] if families else DEFAULT_ENGINE), None


def engine_baseline(baselines: dict, model: str | None, engine: str | None) -> dict | None:
    """The stored baseline of `engine` on the phone `model`: the phone's own entry for DEFAULT_ENGINE, the entry under
    its `engines` for any other family. None when there is none."""
    phone = (baselines.get("devices") or {}).get(model) if model else None
    if not isinstance(phone, dict) or not engine:
        return None
    if engine == DEFAULT_ENGINE:
        return phone if isinstance(phone.get("reads"), dict) else None
    entry = (phone.get("engines") or {}).get(engine)
    return entry if isinstance(entry, dict) else None


def check_regressions(report: dict, baselines: dict | None = None) -> dict[str, object]:
    """Each read compared with the same phone model's baseline for the same flow and read label. A read fails when its
    RTF rises by more than rtf_allowance() or its first audio by more than FIRST_AUDIO_SLACK_S. Stopped reads and
    replays are compared only with their own baselines, and only when they ended the same way. A stopped read is
    judged on first audio only: its RTF depends on when the stop lands, so it is reported and never judged. A
    baselined number the current read does not give (an RTF line that does not parse, a missing first audio) is
    listed under not_compared, never skipped silently.

    A size-ladder read is compared and listed like any other, but not judged on its own: one shuffled read varies by
    more than RTF_RISE_REL from one cold run to the next. The ladder is judged per size instead (ladder_sizes): the
    median of the size's reads against the median of the same texts' baseline reads, with the same allowances.

    Each engine is compared with its own baseline on the phone (engine_baseline), never another engine's. An engine
    other than DEFAULT_ENGINE with no baseline there is `incomplete`, named as unmeasured: nothing says how fast it
    was, and the clip-size bars were set from DEFAULT_ENGINE's reads. DEFAULT_ENGINE on a phone with no entry is held
    to those bars alone, as before. A report whose reads ran on more than one engine is `incomplete` too."""
    baselines = baselines if baselines is not None else load_baselines()
    model = (report.get("phone") or {}).get("model")
    engine, mixed = report_engine(report)
    base = engine_baseline(baselines, model, engine)
    stored = (base or {}).get("reads") or {}
    failures, compared, unmatched = [], [], []
    unmeasured = []
    if mixed:
        unmeasured.append(f"unmeasured: {mixed}; a speed run reads with one engine")
    elif base is None and engine != DEFAULT_ENGINE:
        unmeasured.append(f"unmeasured: no {engine} baseline for {model or 'this phone'}; record one with "
                          f"--record-baseline")
    whose = f"{model} {engine}" if engine and engine != DEFAULT_ENGINE else f"{model}"
    ladder: dict[int, list[tuple[dict, dict]]] = {}
    for (flow, label), now in flow_reads(report).items():
        was = (stored.get(flow) or {}).get(label)
        if not isinstance(was, dict):
            unmatched.append(f"{flow} / {label}: no baseline")
            continue
        if was.get("ended") != now["ended"]:
            unmatched.append(f"{flow} / {label}: ended {now['ended']}, baseline ended {was.get('ended')}")
            continue
        judge_rtf = now["ended"] not in UNJUDGED_RTF
        row = {"flow": flow, "read": label, "ended": now["ended"], "rtf": now["rtf"], "rtf_baseline": was.get("rtf"),
               "rtf_judged": judge_rtf, "first_audio_s": now["first_audio_s"],
               "first_audio_baseline_s": was.get("first_audio_s")}
        compared.append(row)
        old, new = was.get("rtf"), now["rtf"]
        number = (int, float)
        size = re.match(r"size (\d+)\b", label) if flow == LADDER_FLOW else None
        if size:
            row["gated"] = False  # judged by its size's median below
            ladder.setdefault(int(size.group(1)), []).append((was, now))
        if isinstance(old, number) and not isinstance(new, number):
            unmatched.append(f"{flow} / {label}: RTF not compared, the RTF line {now.get('rtf_line')!r} does not "
                             f"parse (baseline RTF {old:.2f})")
        if isinstance(was.get("first_audio_s"), number) and not isinstance(now["first_audio_s"], number):
            unmatched.append(f"{flow} / {label}: first audio not compared, none recorded (baseline "
                             f"{was['first_audio_s']:.2f} s)")
        if size:
            continue
        if judge_rtf and isinstance(old, number) and isinstance(new, number)                 and round(new - old, 6) > round(rtf_allowance(old), 6):
            failures.append(f"{flow} / {label}: RTF {old:.2f} -> {new:.2f} (+{new - old:.2f}, allowed "
                            f"+{rtf_allowance(old):.2f}) against the {whose} {base.get('release')} baseline")
        old, new = was.get("first_audio_s"), now["first_audio_s"]
        if isinstance(old, (int, float)) and isinstance(new, (int, float)) and round(new - old, 6) > FIRST_AUDIO_SLACK_S:
            failures.append(f"{flow} / {label}: first audio {old:.2f} s -> {new:.2f} s (+{new - old:.2f} s, allowed "
                            f"+{FIRST_AUDIO_SLACK_S:.1f} s) against the {whose} {base.get('release')} baseline")
    sizes = ladder_sizes(ladder)
    for row in sizes:
        where = f"{LADDER_FLOW} / size {row['size']} median of {row['reads']}"
        old, new = row["rtf_baseline"], row["rtf"]
        if old is not None and new is not None and round(new - old, 6) > round(rtf_allowance(old), 6):
            failures.append(f"{where}: RTF {old:.2f} -> {new:.2f} (+{new - old:.2f}, allowed "
                            f"+{rtf_allowance(old):.2f}) against the {whose} {base.get('release')} baseline")
        old, new = row["first_audio_baseline_s"], row["first_audio_s"]
        if old is not None and new is not None and round(new - old, 6) > FIRST_AUDIO_SLACK_S:
            failures.append(f"{where}: first audio {old:.2f} s -> {new:.2f} s (+{new - old:.2f} s, allowed "
                            f"+{FIRST_AUDIO_SLACK_S:.1f} s) against the {whose} {base.get('release')} baseline")
    return {
        "status": "fail" if failures else "incomplete" if unmeasured else "pass",
        "engine": engine,
        "baseline": {"model": model, "engine": engine, "release": base.get("release"),
                     "commit": base.get("commit")} if base else None,
        "problems": failures + unmeasured,
        "compared": compared,
        "ladder_sizes": sizes,
        "not_compared": unmatched,
    }


def ladder_sizes(ladder: dict[int, list[tuple[dict, dict]]]) -> list[dict[str, object]]:
    """Per ladder size, the median RTF and first audio of its reads that have a baseline read of the same text, beside
    the median of those baseline reads. A number enters only where both the read and its baseline give one (and, for
    RTF, the read is judged), so both medians cover the same texts."""
    number = (int, float)
    out = []
    for size, pairs in sorted(ladder.items()):
        rtf = [(w["rtf"], n["rtf"]) for w, n in pairs if n["ended"] not in UNJUDGED_RTF
               and isinstance(w.get("rtf"), number) and isinstance(n["rtf"], number)]
        first = [(w["first_audio_s"], n["first_audio_s"]) for w, n in pairs
                 if isinstance(w.get("first_audio_s"), number) and isinstance(n["first_audio_s"], number)]
        out.append({"size": size, "reads": len(pairs),
                    "rtf": _median([n for _, n in rtf]), "rtf_baseline": _median([w for w, _ in rtf]),
                    "first_audio_s": _median([n for _, n in first]),
                    "first_audio_baseline_s": _median([w for w, _ in first])})
    return out


def rtf_bar(size: int) -> float:
    """The RTF bar a ladder size is held to: below SHORT_READ_CHARS, the bar in SHORT_RTF_BARS of the largest listed
    size at or under it (the smallest listed size's bar below that); RTF_BAR from SHORT_READ_CHARS up."""
    if size >= SHORT_READ_CHARS:
        return RTF_BAR
    listed = sorted(SHORT_RTF_BARS)
    return SHORT_RTF_BARS[max([n for n in listed if n <= size] or listed[:1])]


# Playback objectives (#1003). Keep the existing release bars separate from tuning eligibility.
LIVE_GAP_S = 0.8
LIVE_START_S = 10.0


def live_tuning(report: dict) -> dict:
    """Screen a candidate before comparing throughput. One late piece can be invisible in a size median."""
    expected = {r["label"]: (r["source"], r["size"]) for r in ladder()}
    declared = ladder_entries(report)
    flows = [f for f in report.get("flows", []) if isinstance(f, dict) and f.get("name") == LADDER_FLOW]
    reads = [r for f in flows for r in f.get("reads", []) if isinstance(r, dict)]
    problems, missing, gaps, starts = [], [], [], []
    totals = {}
    if len(flows) != 1 or flows[0].get("passed") is not True:
        missing.append("expected one successful size-ladder flow")
    sources = {r.get("label"): (r.get("source"), r["size"]) for r in declared}
    if (len(declared) != len(expected) or sources != expected
            or len(reads) != len(expected) or {r.get("label") for r in reads} != expected.keys()):
        missing.append("expected one completed read of each size fixture")
    if report_engine(report)[0] is None:
        missing.append("mixed engine families")
    for read in reads:
        label = read.get("label")
        engine = read.get("engine") or {}
        n = engine.get("pieces")
        walls, audio = engine.get("piece_wall_s"), engine.get("piece_audio_s")
        first = read.get("first_audio_s")
        if (read.get("ended") != "completed" or not engine.get("family")
                or parse_rtf(read.get("rtf_line")) is None
                or type(n) is not int or n < 1 or engine.get("reported_pieces") != n
                or not isinstance(walls, list) or not isinstance(audio, list) or len(walls) != n or len(audio) != n
                or any(type(x) not in (int, float) or not math.isfinite(x) or x < 0 for x in [first, *walls, *audio])
                or any(x == 0 for x in audio) or walls != sorted(walls)):
            missing.append(f"{label}: missing or inconsistent live delivery timing")
            continue
        waits = silences([{"wall_s": w, "audio_s": a} for w, a in zip(walls, audio)], digits=6)
        if label in expected:
            totals.setdefault(expected[label][1], []).append(sum(waits))
        gaps.extend(waits)
        starts.append(first)
        if max(waits, default=0) > LIVE_GAP_S:
            problems.append(f"{label}: longest gap {max(waits):.3f} s")
        if first > LIVE_START_S:
            problems.append(f"{label}: first audio {first:.3f} s")
    for size, values in sorted(totals.items()):
        if len(values) == TEXTS_PER_SIZE and _median(values) > GAP_BAR_S:
            problems.append(f"size {size}: median total silence {_median(values):.3f} s")
    return {"status": "fail" if problems else "incomplete" if missing else "pass",
            "measured": len(starts), "expected": len(expected),
            "median_total_limit_s": GAP_BAR_S, "long_gaps": sum(g > LIVE_GAP_S for g in gaps), "max_gap_s": LIVE_GAP_S,
            "longest_gap_s": max(gaps, default=0.0) if starts else None,
            "max_first_audio_s": LIVE_START_S, "latest_start_s": max(starts, default=None),
            "problems": problems + missing}


def check_gaps(rows: list[dict[str, object]]) -> dict[str, object]:
    """The silence bar (#991): `fail` when a ladder size's median read has more than GAP_BAR_S of silence after first
    audio, summed over every gap; `incomplete` when a completed read carries no gap measurement. Blocking only when
    GAPS_BLOCK is set; otherwise the verdict is reported beside the speed check and changes nothing."""
    failures, unmeasured = [], []
    for row in rows:
        if row["size"] < MIN_GATED_CHARS or not row["measured"]:
            continue
        name = f"size {row['size']}"
        if row["silence_measured"] < row["measured"]:
            unmeasured.append(f"{name}: silence not measured on {row['measured'] - row['silence_measured']} of "
                              f"{row['measured']} reads (no engine log, or a plan that does not match the read)")
        elif row["silence_s"] > GAP_BAR_S:
            each = ", ".join(f"{i['silence_s']:.1f}" for i in row["items"] if i["silence_s"] is not None)
            failures.append(f"{name}: median silence after first audio {row['silence_s']:.1f} s, over the bar "
                            f"{GAP_BAR_S:.1f} s (reads: {each} s)")
    return {"status": "fail" if failures else "incomplete" if unmeasured else "pass", "blocking": GAPS_BLOCK,
            "bar_s": GAP_BAR_S, "problems": failures + unmeasured}


def check_sizes(report: dict) -> dict[str, object]:
    """The clip-size bar, by the median of each size's texts: `fail` when a size of MIN_GATED_CHARS or more is at its
    bar (rtf_bar()) or above, `incomplete` when a gated size was not measured or the ladder came from one source text
    (refused: one text's wording measures that text), else `pass`. Each problem names the size and the numbers. The
    gap check rides along (check_gaps) and counts only when GAPS_BLOCK is set."""
    rows = size_rows(report)
    failures, unmeasured = [], []
    sources = ladder_sources(report)
    if len(sources) < 2:
        unmeasured.append(f"refused: every ladder size comes from one source text ({next(iter(sources))}); the size "
                          f"check reads {SIZES_FIXTURE_NAME}, {TEXTS_PER_SIZE} texts per size")
    for row in rows:
        size, chars = row["size"], row["characters"]
        if size < MIN_GATED_CHARS:  # the ladder's own size, never a count the report supplies
            continue
        name = f"size {size}" + (f" ({chars} characters)" if chars is not None else "")
        rtf = row["rtf"]
        if row["ended"] != "completed" or rtf is None:
            unmeasured.append(f"{name}: not measured (ended {row['ended']}, RTF line {row['rtf_line']!r})")
        elif rtf >= rtf_bar(size):
            spread = row["rtf_range"]
            failures.append(f"{name}: RTF {rtf:.2f}, at or above the bar {rtf_bar(size):.2f}"
                            + (f" (median of {row['measured']}, range {spread[0]:.2f}-{spread[1]:.2f})"
                               if row["measured"] > 1 else ""))
    gaps = check_gaps(rows)
    if GAPS_BLOCK:
        if gaps["status"] == "fail":
            failures += gaps["problems"]
        elif gaps["status"] == "incomplete":
            unmeasured += gaps["problems"]
    return {"status": "fail" if failures else "incomplete" if unmeasured else "pass",
            "problems": failures + unmeasured, "sizes": rows, "gaps": gaps, "order": order_effect(rows)}


def check_speed(report: dict, baselines: dict | None = None, sizes: bool = True) -> dict[str, object]:
    """The device report's speed verdict, the one implementation the runner and the release gate share: the clip-size
    bar (when `sizes`) and the comparison with the stored baseline. `fail` beats `incomplete` beats `pass`."""
    size_part = check_sizes(report) if sizes else None
    regress = check_regressions(report, baselines)
    states = [regress["status"]] + ([size_part["status"]] if size_part else [])
    status = "fail" if "fail" in states else "incomplete" if "incomplete" in states else "pass"
    return {
        "status": status,
        "bars": {"rtf_bar": RTF_BAR, "short_rtf_bars": {str(k): v for k, v in sorted(SHORT_RTF_BARS.items())},
                 "short_read_chars": SHORT_READ_CHARS,
                 "min_gated_chars": MIN_GATED_CHARS, "rtf_rise_abs": RTF_RISE_ABS,
                 "rtf_rise_rel": RTF_RISE_REL, "first_audio_rise_s": FIRST_AUDIO_SLACK_S,
                 "gap_bar_s": GAP_BAR_S, "gaps_block": GAPS_BLOCK, "sizes_fixture": SIZES_FIXTURE_NAME},
        "problems": (size_part["problems"] if size_part else []) + regress["problems"],
        "sizes": size_part["sizes"] if size_part else None,
        "live_tuning": live_tuning(report) if sizes else None,
        "gaps": size_part["gaps"] if size_part else None,
        "order": size_part["order"] if size_part else None,
        "regressions": regress,
    }


def speed_table(verdict: dict) -> str:
    b, base = verdict["bars"], verdict["regressions"]["baseline"]
    if "short_rtf_bars" in b:
        short = ", ".join(f"{v:.2f} at {k}" for k, v in b["short_rtf_bars"].items()) + " characters, "
    elif "short_rtf_bar" in b:  # a verdict from before the per-size bars
        short = f"{b['short_rtf_bar']:.2f} for {b['min_gated_chars']}-{b['short_read_chars'] - 1} characters, "
    else:
        short = ""
    lines = [f"speed: {verdict['status']} (RTF under {short}{b['rtf_bar']:.2f} for "
             f"{b.get('short_read_chars', b['min_gated_chars'])}+ characters; "
             f"against the baseline, RTF may rise by {b['rtf_rise_abs']:.2f} or {b['rtf_rise_rel']:.0%}, the larger, "
             f"and first audio by {b['first_audio_rise_s']:.1f} s; engine "
             f"{verdict['regressions'].get('engine') or 'not one'}; baseline: "
             f"{base or 'none stored for this phone and engine'})"]
    tuning = verdict.get("live_tuning")
    if tuning:
        lines.insert(0, f"live tuning: {tuning['status']} ({tuning['measured']}/{tuning['expected']} reads, "
                     f"{tuning['long_gaps']} gaps over {tuning['max_gap_s']} s, "
                     f"median total silence limit {tuning['median_total_limit_s']} s per size, "
                     f"first audio limit {tuning['max_first_audio_s']} s)")
        lines[1:1] = [f"  tuning: {problem}" for problem in tuning["problems"]]
    def num(v, unit="", fmt="{:.2f}"):
        return "-" if v is None else fmt.format(v) + unit

    for r in verdict["sizes"] or []:
        items = r.get("items")
        if items is None:  # a verdict from before #991
            lines.append(f"  size {r['size']:>3} ({r['characters']} chars): RTF {r['rtf']}, first audio "
                         f"{r['first_audio_s']} s, {r['ended']}")
            continue
        spread = r.get("rtf_range")
        # Gaps first: they are what a listener hears, and the order every engine's table is read in.
        lines.append(f"  size {r['size']:>3} ({r['characters']} chars, {r['measured']}/{len(items)} read): silence "
                     f"after first audio {num(r['silence_s'], ' s', '{:.1f}')}, longest gap "
                     f"{num(r.get('longest_gap_s'), ' s', '{:.1f}')}, RTF {num(r['rtf'])}"
                     + (f" [{spread[0]:.2f}-{spread[1]:.2f}]" if spread else "")
                     + f", first audio {num(r['first_audio_s'], ' s', '{:.1f}')}")
        for i in items:
            st = i.get("steps") or {}
            # Whatever step times the engine reports, by its own names (they differ by engine).
            step = ", ".join(f"{k} {v:.1f}" for k, v in st.items()
                             if k.endswith("_ms") and isinstance(v, (int, float)) and not isinstance(v, bool))
            lines.append(f"      {i['label']} (#{i['position']}): silence {num(i['silence_s'], ' s', '{:.1f}')}, "
                         f"longest gap {num(i.get('longest_gap_s'), ' s', '{:.1f}')}, RTF {num(i['rtf'])}, first "
                         f"audio {num(i['first_audio_s'], ' s', '{:.1f}')}"
                         + (f", ms a frame: {step}" if step else "") + f", {i['ended']}")
    gaps = verdict.get("gaps")
    if gaps:
        lines.append(f"  silence after first audio: {gaps['status']} against {gaps['bar_s']:.1f} s per size "
                     f"({'blocking' if gaps['blocking'] else 'reported only, GAPS_BLOCK is off'})")
        lines += [f"    {p}" for p in gaps["problems"]]
    order = verdict.get("order")
    if order and order.get("spearman") is not None:
        lines.append(f"  order: Spearman {order['spearman']:+.2f} between a read's place in the run and its RTF over "
                     f"its size's median ({order['reads']} reads; near 0, order did not matter)")
    for r in verdict["regressions"]["compared"]:
        lines.append(f"  {r['flow']} / {r['read']}: RTF {r['rtf_baseline']} -> {r['rtf']}"
                     f"{'' if r['rtf_judged'] else ' (stopped: not judged)'}, first audio "
                     f"{r['first_audio_baseline_s']} -> {r['first_audio_s']} s"
                     f"{' (judged by its size median)' if r.get('gated') is False else ''}")
    for r in verdict["regressions"].get("ladder_sizes") or []:
        lines.append(f"  {LADDER_FLOW} / size {r['size']} median of {r['reads']}: RTF {num(r['rtf_baseline'])} -> "
                     f"{num(r['rtf'])}, first audio {num(r['first_audio_baseline_s'], ' s', '{:.1f}')} -> "
                     f"{num(r['first_audio_s'], ' s', '{:.1f}')}")
    lines += [f"  not compared: {n}" for n in verdict["regressions"]["not_compared"] if "no baseline" not in n]
    lines += [f"  {p}" for p in verdict["problems"]]
    return "\n".join(lines)


def baseline_entry(report: dict, release: str) -> dict[str, object]:
    """The numbers a baseline keeps for one report: per flow and read label, how it ended, its RTF and first audio.
    Nothing else: no serial, path or text."""
    reads: dict[str, dict[str, object]] = {}
    for (flow, label), row in sorted(flow_reads(report).items()):
        reads.setdefault(flow, {})[label] = {k: row[k] for k in ("ended", "rtf", "first_audio_s")}
    return {"release": release, "commit": report.get("commit"), "reads": reads}


def complete_ladder(report: dict) -> bool:
    """Check the entire fixed fixture, independently of the subset declared in a report."""
    expected = {r["label"]: (r["size"], r["source"], r["characters"]) for r in ladder()}
    declared = report.get("ladder")
    if not isinstance(declared, list) or len(declared) != len(expected):
        return False
    actual = {r["label"]: (r.get("size"), r.get("source"), r.get("characters"))
              for r in declared if isinstance(r, dict) and isinstance(r.get("label"), str)}
    if actual != expected:
        return False
    reads = {label: row for (flow, label), row in flow_reads(report).items() if flow == LADDER_FLOW}
    return reads.keys() == expected.keys() and all(
        row["ended"] == "completed" and all(
            type(row[key]) in (int, float) and math.isfinite(row[key]) and row[key] > 0
            for key in ("rtf", "first_audio_s")
        ) for row in reads.values()
    )


def record_baseline(report_paths, release: str, path: Path = BASELINES) -> int:
    """Stores reports' numbers as the baseline for their phone model. Each report must be from a clean checkout, with
    every flow passed; its speed is recorded as it was, so a slow release is the bar the next one must not fall below.
    Several reports from one phone and one commit may be given, each a separate run of some flows (so each flow can
    start cold): their flows replace those flows in the phone's stored entry, a flow no report ran keeps its stored
    numbers, and the entry's `sources` says which release and commit each flow's numbers come from."""
    if isinstance(report_paths, (str, Path)):
        report_paths = [report_paths]
    reports = []
    for report_path in report_paths:
        report = json.loads(Path(report_path).read_text(encoding="utf-8"))
        model = (report.get("phone") or {}).get("model")
        flows = [f for f in report.get("flows", []) if isinstance(f, dict)]
        if not model or report.get("dirty") is not False or not flows or not all(f.get("passed") is True for f in flows):
            say(f"not a baseline: {report_path}: phone model {model!r}, dirty {report.get('dirty')!r}, "
                f"flows passed {[f.get('name') for f in flows if f.get('passed') is True]}")
            return 1
        if any(f.get("name") == LADDER_FLOW for f in flows) and not complete_ladder(report):
            say(f"not a baseline: {report_path}: size-ladder needs every fixture label exactly once, "
                "with completed reads, RTF and first audio")
            return 1
        reports.append(report)
    models = {r["phone"]["model"] for r in reports}
    commits = {r.get("commit") for r in reports}
    ran = [f.get("name") for r in reports for f in r["flows"] if isinstance(f, dict)]
    engines = {report_engine(r)[0] for r in reports}
    if len(models) > 1 or len(commits) > 1 or len(ran) != len(set(ran)) or len(engines) > 1 or None in engines:
        say(f"not a baseline: the reports must share one phone model, one commit and one engine and not repeat a "
            f"flow (models {sorted(models)}, commits {sorted(map(str, commits))}, engines "
            f"{sorted(map(str, engines))}, flows {ran})")
        return 1
    model, commit, engine = models.pop(), commits.pop(), engines.pop()
    data = load_baselines(path)
    phone = data.setdefault("devices", {}).get(model) or {}
    old = engine_baseline(data, model, engine) or {}
    entry = {"release": release, "commit": commit, "reads": {}, "sources": {}}
    for flow, reads in (old.get("reads") or {}).items():
        entry["reads"][flow] = reads
        entry["sources"][flow] = (old.get("sources") or {}).get(flow) or {"release": old.get("release"),
                                                                          "commit": old.get("commit")}
    for report in reports:
        for flow, reads in baseline_entry(report, release)["reads"].items():
            entry["reads"][flow] = reads
            entry["sources"][flow] = {"release": release, "commit": commit}
    entry["reads"] = dict(sorted(entry["reads"].items()))
    entry["sources"] = dict(sorted(entry["sources"].items()))
    if engine == DEFAULT_ENGINE:
        if phone.get("engines"):  # the other engines' baselines on this phone stay
            entry["engines"] = phone["engines"]
        data["devices"][model] = entry
    else:
        phone.setdefault("engines", {})[engine] = entry
        phone["engines"] = dict(sorted(phone["engines"].items()))
        data["devices"][model] = phone
    Path(path).write_text(json.dumps(data, ensure_ascii=False, indent=2) + "\n", encoding="utf-8", newline="\n")
    say(f"baseline for {model} ({engine}) from {release} ({len(reports)} report(s)): {path}")
    return 0


def make_epub(path: Path, title: str | None = None, chapters: list[tuple[str, list[str]]] | None = None,
              language: str = "yue") -> None:
    """An EPUB 3 of `chapters`, by default two chapters from the story fixture."""
    if chapters is None:
        lines = STORY.read_text(encoding="utf-8").strip().split("\n")
        title, body = lines[0], [l for l in lines[1:] if l.strip()]
        chapters = [("第一章", body[:3]), ("第二章", body[3:])]

    def xhtml(name, paras):
        ps = "".join(f"<p>{p}</p>" for p in paras)
        return (
            f'<?xml version="1.0" encoding="utf-8"?><html xmlns="http://www.w3.org/1999/xhtml" lang="{language}">'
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
            f'<dc:identifier id="id">{path.stem}</dc:identifier><dc:title>{title}</dc:title>'
            f"<dc:language>{language}</dc:language></metadata><manifest>"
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


def utc_stamp(when: dt.datetime) -> str:
    """A UTC time to the second, as every release stage is recorded: 2026-12-12T15:38:25Z."""
    return when.astimezone(dt.timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ")


def main(argv: list[str] | None = None) -> int:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--serial", required=True, help="adb serial of the phone")
    ap.add_argument("--out", required=True, type=Path, help="directory for report.json and screenshots")
    ap.add_argument("--fresh", action="store_true", help="start from a fresh install and download the model")
    ap.add_argument("--flows", default="",
                    help=f"comma-separated subset of: {','.join(FLOWS)}; or the opt-in {','.join(OPT_IN_FLOWS)}")
    ap.add_argument("--flutter", default=shutil.which("flutter") or "flutter")
    ap.add_argument("--adb", default=shutil.which("adb") or "adb")
    ap.add_argument("--timeout-min", type=float, default=180,
                    help="whole-run limit; with --cool-to, each flow's longest wait is added to it")
    ap.add_argument("--cool-to", type=float, metavar="C",
                    help="before each flow, rest the phone until its battery and processor (AP sensor, where it has "
                         "one) read C or below, so every flow is measured cold; each wait is recorded in the report")
    ap.add_argument("--cool-min-s", type=float, default=COOL_MIN_S, help="with --cool-to, the least rest before a flow")
    ap.add_argument("--cool-max-s", type=float, default=COOL_MAX_S,
                    help="with --cool-to, the longest wait before a flow; the flow then starts and the wait is "
                         "recorded as timed out")
    ap.add_argument("--check-speed", type=Path, metavar="REPORT",
                    help="print the speed verdict for a report: the clip-size bar and the baseline comparison")
    ap.add_argument("--record-baseline", type=Path, metavar="REPORT", nargs="+",
                    help="store the reports' RTF and first audio per read as their phone's baseline (needs --release); "
                         "several reports of one phone and commit, each replacing whole flows only. "
                         "A partial size-ladder is refused. See benchmarks/calibration/fold5-30.md for cold repeats.")
    ap.add_argument("--release", help="the release the baseline was measured on")
    ap.add_argument("--kitten-voice", type=Path, default=os.environ.get("GGTTS_FLOW_KITTEN_VOICE") or None,
                    help="a prepared Kitten-TTS 2 voice (ggtts-kitten prepare) for every-engine; default "
                         "$GGTTS_FLOW_KITTEN_VOICE")
    if argv is None:
        argv = sys.argv[1:]
    if "--check-speed" in argv or "--record-baseline" in argv:
        for action in ap._actions:
            action.required = False
    args = ap.parse_args(argv)
    if args.check_speed:
        report = json.loads(args.check_speed.read_text(encoding="utf-8"))
        ran = {f.get("name") for f in report.get("flows", []) if isinstance(f, dict)}
        verdict = check_speed(report, sizes="size-ladder" in ran)
        print(speed_table(verdict))
        return {"pass": 0, "fail": 1}.get(verdict["status"], 2)
    if args.record_baseline:
        if not args.release:
            say("--record-baseline needs --release")
            return 2
        return record_baseline(args.record_baseline, args.release)
    if not args.serial or not args.out:
        ap.error("--serial and --out are required")

    chosen = [f for f in (args.flows.split(",") if args.flows else FLOWS) if f]
    unknown = sorted(set(chosen) - set(FLOWS) - set(OPT_IN_FLOWS))
    if unknown:
        say(f"unknown flows: {unknown}")
        return 2
    filters = calibration_filters(chosen)
    profile = load_profile() if "live-benchmark" in chosen else None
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
    run_started = dt.datetime.now(dt.timezone.utc)
    run_id = run_started.strftime("%Y%m%dT%H%M%SZ")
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
        # The texts go to the app's external files folder as a file, not as a dart-define: Flutter hands every
        # define to Gradle on its command line, and the size ladder made that line too long for Windows.
        texts_file = Path(tmp) / TEXTS_FILE
        flow_texts = texts(run_id)
        texts_file.write_text(json.dumps(flow_texts, ensure_ascii=False), encoding="utf-8")
        app_files = f"/sdcard/Android/data/{PACKAGE}/files"
        adb.shell(f"mkdir -p {app_files}")
        adb.run("push", str(texts_file), f"{app_files}/{TEXTS_FILE}")
        kitten = args.kitten_voice is not None and "every-engine" in chosen
        if kitten:
            if not Path(args.kitten_voice).is_file():
                say(f"--kitten-voice {args.kitten_voice} is not a file")
                return 2
            adb.run("push", str(args.kitten_voice), f"{app_files}/{KITTEN_VOICE_FILE}")
        defines = Path(tmp) / "flows.json"
        defines.write_text(json.dumps(flow_defines(run_id, chosen, cool=args.cool_to is not None,
                                                   kitten_voice=kitten)), encoding="utf-8")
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
        # A picker left open by an earlier run (a timed-out flow) sits over the app, so the test never starts and the
        # helper keeps answering the stale picker. Close any before the run.
        for picker in PICKERS:
            adb.shell(f"am force-stop {picker}", check=False)
        helper = PickerHelper(adb)
        helper.start()
        adb.shell(f"run-as {PACKAGE} rm -f files/{AWAY} files/{BACK}", check=False)
        away = AwayHelper(adb)
        away.start()
        cooler = None
        if args.cool_to is not None:
            adb.shell(f"run-as {PACKAGE} rm -f files/{COOL_WAIT} files/{COOL_GO}", check=False)
            cooler = CoolHelper(adb, args.cool_to, args.cool_min_s, args.cool_max_s)
            cooler.start()
        # The engine's own log, from now on (the phone's clock), for the gaps and step times of each read.
        since = adb.shell("date +%s", check=False).strip()
        engine_path = args.out / "engine-log.txt"
        engine_out = open(engine_path, "w", encoding="utf-8", errors="replace")
        logcat = subprocess.Popen(
            [args.adb, "-s", args.serial, "logcat", "-v", "epoch", "-s", "ggtts:I"]
            + (["-T", f"{int(since) - 1}.000"] if since.isdigit() else []),
            stdout=engine_out, stderr=subprocess.DEVNULL, text=True, encoding="utf-8", errors="replace")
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
                    timeout=args.timeout_min * 60 + (len(chosen) * args.cool_max_s if cooler else 0),
                )
                code = p.returncode
            except subprocess.TimeoutExpired:
                code = "timeout"
        helper.stop.set()
        away.stop.set()
        helper.join(5)
        if cooler:
            cooler.stop.set()
            cooler.join(15)
        seconds = round(time.monotonic() - started)
        time.sleep(2)  # the last read's end event
        logcat.terminate()
        try:
            logcat.wait(10)
        except subprocess.TimeoutExpired:
            logcat.kill()
        engine_out.close()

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
            for shot in [f.get("screenshot"), *(f.get("screenshots") or [])]:
                if shot and re.fullmatch(r"[A-Za-z0-9_.-]+\.png", shot):
                    data = subprocess.run(
                        [args.adb, "-s", args.serial, "exec-out", "run-as", PACKAGE, "cat", f"files/ui-flows/{shot}"],
                        capture_output=True,
                    ).stdout
                    (args.out / shot).write_bytes(data)
            if f.get("name") == "live-benchmark" and profile:
                live = live_benchmark(f, profile)
                if live:
                    export_timing_traces(live, args.out)
                    (args.out / "live-benchmark.json").write_text(
                        json.dumps(live, ensure_ascii=False, indent=2) + "\n", encoding="utf-8", newline="\n")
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
    engine = engine_reads(engine_path.read_text(encoding="utf-8", errors="replace").splitlines())
    attached = attach_engine(flows, engine)
    check_leave_app(flows)
    report = {
        "schema": "ggtts-device-flows/1",
        "run_id": run_id,
        # The device gate's stage times (UTC), which scripts/rc_gate.py copies into rc-gate.json's stages.
        "started": utc_stamp(run_started),
        "finished": None,  # set below, when the report is written
        "passed": None,  # set below, once the clip sizes are checked
        "commit": git_head(),
        "dirty": git_dirty(),
        # The native libraries are built outside git (tool/build_native.sh), so the commit alone does not say
        # which engine the app ran.
        "native": native_libs(),
        "phone": phone,
        "package": PACKAGE,
        "build": "debug (flutter test)",
        "selected": chosen,
        **({"calibration_filters": filters} if filters else {}),
        "missing": missing,
        "flutter_exit": code,
        "seconds": seconds,
        "timeouts": {
            "whole_run_base_limit_seconds": args.timeout_min * 60,
            "whole_run_limit_seconds": args.timeout_min * 60 + (len(chosen) * args.cool_max_s if cooler else 0),
            "cool_down_per_flow_limit_seconds": args.cool_max_s if cooler else None,
        },
        "ladder": [{k: r[k] for k in ("size", "id", "label", "source", "characters", "position")}
                   for r in flow_texts["ladder"]],
        "engine_log": {"file": engine_path.name, "reads": len(engine), "attached": attached},
        "flows": flows,
        "picker_steps": helper.log,
        "away_trips": away.trips,
        "cool_to": args.cool_to,
        "cool_downs": cooler.waits if cooler else [],
        "log": log_path.name,
    }
    speed = check_speed(report, sizes="size-ladder" in chosen)
    report["speed_check"] = speed
    report["passed"] = (code == 0 and not missing and all(f.get("passed") for f in flows)
                        and speed["status"] == "pass")
    passed = report["passed"]
    report["finished"] = utc_stamp(dt.datetime.now(dt.timezone.utc))
    (args.out / "report.json").write_text(json.dumps(report, ensure_ascii=False, indent=2), encoding="utf-8")
    for f in flows:
        reads = "; ".join(
            f"{r.get('label')}: {r.get('ended')}, {r.get('rtf_line')}, first audio {r.get('first_audio_s')} s, "
            f"UI empty transitions {r.get('ui_empty_transitions')}"
            for r in f.get("reads", [])
        )
        say(f"{'PASS' if f.get('passed') else 'FAIL'} {f.get('name')} ({f.get('seconds')} s) {reads} {f.get('error') or ''}")
    say(speed_table(speed))
    for m in missing:
        say(f"MISSING {m}: no entry in the app's report (see {log_path})")
    say(f"{'passed' if passed else 'FAILED'}: {args.out / 'report.json'}")
    return 0 if passed else 1


if __name__ == "__main__":
    sys.exit(main())
