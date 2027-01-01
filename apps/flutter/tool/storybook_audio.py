#!/usr/bin/env python3
"""Reads back, with a speech recogniser, what the storybook walk recorded (#1523).

    python3 apps/flutter/tool/storybook_audio.py DIR

DIR holds `NAME.flac` and `NAME.json` (`text` and `language`), as happy_path.py writes them. What was heard is printed
beside the text. English fails under 80% of the words, which is what a voice that is cut in the middle of words gives.
Cantonese is only printed: the recogniser's characters differ from the book's too often to judge by.

A recogniser says that the words can be made out. It does not say that the reading sounds good.
Needs faster-whisper 1.2.1 with av 16.1.0: newer av releases no longer open files the way it asks.
"""

from __future__ import annotations

import difflib
import json
import re
import sys
from pathlib import Path

LEAST = 0.8


def words(text: str) -> list[str]:
    return re.findall(r"[a-z0-9']+", text.lower().replace("’", "'").replace("harbor", "harbour").replace("gray", "grey"))


def share(text: str, heard: str) -> float:
    """How much of `text`'s words were heard, in order."""
    want = words(text)
    same = difflib.SequenceMatcher(None, want, words(heard), autojunk=False).get_matching_blocks()
    return sum(block.size for block in same) / len(want) if want else 1.0


def main(folder: Path) -> int:
    from faster_whisper import WhisperModel

    clips = sorted(folder.glob("*.flac"))
    if not any(json.loads(c.with_suffix(".json").read_text(encoding="utf-8"))["language"] == "en" for c in clips):
        print("no English recording to check")
        return 1
    model, bad = WhisperModel("small", device="cpu", compute_type="int8"), 0
    for clip in clips:
        meta = json.loads(clip.with_suffix(".json").read_text(encoding="utf-8"))
        english = meta["language"] == "en"
        parts, info = model.transcribe(str(clip), language="en" if english else "yue" if "yue" in model.supported_languages else "zh",
                                       beam_size=5, condition_on_previous_text=False)
        heard = " ".join(part.text.strip() for part in parts)
        found = share(meta["text"], heard) if english else None
        print(f"HEARD {clip.name} {info.duration:.1f} s\n  text:  {' '.join(meta['text'].split())}\n  heard: {heard}"
              + (f"\n  words: {found:.0%}" if english else ""), flush=True)
        if english and found < LEAST:
            bad += 1
            print(f"::error::{clip.name}: {found:.0%} of the words were heard, under {LEAST:.0%}", flush=True)
    return 1 if bad else 0


if __name__ == "__main__":
    sys.exit(main(Path(sys.argv[1])))
