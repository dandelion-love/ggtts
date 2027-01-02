import tempfile
import unittest
from pathlib import Path

import ggtts
from ggtts.audiobook import render_chapter
from ggtts.d1 import Native, UNKNOWN
from ggtts.memory import BookMemory

NAMES = ("阿甲", "阿乙")
EMPTY = {"scene": [UNKNOWN, 1], "speaker": [UNKNOWN, 1]}


def blank(*args):
    return EMPTY


def turn(context, chapter=1):
    return {"context": context, "target": "試吓。", "chapter": chapter}


class MemoryTest(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.path = Path(tmp.name) / "state.db"

    def test_alias_reopen_boundary_and_privacy(self):
        row = turn("原來面具客就係阿甲。面具客入到茶樓話：")
        with BookMemory(self.path) as db:
            a = db.advance("a", 1, NAMES, row, blank)
            self.assertEqual((a.speaker, a.scene), ("阿甲", "tavern"))
        with BookMemory(self.path) as db:
            self.assertEqual(db.advance("a", 1, NAMES, row, lambda *_: self.fail()), a)
            b = db.advance("a", 2, NAMES, turn("佢又話："), blank)
            self.assertEqual((b.speaker, b.scene, b.changed), ("阿甲", "tavern", False))
            c = db.advance("a", 3, NAMES, turn("面具客問：", 2), blank)
            self.assertEqual((c.speaker, c.scene), ("阿甲", UNKNOWN))
            self.assertEqual(db.advance("b", 1, NAMES, turn("面具客問："), blank).speaker, UNKNOWN)
            db.forget("a")
            self.assertEqual(db.advance("a", 1, NAMES, turn("面具客問："), blank).speaker, UNKNOWN)
        self.assertNotIn(row["target"].encode(), self.path.read_bytes())

    def test_order_cast_and_failure(self):
        with BookMemory(self.path) as db:
            db.advance("a", 1, NAMES, turn("阿乙", 2), blank)
            for seq, names, row in [
                (3, NAMES, turn("x", 2)),
                (1, NAMES, turn("y", 2)),
                (2, NAMES, turn("z")),
                (2, NAMES[::-1], turn("x", 2)),
            ]:
                with self.assertRaises(ValueError):
                    db.advance("a", seq, names, row, blank)
            with self.assertRaises(ValueError):
                db.advance("a", 2, NAMES, turn("x", 2), lambda *_: dict(scene=["hall", 2], speaker=["阿甲", 1]))
            db.advance("a", 2, NAMES, turn("x", 2), blank)

    def test_race_does_not_overwrite(self):
        with BookMemory(self.path) as db, BookMemory(self.path) as other:

            def concurrent(*args):
                other.advance("a", 1, NAMES, turn("阿甲問："), blank)
                return EMPTY

            with self.assertRaisesRegex(ValueError, "checkpoint changed"):
                db.advance("a", 1, NAMES, turn("阿乙問："), concurrent)
            self.assertEqual(db.advance("a", 2, NAMES, turn("佢又問："), blank).speaker, "阿甲")

    def test_ambiguity_wins_over_model(self):
        def certain(*args):
            return dict(speaker=["阿甲", 0.99], scene=["hall", 0.99])

        with BookMemory(self.path) as db:
            db.advance("a", 1, NAMES, turn("原來刀客就係阿甲。刀客話："), blank)
            conflict = db.advance("a", 2, NAMES, turn("原來刀客就係阿乙。刀客話："), certain)
            self.assertEqual(conflict.speaker, UNKNOWN)
            self.assertEqual(db.advance("a", 3, NAMES, turn("兩人同時問："), certain).speaker, UNKNOWN)
            self.assertEqual(db.advance("a", 4, NAMES, turn("阿甲對阿乙話："), certain).speaker, "阿甲")
            self.assertEqual(db.advance("a", 5, NAMES, turn("望住阿乙問："), certain).speaker, UNKNOWN)

    def test_history_and_expiry(self):
        seen = []

        def capture(row, names):
            seen.append(row)
            return EMPTY

        with BookMemory(self.path) as db:
            db.advance("b", 1, NAMES, turn("阿甲喺茶樓話："), capture, contextual=True)
            for i in range(2, 7):
                result = db.advance("b", i, NAMES, dict(turn("佢又話："), gold="secret"), capture, contextual=True)
            self.assertEqual(result.scene, UNKNOWN)
            self.assertIn("Previous location: tavern", seen[1]["context"])
            self.assertNotIn("gold", seen[1])
            self.assertNotIn("Previous location", seen[-1]["context"])

    def test_explicit_review_and_native_render(self):
        with BookMemory(self.path) as db:
            result = db.advance(
                "b", 1, NAMES, turn("笑道："), lambda *_: dict(speaker=["阿乙", 0.9], scene=["hall", 0.8])
            )
        self.assertEqual(result.speaker_source, "model")
        self.assertEqual(result.cue("好。", pause_ms=300).role, "narrator")
        self.assertEqual(result.cue("好。", pause_ms=300).pause_before_ms, 0)
        reviewed = result.cue("好。", approve_voice=True, approve_change=True, pause_ms=300)
        self.assertEqual((reviewed.role, reviewed.pause_before_ms), ("阿乙", 300))
        with ggtts.load("fake") as voice:
            chapter = render_chapter([reviewed], {"阿乙": voice})
            self.assertIn("好。", chapter.webvtt())

    def test_unverified_model(self):
        self.path.write_bytes(b"invalid")
        with self.assertRaises(ValueError):
            Native("unused", self.path)

    def test_review_changes_next_turn(self):
        with BookMemory(self.path) as db:
            first = turn("茶樓入面，阿乙問：")
            db.advance("b", 1, NAMES, first, blank)
            corrected = db.correct("b", 1, NAMES, speaker="阿甲", scene="outdoors")
            self.assertEqual(corrected, db.advance("b", 1, NAMES, first, blank))
            next_row = db.advance("b", 2, NAMES, turn("佢又講："), blank)
            self.assertEqual((next_row.speaker, next_row.scene), ("阿甲", "outdoors"))
            with self.assertRaises(ValueError):
                db.correct("b", 1, NAMES, scene="hall")
            with self.assertRaises(ValueError):
                db.correct("b", 2, NAMES, speaker="not in cast")

    def test_large_roster(self):
        names = (*NAMES, "阿丙", "阿丁", "阿戊", "阿己")

        def check(row, candidates):
            self.assertEqual(len(candidates), 4)
            self.assertIn("阿己", candidates)
            return EMPTY

        with BookMemory(self.path) as db:
            db.advance("a", 1, names, turn("原來大師兄就係阿己。阿己問："), check)
            last = db.advance("a", 2, names, turn("大師兄話：", 2), check)
            self.assertEqual(last.speaker, "阿己")
