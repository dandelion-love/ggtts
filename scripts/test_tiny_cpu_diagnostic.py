import unittest
from pathlib import Path
from tiny_cpu_diagnostic import select, START, DEFAULT, ASSERTION

class DiagnosticSelectionTest(unittest.TestCase):
    def test_preserves_strict_default_and_controls(self):
        text = (Path(__file__).resolve().parent.parent / 'crates/ggtts-qwen3-tts/tests/tiny_model.rs').read_text(encoding='utf-8')
        chosen = select(text)
        self.assertEqual(chosen.count(DEFAULT), 1)
        self.assertEqual(chosen.count(ASSERTION), text.count(ASSERTION))
        self.assertIn('Context::Prefix, DEFAULT_EVERY, 8, Expect::Beyond(0)', chosen)
        self.assertIn('Context::NewFramesOnly, DEFAULT_EVERY, DEFAULT_HOLD, Expect::Beyond(0)', chosen)
        self.assertIn('if name != wanted', chosen)
        self.assertIn('assert_eq!(selected_texts, 1, "no diagnostic fixture matched exactly once")', chosen)
        for marker in (START, DEFAULT, ASSERTION):
            with self.assertRaises(ValueError): select(text.replace(marker, 'changed'))
        with self.assertRaises(ValueError): select(chosen)

if __name__ == '__main__': unittest.main()
