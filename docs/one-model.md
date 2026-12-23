# One model: KnightLM plays chess and talks about it

Status: the owner's direction since 2026-12-10. Nothing on this page has trained. Step 1 is under way: the facts
command and the writer (`model/coach`) are done; the 50-position blind comparison is next. The direction replaces the arms that gave the
LLM help from a second network (T4, T5, the move head) and the text arms that had not run (T1, T3, reasoning v2).

KnightLM is **one plain language model** that learns chess itself and talks about it. No chess network is built into it
or connected to it: not Leela, not our own board encoder.

## The rules it keeps

- **Engines teach, they do not play.** Stockfish scores are training data. In play mode no engine is reachable. In coach
  mode the app may hand the model engine lines, so the coach does not miss anything.
- **Truthful teaching wins ties.** It should beat a 1500 to 1800 player, and after that teaching comes first.
- **The rules code lists legal moves and applies them.** It never judges a move.
- **The model's own scores choose the move.**
- **Explanations are facts first, then words.** Checks decide whether a claim is true; a person, comparing blind, decides
  whether an explanation is useful.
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
| Base | A small general model of about 0.5B to 1B first, then a 2B to 4B one once the recipe works. Qwen3.5-0.8B was the first choice, but see [speed](#known-weak-points) |
| Board in | `ctok/2`: [`ctok/1`](tokenizer.md) plus 64 win-chance tokens and "unknown clock" tokens (Lichess evaluations carry no clocks) |
| Move out | a win-chance token, then a move token; illegal moves are masked when playing, and the unmasked legal rate is always reported |
| Lines out | candidate lines as move tokens, each ending in a win-chance token; the rules code replays each one and rejects a broken one |
| Looking ahead | the same model scores positions a few moves deep; strength with and without it is reported separately |
| Talk | ordinary words, the board tokens in the conversation, the same weights |

## Arms

The same data and budget; each adds one thing.

| Arm | Trains on | Question |
| --- | --- | --- |
| basic | the board, then the best move | the control |
| +judge | the win chance | does knowing who is winning help? |
| +lines | the best lines with their verdicts | does thinking in lines help play and truth? |
| +pieces | questions about attacks, defences, pins and loose pieces | does it help? Dropped if shuffled answers help as much |
| raw-fen | basic, with the FEN as ordinary text | what one token per square is worth |

Yardsticks, never parts of KnightLM: DeepMind's 9M searchless model, Stockfish at limited strength.

## Order of work and gates

1. **Thin coach, no training.** Facts from the rules code (`knightlm position-facts`), the engine's line and the refutation of a tempting move,
   written out by code (`python -m model.coach.build`; every sentence is held to the claim checker,
   `model/eval/explain.py`, which now also checks attacks, defences, pins, loose pieces and whole lines). *Gate:* in 50 blind comparisons with a plain engine readout, at least 30 for ours. What the model
   later learns to say comes from here. `python -m model.coach.compare` runs the test: `pick` takes positions from
   rated Lichess games, one per game and an equal share per game stage; `page` writes the blind page, with A and B in
   a seeded random order and the answer key in a separate `key.json`; `tally` unblinds the votes. The test's
   positions are held out of the stage 2 data (`compare holdout` writes them as `--holdout-fens`).
2. **Data.** Lichess evaluations and puzzles (CC0), balanced across openings, middlegames and endgames, whole positions
   held out, scores below a minimum depth dropped.
3. **Trainer and a 10-minute speed test** (`python -m model.train.positions`, on the [ctok/2](tokenizer.md#ctok2-win-chance-and-unknown-clocks) board). *Gate:* how many positions one night buys, measured, before one is planned.
4. **Short runs**, about an hour an arm, scored per game stage. *Gate:* every square read on at least 99% of boards at
   every stage, unmasked legal moves at least 99%, and a curve still rising.
5. **One night on the winner**, then games against the yardsticks. *Stop:* under about 1200 after one night and one
   follow-up, or a flat curve.
6. **Talking**, mixed in with general text. *Gate:* under 5% false checked claims, at most about 50 points of strength
   lost, and preferred blind to the code-written coach.
7. **A larger base.**

Every GPU run needs the owner's go on a named command.

## Known weak points

- Speed. One night may cover a few million positions against ChessLFM's 126M; step 3 measures it. The two packages
  Qwen3.5-0.8B's layers need for speed are now installed: a micro-benchmark gave 5,700 to 13,400 tokens a second, against
  about 2,600 without them, and without them the larger batches do not fit in memory
  (`keep/qwen-fast-kernels-2026-12-11`). Run 1's 500M model reached about 29,000 in the trainer; Qwen's trainer speed is
  not yet measured.
- General chess talk. A claim about a board can be checked; most claims about openings or history cannot.
- Playing and talking in one set of weights may cost each other strength. No published model we know of does both.

## The engine rule: wording waiting for the owner

The earlier SPEC, SAS and Warrants (archived at tag `archive/pre-split`) said that no engine is in any inference path.
The rule changes only when the owner accepts the change. Proposed wording:

> No engine is reachable while KnightLM plays. In coach mode the application may pass engine lines to the model as data.
> The model server still neither runs nor imports an engine.
