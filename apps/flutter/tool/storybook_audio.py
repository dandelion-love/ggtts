#!/usr/bin/env python3
"""Reads back, with a speech recogniser, what the storybook walk recorded (#1523).

    python3 apps/flutter/tool/storybook_audio.py DIR

DIR holds `NAME.flac` and `NAME.json` (`text` and `language`), as happy_path.py writes them. What was heard is printed
beside the text. English fails under 80% of the words of all its chapters together, or under 60% of one chapter's: a
voice that is cut in the middle of words gave 64%. A short chapter alone is too few words to hold to 80%.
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

LEAST, LEAST_IN_ONE = 0.8, 0.6
# Fixed, so that a check never changes by a new upload.
MODEL, REVISION = "small", "536b0662742c02347bc0e980a01041f333bce120"


def words(text: str) -> list[str]:
    return re.findall(r"[a-z0-9']+", text.lower().replace("’", "'").replace("harbor", "harbour").replace("gray", "grey"))


def share(text: str, heard: str) -> float:
    """How much of `text`'s words were heard, in order."""
    want = words(text)
    same = difflib.SequenceMatcher(None, want, words(heard), autojunk=False).get_matching_blocks()
    return sum(block.size for block in same) / len(want) if want else 1.0


def problems(shares: list[tuple[str, int, float]]) -> list[str]:
    """What is wrong with the chapters, each given as its name, its number of words and the share that was heard."""
    found = [f"{name}: {share:.0%} of the words were heard, under {LEAST_IN_ONE:.0%}"
             for name, _, share in shares if share < LEAST_IN_ONE]
    together = sum(count * share for _, count, share in shares) / sum(count for _, count, _ in shares)
    if together < LEAST:
        found.append(f"all chapters: {together:.0%} of the words were heard, under {LEAST:.0%}")
    return found


def main(folder: Path) -> int:
    from faster_whisper import WhisperModel

    clips = sorted(folder.glob("*.flac"))
    if not any(json.loads(c.with_suffix(".json").read_text(encoding="utf-8"))["language"] == "en" for c in clips):
        print("no English recording to check")
        return 1
    model = WhisperModel(MODEL, revision=REVISION, device="cpu", compute_type="int8")
    shares: list[tuple[str, int, float]] = []
    for clip in clips:
        meta = json.loads(clip.with_suffix(".json").read_text(encoding="utf-8"))
        english = meta["language"] == "en"
        parts, info = model.transcribe(str(clip), language="en" if english else "zh",
                                       beam_size=5, condition_on_previous_text=False)
        heard = " ".join(part.text.strip() for part in parts)
        found = share(meta["text"], heard) if english else None
        print(f"HEARD {clip.name} {info.duration:.1f} s\n  text:  {' '.join(meta['text'].split())}\n  heard: {heard}"
              + (f"\n  words: {found:.0%}" if english else ""), flush=True)
        if english:
            shares.append((clip.name, len(words(meta["text"])), found))
    for problem in (bad := problems(shares)):
        print(f"::error::{problem}", flush=True)
    return 1 if bad else 0


if __name__ == "__main__":
    sys.exit(main(Path(sys.argv[1])))
