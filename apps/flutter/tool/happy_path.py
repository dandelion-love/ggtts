#!/usr/bin/env python3
"""Walk the reader's main paths on an Android emulator, as a person would after a fresh install.

    python3 apps/flutter/tool/happy_path.py --apk real.apk --out DIR [--serial emulator-5554]

It downloads the default model into a folder it picks through Android's own picker, speaks, renders, saves, listens to
the storybooks of storybooks.json chapter by chapter, opens another EPUB, starts an export and opens every page of the app, then repeats the main screens in Hong Kong Chinese and with
larger text. For each screen it writes a screenshot and what a screen reader would hear, and lists controls without a
label and touch targets under 48 dp. A step whose control is missing is reported and the walk goes on.

It judges nothing about wording: a person reads the screens. With --print-images each screenshot is also printed as a
small JPEG in base64, for a run whose files cannot be fetched (needs Pillow), and the DOCS screens as full PNGs. Only for an emulator that can be wiped.
"""

from __future__ import annotations

import argparse
import base64
import io
import json
import re
import sys
import time
from pathlib import Path

import device_flows
from update_flow import PACKAGE, Device, Failed

MODELS = "ggtts-models"
SHORT = "ggtts-uiflows-short.epub"
PICKER = r"documentsui"
STORYBOOKS = json.loads(Path(__file__).with_name("storybooks.json").read_text(encoding="utf-8"))["books"]
ANY = r"."
PLAY = r"^Play completed read$"
# The screens that the guides in docs/journeys show.
DOCS = {
    "en-first-launch-settled", "en-model-choices", "en-model-versions", "en-folder-permission-lost", "en-unsaved-settings", "en-saved-reads", "en-book-open", "en-export-format",
    "en-exported", "en-voice-variation", "en-menu", "en-about",
    "en-shared-text", "en-render-queue-running", "en-render-queue-notification", "en-saved-read-menu", "en-saved-read-playing", "en-feedback-page", "en-feedback-page-again",
}

# The menu beside the title: "Book options" with a book open, else "More".
PAGE_MENU = r"^(Book options|More|書籍選項|更多)$"


