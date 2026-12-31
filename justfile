# KnightLM tasks. `just` lists them; `just <task>` runs one. Python runs from .venv (`just setup`).

py := ".venv/bin/python"
ruff := ".venv/bin/ruff"

# List the tasks.
default:
    @just --list --unsorted

# --- Start here ------------------------------------------------------------------------------

# The environment: the pinned knightlm-tools wheel, plus torch (CPU) and the serving packages.
setup:
    uv sync --group ci

# Every experiment (arms/README.md): `just arm list`, `just arm show NAME`, `just arm new NAME`,
# `just arm submit NAME`, `just arm run --pr N`. `show` prints commands; it runs no training.
[no-exit-message]
arm *args:
    @{{ py }} scripts/arm.py {{ args }}

# Browse the arms in the terminal. Read-only.
arms:
    @{{ py }} scripts/arm_tui.py

# --- The loop: data, train, eval, compare, serve ---------------------------------------------

# Build and audit a small real corpus from the bundled Lichess sample (no GPU). Optional output dir.
sample-corpus out="":
    #!/usr/bin/env bash
    set -euo pipefail
    out="{{ out }}"
    [ -n "$out" ] || out="$(mktemp -d)/sample-corpus"
    {{ py }} -m model.corpus.pipeline build --pgn fixtures/lichess-sample/lichess_2026-09_sample.pgn.zst \
        --output "$out" --reasoning --train-games 200 --holdout-games 20 --candidates 600
    {{ py }} -m model.corpus.pipeline audit "$out"
    echo "Corpus: $out (manifest.json, train-*.jsonl, holdout-*.jsonl). Delete it when you are done."

# Stage 2 data: Lichess evaluations and puzzles (CC0, .zst) into audited shards, then the audit. OUT must be new or empty.
evals-data evals puzzles out:
    {{ py }} -m model.corpus.lichess_evals build --evals {{ evals }} --puzzles {{ puzzles }} --out {{ out }}
    {{ py }} -m model.corpus.lichess_evals audit {{ out }}

# Train: the CPU preflight of a recipe (prints the plan, changes nothing). Adding --gpu launches it,
# which needs the owner's go on the exact command (docs/training-gate.md).
train *args:
    {{ py }} -m model.train.run {{ args }}

# Score a predictor on held-out rows; writes a scorecard (docs/scorecard.md).
eval *args:
    {{ py }} -m model.eval.run {{ args }}

# Two scorecards side by side, axis by axis. No composite score.
compare a b:
    {{ py }} -m model.eval.compare {{ a }} {{ b }}

# Serve a checkpoint over the OpenAI-compatible API RustyBrickChess talks to (docs/serving.md).
serve *args:
    {{ py }} -m model.serve.server {{ args }}

# The same API over a first-legal-move predictor: no GPU, no weights.
serve-fake *args:
    {{ py }} -m model.serve.fake_server {{ args }}

# --- Checks (CI runs check and check-torch) --------------------------------------------------

# Format and lint-fix.
fix:
    {{ ruff }} format .
    {{ ruff }} check --fix .

# Lint, the CPU model tests, the scripts' tests, the arms, doc links and spelling.
check:
    {{ ruff }} format --check .
    {{ ruff }} check .
    # One runner so every skip (module and reason) is printed at the end, not hidden in "skipped=N".
    {{ py }} scripts/run_py_tests.py \
        model.corpus.test_pipeline model.corpus.test_sample model.corpus.test_v3 model.corpus.test_reasoning model.corpus.test_reasoning2 model.corpus.test_s0 \
        model.tests.test_materialize model.tests.test_train_run model.tests.test_pipeline model.tests.test_prompt \
        model.eval.test_illegal model.eval.test_eval model.eval.test_oracles model.eval.test_explain model.eval.test_playmode model.eval.test_s0 model.eval.test_reading model.eval.test_primitives model.eval.test_positions model.eval.test_player \
        model.serve.test_play model.serve.test_chat model.encoder.test_encoder model.encoder.test_writers \
        model.tokenizer.test_tokenizer model.tokenizer.test_hf model.tokenizer.test_arms model.tokenizer.test_ctok2 model.train.test_ctok model.train.test_grounding model.train.test_legality model.train.test_positions \
        model.policy_head.test_policy_head model.policy_head.test_joint model.eval.test_move_head model.serve.test_coach \
        model.serve.test_head model.eval.test_playhead model.serve.test_uci_gate \
        model.encoder.test_task model.train.test_masked model.coach.test_writer model.coach.test_compare model.corpus.test_lichess_evals
    {{ py }} scripts/test_run_py_tests.py
    {{ py }} scripts/test_check_checkpoint.py
    {{ py }} scripts/test_docs_tools.py
    {{ py }} scripts/test_model_map.py
    {{ py }} scripts/test_arm.py
    {{ py }} scripts/test_arm_queue.py
    {{ py }} scripts/test_arm_tui.py
    {{ py }} scripts/arm.py check
    {{ py }} scripts/check_doc_links.py
    typos

# Torch and serving tests; a skip for a missing dependency fails. Needs `just setup`.
# The two GPU tests (KNIGHTLM_BASE_DIR, CUDA) skip by design and name themselves.
check-torch forbid="torch|transformers|peft|Pillow|numpy|fastapi|httpx|openai|not found|not installed":
    {{ py }} scripts/run_py_tests.py --forbid-skip '{{ forbid }}' \
        model.encoder.test_encoder model.tokenizer.test_hf \
        model.policy_head.test_policy_head model.eval.test_move_head model.serve.test_uci_gate \
        model.serve.test_serve model.serve.test_play model.serve.test_chat model.serve.test_coach model.serve.test_head \
        model.policy_head.test_joint model.encoder.test_task model.encoder.test_writers model.train.test_masked model.train.test_legality \
        model.eval.test_positions model.corpus.test_sample model.blut_train.test_golden model.blut_train.test_parity \
        model.blut_train.test_task_parity
    {{ py }} scripts/check_checkpoint.py --fake --require-chat --python {{ py }}
