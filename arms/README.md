# Arms: one folder per training experiment

New here? [Add an experiment](../CONTRIBUTING.md#add-an-experiment) is the short version, with an example. This page
is the reference.

Status: the format, `just arm` (list, show, check, new) and [requests](#requests) are in place. Anyone opens a
request with `just arm submit NAME`; someone with the GPU queues it on BLUT with `just arm run --pr N`, which asks
for their go, and the result comes back to the pull request.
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
2. `just arm submit NAME` commits the folder, pushes the branch and opens a draft pull request: the
   [request](#requests). It needs no GPU, no passing CI and nobody's approval.
3. Someone with the GPU runs `just arm run --pr N`. **Their answer to its prompt is the go.**
4. The run goes through the BLUT host queue; its scorecard and the comparison with `compare` come back
   to the pull request as a comment. The request is never merged: a losing arm's PR is closed with its
   result on it, and that is the record.
5. **Promotion.** When an arm beats main, the owner promotes it in a separate pull request: its recipe
   becomes `arms/main`, any arm code moves into `model/`, a changed view gets Rust prompt parity so RBC
   can serve it, and the old main is kept under `arms/_archive/`. That pull request runs the full CI and is
   merged as usual. Scorecards have no composite score, so the decision reads the axes: the play axes
   (raw legality, CPL, claim truth) improve, none gets worse beyond its noise, and the result holds on a
   second seed.

## Requests

A **request** is any open pull request that adds or changes an `arms/<name>/arm.toml` other than main's.
`just arm requests` lists them with their author, kind and state. Nothing has to pass first: CI skips a
pull request that touches only arm folders (`arm-request.yml` runs `just arm check` on it and blocks
nothing), and a fork can open one too; a request needs no label.

```sh
just arm submit lower-lr          # anyone: commit arms/lower-lr/, push, open the draft PR
just arm requests                 # the GPU owner: what is waiting
just arm run --pr 214 --dry-run   # everything it would run, checked and typechecked; nothing queued
just arm run --pr 214             # the same, then a prompt: type the arm's name to queue it
just arm report --pr 214          # post the last result on the PR again
```

`just arm run` sorts a request into one of two kinds:

| Kind | What the PR changes | How it runs |
| --- | --- | --- |
| config | only `arm.toml` and `README.md` files under `arms/<name>/` | on current main with the PR's arm files copied in |
| code | anything else, arm `.py` files included | at the PR's own commit, and only with `--reviewed` |

Code runs with the GPU owner's access, keys included, so a code request waits until someone has read the
diff. A config request cannot add code, and its values cannot reach a shell either:

- each step is a `model.*` module run as an argument list through `blut run`, never a shell line;
- `$C`, `$R`, `$K`, `$BASE`, `$PY` and `$KNIGHTLM_BIN` are expanded by the runner; `$( )`, backticks and
  any other variable are refused;
- an arm may set only `KNIGHTLM_*` environment variables, its predictor must live in `model/`, and its run
  name cannot contain a slash;
- a path outside the artifacts, the venvs and the checkout, or one that climbs with `..`, is shown under
  "needs a read" and the run waits for `--reviewed`.

The run is pinned to the commit `just arm run` fetched: a push after the go is not part of it. The records
(the request, the DAG, the log and the report) are kept under
`/mnt/4tb/artifacts/KnightLM/keep/arm-requests/pr-<N>-<commit>/`; the run itself is a `systemd --user` unit
named `knightlm-arm-pr-<N>-<commit>`. The train and evaluation steps hold no BLUT GPU lease of their
own: the trainer takes the GPU through its own recipe, so two GPU runs should not be queued at once
until the queue's GPU pool is set up.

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
