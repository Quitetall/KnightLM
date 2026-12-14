# Every task in this repository. `just` lists them; `just <task>` runs one.
# Install just: `cargo install just`, or your package manager (https://just.systems).

# List the tasks.
default:
    @just --list --unsorted

# --- Start here ------------------------------------------------------------------------------

# A tour built from the repository: the map, recent work, open work, your machine. Or one area:
# data, training, serving, rules, app.
brief area="":
    @python3 scripts/brief.py {{area}}

# Training experiments (arms/README.md): `just arm list`, `just arm show NAME`, `just arm check`,
# `just arm new NAME [--from PARENT]`. Prints commands; runs no training.
[no-exit-message]
arm *args:
    @python3 scripts/arm.py {{args}}

# Browse the arms in the terminal: summary, diff, recipe and commands of each. Read-only.
arms:
    @python3 scripts/arm_tui.py

# What this machine can do already, and the command that fixes each gap. Changes nothing.
[no-exit-message]
doctor:
    @python3 scripts/doctor.py

# Build and audit a real corpus from the bundled Lichess sample (no GPU; the first run also builds the rules binary, a few
# minutes). Optional: a new output dir.
sample-corpus out="":
    #!/usr/bin/env bash
    set -euo pipefail
    cargo build --release --locked -p knightlm-cli
    out="{{ out }}"
    [ -n "$out" ] || out="$(mktemp -d)/sample-corpus"
    python3 -m model.corpus.pipeline build --pgn fixtures/lichess-sample/lichess_2026-09_sample.pgn.zst \
        --output "$out" --reasoning --train-games 200 --holdout-games 20 --candidates 600
    python3 -m model.corpus.pipeline audit "$out" --knightlm target/release/knightlm
    echo "Corpus: $out (manifest.json, train-*.jsonl, holdout-*.jsonl). Delete it when you are done."

# Format and lint-fix Python (ruff), then the Rust workspace (cargo fmt).
fix:
    ruff format .
    ruff check --fix .
    cargo fmt --all

# --- Checks (CI runs check, check-torch, check-apps, check-desktop) ---------------------------

# The fast tier: Rust workspace, Python model tests, contract, layering and doc-link checks.
check:
    cargo fmt --all -- --check
    ruff format --check .
    ruff check .
    cargo clippy --workspace --all-targets --locked -j 2 -- -D warnings
    # Rust tests through cargo-nextest (.config/nextest.toml); doctests need cargo test.
    cargo nextest run --workspace --locked --build-jobs 2
    cargo nextest run --workspace --all-features --locked --build-jobs 2
    cargo test --workspace --all-features --doc --locked -j 2
    cargo build --locked -j 2
    python3 -m unittest discover -s model/parity/python
    # One runner so every skip (module and reason) is printed at the end, not hidden in "skipped=N".
    python3 scripts/run_py_tests.py \
        model.corpus.test_pipeline model.corpus.test_sample model.corpus.test_v3 model.corpus.test_reasoning model.corpus.test_reasoning2 model.corpus.test_s0 \
        model.tests.test_materialize model.tests.test_train_run model.tests.test_pipeline model.tests.test_prompt \
        model.eval.test_eval model.eval.test_oracles model.eval.test_explain model.eval.test_playmode model.eval.test_s0 \
        model.serve.test_play model.serve.test_chat model.encoder.test_encoder model.encoder.test_writers \
        model.tokenizer.test_tokenizer model.tokenizer.test_hf model.tokenizer.test_arms model.train.test_ctok model.perceiver.test_perceiver \
        model.policy_head.test_policy_head model.policy_head.test_joint model.eval.test_move_head model.serve.test_coach \
        model.serve.test_head model.eval.test_playhead model.serve.test_uci_gate \
        model.encoder.test_task model.train.test_masked model.coach.test_writer
    python3 scripts/test_run_py_tests.py
    python3 scripts/check_cli.py
    python3 scripts/check_ports.py
    python3 scripts/test_check_pins.py
    python3 scripts/check_pins.py
    python3 scripts/test_check_layers.py
    python3 scripts/test_check_model_runtime_files.py
    python3 scripts/check_model_runtime_files.py
    python3 scripts/check_layers.py
    python3 scripts/test_publish_checkpoint.py
    python3 scripts/test_check_checkpoint.py
    python3 scripts/test_check_release.py
    python3 scripts/test_docs_tools.py
    python3 scripts/test_doctor.py
    python3 scripts/test_brief.py
    python3 scripts/test_model_map.py
    python3 scripts/test_arm.py
    python3 scripts/test_arm_queue.py
    python3 scripts/test_arm_tui.py
    python3 scripts/arm.py check
    python3 scripts/test_check_python_pins.py
    python3 scripts/check_doc_links.py
    typos

