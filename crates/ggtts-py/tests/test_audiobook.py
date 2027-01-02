import array
import tempfile
import unittest
from pathlib import Path

import ggtts
from ggtts.audiobook import Cue, render_chapter


class Voice:
    def __init__(self, values, rate=1000):
        self.calls = []
        self.rate = rate
        self.values = values

    def render(self, text, seed=None):
        self.calls.append((text, seed))
        return ggtts.Audio(bytearray(array.array("f", self.values)), self.rate)


class AudiobookTest(unittest.TestCase):
    def test_cast_reading_and_existing_pause(self):
        narrator, actor = Voice([1, 0, 0]), Voice([0, -0.25])
        cues = [Cue("山門開了。"), Cue("「行。」", "guest", reading="「得。」", pause_before_ms=5)]
        chapter = render_chapter(iter(cues), {"narrator": narrator, "guest": actor}, seed=42)
        self.assertEqual(narrator.calls, [("山門開了。", 42)])
        self.assertEqual(actor.calls, [("「得。」", 42)])
        self.assertEqual(chapter.spans[1].cue.text, "「行。」")
        self.assertEqual([(s.start, s.end) for s in chapter.spans], [(0, 3), (5, 7)])
        self.assertEqual(list(chapter.audio.samples), [1, 0, 0, 0, 0, 0, -0.25])

    def test_long_engine_pauses_and_quiet_samples_survive(self):
        engine = Voice([0, 0, 1e-7, 0, 0])
        result = render_chapter([Cue("A"), Cue("B", pause_before_ms=1)], {"narrator": engine})
        self.assertEqual(len(result.audio), 10)
        self.assertGreater(result.audio.samples[7], 0)

    def test_validates_before_synthesis(self):
        engine = Voice([1])
        for invalid in [
            Cue(""),
            Cue("a", reading=" "),
            Cue("b", role="missing"),
            Cue("x", pause_before_ms=True),
            Cue("x", pause_before_ms=-1),
            Cue("x", pause_before_ms=60001),
            Cue("a\0b"),
        ]:
            with self.assertRaises(ValueError):
                render_chapter([Cue("a"), invalid], {"narrator": engine})
        with self.assertRaises(ValueError):
            render_chapter([], {})
        self.assertEqual(engine.calls, [])

    def test_sample_rate_and_empty_audio(self):
        for bad in [Voice([], 1000), Voice([1], 0), Voice([1], 24000)]:
            with self.assertRaises(ValueError):
                render_chapter([Cue("a"), Cue("b", "b")], {"narrator": Voice([1]), "b": bad})

    def test_subtitles_use_display_text_and_sample_clock(self):
        cues = [Cue("<劍> & 刀", reading="swords"), Cue("甲\r\n\r\n乙", pause_before_ms=750)]
        chapter = render_chapter(cues, {"narrator": Voice([1] * 250)})
        self.assertEqual(
            chapter.webvtt(),
            "WEBVTT\n\n00:00:00.000 --> 00:00:00.250\n&lt;劍&gt; &amp; 刀\n\n00:00:01.000 --> 00:00:01.250\n甲\n乙\n\n",
        )

    def test_native_chapter(self):
        with ggtts.load("fake") as tts:
            original = tts.render("A.", seed=7)
            chapter = render_chapter([Cue("A."), Cue("B.", pause_before_ms=250)], {"narrator": tts}, seed=7)
            self.assertEqual(chapter.audio.pcm[: len(original.pcm)], original.pcm)
            self.assertEqual(chapter.spans[-1].end, len(chapter.audio))
            with tempfile.TemporaryDirectory() as tmp:
                path = chapter.audio.write_flac(Path(tmp) / "chapter.flac")
                self.assertEqual(Path(path).read_bytes()[:4], b"fLaC")
