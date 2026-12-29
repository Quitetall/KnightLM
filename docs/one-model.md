# One model: KnightLM plays chess and talks about it

## Current checkpoint

The owner accepted the first coach on 2026-12-26 after a partial review. The original
30-of-50 threshold was waived. Version 7 kept the wording and made the moves clickable.
The data conversion and two batch-32 speed trials are complete. Stage 4 is next.
The speed trials measured throughput. They do not establish playing strength.

| Stage 2 split | Opening | Middlegame | Endgame |
| --- | ---: | ---: | ---: |
| Training | 38,176,346 | 231,738,710 | 121,208,698 |
| Holdout | 391,894 | 2,489,291 | 1,298,347 |

The December dataset uses a depth floor of 20. The checksum audit covered all 399
evaluation shards and the puzzle file. All 60 review inputs are in the forced holdout list.
Training samples the three phases equally by default despite different raw counts.

For stage 4, keep the evaluation sample fixed across arms. Use `--eval-seed 43` with
`model.train.positions` and `--seed 43` with `model.eval.positions`, with 1,000 positions
and 300 puzzles per phase. The trainer still defaults to its training seed plus one.
Check the ordered row hashes in `scorecard.json` under `inputs` before comparing results.
Matching sample hashes alone do not establish matching search depth, scoring engine,
game openings or compute budgets. The unmasked legality gate uses exact counts.
[Board reading](board-reading.md) is opt-in. A missing or partial measurement cannot qualify a run.

KnightLM is **one plain language model** that learns chess itself and talks about it. No chess network is built into it
or connected to it: not Leela, not our own board encoder.

## The rules it keeps

- **Engines teach, they do not play.** Stockfish scores are training data. In play mode no engine is reachable. In coach
  mode the app may hand the model engine lines, so the coach does not miss anything.
- **Truthful teaching wins ties.** It should beat a 1500 to 1800 player, and after that teaching comes first.
- **The rules code lists legal moves and applies them.** It never judges a move.
- **The model's own scores choose the move.**
- **Explanations are facts first, then words.** Checks decide whether a claim is true; a person decides whether an
  explanation is useful.
- **Reading an image is a separate tool**, outside the model, and an existing one.

## Why a plain LLM can do this

- ChessLFM (M. Labonne, September 2026) is a 230M general LLM with one token per square and per move, trained on 126M
  Stockfish-scored positions. Its author reports about 1450 without looking ahead and about 2000 looking three moves ahead
  with its own scores. It does not converse. Training hours are not published.
- A 25M model trained only on game text took 72 hours on one RTX 3090 and won 46% against Stockfish level 0
  (arXiv 2403.15498).
- Training a 7B LLM on best moves alone gave reasoning disconnected from its answers; whole lines ending in a verdict did
  not (arXiv 2604.05134).
- Run 1 failed on a different recipe: FEN as ordinary text, which glues neighbouring pieces into one token, 20,000 rows,
  one point of the game (ply 24) and a small adapter.

## Design

