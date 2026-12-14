# Contributing

This is the one guide for working in this repository: setup, where things are, what to work on
and how to send a change.

The repository holds two products that meet at one contract:

- **RustyBrickChess (RBC)**, a local chess app: play, analyse with Stockfish, keep a game
  database, build studies. Rust server, Leptos (wasm) frontend, Tauri desktop shell.
- **KnightLM**, one small language model that learns to play chess and to talk about it: data,
  training, evaluation and serving. Mostly Python, with the chess rules in Rust.
  [One model](docs/model/one-model.md) says what it is and what comes next.

They share only `crates/contract` and an OpenAI-compatible API ([the seam](docs/model/seam.md)).
You can work on either without the other. Where the project is heading:
[roadmap](apps/rusty-brick-chess/ROADMAP.md).

## Your first fifteen minutes

You need [rustup](https://rustup.rs) and Python 3.11+. Then get the command-line tools in one of two ways:

- **With [mise](https://mise.jdx.dev):** `mise install`, run inside the checkout, installs all of them at the versions in
  `mise.toml`. Your shell does not see them until you [activate mise](https://mise.jdx.dev/getting-started.html). Without
  that, put `mise exec --` in front of a command: `mise exec -- just check`.
- **By hand:** install [just](https://just.systems). `just doctor` then lists what else is missing and how to get it.

```sh
git clone https://github.com/Quitetall/KnightLM && cd KnightLM
just brief           # a tour: what each part is, recent work, open tickets; `just brief data` for one area
just doctor          # what this machine has, and the command that fixes each gap
just sample-corpus   # a real, audited training corpus from bundled Lichess games
just check           # the fast checks CI runs
just                 # every other task
```

`just sample-corpus` builds the Rust rules binary (a few minutes the first time), then replays
3,000 bundled Lichess games, picks one decision per eligible game, splits train from a strictly
later holdout with no shared games, openings or positions, writes shards plus a manifest, and
audits the result. The corpus build itself takes under a second. Open `manifest.json` and a line
of `train-00000.jsonl` to see what the model trains on. No GPU is needed for anything in this
section.

## Pick a path

| You want to work on | Code | Read first | Start with |
| --- | --- | --- | --- |
| **Data: sources, ETL, corpus quality** | `model/corpus/` | [corpus v3](docs/model/corpus-v3.md), [contracts](docs/model/contracts.md) | `just sample-corpus`, then the same build on a full Lichess month |
| **Training and evaluation** | `arms/`, `model/train/`, `model/tokenizer/`, `model/eval/` | [one model](docs/model/one-model.md), [glossary](docs/model/training-glossary.md), [scorecard](docs/model/scorecard.md) | `just arms`, then [add an experiment](#add-an-experiment) |
| **Serving a model** | `model/serve/` | [the seam](docs/model/seam.md) | the fake server (below) |
| **The chess rules** | `crates/notation`, `crates/core`, `crates/cli` | [implementation contract](docs/model/plan.md) | `just check` |
| **The chess app** | `apps/rusty-brick-chess/` | [running RBC](docs/app/running.md), [app reference](apps/rusty-brick-chess/README.md) | `./packaging/install.sh`, then `~/.local/bin/rusty-brick-chess --open` |

[`docs/model/README.md`](docs/model/README.md) is the map of the model path: every package and command,
the page that documents it, and the reading order.

### Data

Only public-domain (CC0) game data is used for training until other licences are settled. The
[Lichess database](https://database.lichess.org/) is CC0: download any month and build from it.

```sh
cargo build --release --locked -p knightlm-cli
python3 -m model.corpus.pipeline build --pgn lichess_db_standard_rated_2026-09.pgn.zst \
    --output ~/knightlm-data/corpus-a --train-games 1000 --holdout-games 100 --reasoning
python3 -m model.corpus.pipeline audit ~/knightlm-data/corpus-a --knightlm target/release/knightlm
```

Every corpus must keep these properties; the audit refuses a corpus that breaks them:

- every position comes from the Rust rules binary, never copied from the source;
- every row traces to its source file and checksum;
- train and holdout share no game, opening family or scored position, and the holdout is later;
- engine scores are marked as engine labels, never mixed in unmarked;
- the same input gives byte-identical output.

The bundled sample is described in [`fixtures/lichess-sample/`](fixtures/lichess-sample/README.md).
This builds a Run 1 corpus: one decision per game, all at ply 24. The [next model](docs/model/one-model.md#order-of-work-and-gates)
needs Lichess's Stockfish-scored positions, balanced across the stages of a game; that builder is not written yet.

### Python environments

`just check` needs only the system `python3`; tests that need torch skip there and say so.
[uv](https://docs.astral.sh/uv/) builds the full environment from `pyproject.toml` and the
locked versions in `uv.lock` (CPU-only torch, about 1 GB, about a minute):

```sh
uv sync --group ci            # .venv with torch, transformers, peft and the serving packages
just check-torch .venv/bin/python
uv run --group ci python -m model.serve.fake_server --port 8123   # or run anything in it
```

`uv sync --group serve` is the small set for the fake server alone. To add or bump a package,
edit `pyproject.toml` and run `uv lock`; if the package also ships with the app, change
`model/serve/requirements.txt` to the same version (`just check` compares them).

Training uses the CUDA environment in the [training gate](docs/model/training-gate.md) (The recipe);
real-checkpoint serving, the one in [serving](docs/model/serving.md).

### Serving with no model

The real serving app runs over a fake predictor that answers with the first legal move, so the
whole HTTP contract works with no torch and no GPU:

```sh
uv sync --group serve
.venv/bin/python -m model.serve.fake_server --port 8123
```

Point RBC's **KnightLM server** provider at `http://127.0.0.1:8123/v1`, or post to
`/v1/chat/completions` yourself; the request shape is in [the seam](docs/model/seam.md).

### Add an experiment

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
```

```sh
just arm submit lower-lr   # commits arms/lower-lr/, pushes it and opens a draft pull request: the request
```

That is all you do. You need no GPU and no passing CI, and the pull request is never merged. Someone with the GPU
queues it with `just arm run --pr N`, and the scorecard comes back to your pull request as a comment
([requests](arms/README.md#requests)).

Two things to know first:

- **Config runs sooner than code.** A request that changes only `arm.toml` and `README.md` runs after a glance. One
  that adds Python waits until someone has read it, because it runs on the owner's machine with their access.
- **Only the old recipe can be varied today.** `arms/main` is Run 1 short. The arms of the [new design](docs/model/one-model.md#arms)
  need a board format and a trainer that do not exist yet, so `just arm check` refuses them.

Everything short of a GPU launch is open to anyone: corpus builds, audits, token counts and an arm's CPU preflight (its
command without `--gpu`). **A GPU run needs the owner's explicit go**, because it uses shared hardware and produces
evidence other work cites. The format, every field and how an arm becomes `main` are in [arms](arms/README.md).

## Find work

| Work | Where | Good for |
| --- | --- | --- |
| Play a first KnightLM game in RBC and report what was clear and what was not | [t-8021](docs/work/t-8021/t-8021-playtester-try-the-first-knightlm-game-in-rbc.md) | anyone, 30 minutes |
| Try RBC from source on native Windows | [t-a226](docs/work/t-a226/t-a226-windows-tester-try-the-rbc-source-launcher-on.md) | a Windows machine |
| Make **Stop** respond when a model provider stalls | [t-c168](docs/work/t-c168/t-c168-frontend-engineer-make-stop-responsive-during-a.md) | frontend |
| Isolate the RBC browser release gate | [t-5b6e](docs/work/t-5b6e/t-5b6e-qa-engineer-isolate-the-rbc-browser-release-gate.md) | QA |
| A step of KnightLM's new design | [One model, order of work](docs/model/one-model.md#order-of-work-and-gates); say which on a draft pull request first | data, training, evaluation |

Tickets are mirrored to [GitHub Issues](https://github.com/Quitetall/KnightLM/issues);
the ticket file is the record. An ordinary pull request needs no ticket.

Tickets are [OpenWarrant](https://github.com/Quitetall/OpenWarrant) files, and claiming one is
optional. With `war` installed:

```sh
war view prime                              # what is open and who holds what
war start t-8021 --as your-github-handle    # claim a ticket and print its brief
war done t-8021 --as your-github-handle --note "Evidence in PR #NN"
war admin release t-8021 --as your-github-handle   # give it back unfinished
```

A claim in your checkout does not reach other forks, so also say so on the issue or a draft pull
request. A few governed work orders need a person's signature; see the
[signing guide](docs/contributors/signing.md).

## Send a change

1. Branch from current `main`; one short-lived branch per change. Never push to `main`.
2. Open a draft pull request as soon as you push. Link the ticket or issue and list the checks
   you ran.
3. Run the checks that fit the change, and fix what they find on your branch.
4. Mark it ready when CI is green. A maintainer reviews and merges with a merge commit.

| Change touches | Run |
| --- | --- |
| Rust workspace, contract, Python model code | `just check` (`just fix` formats Rust and Python and applies ruff's safe fixes) |
| Torch-dependent model code | `just check-torch <venv python>` |
| RBC server or wasm frontend | `just check-apps` |
| Desktop shell | `just check-desktop` (Linux, Tauri libraries, a virtual display) |
| Docs | `python3 scripts/check_doc_links.py` and `typos` (`typos -w` fixes; chess notation is already ignored in `_typos.toml`) |
| A `Cargo.toml` | `just check-deps` (cargo-shear: unused or misplaced dependencies; `cargo shear --fix` removes them) |
| `Cargo.toml` or a `Cargo.lock` | `just deny` (licences, duplicate crates, sources and security advisories; see `deny.toml`) |
| A shell script or a GitHub workflow | `just check-scripts` (shellcheck, and zizmor for workflow security) |
| A release candidate | `just gate` (maintainers; needs Stockfish) |

CI runs on every push and pull request; these jobs must pass:

| Job | What it checks |
| --- | --- |
| `cpu` | `just check` with Stockfish, cargo-deny's licence, ban and source checks, `just check-scripts`, `just check-deps`, then `just check-apps` |
| `model-torch` | `just check-torch` with CPU torch installed; a skip for a missing dependency or an unbuilt binary fails |
| `desktop-shell` | lints and builds the Tauri shell, launches it under a virtual display |
| `mojo-parity` | Mojo packet parity against Rust and Python |
| `secret-scan` | gitleaks over the full history |

The `advisories` workflow checks every lockfile against the RustSec database daily, and on a pull
request that changes a lockfile. A new advisory turns it red without blocking unrelated work.

## Rules of the road

- **No secrets in the tree**, its history, a ticket or a fixture. Apps hold a reference to a key
  (an environment variable name or `keyring:<service>/<account>`), never the key. If a key is
  committed, rotate it first; rewriting history does not undo the leak. `just check-secrets` runs
  the same scan as CI.
- **No data in the tree.** Corpora, checkpoints, weights, scorecards and databases go in a
  directory outside the checkout. The only bundled data is the small sample in `fixtures/`.
- **Keep docs current with the change**: a wire change updates [the seam](docs/model/seam.md), a finished arm
  records its result in its own `arm.toml`, and a change of direction updates [one model](docs/model/one-model.md),
  the [roadmap](apps/rusty-brick-chess/ROADMAP.md) and the [README](README.md) together.
- Give commands that can hang a timeout, preserve unrelated edits, and do not rewrite published
  history.
