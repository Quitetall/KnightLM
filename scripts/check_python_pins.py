#!/usr/bin/env python3
"""model/serve/requirements.txt (shipped with the app) pins the same versions as pyproject.toml.

The app pip-installs the shipped file on users' machines; CI tests the `ci` dependency group.
A package pinned in both must have one version, or CI would test something users never get.
"""

import re
import sys
import tomllib
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
PIN = re.compile(r"^\s*([A-Za-z0-9_.-]+)\s*==\s*([^\s;#]+)")


def pins(lines):
    """{normalised name: version} for every `name==version` line or string."""
    out = {}
    for line in lines:
        if isinstance(line, str) and (m := PIN.match(line)):
            out[m.group(1).lower().replace("_", "-")] = m.group(2)
    return out


def group(project, name):
    """A dependency group's pins, following `include-group`."""
    found = {}
    for item in project["dependency-groups"][name]:
        found |= group(project, item["include-group"]) if isinstance(item, dict) else pins([item])
    return found


def mismatches(shipped, tested):
    # A `+cpu` local label is the same release as the plain version.
    base = lambda version: version.split("+")[0]  # noqa: E731
    return [
        f"{name}: shipped {shipped[name]}, tested {tested[name]}"
        for name in sorted(shipped.keys() & tested.keys())
        if base(shipped[name]) != base(tested[name])
    ]


def main():
    project = tomllib.loads((ROOT / "pyproject.toml").read_text())
    shipped = pins((ROOT / "model/serve/requirements.txt").read_text().splitlines())
    tested = group(project, "ci")
    missing = sorted(shipped.keys() - tested.keys())
    problems = mismatches(shipped, tested) + [f"{name}: shipped but not in the ci group" for name in missing]
    if problems:
        print("model/serve/requirements.txt and pyproject.toml disagree:\n  " + "\n  ".join(problems))
        return 1
    print(f"python pins agree: {len(shipped)} shipped packages match the ci group")
    return 0


if __name__ == "__main__":
    sys.exit(main())