| Part | What it is |
| --- | --- |
| Base | A small general model of about 0.5B to 1B first, then a 2B to 4B one once the recipe works. Qwen3.5-0.8B was the first choice; its measured [speed](#known-weak-points) is about 7.6M positions a night |
| Board in | `ctok/2`: [`ctok/1`](tokenizer.md) plus 64 win-chance tokens and "unknown clock" tokens (Lichess evaluations carry no clocks) |
| Move out | a win-chance token, then a move token; illegal moves are masked when playing, and the unmasked legal rate is always reported |
| Lines out | candidate lines as move tokens, each ending in a win-chance token; the rules code replays each one and rejects a broken one |
| Looking ahead | the same model scores positions a few moves deep; strength with and without it is reported separately |
| Talk | ordinary words, the board tokens in the conversation, the same weights |

## Arms

The same data and budget; each adds one thing.

| Arm | Trains on | Question | Trainer flags |
| --- | --- | --- | --- |
| basic | the board, then the best move | the control | `--targets move` |
| +judge | the win chance | does knowing who is winning help? | `--targets wc,move` |
| +lines | the best lines with their verdicts | does thinking in lines help play and truth? | `--targets line` |
| +pieces | questions about attacks, defences, pins and loose pieces | does it help? Dropped if shuffled answers help as much | `--questions geometry` |
| raw-fen | basic, with the FEN as ordinary text | what one token per square is worth | `--targets move --board fen` |

Yardsticks, never parts of KnightLM: DeepMind's 9M searchless model, Stockfish at limited strength.

## Order of work and gates

1. **Thin coach, no training.** Facts from the rules code (`knightlm position-facts`), the engine's top lines and the
   refutation of a tempting move, written out by code (`python -m model.coach.build`; every sentence is held to the
   claim checker, `model/eval/explain.py`, which now also checks attacks, defences, pins, loose pieces and whole
   lines). The output is an engine panel, as chess sites show it (`💻 SF`, depth, the top lines with scores in pawns
   from White's side, the tempting move marked), then a short explanation that leads with the best move in the
   active voice: "Bf4 is best: it attacks ...", how many moves are good, and how the tempting move fails, with the
   tactic named. *Gate:* the owner reads 50 positions, each with the engine lines and our explanation, and marks
   whether the explanation helps; at least 30 of 50 "helps". Each position has a notes box, and the notes are read
   at the end. (The first plan was a blind choice against a plain engine readout; the owner replaced it on
   2026-12-23, since the engine lines belong on screen anyway.) What the model later learns to say comes from here.
   `python -m model.coach.compare` runs the test: `pick` takes positions from rated Lichess games, one per game and
   an equal share per game stage; `page` writes the review page; `tally` counts the verdicts and lists the notes.
   The test's positions are held out of the stage 2 data (`compare holdout` writes them as `--holdout-fens`).
2. **Data.** Lichess evaluations and puzzles (CC0), balanced across openings, middlegames and endgames, whole positions
   held out, scores below a minimum depth dropped.
3. **Trainer and a 10-minute speed test** (`python -m model.train.positions`, on the [ctok/2](tokenizer.md#ctok2-win-chance-and-unknown-clocks) board). *Gate:* how many positions one night buys, measured, before one is planned.
4. **Short runs**, about an hour an arm, scored per game stage. *Gate:* every square read on at least 99% of boards at
   every stage, unmasked legal moves at least 99%, and a curve still rising. The card (`python -m model.eval.positions`,
   which the trainer also writes as `scorecard.json`) scores each stage apart: the move it plays against Stockfish's,
   the unmasked legal rate, the win-chance error, centipawn loss, and Lichess puzzles played out with its own moves.
   Every answer is predicted after the model's own earlier ones, never the true ones, so a win chance said first
   cannot leak into the move's score. `--score-every` scores a fixed holdout during the run for the curve. Use `--read-boards 1000` with 1,000 holdout rows per phase for [board reading](board-reading.md).
5. **One night on the winner**, then games against the yardsticks. *Stop:* under about 1200 after one night and one
   follow-up, or a flat curve. `python -m model.eval.positions --games N --opponent-depth D --lookahead 0,1` plays a
   saved model against Stockfish at a fixed depth through `knightlm-match` (`model/eval/player.py`), once on instinct
   and once looking ahead: the rules code lists and applies the moves, the model scores the positions a ply or two
   ahead with its own win chance, and checkmate or stalemate on the way ends a branch. Looking ahead needs the win
   chance as the first target (the +judge arm).
6. **Talking**, mixed in with general text. *Gate:* under 5% false checked claims, at most about 50 points of strength
   lost, and preferred blind to the code-written coach.
7. **A larger base.**

Every GPU run needs the owner's go on a named command.

## Known weak points

- Speed. Step 3 measured it (2026-12-23, RTX 4090, Qwen3.5-0.8B, 77 tokens a position, `wc` and `move` targets,
  `keep/stage3-speed-2026-12-23`):

  | Run | Batch | Positions a second | Tokens a second | A 10-hour night | Peak memory |
  |---|---|---|---|---|---|
  | Full fine-tune | 32 | 212 | 16,321 | 7.6M | 10.3 GB |
  | LoRA rank 16 (with the 2,560 new embedding rows) | 32 | 155 | 11,922 | 5.6M | 8.9 GB |
  | LoRA rank 16 | 64 | 162 (7.7 of 10 minutes, cut by a reboot) | about 12,500 | 5.8M | 14.9 GB |
  | Either | 128 | out of memory at about 20 GB, before the first step | | | |

  The full fine-tune is the faster of the two here, by about a third: the adapter adds small matrix products to every
  layer and still back-propagates through the whole model. One night buys about 7.6M positions, against ChessLFM's 126M
  (about 17 nights). The full run had a quiet CPU (load about 5); the LoRA runs did not (16 to 31), which may cost them a
  little. Not yet measured: a full fine-tune at batch 64 (it should fit, at about 15 GB), and gradient checkpointing for
  larger batches. After 10 minutes (127k positions) the full run's holdout scores were 9.2% top-1 moves, 53.8% legal
  unmasked, and a win-chance error of 0.13. That scoring gave the model the true win chance before its move, which
  may flatter the move numbers; the stage 4 card predicts each answer after the model's own.
- General chess talk. A claim about a board can be checked; most claims about openings or history cannot.
- Playing and talking in one set of weights may cost each other strength. The [QUEEN HCE-4 model](https://huggingface.co/princeton-nlp/queen_hce-4) is an external comparison point. It uses a separate board encoder.

## The engine rule: wording waiting for the owner

The earlier SPEC, SAS and Warrants (archived at tag `archive/pre-split`) said that no engine is in any inference path.
The rule changes only when the owner accepts the change. Proposed wording:

> No engine is reachable while KnightLM plays. In coach mode the application may pass engine lines to the model as data.
> The model server still neither runs nor imports an engine.
