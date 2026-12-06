"""docs/model/README.md is the one index of the model path: it names every entry point and package.

An entry point is a tracked module under model/ that runs as a program (`if __name__ == "__main__"`
or a package `__main__.py`). The map must name each one as `model.x.y`, name each package as
`model/x/`, and every `model/...` or `model.x` it names must exist.
"""

import re
import subprocess
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
MAP = ROOT / "docs/model/README.md"


def tracked_python() -> list[Path]:
    out = subprocess.run(["git", "ls-files", "model/*.py"], cwd=ROOT, capture_output=True, text=True, check=True)
    return [Path(p) for p in out.stdout.split()]


def entry_points() -> set[str]:
    found = set()
    for path in tracked_python():
        if path.name.startswith("test_"):
            continue
        if path.name == "__main__.py":
            found.add(".".join(path.parent.parts))
        elif re.search(r"^if __name__ == ['\"]__main__['\"]", (ROOT / path).read_text(), re.M):
            found.add(".".join(path.with_suffix("").parts))
    return found


def unlisted(text: str) -> set[str]:
    return {name for name in entry_points() if f"`{name}`" not in text}


def packages() -> set[str]:
    return {f"model/{p.parts[1]}/" for p in tracked_python() if len(p.parts) > 2}


class ModelMap(unittest.TestCase):
    text = MAP.read_text()

    def test_every_entry_point_is_on_the_map(self):
        self.assertGreater(len(entry_points()), 20, "entry-point discovery found too few modules")
        self.assertEqual(unlisted(self.text), set(), "add these to docs/model/README.md")

    def test_every_package_is_on_the_map(self):
        for pkg in sorted(packages()):
            with self.subTest(package=pkg):
                self.assertTrue(
                    f"`{pkg}`" in self.text or f"(`{pkg}`)" in self.text or f"`{pkg.rstrip('/')}" in self.text,
                    f"add {pkg} to docs/model/README.md",
                )

    def test_every_name_on_the_map_exists(self):
        for dotted in sorted(set(re.findall(r"`(model(?:\.\w+)+)`", self.text))):
            with self.subTest(module=dotted):
                base = ROOT / dotted.replace(".", "/")
                self.assertTrue(
                    any(p.exists() for p in (base.with_suffix(".py"), base / "__init__.py", base / "__main__.py")),
                    dotted,
                )
        for path in sorted(set(re.findall(r"`((?:model|scripts|crates|fixtures|apps)/[\w./-]+)`", self.text))):
            with self.subTest(path=path):
                self.assertTrue((ROOT / path).exists(), path)

    def test_the_check_refuses_a_missing_entry_point(self):
        # A map that drops one entry point must be caught, and by name.
        name = "model.serve.probe_holdout"
        self.assertEqual(unlisted(self.text.replace(f"`{name}`", "")), {name})


if __name__ == "__main__":
    unittest.main()
