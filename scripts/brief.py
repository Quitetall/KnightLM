#!/usr/bin/env python3
"""A briefing on this repository, built from the repository itself, so it cannot go stale.

    just brief            # the map, recent work, open work and your machine
    just brief data       # one area: its code, what to read first, the first commands

The map comes from each crate's `description` in Cargo.toml, each Python package's docstring
and each folder's README.md. Recent work comes from git. Nothing is written or changed.
"""

import ast
import re
import shutil
import subprocess
import sys
import tomllib
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]

# Each area: what it is, its code, what to read first, and the commands that start it.
AREAS = {
    "data": {
        "what": "Sources, ETL and corpus quality: games in, audited training rows out.",
        "code": ["model/corpus", "crates/notation", "crates/cli", "fixtures/lichess-sample"],
        "read": ["docs/model/corpus-v3.md", "docs/model/contracts.md", "fixtures/lichess-sample/README.md"],
        "run": [
            "just sample-corpus",
            "python3 -m model.corpus.pipeline build --help",
            "python3 -m model.corpus.pipeline audit <corpus> --knightlm target/release/knightlm",
        ],
    },
    "training": {
        "what": "Training experiments (arms), the trainers and the scorecard. GPU runs need the owner's go.",
        "code": ["model/train", "model/tokenizer", "model/eval"],
        "read": [
            "docs/model/one-model.md",
            "docs/model/training-glossary.md",
            "arms/README.md",
            "docs/model/scorecard.md",
        ],
        "run": [
            "just arms",
            "just arm show main",
            "uv sync --group ci",
            "just check-torch .venv/bin/python",
            "python3 -m model.train.run --help",
        ],
    },
    "serving": {
        "what": "Serving a checkpoint over the OpenAI-compatible API the app talks to.",
        "code": ["model/serve", "crates/contract"],
        "read": ["docs/model/seam.md", "docs/model/modes-and-tools.md"],
        "run": ["uv sync --group serve", ".venv/bin/python -m model.serve.fake_server --port 8123"],
    },
    "rules": {
        "what": "The deterministic chess core every other part trusts: state, notation, packets.",
        "code": ["crates/core", "crates/notation", "crates/contract", "crates/cli"],
        "read": ["docs/model/plan.md", "docs/model/contracts.md"],
        "run": ["cargo test -p knightlm-notation", "just check"],
    },
    "app": {
        "what": "RustyBrickChess, the chess app: Rust server, Leptos frontend, Tauri desktop shell.",
        "code": ["apps/rusty-brick-chess", "crates/brick-chess", "crates/rbc-db", "crates/ai"],
        "read": ["docs/app/running.md", "apps/rusty-brick-chess/README.md"],
        "run": ["./packaging/install.sh", "~/.local/bin/rusty-brick-chess --open", "just check-apps"],
    },
}


def git(*args):
    try:
        done = subprocess.run(["git", *args], cwd=ROOT, capture_output=True, text=True, timeout=30)
    except (OSError, subprocess.TimeoutExpired):
        return ""
    return done.stdout if done.returncode == 0 else ""


def tracked_dirs(parent):
    """Immediate subdirectories of `parent` that hold tracked files, sorted."""
    files = git("ls-files", *(["--", parent] if parent else [])).splitlines()
    prefix = f"{parent}/" if parent else ""
    names = {f[len(prefix) :].split("/")[0] for f in files if f.startswith(prefix) and "/" in f[len(prefix) :]}
    return sorted(names)


def first_line(text):
    """The first sentence-bearing line of a README or docstring (headings and blanks skipped)."""
    for line in (text or "").splitlines():
        line = line.strip()
        if line and not line.startswith("#"):
            return line
    return ""


def purpose(path):
    """What a folder is for: crate description, then package docstring, then README."""
    path = ROOT / path
    cargo = path / "Cargo.toml"
    if cargo.exists():
        description = tomllib.loads(cargo.read_text()).get("package", {}).get("description")
        if description:
            return description
    init = path / "__init__.py"
    if init.exists():
        docstring = ast.get_docstring(ast.parse(init.read_text()))
        if docstring:
            return first_line(docstring)
    readme = path / "README.md"
    if readme.exists():
        return first_line(readme.read_text())
    return ""


