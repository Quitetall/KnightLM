"""scripts/brief.py: every area points at paths that exist, and the overview runs end to end."""

import contextlib
import io
import sys
import unittest
from pathlib import Path
from unittest import mock

sys.path.insert(0, str(Path(__file__).resolve().parent))
import brief  # noqa: E402


class Brief(unittest.TestCase):
    def test_every_area_names_real_code_and_docs(self):
        for name, spec in brief.AREAS.items():
            for path in spec["code"] + spec["read"]:
                with self.subTest(area=name, path=path):
                    self.assertTrue((brief.ROOT / path).exists(), f"{name} names missing {path}")

    def test_every_crate_and_model_package_says_what_it_is(self):
        for parent in ("crates", "model"):
            for name in brief.tracked_dirs(parent):
                with self.subTest(path=f"{parent}/{name}"):
                    self.assertTrue(
                        brief.purpose(f"{parent}/{name}"), f"add a description or README to {parent}/{name}"
                    )

    def test_overview_prints_every_section(self):
        out = io.StringIO()
        # The doctor (test_doctor.py) and war are slow and machine-specific; skip them here.
        with (
            mock.patch.object(brief, "machine", lambda: None),
            mock.patch.object(brief, "open_work", lambda: None),
            contextlib.redirect_stdout(out),
        ):
            self.assertEqual(brief.main([]), 0)
        for heading in ("Rust crates", "Model code", "Elsewhere", "Recently merged", "Where to start"):
            self.assertIn(heading, out.getvalue())
        self.assertIn("scripts", out.getvalue().split("Elsewhere")[1])

    def test_unknown_area_is_refused(self):
        with contextlib.redirect_stderr(io.StringIO()):
            self.assertEqual(brief.main(["nonsense"]), 2)


if __name__ == "__main__":
    unittest.main()
