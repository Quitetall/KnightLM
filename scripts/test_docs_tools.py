"""Tests for scripts/check_doc_links.py (stdlib only)."""

import sys
import tempfile
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import check_doc_links as links  # noqa: E402


class LinkTests(unittest.TestCase):
    def check(self, files):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            for name, text in files.items():
                (root / name).parent.mkdir(parents=True, exist_ok=True)
                (root / name).write_text(text)
            return links.check(root, [root / n for n in files if n.endswith(".md")])

    def test_good_links_pass(self):
        self.assertEqual(self.check({"a.md": "[b](b.md#top) [s](#sec)\n## Sec\n", "b.md": "# Top\n"}), [])

    def test_missing_file_and_anchor_are_reported(self):
        bad = self.check({"a.md": "[x](gone.md) [y](b.md#nope)\n", "b.md": "# Top\n"})
        self.assertEqual(len(bad), 2)
        self.assertIn("missing file gone.md", bad[0])
        self.assertIn("missing anchor b.md#nope", bad[1])

    def test_code_and_urls_are_ignored(self):
        text = "[u](https://example.com/x) `[c](nope.md)`\n```\n[f](nope.md)\n```\n"
        self.assertEqual(self.check({"a.md": text}), [])


if __name__ == "__main__":
    unittest.main()
