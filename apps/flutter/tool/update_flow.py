#!/usr/bin/env python3
"""Drive the reader's in-app update on an Android emulator, through its own screens and Android's.

    python3 apps/flutter/tool/update_flow.py --apks DIR --out DIR [--serial emulator-5554]

DIR holds the three APKs of tool/build_update_test.sh. Two parts:

  published  real.apk (v1.1.4) finds, downloads and verifies the published release from GitHub. Android must refuse
             it, because the test build has another key, and the app must say so and stay as it was. On the way the
             install permission is granted on Android's own page, and the report says whether that ended the app.
  update     old.apk (v20.0.1) updates to new.apk (v20.0.2), served from this machine. An altered download is refused,
             a cancelled prompt changes nothing, and a confirmed one installs. A file and the settings must remain.

Only for an emulator that can be wiped: it uninstalls dev.ggtts.ggtts_app, which on a phone is the person's app, and it
needs `adb root`. Writes report.json and a screenshot per step to --out. Exit 0 when every check passed.
"""

from __future__ import annotations

import argparse
import hashlib
import http.server
import json
import os
import re
import subprocess
import sys
import threading
import time
import urllib.request
import xml.etree.ElementTree as ET
from pathlib import Path

PACKAGE = "dev.ggtts.ggtts_app"
PORT = 8123
OLD, NEW = "20.0.1", "20.0.2"
LATEST = "https://api.github.com/repos/dandelion-love/ggtts/releases/latest"


class Failed(Exception):
    pass


class Server(http.server.ThreadingHTTPServer):
    """GitHub's release answer and download for new.apk. With `altered`, one byte of the APK is wrong."""

    def __init__(self, apk: Path):
        super().__init__(("127.0.0.1", PORT), Handler)
        self.apk = apk.read_bytes()
        self.altered = False
        self.requests: list[str] = []


class Handler(http.server.BaseHTTPRequestHandler):
    server: Server

    def do_GET(self):
        self.server.requests.append(self.path)
        name = f"ggtts-v{NEW}-flutter-android.apk"
        path = f"/download/v{NEW}/{name}"
        apk = self.server.apk
        if self.path == "/latest":
            body = json.dumps({
                "tag_name": f"v{NEW}", "draft": False, "prerelease": False,
                "assets": [{"name": name, "size": len(apk), "digest": "sha256:" + hashlib.sha256(apk).hexdigest(),
                            "browser_download_url": f"http://10.0.2.2:{PORT}{path}"}],
            }).encode()
        elif self.path == path:
            body = apk[:-1] + bytes([apk[-1] ^ 1]) if self.server.altered else apk
        else:
            self.send_error(404)
            return
        self.send_response(200)
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        try:
            self.wfile.write(body)
        except (BrokenPipeError, ConnectionResetError):
            pass

    def log_message(self, *_):
        pass


