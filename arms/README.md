# Arms: one folder per training experiment

New here? [Add an experiment](../CONTRIBUTING.md#add-an-experiment) is the short version, with an example. This page
is the reference.

Status: the format and `just arm` (list, show, check, new) are in place. Nothing runs an arm for you yet:
`just arm show NAME` prints the commands and a person runs them, with the owner's go for every GPU step.
**`main` is still the old recipe, Run 1 short.** The arms of the [current design](../docs/model/one-model.md#arms) wait for
their board format and trainer, and `just arm check` refuses them until then.

**`main` is the current best arm** and the template of every other arm: its `arm.toml` is the full
recipe. **Every other arm is an experiment**: it `extends` main (or another arm) and lists only what it
changes. Anything it does not mention comes from its parent, so an arm's folder shows exactly what the
experiment is.

```
arms/
  main/arm.toml           the full recipe of the best arm; changes only by promotion
  s0-t0/arm.toml          extends = "main"; only the changes
  s0-t2/arm.toml          extends = "s0-t0"; one more change
  <arm>/*.py              arm-specific code, when an arm needs some (not yet wired in)
```

```bash
just arms                           # browse them in the terminal (j/k arm, 1-4 view, q quit)
just arm list                       # every arm: status, parent, evaluation suite, hypothesis
just arm show s0-t2                 # resolved recipe, the diff against its parent, the commands it stands for
just arm check                      # validate every arm (also part of `just check`)
just arm new lower-lr               # arms/lower-lr/ from main, on a new branch arm/lower-lr
just arm new s0-t2-lr --from s0-t2
```

## An arm, stage by stage

Every arm passes through the same stages in the same order. Main sets each one; an arm overrides a stage
by changing its fields.

| Stage | Table | What it decides |
| --- | --- | --- |
| Data | `[data]` | `corpus` (a corpus under `$C`), `rows`, and `[[data.build]]` steps that build it. Every corpus passes the audit; CC0 sources only. |
| View | `[view]` | `kind`: how the board is shown to the model, a prompt kind from `model/prompt.py` (`play` is the FEN as text; `just arm check` lists the rest). |
| Model | `[model]` | `base` (from `model/train/bases.py`) and `modules`, a note of any part it adds to the base. |
| Train | `[train.hp]`, `[[train.steps]]` | The hyperparameters and budget (main: 625 steps x 32 rows), and the steps that train. |
| Evaluate | `[eval]` | `suite` (a suite main defines), the `predictor` and its `env`, `extra` flags; or `suite = "none"` with its own `[[eval.steps]]`. |
| Results | `[results]` | Filled in after a run: `scorecard` (under `keep/`), `run`, a one-line `summary`. Never inherited. |

Plus, per arm and never inherited: `name` (the folder's name), `extends`, `status`, `owner`,
`hypothesis` (one sentence: what changes and what it should improve), `run` (the run directory name,
default the arm's name) and `compare` (the arm whose scorecard this one is read against: an arm on the
same suite, `untrained` for the base with no adapter, or `none`).

### Steps

A step is one command of a model entry point (listed in the [model map](../docs/model/README.md)):

```toml
[[train.steps]]
name = "task"
module = "model.encoder.task"
args = ["--corpus", "$C/{data.corpus}", "--kind", "{view.kind}", "--run", "{run}"]
hp = true        # append the [train.hp] flags (and --rows from [data]) that this trainer accepts
gpu = true       # a GPU step; trainers with a CPU preflight get --gpu
optional = false
note = "shown beside the command"
```

Placeholders: `{a.b}` is any field of the resolved arm, `{run}` its run name, `{run:ARM}` another arm's
run name, `{scorecard:ARM}` another arm's recorded scorecard.
`$C`, `$R`, `$K`, `$BASE`, `$PY` and `$KNIGHTLM_BIN` are the training gate's shell variables.

### Inheritance

Tables merge key by key; anything else, including the list of steps, is replaced whole. So an arm that
changes `[train.hp] lr` keeps main's other hyperparameters, and an arm that writes `[[train.steps]]`
replaces main's steps.

## The rules `just arm check` enforces

- Unknown keys are refused, so a typo does not silently fall back to main.
- A step runs only a model entry point, and only with flags that entry point accepts.
- **The evaluation belongs to main.** Suites (what an arm is scored on: rows, corpus, oracles, Stockfish
  and tactics settings) are defined only in `arms/main`; an arm picks one. An arm may not pass those
  flags itself, may not run `model.eval.run` as a step, and may not evaluate inside training. Otherwise
  two arms' scorecards would not be comparable.
- An arm is compared only against an arm on the same suite.
- The hypothesis is written (a fresh `just arm new` fails the check until it is).
- Every placeholder resolves.

## The workflow

1. `just arm new NAME` creates the folder and a branch `arm/NAME`. Write the hypothesis and the changes;
   `just arm show NAME` prints the diff and the commands; `just arm check NAME` validates it.
2. Commit, push the branch and open a pull request. CI runs `just check`, which validates every arm.
3. The owner reviews and merges. **The merge is the go.** Nobody pushes to `main` directly.
4. The arm runs on the owner's GPU and is scored on its suite; its `status` and `[results]` are
   updated by a follow-up pull request. (Today a person runs `just arm show`'s commands; the runner,
   the queue and the Weights & Biases feed are the next pull requests.)
5. **Promotion.** When an arm beats main, the owner promotes it: its recipe becomes `arms/main`, any arm
   code moves into `model/`, a changed view gets Rust prompt parity so RBC can serve it, and the old
   main is kept under `arms/_archive/`. Scorecards have no composite score, so the decision reads the
   axes: the play axes (raw legality, CPL, claim truth) improve, none gets worse beyond its noise,
   and the result holds on a second seed.

Status values: `main`, `proposed`, `queued`, `running`, `done`, `promoted`, `rejected`.

## The arms so far

**The arms below predate [one model](../docs/model/one-model.md) (2026-12-10).** Those that had not run are `rejected`,
each with its reason; the new arms are added when their trainer exists.

`just arm list` prints them. `main` is Run 1 short. The finished ones are the rules-question probes `s0-t0`, `s0-t2` and
`s0-t2-full`, read against `s0-t0`, and `p0-encoder`, which scored itself. The [training gate](../docs/model/training-gate.md)
keeps their results, what they cost and the resource rules.

Two differences from the gate's commands: arms train with main's budget flags spelled out (batch 4 x 8,
625 steps) where the gate left trainer defaults, and the S0 arms train with `--no-eval` and are scored
by the `s0` suite instead of inside the recipe (the same `model.eval.run` call).
