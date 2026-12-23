"""Where the `knightlm` binaries, the contract schemas and the rules provenance come from:
the pinned `knightlm-tools` wheel (pyproject.toml), built in RustyBrickChess from the Rust rules
code. KNIGHTLM_BIN overrides the binary, for example with a local Rust build.
"""

import os
from pathlib import Path


def find_knightlm(explicit=None, name="knightlm"):
    """The binary: explicit path, KNIGHTLM_BIN (for `knightlm` only), then the knightlm-tools wheel.
    None when there is none."""
    candidates = [explicit]
    if name == "knightlm":
        candidates.append(os.environ.get("KNIGHTLM_BIN"))
    for candidate in candidates:
        if candidate and Path(candidate).is_file():
            return Path(candidate).resolve()
    try:
        import knightlm_tools
    except ImportError:
        return None
    try:
        return knightlm_tools.binary(name)
    except FileNotFoundError:
        return None


def knightlm_binary(explicit=None, name="knightlm"):
    """Like find_knightlm, but raises when there is no binary."""
    found = find_knightlm(explicit, name)
    if found is None:
        raise FileNotFoundError(
            f"{name} binary not found: run `uv sync` (the knightlm-tools wheel) or set KNIGHTLM_BIN"
        )
    return found


def _wheel():
    try:
        import knightlm_tools
    except ImportError as error:
        raise FileNotFoundError("the knightlm-tools wheel is not installed: run `uv sync`") from error
    return knightlm_tools


def schemas_dir():
    """The contract schemas (RustyBrickChess crates/contract/schemas at the wheel's commit)."""
    return _wheel().schemas_dir()


def wheel_rules():
    """{"commit", "core_tree", "notation_tree", "dirty", "shakmaty"}: the rules the wheel was built from."""
    return _wheel().rules_revision()


def shakmaty_version():
    """The shakmaty version the binary is built with."""
    return wheel_rules()["shakmaty"]