class Device:
    def __init__(self, serial: str, out: Path):
        self.serial, self.out, self.shots = serial, out, 0

    def adb(self, *args: str, check: bool = True, timeout: float = 300) -> bytes:
        done = subprocess.run(["adb", "-s", self.serial, *args], capture_output=True, timeout=timeout)
        if check and done.returncode:
            raise Failed(f"adb {' '.join(args)}: {(done.stderr or done.stdout).decode(errors='replace').strip()}")
        return done.stdout

    def shell(self, command: str, check: bool = True) -> str:
        return self.adb("shell", command, check=check).decode("utf-8", "replace").strip()

    def shot(self, name: str) -> None:
        self.shots += 1
        path = self.out / f"{self.shots:02d}-{name}.png"
        path.write_bytes(self.adb("exec-out", "screencap", "-p", check=False))

    def nodes(self) -> list[dict]:
        self.shell("rm -f /sdcard/w.xml; uiautomator dump /sdcard/w.xml", check=False)
        xml = self.shell("cat /sdcard/w.xml", check=False)
        try:
            tree = ET.fromstring(xml[xml.index("<?xml"):])
        except (ValueError, ET.ParseError):
            return []
        found = []
        for node in tree.iter("node"):
            box = re.fullmatch(r"\[(-?\d+),(-?\d+)\]\[(-?\d+),(-?\d+)\]", node.get("bounds", ""))
            label = node.get("text") or node.get("content-desc") or ""
            if box:
                x1, y1, x2, y2 = map(int, box.groups())
                found.append({"label": label, "package": node.get("package", ""), "x": (x1 + x2) // 2,
                              "y": (y1 + y2) // 2, "enabled": node.get("enabled") == "true",
                              "checked": node.get("checked") == "true"})
        return found

    def find(self, pattern: str, package: str = PACKAGE) -> dict | None:
        for node in self.nodes():
            if re.search(package, node["package"]) and re.search(pattern, node["label"], re.I):
                return node
        return None

    def absent(self, pattern: str, beside: str) -> bool:
        """Whether nothing matches on a screen that was read: `beside` is there, so an empty answer is no answer."""
        self.wait(beside, 30)
        for _ in range(10):
            nodes = self.nodes()
            if any(re.search(beside, n["label"], re.I) for n in nodes):
                return not any(re.search(pattern, n["label"], re.I) for n in nodes)
            time.sleep(1)
        raise Failed(f"the screen with {beside!r} could not be read")

    def wait(self, pattern: str, seconds: float = 60, package: str = PACKAGE) -> dict:
        end = time.monotonic() + seconds
        while time.monotonic() < end:
            if node := self.find(pattern, package):
                return node
            time.sleep(1)
        self.shot("missing")
        seen = [f"{n['package']}: {n['label']}" for n in self.nodes() if n["label"]]
        raise Failed(f"no {pattern!r} after {seconds:.0f} s; the screen has {seen}")

    def tap(self, node: dict) -> None:
        self.shell(f"input tap {node['x']} {node['y']}")
        time.sleep(1)

    def press(self, pattern: str, then: str, seconds: float = 90) -> None:
        """Tap until what it opens shows: a tap while the app starts up can go nowhere."""
        end, taps = time.monotonic() + seconds, 0
        while time.monotonic() < end:
            if self.find(then):
                if taps > 1:
                    print(f"note {pattern} needed {taps} taps", flush=True)
                return
            if (node := self.find(pattern)) and node["enabled"]:
                self.tap(node)
                taps += 1
            time.sleep(3)
        self.wait(then, 5)

    def pid(self) -> str:
        return self.shell(f"pidof {PACKAGE}", check=False)

    def installed(self) -> str:
        found = re.search(r"versionName=(\S+)", self.shell(f"dumpsys package {PACKAGE}"))
        return found.group(1) if found else ""

    def start(self) -> None:
        self.shell(f"am start -W -n {PACKAGE}/.MainActivity")

    def open_settings(self) -> None:
        """To the app section. It is under the models, and on top where an update was known when Settings opened.
        The button does nothing while the reader starts up."""
        shown = lambda: self.find(r"^App version$") and self.find(r"^Check once a day")
        if shown():
            return
        self.press(r"^Settings$", r"^Display language", 120)
        for _ in range(12):
            if shown():
                return
            self.shell("input swipe 540 1500 540 1000 500")
            time.sleep(1)
        self.wait(r"^App version$", 5)

    def fresh(self, apk: Path) -> None:
        # Android's prompt from an earlier part would stay on top.
        self.shell("am force-stop com.google.android.packageinstaller; am force-stop com.android.packageinstaller")
        self.adb("uninstall", PACKAGE, check=False)
        self.adb("install", str(apk))
        # Android 13 and later ask for this at the first download, over the page this test reads.
        self.shell(f"pm grant {PACKAGE} android.permission.POST_NOTIFICATIONS", check=False)
        self.start()


INSTALLER = r"packageinstaller"
PROMPT = r"^(update|install)$"
# Android's own words differ by version; its prompt always has Cancel beside Update or Install.


