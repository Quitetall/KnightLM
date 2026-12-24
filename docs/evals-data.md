# Evals data: Lichess evaluations and puzzles

Status: converter and tests written; not yet run on the full files. Stage 2 of the
[order of work](one-model.md). Nothing here is a strength claim.

## What the data is

Two Lichess database exports, both CC0-1.0, from `https://database.lichess.org/`:

- `lichess_db_eval.jsonl.zst`: one JSON object per line, `{"fen", "evals": [...]}`. The FEN has four fields (no
  clocks). Each eval has `pvs` (each with `cp` or `mate` from White's point of view, and a `line` of UCI moves),
  `knodes` and `depth`. A position can carry several evals at different depths.
- `lichess_db_puzzle.csv.zst`: one puzzle per row. `FEN` is the position before the opponent's move; `Moves[0]` is the
  opponent's move and `Moves[1:]` is the solution.

`model/corpus/lichess_evals.py` turns them into shards of one record per position, with whole positions held out.
It uses the standard library and the `zstd` command line tool only.

## Record

Shards are `DIR/{split}-{phase}-{NNNNN}.jsonl.zst`, in input order, `--shard-rows` rows each. One row:

```json
{"fen":"<4 fields>","key":"<16 hex>","phase":"opening","depth":36,"knodes":9,"cp":25,"mate":null,"wc":0.5107,"move":"e2e4","line":"e2e4 e7e5 ..."}
```

- Per position, the eval with the greatest depth is used (ties: greater `knodes`); its first pv is the best line.
  `move` is the first UCI move of the line and `line` keeps at most 12 moves. Lichess writes castling as the king
  taking its own rook (`e1h1`); the converter rewrites it as the king's two-square move (`e1g1`), as ctok and the
  legal-move lists have it.
- `wc` is the side to move's win chance. White's chance from `cp` is
  `0.5 + 0.5 * (2 / (1 + exp(-0.00368208 * cp)) - 1)`; `mate > 0` is 1.0 and `mate < 0` is 0.0; for Black to move it is
  `1 - White's`. Four decimals. `cp` is clamped to plus or minus 10000 inside the formula only.
- `phase` from material: `p = N + B + 2*R + 4*Q` over both sides, capped at 24. `endgame` if `p <= 8`; `opening` if
  `p == 24` and there are at least 14 pawns; otherwise `middlegame`. The manifest repeats this rule.
- `key` is the first 16 hex characters of sha256 of `"<placement> <side> <castling>"`. En passant is left out on
  purpose, so near-duplicates collide and are held out together.

Skipped positions are counted by reason in the manifest: `malformed_json`, `malformed_fen`, `impossible_position` (material
no game can reach, which the Lichess analysis board allows and the rules code refuses: a pawn on the first or last
rank, more than 8 pawns or 16 pieces a side, or more promoted pieces than missing pawns, where two bishops on the
same square colour count one as promoted), `no_evals`, `low_depth`
(best eval below `--min-depth`, default 20), `empty_pvs`, `empty_line`, `no_score` (neither `cp` nor a non-zero `mate`).

## Split

A row is holdout if its key is a puzzle key, or is in a `--holdout-fens` file (JSONL with a `fen` field; keys are
computed from it), or `int(key[:8], 16) % 1000 < --holdout-permille` (default 10). Otherwise it is train.

`puzzles-holdout.jsonl.zst` holds every puzzle as `{"id","fen","key","phase","rating","themes","move","solution"}`.
The FEN is the position after the opponent's move (en passant is written only when a legal capture exists), `move` is
`Moves[1]` and `solution` is `Moves[1:]`. A puzzle whose first solution move is not legal there is skipped as
`illegal_solution` (other puzzle reasons: `malformed_fen`, `malformed_row`, `illegal_opponent_move`). Puzzle keys are
never in train. They are for evaluation only.

## Build and audit

```
just evals-data EVALS.jsonl.zst PUZZLES.csv.zst OUT
# or
python3 -m model.corpus.lichess_evals build --evals EVALS --puzzles PUZZLES --out OUT \
    [--min-depth 20] [--holdout-permille 10] [--holdout-fens FILE ...] [--shard-rows 1000000] [--limit N] [--workers N]
python3 -m model.corpus.lichess_evals audit OUT [--knightlm BIN] [--sample 2000]
python3 -m model.corpus.lichess_evals sample OUT --per-phase N --split holdout --seed S --out FILE
```

`build` refuses a non-empty `OUT`, parses lines in a process pool (chunks of 20,000, order kept) and writes in the main
process. `--limit N` reads only the first N evaluation lines. `manifest.json` (`"format": "knightlm-evals/1"`) records
the sources (size, sha256, url, licence), the converter's git revision and whether the tree was dirty, `min_depth`, the
phase rule, the holdout rule and forced files, counts per split and phase, skip counts, and every shard's file, split,
phase, rows and sha256.

`audit` re-hashes every shard and the puzzle file, recounts rows, proves no key is in both train and holdout and no
puzzle or forced-holdout key is in train, and, for a seeded sample per split, recomputes key, phase and `wc` and checks
that `move` is legal with `knightlm board-labels` (skipped with a printed note when no binary is found). It exits 1 on
any failure. `sample` picks N rows per phase from a split with a seed, for evaluation sets and the coach page.
