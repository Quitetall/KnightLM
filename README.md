# KnightLM

One language model that plays chess and talks about it. KnightLM is a plain LLM (the first base is
Qwen3.5-0.8B) that learns chess itself: no chess network is built in, and engines only teach, as
training data. The design, the arms and the order of work are in [one model](docs/one-model.md).

This is the research repository: data, training, evaluation and serving. The chess app that plays
against it is [RustyBrickChess](https://github.com/Quitetall/RustyBrickChess); the two meet at one
OpenAI-compatible API ([the seam](docs/seam.md)).

## Setup

You need [uv](https://docs.astral.sh/uv/) and [just](https://just.systems). No Rust toolchain: the
chess rules, facts and scoring come as binaries in the pinned `knightlm-tools` wheel, built in
RustyBrickChess (Linux x86_64 for now; elsewhere set `KNIGHTLM_BIN` to a local build of its `knightlm`).

```sh
just setup     # .venv with the knightlm-tools wheel, CPU torch and the serving packages
just check     # lint and the CPU tests, a few minutes
```

## The loop

```sh
just sample-corpus             # a small real corpus from the bundled Lichess sample
just train --corpus DIR --run NAME     # CPU preflight: prints the plan, changes nothing
just eval --predictor P --label L --rows FILE  # a scorecard on held-out rows
just compare A B               # two scorecards, axis by axis
just serve --base-dir DIR      # the API RustyBrickChess talks to (`just serve-fake` needs no GPU)
```

**A GPU run needs the owner's explicit go on the exact command**: it uses shared hardware and produces
evidence other work cites. Everything short of that is open to anyone: corpus builds, audits, token
counts and a CPU preflight. The full recipe, costs and gates are in the [training gate](docs/training-gate.md);
every package and entry point is on [the map](docs/README.md).

## Add an experiment

An experiment is an **arm**: a folder in `arms/` that says what it changes and nothing else. Everything it does
not mention comes from its parent, `arms/main` unless you choose another.

```sh
just arms                  # browse the existing ones (j and k move, 1 to 4 change the view, q quits)
just arm new lower-lr      # makes arms/lower-lr/ and a branch arm/lower-lr
```

Open `arms/lower-lr/arm.toml`, replace the `TODO` hypothesis with one sentence, and add only what you change:

```toml
hypothesis = "Half the learning rate lowers the false-claim rate"

[train.hp]
lr = 1e-4
```

```sh
just arm check lower-lr    # refuses an unknown key, an unknown module or a missing hypothesis, and says which
just arm show lower-lr     # the change against its parent, the full recipe, and the exact commands
just arm submit lower-lr   # commits arms/lower-lr/, pushes it and opens a draft pull request: the request
```

That is all you do. You need no GPU and no passing CI, and the pull request is never merged. Someone with the GPU
queues it with `just arm run --pr N`, and the scorecard comes back to your pull request as a comment
([requests](arms/README.md#requests)).

- **Config runs sooner than code.** A request that changes only `arm.toml` and `README.md` runs after a glance. One
  that adds Python waits until someone has read it, because it runs on the owner's machine with their access.
- **Only the old recipe can be varied today.** `arms/main` is Run 1 short. The arms of the [new design](docs/one-model.md#arms)
  need a board format and a trainer that do not exist yet, so `just arm check` refuses them.

## Send a change

Branch from `main`, open a draft pull request as soon as you push, and list the checks you ran. It merges with a merge
commit once CI is green. Open work is in [GitHub Issues](https://github.com/Quitetall/KnightLM/issues).

- **No secrets** in the tree, its history or a fixture.
- **Truth over polish**: a check that could not run is reported as not run, never as a pass.

## History

KnightLM and RustyBrickChess shared one repository until December 2026. The full shared history, including
the retired planning records, is in RustyBrickChess at tag `archive/pre-split`.

## Licence

AGPL-3.0-only ([LICENSE](LICENSE)).
