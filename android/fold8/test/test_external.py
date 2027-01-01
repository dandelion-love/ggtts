"""Local unit tests with invented rows, no external data or GGUF required."""

import json
from pathlib import Path
from tempfile import TemporaryDirectory
from unittest import TestCase, main
from unittest.mock import patch

from score_external import baseline, evaluate, scores


class ScoreTest(TestCase):
    def test_macro_and_disagreements(self):
        rows = [
            dict(task="DA", ref=ref, rules=rule, pred=pred)
            for ref, rule, pred in [(0, 1, 0), (0, 0, 1), (1, 0, 1)]
        ]
        result = scores(rows, "pred")
        self.assertAlmostEqual(result["macro_f1"], 2 / 3)
        self.assertEqual((result["rescues"], result["regressions"]), (2, 1))

    def test_no_alias_is_a_miss(self):
        opts = ["other speaker", "unknown"]
        self.assertEqual(baseline("speaker", ["门开了。"], "谁？", opts)[0], -1)
        self.assertEqual(
            scores([dict(task="speaker", ref=-2, rules=-1)], "rules")["hits"], 0
        )

    def test_validate_and_strip(self):
        example = (
            "speaker",
            0,
            ["周先生说："],
            "早。",
            "Speaker?",
            ["周先生", "other speaker"],
            "周先生",
            "explicit",
        )
        with (
            TemporaryDirectory() as folder,
            patch("score_external.novel", return_value=[example]),
        ):
            root = Path(folder)
            filename = root / "novel.jsonl"
            line = (
                json.dumps(
                    dict(
                        task="speaker",
                        index=0,
                        ref=0,
                        pred=1,
                        arm=2,
                        category="explicit",
                        tokens=50,
                    )
                )
                + "\n"
            )
            filename.write_text(line)
            summary, rows = evaluate(root, "novel", [2])
            self.assertEqual(summary["speaker"]["hybrid"]["hits"], 1)
            self.assertNotIn("周", str(rows))
            filename.write_text(line + line)
            with self.assertRaises(ValueError):
                evaluate(root, "novel", [2])
            filename.write_text(line)
            with self.assertRaises(KeyError):
                evaluate(root, "novel", [0, 2])


if __name__ == "__main__":
    main()
