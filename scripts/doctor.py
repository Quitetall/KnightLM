#!/usr/bin/env python3
"""Say what this machine can already do in the repository, and the one command to fix each gap.

    just doctor            # or: python3 scripts/doctor.py

Changes nothing. Exit status 1 only when a tool every path needs (git, Rust, Python 3.11+) is
missing; optional tools are reported, never required.
"""

import os
import re
import shutil
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]


def run(*cmd):
    """stdout+stderr of a command, or None when it is missing or fails."""
    try:
        done = subprocess.run(cmd, capture_output=True, text=True, timeout=600, cwd=ROOT)
    except (OSError, subprocess.TimeoutExpired):
        return None
    return (done.stdout + done.stderr).strip() if done.returncode == 0 else None


def version(text):
    """The first dotted version in a tool's output, as a tuple of ints (empty when none)."""
    found = re.search(r"(\d+)\.(\d+)(?:\.(\d+))?", text or "")
    return tuple(int(part) for part in found.groups() if part is not None) if found else ()


def tool_version(name, *args):
    return version(run(name, *args)) if shutil.which(name) else ()


def checks():
    """(group, label, ok, fix) rows. `fix` is shown only when the row is not ok."""
    pinned = re.search(r'channel = "([^"]+)"', (ROOT / "rust-toolchain.toml").read_text()).group(1)
    # Inside the checkout rustc is the pinned toolchain; rustup installs it on first use.
    rust = tool_version("rustc", "--version") if shutil.which("rustup") else ()
    python = sys.version_info[:2]
    leptos = tool_version("cargo-leptos", "--version")
    binary = next((p for p in (ROOT / "target/release/knightlm", ROOT / "target/debug/knightlm") if p.exists()), None)
    stockfish = os.environ.get("STOCKFISH_PATH") or shutil.which("stockfish")
    return [
        ("Everyone", "git", bool(shutil.which("git")), "install git"),
        (
            "Everyone",
            f"Rust {pinned} through rustup (rust-toolchain.toml)",
            ".".join(map(str, rust)) == pinned,
            "install rustup (https://rustup.rs); it fetches the pinned Rust on the first cargo command",
        ),
        (
            "Everyone",
            "just (runs every task: `just` lists them)",
            bool(shutil.which("just")),
            "cargo install just (or your package manager; https://just.systems)",
        ),
        (
            "Everyone",
            "ruff (Python format and lint in `just check`)",
            bool(shutil.which("ruff")),
            "uv tool install ruff (or your package manager)",
        ),
        (
            "Everyone",
            "typos (spell-check in `just check`)",
            bool(shutil.which("typos")),
            "cargo install typos-cli (or your package manager)",
        ),
        (
            "Everyone",
            "cargo-nextest (runs the Rust tests in `just check`)",
            bool(run("cargo", "nextest", "--version")),
            "cargo install cargo-nextest --locked (or mise install)",
        ),
        (
            "Everyone",
            f"Python {python[0]}.{python[1]} (needs 3.11+)",
            python >= (3, 11),
            "install Python 3.11 or newer",
        ),
        (
            "Model and data",
            "zstd (reads Lichess .pgn.zst files)",
            bool(shutil.which("zstd")),
            "install zstd with your package manager",
        ),
        (
            "Model and data",
            "knightlm rules binary built",
            binary is not None,
            "cargo build --release --locked -p knightlm-cli",
        ),
        (
            "Model and data",
            "uv (creates the model virtualenvs)",
            bool(shutil.which("uv")),
            "curl -LsSf https://astral.sh/uv/install.sh | sh (or use python -m venv)",
        ),
        (
            "Model and data",
            "Stockfish (evaluation oracle; optional)",
            bool(stockfish),
            "install stockfish, or set STOCKFISH_PATH",
        ),
        (
            "Chess app",
            "cargo-leptos 0.3.11 (builds the frontend)",
            leptos[:3] == (0, 3, 11),
            "cargo install cargo-leptos --version 0.3.11 --locked",
        ),
        (
            "Optional",
            "cargo-deny (licences and advisories: `just deny`)",
            bool(run("cargo", "deny", "--version")),
            "cargo install cargo-deny --locked (or mise install)",
        ),
        (
            "Optional",
            "shellcheck (shell scripts: `just check-scripts`)",
            bool(shutil.which("shellcheck")),
            "your package manager (apt, brew, pacman: shellcheck), or mise install",
        ),
        (
            "Optional",
            "cargo-shear (unused Rust dependencies: `just check-deps`)",
            bool(run("cargo", "shear", "--version")),
            "cargo install cargo-shear --locked (or mise install)",
        ),
        (
            "Optional",
            "war (OpenWarrant: claim tickets)",
            bool(shutil.which("war")),
            "see https://github.com/Quitetall/OpenWarrant/releases",
        ),
        (
            "Optional",
            "GPU with CUDA (training only)",
            bool(shutil.which("nvidia-smi")),
            "not needed for tests, data work or the fake model server",
        ),
    ]


def main():
    rows = checks()
    group = None
    for name, label, ok, fix in rows:
        if name != group:
            print(f"\n{name}")
            group = name
        print(f"  {'ok ' if ok else '-- '} {label}" + ("" if ok else f"\n       fix: {fix}"))
    if shutil.which("mise") and not shutil.which("ruff"):  # mise installs ruff, so its tools are not on PATH
        print("\nmise is here: after `mise install`, activate it in your shell or run `mise exec -- just check`.")
    core_missing = [label for name, label, ok, _ in rows if name == "Everyone" and not ok]
    print(
        "\nNext: just sample-corpus   (builds and audits a small real corpus; the first run compiles for a few minutes)"
        "\n      just check           (the fast checks CI runs)"
    )
    return 1 if core_missing else 0


if __name__ == "__main__":
    sys.exit(main())
