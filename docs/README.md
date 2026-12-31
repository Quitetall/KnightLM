# KnightLM: the map

KnightLM is corpus, tokenizer, training, evaluation and serving of [one language model that plays chess and
talks about it](one-model.md). RustyBrickChess, the chess app, is a separate repository that meets it at one contract.

**This page is the one index of the model path.** Every model package and every command-line entry
point is listed below with the page that documents it; other READMEs point here instead of repeating
it. `scripts/test_model_map.py` (run by `just check`) fails when an entry point or package is missing
from this page or a path on it no longer exists.

**Status** lives in one place: [one model](one-model.md) holds the direction, the arms and their gates. The
[training gate](training-gate.md) keeps what trained before it and the measured costs. Nothing here is a strength claim. Each document opens with
its own `Status:` line; trust that line over the title.

## Where the commands are

| To | Read |
| --- | --- |
| Set up a machine, run the checks, use the fake model server | [README](../README.md) |
| See every experiment, propose a new one (`just arm new`) | [Arms](../arms/README.md): `arms/main` is the best recipe, each other arm a diff against it |
| Build the corpora, then preflight, launch, resume and score any training arm | [Training gate](training-gate.md) |
| Serve a real checkpoint, talk to it over UCI, connect it to RBC | [Serving](serving.md) |

## Reading order for a newcomer

1. [One model](one-model.md): what KnightLM is, its arms and the order of work.
2. [Training vocabulary](training-glossary.md): tokens, SFT, LoRA and data terms.
3. [Implementation contract](plan.md): the invariants. State comes from a deterministic compiler,
   never from model memory; no engine at inference; perception is not reasoning; separate axes.
4. [Version 1 contracts](contracts.md): the packet and the data and evidence records.
5. [The seam](seam.md): the OpenAI-compatible contract with RBC, and what each side may import.
6. Representations: the [tokenizer](tokenizer.md) and [Chess Graph Text](graph-text.md). Dropped, kept for their
   results: [board encoder](board-encoder.md), [move head](move-head.md).
7. Data and turns: [corpus v3](corpus-v3.md), [reasoning v2](reasoning-v2.md),
   [modes and tools](modes-and-tools.md).
8. [Training gate](training-gate.md), then [scorecard](scorecard.md) and
   [strength baseline](strength-baseline.md).

## The code, step by step

Chess truth comes only from the Rust rules core in RustyBrickChess (its crates/core and crates/notation),
through the `knightlm` binary of the pinned `knightlm-tools` wheel (`model/tools.py` finds it); no Python
module computes a legal move, an attack or a check.
"Gate A1" means block A1 of the [training gate](training-gate.md).

### 1. Data: games to audited corpora (`model/corpus/`)

| Entry point | What it does | Documented in |
| --- | --- | --- |
| `model.corpus.pipeline` | Lichess PGN to a sharded, audited train/holdout corpus (`build`, `audit`); `--reasoning` adds reasoning v1 | gate, Build the corpora; [corpus v3](corpus-v3.md) |
| `model.corpus.lichess_evals` | Lichess evaluations and puzzles (CC0) to audited shards (`build`, `audit`, `sample`) | [evals data](evals-data.md); [one model](one-model.md), stage 2 |
| `model.corpus.s0` | the S0 rules-QA corpora, one per arm, answers only from the compiler | gate, Build the corpora; [graph text](graph-text.md) |
| `model.corpus.s0_token_cost` | token counts of matched S0 arms | gate, Build the corpora |
| `model.corpus.reasoning2` | reasoning v2 corpora (variants a and b) from compiler facts | [reasoning v2](reasoning-v2.md); gate A9, A10 |
| `model/coach/`, `model.coach.build` | the code-written coach (stage 1; its text is what the model later learns to say): Stockfish's top lines as an engine panel and the rules facts (`knightlm position-facts`) as short sentences, each held to the claim checker; `model.coach.compare`, the stage 1 review page (helps or not, with notes) | [one model](one-model.md), step 1; [strength baseline](strength-baseline.md) (claim types) |
| `model.corpus.rejection` | rejection sampling: keep only reasonings the rules oracle accepts | [reasoning v2](reasoning-v2.md) |
| `model.corpus.book`, `model.corpus.commentary` | corpus v3 pilot adapters (public-domain book, annotated PGN) | [corpus v3](corpus-v3.md) |
| `model.corpus.cgt_token_cost` | token cost of Chess Graph Text against the FEN packet | [graph text](graph-text.md) |

`reasoning.py` (reasoning v1), `render.py` and `records.py` are libraries of these entry points.
`fixtures/lichess-sample/` is a bundled sample (`just sample-corpus`).

### 2. Prompt and configuration

`model/prompt.py` renders every prompt for training, evaluation and serving; its goldens live in
RustyBrickChess's crates/contract (shipped in the `knightlm-tools` wheel) and Rust reproduces them byte for byte ([the seam](seam.md),
[modes and tools](modes-and-tools.md)). `model/configs/` holds the pinned base-model profile
(`models/smolvlm-500m.json`) and `experiment.json`.

### 3. Representations

| Package or entry point | What it is | Documented in |
| --- | --- | --- |
| `model/tokenizer/`, `model.tokenizer` (`manifest`), `model.tokenizer.token_cost` | `ctok/1`: one token per square and per move, and their cost. The current design extends it | [tokenizer](tokenizer.md) |
| `model/encoder/`, `model.encoder.rows` | dropped: board planes, the encoder, projector injection; rows for it | [board encoder](board-encoder.md); gate A7, A8 |
| `model/policy_head/` | dropped: the move head. Its list of 1,968 moves (`space.py`) is still used | [move head](move-head.md) |

