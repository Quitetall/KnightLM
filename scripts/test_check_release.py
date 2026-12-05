"""Unit tests for the pure checks in check_release.py (no network)."""

import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import check_release as cr  # noqa: E402

GOOD = [
    "RustyBrickChess-0.1.0-1.x86_64.rpm",
    "RustyBrickChess_0.1.0_amd64.AppImage",
    "RustyBrickChess_0.1.0_amd64.deb",
    "RustyBrickChess_0.1.0_x64-setup.exe",
    "RustyBrickChess_0.1.0_x64_en-US.msi",
    "rusty-brick-chess-web-linux-x64.tar.gz",
]


def statuses(rows):
    return [s for s, _ in rows]


class Checks(unittest.TestCase):
    def test_base_version(self):
        self.assertEqual(cr.base_version("v0.1.0-prealpha.5"), "0.1.0")
        self.assertEqual(cr.base_version("v1.2.3"), "1.2.3")
        self.assertIsNone(cr.base_version("model-run1"))

    def test_prerelease_flag_follows_the_dash(self):
        self.assertEqual(cr.check_prerelease("v0.1.0-prealpha.5", True)[0], "PASS")
        self.assertEqual(cr.check_prerelease("v0.2.0", False)[0], "PASS")
        self.assertEqual(cr.check_prerelease("v0.1.0-prealpha.5", False)[0], "FAIL")
        self.assertEqual(cr.check_prerelease("v0.2.0", True)[0], "FAIL")

    def test_a_complete_release_passes(self):
        self.assertEqual(set(statuses(cr.check_assets("v0.1.0-prealpha.5", GOOD))), {"PASS"})

    def test_a_missing_or_doubled_asset_fails(self):
        rows = cr.check_assets("v0.1.0-prealpha.5", [n for n in GOOD if not n.endswith(".tar.gz")])
        self.assertIn(("FAIL", "Linux web server: missing (expected rusty-brick-chess-web-linux-x64.tar.gz)"), rows)
        rows = cr.check_assets("v0.1.0-prealpha.5", GOOD + ["RustyBrickChess_0.0.9_amd64.deb"])
        self.assertTrue(any(s == "FAIL" and r.startswith("Linux .deb: 2 matches") for s, r in rows))

    def test_a_version_mismatch_is_flagged_not_failed(self):
        rows = cr.check_assets("v0.2.0", GOOD)
        self.assertEqual(rows[-1][0], "WARN")

    def test_jobs(self):
        ok = [
            {"name": "bundle (ubuntu-22.04)", "conclusion": "success"},
            {"name": "bundle (macos-14)", "conclusion": "cancelled"},
        ]
        self.assertEqual(statuses(cr.check_jobs(ok)), ["PASS", "WARN"])
        bad = [{"name": "bundle (windows-latest)", "conclusion": "failure"}]
        self.assertEqual(statuses(cr.check_jobs(bad)), ["FAIL"])
        # A cancelled job that is not macOS is a failure, not a known gap.
        self.assertEqual(
            statuses(cr.check_jobs([{"name": "web server (linux-x64)", "conclusion": "cancelled"}])), ["FAIL"]
        )
        self.assertEqual(statuses(cr.check_jobs([{"name": "bundle (ubuntu-22.04)", "conclusion": None}])), ["UNKNOWN"])
        self.assertEqual(statuses(cr.check_jobs([])), ["UNKNOWN"])

    def test_notes(self):
        self.assertEqual(cr.check_notes("")[0], "FAIL")
        self.assertEqual(cr.check_notes(cr.GENERIC_BODY + " (plus a tarball)")[0], "WARN")
        self.assertEqual(cr.check_notes("## What changed\n- the redesign")[0], "PASS")


if __name__ == "__main__":
    unittest.main()
