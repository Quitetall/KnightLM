"""Where the `knightlm` binaries and the contract schemas come from.

In this repository they come from the checkout: the Rust build under target/ and
crates/contract/schemas. Without a checkout build they come from the pinned
`knightlm-tools` wheel (crates/cli/pyproject.toml), which carries the same
binaries and schemas. KNIGHTLM_BIN overrides the binary in both cases.
"""

import os
from pathlib import Path

REPO = Path(__file__).resolve().parent.parent
CHECKOUT_SCHEMAS = REPO / "crates" / "contract" / "schemas"


def find_knightlm(explicit=None, name="knightlm"):
    """The binary: explicit path, KNIGHTLM_BIN (for `knightlm` only), target/release, target/debug,
    then the knightlm-tools wheel. None when there is none."""
    candidates = [explicit]
    if name == "knightlm":
        candidates.append(os.environ.get("KNIGHTLM_BIN"))
    candidates += [REPO / "target/release" / name, REPO / "target/debug" / name]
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
            f"{name} binary not found: install the knightlm-tools wheel, build it "
            "(cargo build --release -p knightlm-cli), or set KNIGHTLM_BIN"
        )
    return found


def schemas_dir():
    """The contract schemas: the checkout's crates/contract/schemas, else the knightlm-tools wheel's."""
    if CHECKOUT_SCHEMAS.is_dir():
        return CHECKOUT_SCHEMAS
    try:
        import knightlm_tools
    except ImportError as error:
        raise FileNotFoundError("contract schemas not found: install the knightlm-tools wheel") from error
    return knightlm_tools.schemas_dir()


def has_rules_checkout():
    """Whether this is the Rust checkout (crates/core is here), so rules come from git, not the wheel."""
    return (REPO / "crates" / "core").is_dir()


def wheel_rules():
    """The rules provenance recorded in the knightlm-tools wheel."""
    import knightlm_tools

    return knightlm_tools.rules_revision()


def shakmaty_version():
    """The shakmaty version the binary is built with: Cargo.lock in a checkout, else the wheel."""
    lock = REPO / "Cargo.lock"
    if lock.is_file():
        import re

        return re.search(r'name = "shakmaty"\nversion = "([^"]+)"', lock.read_text()).group(1)
    return wheel_rules()["shakmaty"]