### 4. Training (`model/train/`; each GPU launch needs the owner's go)

Each arm in `arms/` names the entry points below as its steps (`scripts/arm.py` resolves and checks them). `model.train.positions` is the
trainer for the [current design](one-model.md) (stage 3). `model.train.run` is the recipe behind `arms/main`; the rows marked dropped
belong to arms that will not run.

| Entry point | Arm | Documented in |
| --- | --- | --- |
| `model.train.positions` | stage 3: `ctok/2` boards from the stage 2 shards, win chance and move targets, LoRA or full fine-tune; writes the stage 4 card at the end and, with `--score-every`, the curve; without `--gpu`, the CPU preflight | [one model](one-model.md), stage 3; [tokenizer](tokenizer.md#ctok2-win-chance-and-unknown-clocks) |
| `model.train.run` | the BLUT LoRA recipe: S0 arms, Run 1, v2a | gate, The recipe; A1 to A3, A9 |
| `model.train.ctok` | adds the `ctok/1` tokens to a base model; the current design will extend it | gate A4 |
| `model.policy_head.train` | dropped: S1 move head (warm-up, then joint) | gate A5; [move head](move-head.md) |
| `model.encoder.pretrain` | dropped: P0 encoder pretraining on rules labels | gate A6 |
| `model.encoder.align` | dropped: P1 projector alignment | gate A7 |
| `model.encoder.task` | dropped: T4 and T5 (adapter + projector) | gate A8 |
| `model.train.masked` | dropped: v2b, loss on the tool calls only | gate A10 |
| `model.train.harness` | the reference trainer the recipe is checked against, token for token | gate, The recipe |
| `model.run_pipeline` | the joined smoke: corpus slice to a registered adapter in one command | gate, The recipe |
| `model.tests.crash_resume` | GPU check: kill the recipe mid-run, resume, compare | gate, The recipe |

The GPU work of `model.train.run` happens in the BLUT recipe `knightlm_lora`
([`apps/blut-knightlm/`](../apps/blut-knightlm/README.md)). `model/train/` also holds the pinned
bases (`bases.py`), the CPU preflight (`preflight.py`), resume state (`resume.py`) and loss masks
(`segments.py`). `model/tests/` holds shared fixtures and cross-module tests. `model/blut_train/` holds the bodies of
the training loops as functions BLUT's generic trainer can call; `model.blut_train.test_golden` pins what the move-head
loop computes, bit for bit. `model.blut_train.test_parity` checks that the generic trainer, with the move-head
ingredients of `knightlm_blut.joint` (apps/blut-knightlm), trains the same way as the loop, step for step.
`model.blut_train.test_task_parity` checks the same for the loop of `model.encoder.task` and `model.train.masked`, with
`knightlm_blut.task`.
The recipes `knightlm_head` (the move head) and `knightlm_board` (an image-text LoRA on the corpus's own prompts) train
through it; neither has run on the GPU yet. `knightlm_blut.task` has no recipe yet.

### 5. Evaluation (`model/eval/`)

| Entry point | What it does | Documented in |
| --- | --- | --- |
| `model/eval/reading.py` | Independent board questions, labels and metrics | [Board reading](board-reading.md) |
| `model/train/grounding.py` | Balanced square and one-ply transition sampling for A3, B1 and B2 | [Board reading](board-reading.md) |
| `model/train/legality.py` | Move probability objectives and phase and side controls | [Group C](group-c.md) |
| `model/eval/primitives.py` | Exchange, tactical motifs and pawn structure labels | [Board reading](board-reading.md) |
| `model.eval.positions` | the stage 4 card of a `model.train.positions` model, per game stage: moves against Stockfish's, unmasked legality, win chance, centipawn loss, Lichess puzzles; every answer follows the model's own earlier ones. With `--games`, stage 5 games against Stockfish, on instinct and looking ahead (`model/eval/player.py`) | [one model](one-model.md), stages 4 and 5 |
| `model.eval.illegal` | Classify saved unmasked decisions against ordered holdout rows | [Group C](group-c.md) |
| `model.eval.run` | one scorecard: legality, CPL, claim truth, tactics, S0 and move-head axes, each apart | [scorecard](scorecard.md), [strength baseline](strength-baseline.md) |
| `model.eval.compare` | two scorecards side by side, axis by axis, no composite | [scorecard](scorecard.md) |
| `model.eval.tactics` | the tactical set derived from the holdout | [scorecard](scorecard.md) |

`explain.py` checks every claim in a reasoning against the rules; `engine.py` is the only Stockfish
client in Python, used to score a move after it is chosen.

### 6. Serving and checkpoints (`model/serve/`)

| Entry point | What it does | Documented in |
| --- | --- | --- |
| `model.serve.server` | the real server: base + adapter; `/v1/chat/completions`, `/v1/play`, `/v1/move` | [serving](serving.md), [the seam](seam.md) |
| `model.serve.fake_server` | the same app over a first-legal-move predictor (no torch) | [contributing guide](../README.md) |
| `model.serve.make_provisional` | a no-op adapter, proven equal to the base | [serving](serving.md) |
| `model.serve.probe_holdout` | raw and constrained behaviour of a checkpoint on holdout positions | [serving](serving.md) |

`scripts/check_checkpoint.py` checks a checkpoint against the wire contract.

## Reference and history

- [Track B: SmolVLM and Burn study](trackb-smolvlm-study.md), [scaffold verification](history/verification.md),
  [the Lichess LoRA pilot](history/pilot.md).
