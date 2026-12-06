"""scripts/arm_tui.py: every arm renders in every view, inside the pane width, with no errors."""

import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import arm  # noqa: E402
import arm_tui  # noqa: E402


class Views(unittest.TestCase):
    def test_every_arm_and_view_renders_within_width(self):
        for name in arm.names():
            for view in arm_tui.VIEWS:
                for width in (40, 100):
                    with self.subTest(arm=name, view=view, width=width):
                        lines = arm_tui.lines_for(name, view, width)
                        self.assertTrue(lines)
                        self.assertTrue(all(len(line) <= width for line in lines))
                        self.assertNotIn("errors:", lines)

    def test_diff_shows_before_and_after(self):
        lines = arm_tui.lines_for("t5-encoder-cgt", "diff", 80)
        self.assertIn("view.kind:", lines)
        self.assertIn("    - play-enc", lines)
        self.assertIn("    + play-enc-cgt", lines)

    def test_a_broken_arm_shows_its_error(self):
        self.assertEqual(arm_tui.lines_for("no-such-arm", "summary", 80)[0][:6], "error:")


if __name__ == "__main__":
    unittest.main()
