"""Run with fake for a plumbing check or qwen3-tts for the default Cantonese cast."""
import sys
from pathlib import Path

import ggtts
from ggtts.audiobook import Cue, render_chapter


def main(engine):
    if engine not in ("fake", "qwen3-tts"):
        raise SystemExit("Choose fake or qwen3-tts")
    guest = {"speaker": "hk_voice_777"} if engine == "qwen3-tts" else {}
    cues = [
        Cue("大雨過後，渡頭只剩低一盞燈。"),
        Cue("「第3艘船呢？」", "guest", reading="「第三艘船呢？」", pause_before_ms=350),
        Cue("船家冇答，淨係指住對岸。", pause_before_ms=650),
    ]
    with ggtts.load(engine) as narrator, ggtts.load(engine, **guest) as actor:
        chapter = render_chapter(cues, {"narrator": narrator, "guest": actor}, seed=7)
    chapter.audio.write_flac("chapter.flac")
    Path("chapter.vtt").write_text(chapter.webvtt(), encoding="utf-8")


if __name__ == "__main__":
    main(sys.argv[1] if len(sys.argv) > 1 else "fake")
