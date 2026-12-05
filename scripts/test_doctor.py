"""scripts/doctor.py: version parsing and the report's shape."""

from pathlib import Path
import subprocess
import sys
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parent))
import doctor  # noqa: E402


class DoctorTests(unittest.TestCase):
    def test_version_parsing(self):
        self.assertEqual(doctor.version("rustc 1.99.0 (abc 2026-11-01)"), (1, 99, 0))
        self.assertEqual(doctor.version("cargo-leptos 0.3.11"), (0, 3, 11))
        self.assertEqual(doctor.version("Python 3.12"), (3, 12))
        self.assertEqual(doctor.version(None), ())
        self.assertEqual(doctor.version("no digits"), ())

    def test_every_gap_names_a_fix(self):
        for group, label, _ok, fix in doctor.checks():
            self.assertTrue(group and label and fix, label)

    def test_report_runs_and_changes_nothing(self):
        done = subprocess.run([sys.executable, str(Path(doctor.__file__))], capture_output=True, text=True, timeout=120)
        self.assertIn(done.returncode, (0, 1))
        self.assertIn("Everyone", done.stdout)
        self.assertIn("just sample-corpus", done.stdout)


if __name__ == "__main__":
    unittest.main()