def shorten(text, width):
    return text if len(text) <= width else text[: width - 1].rstrip() + "…"


def section(title):
    print(f"\n{title}")


def show_map():
    groups = [
        ("Rust crates (crates/)", "crates", tracked_dirs("crates")),
        ("Apps (apps/)", "apps", tracked_dirs("apps")),
        ("Model code (model/)", "model", tracked_dirs("model")),
        ("Elsewhere", "", [d for d in tracked_dirs("") if d in ("scripts", "fixtures", "packaging", "integrations")]),
    ]
    for title, parent, names in groups:
        section(title)
        for name in names:
            rel = f"{parent}/{name}" if parent else name
            print(f"  {name:<22} {shorten(purpose(rel) or '(no description yet)', 96)}")


def recent_work(count=6):
    section("Recently merged")
    log = git("log", "--first-parent", "--merges", f"-n{count}", "--format=%h%x1f%as%x1f%s%x1f%b%x1e")
    for record in filter(None, (r.strip() for r in log.split("\x1e"))):
        sha, date, subject, body = (record.split("\x1f") + ["", "", "", ""])[:4]
        number = re.search(r"#(\d+)", subject)
        title = first_line(body) or subject
        print(f"  {date}  {'#' + number.group(1) if number else sha:<6} {shorten(title, 90)}")


def open_work(limit=6):
    section("Open work")
    lines = []
    if shutil.which("war"):
        try:
            done = subprocess.run(["war", "view", "warrants"], cwd=ROOT, capture_output=True, text=True, timeout=20)
            lines = [line for line in done.stdout.splitlines() if re.match(r"t-[0-9a-f]{4}\s+open\b", line)]
        except (OSError, subprocess.TimeoutExpired):
            pass
    for line in lines[:limit]:
        ticket, _status, _ticks, priority, title = re.split(r"\s{2,}", line.strip(), maxsplit=4)
        title = re.sub(r"\s+\[.*$", "", title)
        print(f"  {ticket}  {priority}  {shorten(title, 88)}")
    if lines:
        print(f"  {len(lines)} open in all: `war view warrants` lists them, `war claim <id>` takes one.")
    else:
        print("  The ticket table in CONTRIBUTING.md (Find work), or https://github.com/Quitetall/KnightLM/issues")


def machine():
    section("Your machine")
    sys.path.insert(0, str(ROOT / "scripts"))
    import doctor

    missing = [label for _group, label, ok, _fix in doctor.checks() if not ok]
    if missing:
        names = ", ".join(label.split(" (")[0] for label in missing)
        print(f"  {len(missing)} missing: {shorten(names, 80)}. `just doctor` says how to fix each.")
    else:
        print("  Everything `just doctor` checks is installed.")


def overview():
    head = git("log", "-1", "--format=%h %as").strip()
    branch = git("branch", "--show-current").strip() or "detached"
    print(f"KnightLM and RustyBrickChess   {branch} @ {head}")
    print(
        "  RBC is a local chess app. KnightLM is one small language model that learns to play chess\n"
        "  and to talk about it (docs/model/one-model.md). They meet at one API (docs/model/seam.md)."
    )
    show_map()
    recent_work()
    open_work()
    machine()
    section("Where to start")
    for name, area in AREAS.items():
        print(f"  just brief {name:<9} {area['what']}")
    print("  CONTRIBUTING.md is the full guide; just lists every task.")


def area(name):
    spec = AREAS[name]
    print(f"{name}: {spec['what']}")
    section("Code")
    for path in spec["code"]:
        print(f"  {path:<30} {shorten(purpose(path), 80)}")
    section("Read first")
    for doc in spec["read"]:
        print(f"  {doc}")
    section("Run")
    for command in spec["run"]:
        print(f"  {command}")


def main(argv):
    if not argv:
        overview()
        return 0
    if argv[0] not in AREAS:
        print(f"no area {argv[0]!r}; choose one of: {', '.join(AREAS)}", file=sys.stderr)
        return 2
    area(argv[0])
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