# python: one with the `ci` group installed (uv sync --group ci). CI also forbids "not built|not installed".
# The two GPU tests (KNIGHTLM_BASE_DIR, CUDA) skip by design and name themselves.
# Torch-dependent model tests; a skip for a missing dependency fails. Pass a venv python.
check-torch python="python3" forbid="torch|transformers|peft|Pillow|numpy|fastapi|httpx|openai":
    {{ python }} scripts/run_py_tests.py --forbid-skip '{{ forbid }}' \
        model.encoder.test_encoder model.tokenizer.test_hf model.perceiver.test_perceiver \
        model.policy_head.test_policy_head model.eval.test_move_head model.serve.test_uci_gate \
        model.serve.test_serve model.serve.test_play model.serve.test_chat model.serve.test_coach model.serve.test_head \
        model.policy_head.test_joint model.encoder.test_task model.encoder.test_writers model.train.test_masked \
        model.corpus.test_sample model.blut_train.test_golden model.blut_train.test_parity \
        model.blut_train.test_task_parity
    {{ python }} scripts/check_checkpoint.py --fake --require-chat --python {{ python }}

# The application crates, which the workspace excludes: the server and the wasm frontend.
check-apps:
    ./scripts/check_apps.sh

# fmt, clippy and the virtual-display smoke test for the desktop shell (Linux).
check-desktop:
    cd apps/rusty-brick-chess/src-tauri && cargo fmt --all -- --check && cargo clippy --locked --all-targets -- -D warnings && cargo build --locked
    ./scripts/rbc_desktop_smoke.sh

# Mojo packet parity (needs the Mojo toolchain).
check-mojo: check
    python3 scripts/check_ports.py --require-mojo

# Unused or misplaced Rust dependencies, in the workspace and each app. Needs cargo-shear.
# `cargo shear --fix` removes them; a dependency kept on purpose goes in
# [package.metadata.cargo-shear] ignored = [...], with a comment saying why.
check-deps:
    cargo shear
    for app in apps/rusty-brick-chess apps/rusty-brick-chess/src-tauri apps/blut-knightlm; do \
        (cd "$app" && cargo shear) || exit 1; \
    done

# Shell scripts (shellcheck, warnings and up) and GitHub workflows (zizmor: pinned actions,
# token scope, template injection). Needs shellcheck and uv.
check-scripts:
    shellcheck -S warning $(git ls-files '*.sh')
    uvx zizmor@1.33.1 --offline .github/workflows

# Committed credentials anywhere in history; CI runs the same policy as `secret-scan`. Needs gitleaks.
check-secrets:
    gitleaks detect --source . --config .gitleaks.toml --redact --no-banner --log-opts="--all"

# Dependencies (deny.toml): licences, duplicate crates and sources for the workspace, and known
# security advisories for it and every app's lockfile. Needs cargo-deny. Fetches the advisory database.
deny:
    cargo deny check
    for app in apps/rusty-brick-chess apps/rusty-brick-chess/frontend apps/rusty-brick-chess/src-tauri apps/blut-knightlm; do \
        echo "advisories: $app"; cargo deny --manifest-path "$app/Cargo.toml" --config deny.toml check advisories || exit 1; \
    done

# Everything a release rests on: the fast tier, the app crates and every browser suite.
gate: check check-apps
    ./scripts/check_all.sh --cdp

# --- The chess app ---------------------------------------------------------------------------

# Run the desktop app (Tauri). Needs the frontend built (apps/rusty-brick-chess/frontend/deploy.sh).
rbc-desktop:
    cd apps/rusty-brick-chess/src-tauri && cargo run --release

# Installers for this platform (needs `cargo install tauri-cli --version "^2"`).
rbc-desktop-bundle:
    cd apps/rusty-brick-chess/src-tauri && cargo tauri build