class Walk:
    def __init__(self, device: Device, print_images: bool, apk: Path):
        self.d, self.print_images, self.apk = device, print_images, apk
        self.density = int(re.findall(r"\d+", device.shell("wm density"))[-1]) / 160
        self.screens: list[dict] = []
        self.missing: list[str] = []
        self.targets: dict[str, tuple[float, float]] = {}
        self.prefix = "en"

    # What is on the screen

    def screen(self, name: str) -> None:
        name = f"{self.prefix}-{name}"
        self.d.shot(name)
        path = self.d.out / f"{self.d.shots:02d}-{name}.png"
        xml = self.d.shell("rm -f /sdcard/w.xml; uiautomator dump /sdcard/w.xml >/dev/null 2>&1; cat /sdcard/w.xml", check=False)
        labels, problems = [], []
        for node in re.findall(r"<node [^>]*>", xml):
            get = lambda key: (re.search(rf' {key}="([^"]*)"', node) or [None, ""])[1].replace("&#10;", " / ")
            label = get("text") or get("content-desc") or get("hint")
            box = list(map(int, re.findall(r"-?\d+", get("bounds"))))
            if len(box) != 4:
                continue
            width, height = (box[2] - box[0]) / self.density, (box[3] - box[1]) / self.density
            clickable = get("clickable") == "true"
            if label:
                kind = "button" if clickable else "text"
                labels.append(f"[{kind}{'' if get('enabled') == 'true' else ', off'}] {label}")
            if clickable and get("package") == PACKAGE and width > 0 and height > 0:
                if not label:
                    problems.append(f"no label: {get('class')} at {box}")
                key = label or f"{get('class')} {box}"
                known = self.targets.get(key, (0, 0))
                self.targets[key] = (max(width, known[0]), max(height, known[1]))
        self.screens.append({"screen": name, "labels": labels, "problems": problems})
        print(f"SCREEN {json.dumps(self.screens[-1], ensure_ascii=False)}", flush=True)
        if self.print_images and path.stat().st_size:
            from PIL import Image

            image = Image.open(path).convert("RGB")
            if name in DOCS:
                full = image.resize((540, image.height * 540 // image.width), Image.LANCZOS)
                data = io.BytesIO()
                full.save(data, "PNG", optimize=True)
                print(f"DOC {name} {base64.b64encode(data.getvalue()).decode()}", flush=True)
            image.thumbnail((420, 940))
            data = io.BytesIO()
            image.save(data, "JPEG", quality=60)
            print(f"IMAGE {name} {base64.b64encode(data.getvalue()).decode()}", flush=True)

    def scrolled(self, name: str, most: int = 6) -> None:
        """The screen, then each further page of it until it stops moving."""
        self.screen(name)
        before = self.labels()
        for page in range(2, most + 1):
            self.swipe(up=True)
            after = self.labels()
            if after == before:
                return
            before = after
            self.screen(f"{name}-{page}")

    def labels(self) -> list[str]:
        return [n["label"] for n in self.d.nodes() if n["label"]]

    def swipe(self, up: bool, times: int = 1) -> None:
        for _ in range(times):
            a, b = (1500, 700) if up else (700, 1500)
            self.d.shell(f"input swipe 540 {a} 540 {b} 500")
            time.sleep(1)

    # What a person does

    def tap(self, pattern: str, seconds: float = 20, package: str = PACKAGE) -> bool:
        end = time.monotonic() + seconds
        while time.monotonic() < end:
            node = self.d.find(pattern, package)
            if node and node["enabled"]:
                self.d.tap(node)
                time.sleep(1)
                return True
            time.sleep(1)
        self.missing.append(f"{self.prefix}: {pattern}")
        print(f"MISSING {self.prefix}: {pattern}", flush=True)
        self.screen("missing-" + re.sub(r"\W+", "-", pattern).strip("-")[:40])
        return False

    def until(self, pattern: str, seconds: float, package: str = PACKAGE) -> bool:
        end = time.monotonic() + seconds
        while time.monotonic() < end:
            if self.d.find(pattern, package):
                return True
            time.sleep(3)
        self.missing.append(f"{self.prefix}: {pattern} after {seconds:.0f} s")
        print(f"MISSING {self.prefix}: {pattern} after {seconds:.0f} s", flush=True)
        self.screen("timeout-" + re.sub(r"\W+", "-", pattern).strip("-")[:40])
        return False

    def back(self) -> None:
        self.d.shell("input keyevent BACK")
        time.sleep(2)

    def home(self) -> None:
        """The reader's first screen, whatever is open."""
        for _ in range(5):
            # Saved reads has its own name at the top, without the Settings button.
            if self.d.find(r"^(Saved reads|已儲存的朗讀)$") and self.d.find(r"^(Settings|設定)$"):
                return
            self.back()
        self.d.start()
        time.sleep(3)

    def pick_folder(self, name: str) -> None:
        self.until(r"use this folder", 30, PICKER)
        self.screen("android-folder-picker")
        for _ in range(10):
            if self.d.find(rf"^Files in {name}$", PICKER) or (
                self.d.find(rf"^{name}$", PICKER) and self.d.find(r"^No items$", PICKER)
            ):
                break
            if node := self.d.find(rf"^{name}$", PICKER):
                self.d.tap(node)
            elif node := self.d.find(r"^Documents$", PICKER):
                self.d.tap(node)
            elif node := self.d.find(r"^Show roots$", PICKER):
                self.d.tap(node)
                if node := self.d.find(r"sdk_gphone|internal storage|Android SDK", PICKER):
                    self.d.tap(node)
            time.sleep(2)
        self.tap(r"^use this folder$", 20, PICKER)
        self.tap(r"^allow$", 20, ANY)

    def pick_book(self, file: str = device_flows.EPUB) -> None:
        """The app asks for Downloads, then the last book's folder. An Android that opens elsewhere is steered there."""
        name = "^" + re.escape(file) + "$"
        if not self.d.find(name, PICKER):
            self.tap(r"^Show roots$", 5, PICKER)
            self.tap(r"^Downloads$", 5, PICKER)
        self.tap(name, 20, PICKER)
        time.sleep(5)

    def step(self, name: str, action) -> None:
        print(f"== {self.prefix} {name}", flush=True)
        try:
            action()
        except (Failed, OSError, ValueError, KeyError) as error:
            self.missing.append(f"{self.prefix}: {name}: {error}")
            print(f"MISSING {self.prefix}: {name}: {error}", flush=True)
        self.home()

    # The paths

    def first_launch(self) -> None:
        time.sleep(3)
        self.screen("first-launch")
        self.until(r"^(Download model|Speak)$", 90)
        self.scrolled("first-launch-settled")
        self.swipe(up=False, times=4)

    def get_model(self) -> None:
        if not self.tap(r"^Download model$", 60):
            return
        self.pick_folder(MODELS)
        time.sleep(6)
        self.screen("download-started")
        if self.d.find(r"^Allow$", ANY):
            self.tap(r"^Allow$", 5, ANY)
        time.sleep(10)
        self.screen("downloading")
        self.until(r"Model ready|Resume download|Retry preparation|Technical details", 2400)
        self.scrolled("model-ready")
        self.swipe(up=False, times=4)

    def speak(self) -> None:
        if not self.tap(r"^Speak$", 60):
            return
        time.sleep(3)
        self.screen("speak-started")
        self.until(r"^Pause$|Save read", 300)
        self.screen("speaking")
        self.until(r"Save read", 900)
        self.screen("speak-finished")
        if self.tap(r"^Play completed read$|^Play$", 10):
            self.screen("playing-finished-read")
        self.tap(r"^Save read$", 30)
        self.screen("read-saved")

    def saved_reads(self) -> None:
        self.tap(r"^Saved reads$")
        time.sleep(2)
        self.scrolled("saved-reads")
        self.give_away()

    def give_away(self) -> None:
        """The newest saved read, in Music and in Android's share sheet."""
        if not self.tap(r"^Read options$", 20):
            return
        self.screen("saved-read-menu")
        if self.tap(r"^Save to Music$", 10) and self.until(r"Saved in Music/ggtts as .+\.flac", 60):
            kept = self.d.shell("ls -s /sdcard/Music/ggtts", check=False)
            self.expect("the read is in Music", lambda: bool(re.search(r"^\s*[1-9]\d* .+\.flac$", kept, re.M)), 5)
        sheet = r"intentresolver|^android$"
        if self.tap(r"^Read options$", 20) and self.tap(r"^Share$", 10):
            self.expect("Android's share sheet has the audio", lambda: self.d.find(r"\.flac", sheet) is not None)
            self.screen("share-sheet")
            self.back()
        # The feedback page is a web page over the reader.
        if self.tap(r"^Read options$", 20) and self.tap(r"^Give feedback$", 10) and self.until(r"^Submit feedback$", 60):
            self.screen("feedback-page")
            self.tap(r", character 1, not marked$", 20)
            self.tap(r"^Submit feedback$", 10)
            self.until(r"Feedback saved on this phone", 30)
            self.screen("feedback-saved")
            if self.tap(r"^Read options$", 20) and self.tap(r"^Give feedback$", 10):
                self.until(r", character 1, marked$", 60)
                self.screen("feedback-page-again")
                self.back()
            if self.tap(r"^Read options$", 20):
                self.until(r"^Share feedback$", 10)
                self.back()

    def render(self) -> None:
        if not self.tap(r"^Render$", 30):
            return
        time.sleep(4)
        self.screen("rendering")
        self.until(r"Save read", 900)
        self.screen("render-finished")
        self.home()
        self.tap(r"^Shrink the player to one row$", 10)
        self.screen("player-collapsed")
        self.tap(r"^Show all reading controls$", 10)
        self.screen("player-unfolded")
        self.tap(r"^Discard read$", 20)
        self.screen("read-discarded")

    def reading_language(self) -> None:
        if self.tap(r"^Reading language: ", 10):
            self.screen("language-list")
            self.back()

    def reader_controls(self) -> None:
        if self.tap(r"^Focus on the text$", 10):
            self.screen("focus")
            self.tap(r"^Leave focus mode$", 10)
        if self.tap(r"^Show model and voice settings$", 10):
            self.scrolled("model-and-voice")
            if self.tap(r"^Model details$", 10):
                self.screen("model-details")
            self.swipe(up=False, times=5)
            if self.tap(r"^Voice\s+Model default$", 10) and self.tap(r"Add or manage voices", 10):
                self.scrolled("voice-cloning")
        self.home()
        self.swipe(up=True, times=2)
        if self.tap(r"^Advanced sound controls", 10):
            self.scrolled("advanced")
        self.swipe(up=False, times=5)

    def book(self) -> None:
        self.swipe(up=False, times=3)
        if not self.choose_book():
            return
        self.until(r".", 20, PICKER)
        self.screen("android-book-picker")
        self.pick_book()
        time.sleep(5)
        self.scrolled("book-open")
        self.swipe(up=False, times=5)
        if self.tap(r"/ \d+ · 第一章$", 10):
            self.screen("chapters")
            self.tap(r"第二章$", 10)
        if self.tap(r"^Focus on the text$", 10):
            self.screen("book-focus")
            self.tap(r"^Leave focus mode$", 10)

    # Listening to a book (#1523)

    def gone(self, pattern: str, beside: str) -> None:
        if not self.d.absent(pattern, beside):
            self.missing.append(f"{self.prefix}: {pattern} is shown")
            print(f"MISSING {self.prefix}: {pattern} is shown", flush=True)
            self.screen("unexpected-" + re.sub(r"\W+", "-", pattern).strip("-")[:40])

    def open_storybook(self, book: dict) -> bool:
        self.swipe(up=False, times=5)
        if not self.choose_book():
            return False
        self.until(r".", 20, PICKER)
        self.pick_book(book["file"])
        return self.until(re.escape(f"1 / {len(book['chapters'])} · {book['chapters'][0][0]}"), 30)

    def speak_in(self, language: str) -> None:
        if not self.d.find(rf"^Reading language: {language}$") and self.tap(r"^Reading language: ", 10):
            self.tap(rf"^{language}$", 10)

    def storybook(self) -> None:
        """A book with a contents page, listened to as a person would: skip what comes before the story, go on to the
        next chapter, look around in full screen, and come back to the book later."""
        book = STORYBOOKS[0]
        story, home = (re.escape(name) for name, _ in book["chapters"][2:])
        if not self.open_storybook(book):
            return
        self.speak_in("English")
        self.screen("storybook-open")
        # The contents are being read. Two taps later the story is, and nothing else was pressed.
        self.tap(r"^Speak$", 30)
        self.until(r"^Stop$", 60)
        self.screen("storybook-contents-read")
        self.tap(r"^Next chapter$", 10)
        self.tap(r"^Next chapter$", 10)
        self.until(rf"^3 / 4 · {story}$", 20)
        self.until(r"^Stop$", 300)
        self.screen("storybook-story-read")
        self.until(r"^Save read$", 1500)
        self.until(r"^1 of 4 chapters have audio$", 20)
        self.screen("storybook-story-heard")
        # The next chapter, while the recording of this one plays.
        following, play = self.d.find(r"^Next chapter$"), self.d.find(PLAY)
        if following and play:
            self.d.tap(play)
            # The recording is about 12 s long. Its moving position keeps uiautomator from reading the screen, so
            # the place of Next chapter was found before, and what follows shows whether the tap came in time.
            time.sleep(3)
            self.d.tap(following)
        else:
            self.missing.append(f"{self.prefix}: storybook: no Play or Next chapter after the story")
        self.until(rf"^4 / 4 · {home}$", 20)
        self.until(r"^Stop$", 120)
        self.screen("storybook-home-read")
        self.until(r"^Save read$", 1500)
        self.until(r"^2 of 4 chapters have audio$", 20)
        # Full screen: the player in place of Speak, the chapter list, and a chapter without audio.
        self.tap(r"^Focus on the text$", 10)
        self.until(PLAY, 20)
        self.gone(r"^Speak$", rf"^4 / 4 · {home}$")
        self.screen("storybook-full-screen")
        self.tap(r"^Previous chapter$", 10)
        self.until(rf"^3 / 4 · {story}$", 20)
        self.until(PLAY, 20)
        self.tap(rf"^3 / 4 · {story}$", 10)
        self.until(rf"{story}\s+Has audio", 20)
        self.screen("storybook-chapters")
        self.tap(r"^2\s+Words to know$", 10)
        self.until(r"^Speak$", 20)
        self.gone(PLAY, r"^2 / 4 · Words to know$")
        self.screen("storybook-full-screen-no-audio")
        self.tap(r"^Leave focus mode$", 10)
        # Another day: the book is opened again.
        self.d.shell(f"am force-stop {PACKAGE}")
        self.d.start()
        self.until(r"Model ready|^Speak$", 600)
        if self.open_storybook(book):
            self.until(r"^2 of 4 chapters have audio$", 60)
            self.screen("storybook-opened-again")
        self.recordings(book)

    def storybook_hk(self) -> None:
        """The Cantonese book: a chapter is rendered while another one is looked at."""
        book = STORYBOOKS[1]
        if not self.open_storybook(book):
            return
        self.speak_in("Cantonese")
        self.tap(r"^Next chapter$", 10)
        self.tap(r"^Next chapter$", 10)
        self.until(r"^3 / 4 · 海邊$", 20)
        self.tap(r"^Render$", 30)
        self.until(r"^Stop$", 60)
        self.tap(r"^Next chapter$", 10)
        self.until(r"^4 / 4 · 返屋企$", 20)
        self.until(r"^Stop$", 20)
        self.screen("storybook-hk-render-goes-on")
        self.until(r"^1 of 4 chapters have audio$", 1500)
        self.gone(PLAY, r"^4 / 4 · 返屋企$")
        self.tap(r"^Previous chapter$", 10)
        self.until(PLAY, 20)
        self.screen("storybook-hk-chapter-heard")
        self.read_to_the_end()
        self.recordings(book)

    def read_to_the_end(self) -> None:
        """From the second chapter on with the phone put away: it is read, the third one's recording plays, and the last
        one is read. Android would let no second service start off screen, so the first one has to last."""
        self.tap(r"^Previous chapter$", 10)
        self.until(r"^2 / 4 · 生字$", 20)
        for _ in range(6):
            if self.d.find(r"^Read to end of book"):
                break
            self.swipe(up=True)
        if not self.tap(r"^Read to end of book", 10):
            return
        self.screen("storybook-hk-read-to-end")
        if not self.tap(r"^Speak$", 30) or not self.expect("the book's service starts", self.playback_service, 300):
            return
        self.d.shell("input keyevent HOME")
        self.expect("the service ends with the book", lambda: not self.playback_service(), 2400)
        self.d.start()
        self.until(r"^4 / 4 · 返屋企$", 60)
        self.until(r"^3 of 4 chapters have audio$", 60)
        self.screen("storybook-hk-read-to-the-end")

    def recordings(self, book: dict) -> None:
        """Copies what was recorded of `book` out of the app, for storybook_audio.py."""
        out = self.d.out / "recordings"
        out.mkdir(exist_ok=True)
        self.d.adb("root")
        time.sleep(5)
        self.d.adb("wait-for-device")
        found = 0
        for path in self.d.shell(f"find /data/data/{PACKAGE}/ -name pending.json", check=False).splitlines():
            read = json.loads(self.d.shell(f"cat '{path}'"))
            chapter = next((i for i, (_, text) in enumerate(book["chapters"]) if text[0] in read["text"]), None)
            if chapter is None:
                continue
            name = f"{book['language']}-{chapter + 1}"
            self.d.adb("pull", path.rsplit("/", 1)[0] + "/audio.flac", str(out / f"{name}.flac"))
            (out / f"{name}.json").write_text(json.dumps({"text": read["text"], "language": book["language"]}, ensure_ascii=False), encoding="utf-8")
            found += 1
        print(f"RECORDINGS {found} of {book['title']}", flush=True)
        if not found:
            self.missing.append(f"{self.prefix}: no recording of {book['title']}")

    def export(self) -> None:
        """The open book, without choosing its file again."""
        self.swipe(up=False, times=5)
        if not self.in_menu(r"^Export audiobook"):
            return
        self.screen("export-format")
        self.tap(r"M4B audiobook", 20)
        if self.until(r"use this folder", 20, PICKER):
            self.pick_folder(MODELS)
        time.sleep(8)
        self.screen("exporting")
        self.tap(r"^Stop export$", 20)
        self.until(r"Export stopped|Continue export", 180)
        self.scrolled("export-stopped", 3)
        self.swipe(up=False, times=4)
        if self.tap(r"^Continue export", 20) and self.until(r"chapters ready", 300):
            self.screen("export-continued")
            self.tap(r"^Stop export$", 20)
            self.until(r"Export stopped", 180)

    def export_to_the_end(self) -> None:
        """A book of one sentence: an emulator takes most of an hour for the other one."""
        self.swipe(up=False, times=5)
        if not self.choose_book():
            return
        self.until(r".", 20, PICKER)
        self.pick_book(SHORT)
        self.swipe(up=False, times=5)
        if not self.in_menu(r"^Export audiobook"):
            return
        self.tap(r"M4B audiobook", 20)
        if self.until(r"use this folder", 20, PICKER):
            self.pick_folder(MODELS)
        self.until(r"^Audiobook (exported|saved as)", 1200)
        self.screen("exported")
        folder = self.d.shell(f"ls -l /sdcard/Documents/{MODELS}")
        files = [line for line in folder.splitlines() if line.endswith(".m4b")]
        print(f"FILES {files}", flush=True)
        if not files:
            self.missing.append(f"{self.prefix}: an .m4b in the chosen folder")

    def other_pages(self) -> None:
        self.swipe(up=False, times=5)
        if self.tap(PAGE_MENU):
            self.screen("menu")
            self.back()
        for label, name in ((r"^Settings$", "settings"), (r"^About ggtts$", "about"),
                            (r"^Listening tests$", "listening"), (r"^Benchmark current model$", "benchmark")):
            if self.open(label):
                time.sleep(2)
                self.scrolled(name)
            self.home()

    def open(self, label: str) -> bool:
        """A page from the toolbar, or from the end of Settings."""
        if self.d.find(label):
            return self.tap(label, 15)
        if not self.tap(r"^(Settings|設定)$", 15):
            return False
        time.sleep(2)
        for _ in range(20):
            if self.d.find(label):
                break
            self.swipe(up=True)
        return self.tap(label, 15)

    def choose_book(self) -> bool:
        """Android's picker, for the first book or another one."""
        if self.d.find(r"^(Open EPUB|Open book)$"):
            return self.tap(r"^(Open EPUB|Open book)$", 20)
        return self.in_menu(r"^Change book$")

    def in_menu(self, label: str) -> bool:
        """An action in the menu beside the title of the text or the book."""
        return self.tap(PAGE_MENU, 20) and self.tap(label, 20)

    def unsaved_settings(self) -> None:
        """A choice that is not saved is asked about on the way out, and can be thrown away."""
        self.tap(r"^Settings$")
        time.sleep(2)
        self.screen("model-choices")
        if self.tap(r"^Version and size", 10):
            self.screen("model-versions")
        for _ in range(8):
            if self.d.find(r"^Qwen3-TTS 0\.6B"):
                break
            self.swipe(up=True)
        if self.tap(r"^Qwen3-TTS 0\.6B", 10):
            self.back()
            self.screen("unsaved-settings")
            self.tap(r"^Discard changes$", 10)

    def shared_text(self) -> None:
        self.d.shell(f"am start -W -a android.intent.action.SEND -t text/plain --es android.intent.extra.TEXT "
                     f"'Shared from another app.' -n {PACKAGE}/.MainActivity")
        time.sleep(3)
        self.screen("shared-text")
        self.tap(r"^Use shared text$", 10)
        self.screen("shared-text-used")

        # "Read aloud" in another app's text selection menu.
        offered = self.d.shell("cmd package query-activities --brief -a android.intent.action.PROCESS_TEXT -t text/plain")
        self.expect("other apps are offered Read aloud", lambda: PACKAGE in offered, 1)
        self.d.shell(f"am start -W -a android.intent.action.PROCESS_TEXT -t text/plain "
                     f"--es android.intent.extra.PROCESS_TEXT 'Picked in another app.' -n {PACKAGE}/.MainActivity")
        self.until(r"Picked in another app\.", 20)
        self.screen("read-aloud-picked")
        self.tap(r"^Use shared text$", 10)
        # A .txt file, by the content URI that a file manager hands over.
        self.text_file("walk.txt", "Opened from a text file.".encode())
        self.until(r"Opened from a text file\.", 20)
        self.screen("text-file-offered")
        self.tap(r"^Use shared text$", 10)
        # The same kind of file, shared instead of opened.
        self.text_file("walk-shared.txt", "Shared as a text file.".encode(), share=True)
        self.until(r"Shared as a text file\.", 20)
        self.tap(r"^Use shared text$", 10)
        self.text_file("walk-big5.txt", "今日天氣".encode("big5"))
        self.until(r"not plain text in UTF-8", 20)
        self.screen("text-file-refused")

    def text_file(self, name: str, content: bytes, share: bool = False) -> None:
        """Puts a file in Download, and opens it with the reader or shares it to the reader."""
        path = f"/sdcard/Download/{name}"
        self.d.shell(f"echo {base64.b64encode(content).decode()} | base64 -d > {path}")
        self.d.shell(f"content call --uri content://media --method scan_file --arg {path}", check=False)
        uri = ""
        for _ in range(15):
            rows = self.d.shell(f"content query --uri content://media/external/file --projection _id "
                                f"--where \"_display_name='{name}'\"", check=False)
            if found := re.search(r"_id=(\d+)", rows):
                uri = f"content://media/external/file/{found[1]}"
                break
            time.sleep(1)
        if not uri:
            raise Failed(f"Android did not list {path}: {rows[:200]}")
        # With share the address is also the intent's data, which is what am can give the reader access to.
        how = f"SEND --eu android.intent.extra.STREAM {uri}" if share else "VIEW"
        self.d.shell(f"am start -W -a android.intent.action.{how} -t text/plain -d {uri} "
                     f"--grant-read-uri-permission -n {PACKAGE}/.MainActivity")

    def share(self, text: str) -> None:
        self.d.shell(f"am start -W -a android.intent.action.SEND -t text/plain --es android.intent.extra.TEXT "
                     f"'{text}' -n {PACKAGE}/.MainActivity")
        time.sleep(3)
        self.tap(r"^Use shared text$", 10)

    def service(self, name: str) -> bool:
        services = self.d.shell(f"dumpsys activity services {PACKAGE}")
        if "ACTIVITY MANAGER SERVICES" not in services:
            raise Failed(f"the services could not be read: {services[:200]}")
        return name in services

    def playback_service(self) -> bool:
        return self.service("ReadPlaybackService")

    def playback_state(self) -> str:
        """The read's state as Android's media controls have it, "NONE" without a session."""
        sessions = self.d.shell("dumpsys media_session", check=False)
        found = re.search(r"ggtts-read .*?state=PlaybackState \{state=(\w+)", sessions, re.S)
        return found[1] if found else "NONE"

    def expect(self, what: str, true, seconds: float = 30) -> bool:
        end = time.monotonic() + seconds
        while time.monotonic() < end:
            if true():
                print(f"CHECK {what}", flush=True)
                return True
            time.sleep(2)
        self.missing.append(f"{self.prefix}: {what} (media state {self.playback_state()})")
        print(f"MISSING {self.missing[-1]}", flush=True)
        self.screen("not-" + re.sub(r"\W+", "-", what)[:40])
        return False

    def background_read(self) -> None:
        """A read plays on after the reader is left, under the notification's buttons, until its end or Stop."""
        ui = r"^com\.android\.systemui$"
        playing = lambda: self.playback_state() in ("PLAYING", "3")
        self.share("今日天氣好好，我哋一齊去公園行下。行完之後去食飯。食完飯再去睇戲，套戲好長，要成三個鐘頭。"
                   "睇完戲天都黑晒，我哋慢慢行返屋企，一路行一路傾偈。")
        if not self.tap(r"^Speak$", 60) or not self.expect("the read starts to sound", playing, 900):
            return
        self.d.shell("input keyevent HOME")
        time.sleep(3)
        self.d.shell("cmd statusbar expand-notifications")
        time.sleep(3)
        self.screen("read-notification")
        if self.tap(r"^Pause$", 20, ui):
            self.expect("the notification pauses the read", lambda: self.playback_state() in ("PAUSED", "2"))
            self.screen("read-notification-paused")
        if self.tap(r"^(Play|Resume)$", 20, ui):
            self.expect("the notification resumes the read", lambda: self.playback_state() in ("PLAYING", "3"))
        self.d.shell("cmd statusbar collapse")
        # A headset's button reaches the read through the media session.
        self.d.shell("cmd media_session dispatch pause")
        self.expect("a headset pauses the read", lambda: self.playback_state() in ("PAUSED", "2"))
        self.d.shell("cmd media_session dispatch play")
        self.expect("a headset resumes the read", lambda: self.playback_state() in ("PLAYING", "3"))
        self.d.shell("input keyevent SLEEP")
        time.sleep(5)
        self.expect("the read goes on with the screen off", self.playback_service, 5)
        self.expect("the service ends with the read", lambda: not self.playback_service(), 900)
        self.d.shell("input keyevent WAKEUP; wm dismiss-keyguard")
        time.sleep(2)
        self.d.start()
        self.until(r"Save read", 60)
        self.screen("read-finished-in-background")
        self.saved_read_plays_on(playing)

        # Another read, ended from the notification.
        if not self.tap(r"^Speak$", 60) or not self.expect("a second read starts to sound", playing, 900):
            return
        self.d.shell("input keyevent HOME")
        time.sleep(2)
        self.d.shell("cmd statusbar expand-notifications")
        time.sleep(3)
        if self.tap(r"^Stop$", 20, ui):
            self.expect("Stop in the notification ends the read", lambda: not self.playback_service(), 180)
        self.d.shell("cmd statusbar collapse")
        self.d.start()
        # A read that came to its end by itself offers Save read instead.
        self.until(r"^Read stopped\.$", 60)
        self.expect("the stopped read left nothing to save", lambda: self.d.absent(r"^Save read$", r"^Speak$"), 10)
        self.screen("read-stopped-in-background")

    def saved_read_plays_on(self, playing) -> None:
        """The read just finished is kept, and plays on from its card with the reader away. Then it is deleted, so
        that the next Speak makes the same text again."""
        if not self.tap(r"^Save read$", 20) or not self.tap(r"^Saved reads$", 30):
            return
        if not self.tap(r"^Play$", 30) or not self.expect("a saved read starts to sound", playing):
            return
        self.d.shell("input keyevent HOME")
        time.sleep(3)
        self.expect("a saved read plays on with the reader away", playing, 5)
        self.d.shell("cmd media_session dispatch pause")
        self.expect("a headset pauses the saved read", lambda: self.playback_state() in ("PAUSED", "2"))
        self.d.start()
        self.until(r"^Resume completed read$", 20)
        self.screen("saved-read-playing")
        self.tap(r"^Delete$", 20)
        self.expect("deleting the saved read ends its notice", lambda: not self.playback_service())
        self.back()

    def below(self, pattern: str) -> bool:
        """Scrolls down to a control that is under the visible part of the page."""
        for _ in range(5):
            if self.d.find(pattern):
                return True
            self.swipe(up=True)
        return self.until(pattern, 5)

    def render_queue(self) -> None:
        """Two passages added to the queue are rendered with the reader away, and wait in Saved reads."""
        ui = r"^com\.android\.systemui$"
        passages = ("今晚食乜嘢好。", "聽日去行山。")
        for passage in passages:
            self.share(passage)
            if self.below(r"^Render later$"):
                self.tap(r"^Render later$", 10)
        if not self.below(r"^Start$") or not self.until(r"^2 passages to render", 20):
            return
        self.screen("render-queue")
        if not self.tap(r"^Start$", 10):
            return
        if button := self.d.find(r"^Allow$", "permissioncontroller"):
            self.d.tap(button)
        rendering = lambda: self.service("RenderQueueService")
        if not self.expect("the queue has its service", rendering):
            return
        self.screen("render-queue-running")
        self.d.shell("input keyevent HOME")
        time.sleep(2)
        self.d.shell("cmd statusbar expand-notifications")
        time.sleep(3)
        self.expect("the notification has Stop", lambda: self.d.find(r"^Stop$", ui) is not None)
        self.screen("render-queue-notification")
        self.d.shell("cmd statusbar collapse; input keyevent SLEEP")
        self.expect("the queue ends with the screen off", lambda: not rendering(), 1200)
        self.d.shell("input keyevent WAKEUP; wm dismiss-keyguard")
        time.sleep(2)
        self.d.start()
        self.tap(r"^Saved reads$", 30)
        for passage in passages:
            self.until(passage, 30)
        self.screen("render-queue-saved")
        self.back()

    def reinstalled(self) -> None:
        """The app is removed and installed again, and Android's backup brings its files back: all but what it leaves
        out, and without the permission for the model folder. That is asked for, and nothing is downloaded again."""
        files, kept, folder = f"/data/data/{PACKAGE}/files", "/data/local/tmp/ggtts-kept", f"/sdcard/Documents/{MODELS}"
        self.d.adb("root")
        time.sleep(5)
        self.d.adb("wait-for-device")
        self.d.shell(f"am force-stop {PACKAGE}; rm -rf {kept}; cp -a {files} {kept}")
        self.d.shell(f"cd {kept} && rm -rf voice_references open_book audiobook_exports && ls shared-models.json")
        before = self.d.shell(f"ls -l {folder}")
        self.d.adb("uninstall", PACKAGE)
        self.d.adb("install", str(self.apk))
        self.d.shell(f"owner=$(stat -c %u /data/data/{PACKAGE}); rm -rf {files}; cp -a {kept} {files}; "
                     f"chown -R $owner:$owner {files}; restorecon -R {files}; rm -rf {kept}")
        self.d.start()
        if not self.until(r"^Allow folder access$", 120):
            return
        self.screen("folder-permission-lost")
        for wrong in (r"^Download model again$", r"^Retry preparation$"):
            if self.d.find(wrong):
                self.missing.append(f"{self.prefix}: {wrong} is shown although only the permission is lost")
        self.tap(r"^Allow folder access$", 10)
        self.pick_folder(MODELS)
        if self.until(r"Model ready", 600):
            self.screen("folder-allowed-again")
        if self.d.shell(f"ls -l {folder}") != before:
            self.missing.append(f"{self.prefix}: the model folder changed although nothing had to be downloaded")

    def hong_kong(self) -> None:
        self.tap(r"^Settings$")
        self.tap(r"^English$", 20)
        self.tap(r"繁體中文（香港）", 20)
        time.sleep(3)
        self.prefix = "hk"
        self.scrolled("settings")
        self.home()
        self.scrolled("reader")
        self.swipe(up=False, times=5)
        for label, name in ((r"^已儲存的朗讀$", "saved-reads"), (r"^關於 ggtts$", "about"), (r"^聆聽測試$", "listening"),
                            (r"^測試目前模型的效能$", "benchmark")):
            if self.open(label):
                time.sleep(2)
                self.scrolled(name, 4)
            self.home()
            self.swipe(up=False, times=4)

    def large_text(self) -> None:
        self.prefix = "hk-large"
        self.d.shell("settings put system font_scale 1.6")
        time.sleep(5)
        self.scrolled("reader")
        self.swipe(up=False, times=6)
        self.tap(r"^設定$", 20)
        self.scrolled("settings", 4)
        self.d.shell("settings put system font_scale 1.0")


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--apk", type=Path, required=True)
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--serial", default="emulator-5554")
    parser.add_argument("--print-images", action="store_true")
    args = parser.parse_args()
    if not args.serial.startswith("emulator-"):
        parser.error("only an emulator: this uninstalls the reader and its data")
    args.out.mkdir(parents=True, exist_ok=True)
    device = Device(args.serial, args.out)
    book, short = args.out / device_flows.EPUB, args.out / SHORT
    device_flows.make_epub(book)
    device_flows.make_epub(short, "短篇", [("第一章", ["今日天氣好好。"])])
    device.shell(f"mkdir -p /sdcard/Documents/{MODELS} /sdcard/Download")
    for made in STORYBOOKS:
        device_flows.make_epub(args.out / made["file"], made["title"], made["chapters"], made["language"])
    for file in (book, short, *(args.out / made["file"] for made in STORYBOOKS)):
        device.adb("push", str(file), "/sdcard/Download/")
        device.shell("am broadcast -a android.intent.action.MEDIA_SCANNER_SCAN_FILE -d file:///sdcard/Download/" + file.name, check=False)
    walk = Walk(device, args.print_images, args.apk)
    device.fresh(args.apk)
    for name in ("first_launch", "get_model", "speak", "saved_reads", "render", "reading_language", "reader_controls", "shared_text", "background_read", "render_queue", "storybook", "storybook_hk", "book",
                 "export", "export_to_the_end", "other_pages", "unsaved_settings", "reinstalled", "hong_kong", "large_text"):
        walk.step(name, getattr(walk, name))
    # A control cut off by scrolling looks small, so each is judged by the largest it was seen.
    small = {label: size for label, size in walk.targets.items() if min(size) < 47.5}
    for label, (width, height) in small.items():
        print(f"SMALL {width:.0f}x{height:.0f} dp: {label}", flush=True)
    (args.out / "walk.json").write_text(
        json.dumps({"screens": walk.screens, "missing": walk.missing, "small_targets": small}, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
    print(f"screens {len(walk.screens)}, missing steps {len(walk.missing)}", flush=True)
    return 1 if walk.missing else 0


if __name__ == "__main__":
    sys.exit(main())
