# blut-knightlm

The KnightLM cookbook for [BLUT](https://github.com/Quitetall/blut). The binary is
`blut-knightlm`. Its recipes:

| recipe | trains | trainer |
|---|---|---|
| `knightlm_lora` | an image-text LoRA, evaluated and registered | `hf_sft_train` |
| `knightlm_head` | the human-only move head (arm S1), with an adapter or on the frozen base | `train_model` |
| `knightlm_board` | an image-text LoRA on the corpus's own prompts and loss spans | `train_model` |
| `knightlm_encoder` | a projector from a frozen board encoder (arms T4, T5), with an adapter or alone | `train_model` |

## `knightlm_lora`

From an audited `knightlm-lichess-v2` corpus to an evaluated, registered adapter.

```
materialize_corpus -> register_corpus -> claim_run -> hf_sft_train -> evaluate_checkpoint -> register_run
```

| stage | from | what it does |
|---|---|---|
| `materialize_corpus` | this crate (`python/knightlm_blut/materialize.py`) | runs `python3 -m model.corpus.pipeline audit` (a failure refuses), converts the train shards to `{"prompt","completion"}` with `model.prompt.user_text` and the played move, records per-shard hashes in the run ledger; re-hashes and reuses an existing result, else rebuilds |
| `register_corpus` | this crate, wraps the standard `register_dataset` | registers `knightlm-<corpus sha12>-<prompt sha8>`; a rerun with the same bytes is a no-op (the standard stage fails on an existing name) |
| `claim_run` | this crate | crash gate on `<run>/state.json` using BLUT's `decide_resume`: fresh, resume a dead or stale run, refuse a live one, refuse a finished one |
| `hf_sft_train` | `blut-cookbook-standard` | `arch = image_text`, LoRA, bf16, cosine + 3% warmup, clip 1, checkpoints every 500 steps (keep 3) in `<run>/checkpoints`, `resume = true`, base weights sha256 checked |
| `evaluate_checkpoint` | this crate | calls KnightLM's `python -m model.eval.run` (PR #18) with this adapter on the holdout; the scorecard path goes in the ledger; optional `baseline` runs `model.eval.compare` (per axis, no composite). Absent harness: recorded as `skipped` |
| `register_run` | this crate | copies the adapter to `<run>/adapter`, writes `run-manifest.json`, registers the adapter's sha256 in BLUT's model registry and points `model://knightlm-lora-<base>@candidate` at it |

Everything for a run lives in `/mnt/4tb/artifacts/KnightLM/expire/runs/<run>/`:
`ledger.jsonl` (append-only), `state.json`, `checkpoints/`, `adapter/`,
`run-manifest.json`.

## `knightlm_head`, `knightlm_board` and `knightlm_encoder`

```
materialize_corpus -> train_model -> evaluate_checkpoint
```

All three train through blut-cookbooks' generic `train_model` stage, with AdamW
(weight decay 0.01), a warmup and decay schedule that moves every optimizer step,
and step checkpoints that hold the trained weights only. Run the same command again
to resume a killed run from its last checkpoint.

* `knightlm_head` needs a reasoning corpus (default: `run1-reasoning-2026-09-a`);
  `"mode": "head-only"` freezes the base and also takes the plain corpus. The head
  trains at `head_lr_mult` (10) times `lr`. The checkpoint's `export/` holds the
  `adapter/` and `head/` directories the server loads, and the evaluation scores
  them with the `play-head` prompt and the move-head axis.
* `knightlm_board` keeps a row's loss spans, so a corpus with tool results
  (reasoning v2, variant b) trains on the calls and not on the results. Its
  `export/` is the adapter. It is scored on the prompt kind the corpus was written
  with; `play-reads` is not scored, because the serving predictor cannot answer it.
* `knightlm_encoder` needs `encoder_dir`, a pretrained board encoder; whether one is
  good enough to train on is the [training gate](../../docs/model/training-gate.md)'s
  step 3, which the recipe does not check. It converts the first `rows` (20,000) train
  rows of a rules-QA or reasoning corpus, for `"kind": "play-enc"` (T4) or
  `"play-enc-cgt"` (T5, which needs `knightlm_bin`). The projector trains at
  `projector_lr_mult` (5) times `lr`; `"mode": "projector-only"` freezes the base.
  Its `export/` holds the `adapter/`, `projector/` and `task.json` the server loads.
  It is scored on the holdout of `eval_corpus_dir` (Run 1), because rules questions
  cannot score it. `python -m model.encoder.task` without `--gpu` is still the
  preflight: it checks the prompts against the server's.
* `min_vram_mib` is the free memory a GPU must have before the engine starts
  training: 12 GiB for the head and 10 GiB for the encoder arms (estimates), and
  21 GiB for the board (the training gate's figure at batch 4).
* The trainer imports its code from a hashed directory. Compiling a recipe, a
  `plan inspect` or a dry run included, copies `model/`, the tool schemas,
  `knightlm_blut` and the pinned `blut_core` into `<run>/code/<hash>` (about 2.5 MB).
  An edit to the checkout does not reach a run that is already queued or training.
  After one, the same command starts training over instead of resuming, because the
  hash is part of what identifies the training.

```sh
target/release/blut-knightlm recipe run knightlm_head --args '{"run":"head-a"}'
target/release/blut-knightlm recipe run knightlm_board --args '{"run":"board-a","max_steps":100}'
target/release/blut-knightlm recipe run knightlm_encoder --args '{"run":"t4-a","encoder_dir":"<P0 encoder>"}'
```

None of them registers its result; `knightlm_lora` does.

## Use

Use `python3 -m model.train.run` (see the [training gate](../../docs/model/training-gate.md), The recipe): it does the CPU
preflight and launches this recipe only with `--gpu`. Directly:

```sh
cd apps/blut-knightlm
oneoff cargo build --release            # target/release/blut-knightlm
export BLUT_HF_VENV_IMAGE_TEXT=/mnt/4tb/venvs/blut-hf-image-text   # see below
target/release/blut-knightlm recipe run knightlm_lora --args '{"run":"run1-a","base":"smolvlm-500m"}'
```

Args are in `blut-knightlm recipe show knightlm_lora`. `base` selects the pinned
base (`smolvlm-500m`, `qwen3_5-0.8b`; `src/profile.rs`), `lora_target_regex`
overrides the LoRA targets. A finished run is never extended: retry under a new
`run` name. A killed run is resumed by running the same command again.

## Environment

* **Image-text venv.** The trainer runs in its own venv (transformers 5.5.3,
  peft 0.21.2). Point `BLUT_HF_VENV_IMAGE_TEXT` at one on the NVMe disk or the
  engine builds it under `~/.local/share/blut` (root disk). The profile in
  blut-cookbooks PR #3 lacks **torchvision**, which transformers 5 needs for the
  SmolVLM image processor: a venv built from the profile alone fails with
  "Unrecognized image processor". Add `torchvision` (until PR #3 does).
* The binary points the standard trainer at its `hf_trainer_runner.py` from the
  cargo checkout of the pinned rev (`BLUT_HF_TRAINER_RUNNER` overrides), and the
  generic trainer at the image-text venv's Python when there is one (`BLUT_PYTHON`
  overrides). `blut_core` comes from the same checkout (`BLUT_CORE_PYTHON_DIR`
  overrides).
* `KNIGHTLM_REPO`, `KNIGHTLM_BLUT_PAYLOAD`, `KNIGHTLM_PYTHON` (materializer's
  interpreter, default `python3`) and `KNIGHTLM_EVAL_PYTHON` (evaluation's, default
  the image-text venv) override locations.
* Isolating a smoke from your registries: `LAMU_TRAIN_JOBS_DIR`,
  `LAMU_TRAIN_DATA_DIR`, `LAMU_MEMORY_DB`, `BLUT_REGISTRY_DB`, `BLUT_REGISTRY_PATH`.

## Dependencies and placement

`Cargo.toml` pins `blut` to the published `=0.3.0-alpha.1` (the version
`blut-cookbook-standard` requires; lamu and lamquant still pin the older git rev
`e1bb077`, whose types do not unify with it) and `blut-cookbook-standard` to
blut-cookbooks `main` at `081b685` (the merge of PR #15, after the trainer
track's #10 to #14). `blut-cookbook-core` (its `train_model` stage) comes from
the same rev, so the graph holds one `blut` (`cargo tree -i blut`).

To move to a newer standard cookbook, change both `rev`s in `Cargo.toml` to a
merge commit on blut-cookbooks `main`, update `STANDARD_REV_SHORT` in
`src/runctx.rs` (a test checks it matches), then `cargo update -p
blut-cookbook-standard -p blut-cookbook-core`, in the same commit.

`build.rs` stamps the build's identity (`identity()`: the last commit that
touched this crate, the repository's `model/` package or the tool schemas its
prompts read, and a digest of uncommitted changes there), which the binary
folds into every stage cache key.

## The move head's ingredients

`python/knightlm_blut/joint.py` holds the ingredients that run the move-head loop
(arm S1, `model.policy_head.joint`) under the standard `train_model` stage: the
model, loss, step, collate and export, built on `model/blut_train`, with a stock
`adamw` (the head's `lr_mult`) and the `per_step` scheduler. `knightlm_head` names
them. `train_model_args` turns the
loop's config into the stage's arguments. `model.blut_train.test_parity` checks
that the trainer trains as the loop does, step for step, and `tests/parity.rs`
does it through the stage itself (it needs a Python with torch, transformers and
peft: `KNIGHTLM_TORCH_PYTHON`, else it skips; `KNIGHTLM_REQUIRE_TORCH_PARITY=1`
makes the skip a failure).

`python/knightlm_blut/task.py` does the same for the loop of `model.encoder.task` and
`model.train.masked`; `knightlm_encoder` names its ingredients, and
`model.blut_train.test_task_parity` checks them. The masked form has no recipe:
`knightlm_board` trains the same adapter on the same loss spans.

The crate lives here because `apps/*` is outside the KnightLM workspace (own
`[workspace]` and `Cargo.lock`). It is symlinked into the blut-cookbooks tree as
`knightlm`. Gate: `scripts/check_apps.sh` (fmt, clippy `-D warnings`, tests).
