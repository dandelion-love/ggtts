#!/usr/bin/env python3
"""Tests of scripts/check_doc_paths.py: its self-test, the real checked pages, and a planted bad path in a copy of
each real page, which must be refused with the planted name.

    python3 scripts/test_check_doc_paths.py

`scripts/check_doc_examples.py --self-test` runs these, so the CI step that runs that script runs them too.
"""
import sys
import tempfile
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import check_doc_paths as cdp  # noqa: E402

PLANTED = "crates/ggtts-core/src/no_such_file_planted.rs"


class CheckDocPaths(unittest.TestCase):
    def test_self_test_passes(self):
        self.assertTrue(cdp.self_test())

    def test_there_is_a_checked_page(self):
        self.assertTrue(cdp.default_pages(cdp.ROOT), "no page under docs/ carries the marker")

    def test_every_path_on_the_real_pages_exists(self):
        self.assertEqual(cdp.check(cdp.default_pages(cdp.ROOT)), [])

    def test_a_planted_bad_path_on_a_real_page_is_refused(self):
        for page in cdp.default_pages(cdp.ROOT):
            text = page.read_text(encoding="utf-8")
            planted = text.replace(cdp.MARKER, f"{cdp.MARKER}\n\nPlanted: `{PLANTED}`.", 1)
            with tempfile.TemporaryDirectory(dir=page.parent) as d:
                copy = Path(d) / page.name
                copy.write_text(planted, encoding="utf-8")
                got = cdp.check([copy])
            # The copy sits one directory deeper, so its relative links are refused too; the planted path must be.
            self.assertTrue(any(f"{PLANTED} does not exist" in g for g in got), f"{page.name}: {got}")


def main():
    result = unittest.main(module=__name__, argv=[sys.argv[0]], exit=False, verbosity=2).result
    return 0 if result.wasSuccessful() else 1


if __name__ == "__main__":
    sys.exit(main())