class Run:
    def __init__(self, device: Device, apks: Path):
        self.d, self.apks = device, apks
        self.checks: list[dict] = []
        self.notes: dict[str, object] = {}

    def check(self, name: str, ok: bool, detail: object = "") -> None:
        self.checks.append({"check": name, "ok": bool(ok), "detail": str(detail)})
        print(f"{'ok  ' if ok else 'FAIL'} {name} {detail}", flush=True)
        if not ok:
            self.d.shot("failed")
            raise Failed(f"{name}: {detail}")

    def ask(self, offered: str) -> None:
        """Check for updates until the offer shows. GitHub limits unsigned requests per address, and a runner shares
        its address, so a refused check is tried again."""
        for _ in range(12):
            self.d.tap(self.d.wait(r"^Check for updates$"))
            node = self.d.wait(r"is available|Could not check|latest version", 60)
            if "Could not check" not in node["label"]:
                break
            self.notes["refused_checks"] = int(self.notes.get("refused_checks", 0)) + 1
            time.sleep(45)
        self.check(f"offers {offered}", f"ggtts {offered} is available" in node["label"], node["label"])

    def published(self) -> None:
        d = self.d
        request = urllib.request.Request(LATEST)
        if token := os.environ.get("GITHUB_TOKEN"):
            request.add_header("Authorization", f"Bearer {token}")
        latest = json.load(urllib.request.urlopen(request, timeout=60))["tag_name"][1:]
        d.fresh(self.apks / "real.apk")
        # It is the last line of Settings.
        d.open_settings()
        for _ in range(20):
            if d.find(r"^About ggtts$"):
                break
            d.shell("input swipe 540 1500 540 700 500")
            time.sleep(1)
        # Settings shows the version and build too: wait for a line that only the information page has.
        d.press(r"^About ggtts$", r"^ggtts · MIT")
        d.wait(r"^ggtts 1\.1\.4$")
        d.wait(r"^Build 100100499$")
        d.shot("information-page")
        self.check("the information page shows the version and build", True)
        d.shell("input keyevent BACK")
        # The line above About in Settings; "About ggtts" is the information page's own title as well.
        d.wait(r"^Listening tests$", 15)
        self.check("Back returns to the end of Settings", True)
        for _ in range(20):
            if d.find(r"^App version$") and d.find(r"^Check once a day"):
                break
            d.shell("input swipe 540 900 540 1600 500")
            time.sleep(1)
        d.open_settings()
        d.shot("settings")
        self.check("no update is offered before a check", d.absent("is available", r"^App version$"))
        self.ask(latest)
        d.shot("offer")
        d.press(r"^Update$", "Allow ggtts to install apps")
        d.shot("permission-needed")
        self.check("permission is asked for before the download", True)

        before = d.pid()
        d.tap(d.wait(r"^Open Android settings$"))
        source = d.wait(r"allow from this source", 30, r"settings")
        d.shot("android-permission-page")
        d.tap(source)
        time.sleep(3)
        d.shot("android-permission-granted")
        allowed = d.shell(f"appops get {PACKAGE} REQUEST_INSTALL_PACKAGES")
        self.check("Android's page grants the permission", "allow" in allowed, allowed)
        after = d.pid()
        self.notes["granting_ended_the_app"] = before != after
        print(f"note granting the permission ended the app: {before != after}", flush=True)
        d.shell("input keyevent BACK")
        time.sleep(3)
        if not d.find(r"^App version$"):
            d.start()
        d.open_settings()
        d.shot("back-from-android")
        d.wait(rf"ggtts {re.escape(latest)} is available")
        self.check("the offer is still there after granting", True)

        d.tap(d.wait(r"^Update$"))
        # Leave ggtts while it downloads: the download goes on, and a notification says when it is ready.
        time.sleep(2)
        d.shell("input keyevent HOME")
        until = time.monotonic() + 900
        notices = ""
        while time.monotonic() < until and "Ready to install" not in notices:
            time.sleep(5)
            notices = d.shell(f"dumpsys notification --noredact | grep -A60 'pkg={PACKAGE}' | grep 'android.t'", check=False)
        self.check("the download finishes in the background and says so", "Ready to install" in notices, notices[-300:])
        d.start()
        d.shot("downloaded-in-the-background")
        d.tap(d.wait(r"^Install$", 60))
        # The published APK is about 220 MB. Android may refuse it before or after its prompt.
        end = time.monotonic() + 900
        prompted = False
        while time.monotonic() < end and not d.find("Android refused"):
            if button := d.find(PROMPT, INSTALLER):
                prompted = True
                d.shot("android-prompt-published")
                d.tap(button)
            elif bad := d.find("did not finish|did not match|not enough free|could not install|was not started"):
                self.check("the published APK is downloaded and verified", False, bad["label"])
            time.sleep(2)
        node = d.wait("Android refused", 30)
        d.shot("refused")
        self.notes["prompt_before_the_refusal"] = prompted
        self.check("Android refuses another key, and the app says so", True, node["label"])
        self.check("the app is as it was", d.installed() == "1.1.4", d.installed())

    def update(self, server: Server) -> None:
        d = self.d
        d.fresh(self.apks / "old.apk")
        d.shell(f"appops set {PACKAGE} REQUEST_INSTALL_PACKAGES allow")
        time.sleep(2)
        d.start()  # Android 11 ends the app when this is granted
        d.open_settings()
        self.check("nothing is requested before the person asks", server.requests == [], server.requests)
        self.ask(NEW)
        self.check("a check downloads nothing", server.requests == ["/latest"], server.requests)
        # The offer that is there now has pushed it down, on some displays off the page.
        for _ in range(6):
            if d.find("Check once a day"):
                break
            d.shell("input swipe 540 1300 540 1000 500")
            time.sleep(1)
        daily = d.wait("Check once a day")
        d.tap(daily)
        time.sleep(2)
        for _ in range(6):
            if d.find(r"^Update$"):
                break
            d.shell("input swipe 540 1000 540 1300 500")
            time.sleep(1)

        server.altered = True
        d.tap(d.wait(r"^Update$"))
        d.wait("did not match", 180)
        d.shot("altered-refused")
        self.check("an altered download is refused", d.installed() == OLD, d.installed())
        left = d.shell(f"find /data/data/{PACKAGE}/cache/app-update -type f", check=False)
        self.check("an altered download leaves no file", ".apk" not in left, left)
        server.altered = False

        marker = f"/data/data/{PACKAGE}/files/update-flow-marker"
        d.shell(f"echo kept-by-the-update > {marker}")
        settings = d.shell(f"find /data/data/{PACKAGE} -name reader-ui.json").splitlines()
        self.check("the settings file exists", len(settings) == 1, settings)
        stored = json.loads(d.shell(f"cat {settings[0]}"))
        self.check("the daily check is stored", stored.get("app_update_automatic") is True, stored)

        d.tap(d.wait(r"^Update$"))
        d.wait(PROMPT, 240, INSTALLER)
        d.shot("android-prompt")
        # The person leaves the prompt, comes back to ggtts and asks again.
        d.shell("input keyevent HOME")
        time.sleep(2)
        d.start()
        # The app's own page must be back, with the prompt behind it. Otherwise asking again would not be tested.
        d.wait(r"Confirm the update", 60)
        self.check("the prompt was left", d.find(PROMPT, INSTALLER) is None)
        d.shot("back-without-the-prompt")
        d.tap(d.wait(r"^Install$", 60))
        d.wait(PROMPT, 120, INSTALLER)
        d.shot("android-prompt-again")
        self.check("the prompt can be asked for again after leaving it", True)
        d.tap(d.wait(r"^cancel$", 30, INSTALLER))
        d.wait("is ready to install", 60)
        d.shot("cancelled")
        self.check("a cancelled prompt changes nothing", d.installed() == OLD, d.installed())

        d.tap(d.wait(r"^Install$"))
        d.tap(d.wait(PROMPT, 120, INSTALLER))
        end = time.monotonic() + 180
        while time.monotonic() < end and d.installed() != NEW:
            time.sleep(2)
        d.shot("after-install")
        self.check("the update is installed", d.installed() == NEW, d.installed())
        self.check("the app's files remain", d.shell(f"cat {marker}") == "kept-by-the-update")
        kept = json.loads(d.shell(f"cat {settings[0]}"))
        self.check("the app's settings remain", kept.get("app_update_automatic") is True, kept)
        d.start()
        d.open_settings()
        d.wait(rf"^ggtts {re.escape(NEW)}$")
        d.shot("updated")
        self.check("the new version no longer offers itself", d.absent("is available", rf"^ggtts {re.escape(NEW)}$"))


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--apks", type=Path, required=True)
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--serial", default="emulator-5554")
    args = parser.parse_args()
    if not args.serial.startswith("emulator-"):
        parser.error("only an emulator: this uninstalls the reader and its data")
    args.out.mkdir(parents=True, exist_ok=True)
    device = Device(args.serial, args.out)
    for attempt in range(5):
        # A booted emulator can still drop its connection while it settles.
        device.adb("wait-for-device")
        try:
            device.adb("root")
            break
        except Failed:
            if attempt == 4:
                raise
            time.sleep(5)
    time.sleep(3)
    device.adb("wait-for-device")
    server = Server(args.apks / "new.apk")
    threading.Thread(target=server.serve_forever, daemon=True).start()
    run = Run(device, args.apks)
    problems = {}
    for name, part in (("published", run.published), ("update", lambda: run.update(server))):
        print(f"== {name}", flush=True)
        try:
            part()
        except (Failed, OSError, ValueError, subprocess.TimeoutExpired) as error:
            problems[name] = str(error)
            print("focus " + device.shell("dumpsys window | grep -E 'mCurrentFocus|mFocusedApp'", check=False), flush=True)
            print(f"FAIL {name}: {error}", flush=True)
            log = device.adb("logcat", "-d", "-t", "3000", check=False)
            (args.out / f"{name}-logcat.txt").write_bytes(log)
            # What held the update back (#1479), and what the app's window went through.
            kept = [line for line in log.decode(errors="replace").splitlines()
                    if "ggtts-update" in line or ("dev.ggtts" in line and ("ActivityTaskManager" in line or "PackageInstaller" in line)) or "ANR in" in line]
            print("\n".join(["log:", *kept[-40:]]), flush=True)
    report = {"android": device.shell("getprop ro.build.version.release"), "sdk": device.shell("getprop ro.build.version.sdk"),
              "image": device.shell("getprop ro.build.fingerprint"), "checks": run.checks, "notes": run.notes, "problems": problems}
    (args.out / "report.json").write_text(json.dumps(report, indent=2) + "\n")
    print(json.dumps({k: report[k] for k in ("android", "sdk", "notes", "problems")}), flush=True)
    return 1 if problems else 0


if __name__ == "__main__":
    sys.exit(main())
