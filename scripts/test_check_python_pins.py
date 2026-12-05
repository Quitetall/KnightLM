"""scripts/check_python_pins.py accepts the repository and refuses a planted drift."""

from pathlib import Path
import sys
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parent))
import check_python_pins as cpp  # noqa: E402


class PinTests(unittest.TestCase):
    def test_repository_agrees(self):
        self.assertEqual(cpp.main(), 0)

    def test_planted_drift_is_refused(self):
        shipped = cpp.pins(["torch==2.9.1", "fastapi==0.115.12  # comment"])
        self.assertEqual(cpp.mismatches(shipped, {"torch": "2.9.1+cpu", "fastapi": "0.115.12"}), [])
        self.assertEqual(cpp.mismatches(shipped, {"torch": "2.10.0", "fastapi": "0.115.12"}),
                         ["torch: shipped 2.9.1, tested 2.10.0"])

    def test_groups_follow_includes(self):
        project = {"dependency-groups": {"a": ["x==1", {"include-group": "b"}], "b": ["y==2"]}}
        self.assertEqual(cpp.group(project, "a"), {"x": "1", "y": "2"})


if __name__ == "__main__":
    unittest.main()
