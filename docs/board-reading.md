# Reading a chess position

The test asks whether the model can retrieve a named square from the position it actually saw.
It does not establish that the model understands a plan, visualizes a line or could recognize a photo.

## Measurement

Use `--read-boards N` on the position trainer or evaluator. Zero leaves it off. Choose the same
N as `--holdout-rows` on the trainer or `--rows` on the evaluator to enable the gate. A smaller N
is a diagnostic with a null gate. Use 1,000 per phase for a decision, even though tiny test fixtures
can also exercise the gate logic. For the fixed comparison use trainer `--eval-seed 43` or evaluator
`--seed 43`. Keep the sample hashes with the checkpoint.

For each held-out board, run 64 independent queries. For example, after 1. e4 the suffix
`<sq:e4>` should produce `<pc:P>` and `<sq:e2>` should produce `<pc:.>`. Black pawns use lowercase
`p`. Neither previous guesses nor the move, evaluation, legal choices or correct answers enter
the prompt. The board itself is visible. ctok/2 lists squares in FEN order from a8 to h1.
Query names use absolute coordinates regardless of the active player or screen orientation.

The raw winner across the entire vocabulary counts. An ordinary word, the wrong colour or an
extra pawn on an empty square fails that board. Require 990 of 1,000 **complete boards** in
each phase. A model missing one square on every board scores 98.4375% by square and 0% by board.
See `reading` for occupied and empty accuracy, invalid token counts, errors by square, and
confusions such as `p->P`. The best of the 13 piece and empty tokens is a separate diagnostic.
Compare it with `always_empty_accuracy` and inspect `piece_only_occupied_accuracy`.
On a board with nine pieces, always answering empty scores 55/64 (85.94%) while
identifying zero pieces. A large gap between that accuracy and the raw score suggests difficulty emitting the right
token type. It does not prove that the board representation is correct.

Seven more independent questions measure turn, en passant, check and four castling rights.
`placement_and_state_exact` requires all 71 answers. Those seven are reported separately from
the agreed placement gate. A right can exist when castling is blocked. An en passant target
in the input need not imply a legal capture. No repetition count or clock is invented.

The `primitives` section samples one question each for counts, geometry, rules, one-ply updates,
short lines, exchange, motifs and pawn structure per board. Its binary rates include separate positive and negative accuracy so
an always-no predictor cannot hide behind a high aggregate score. Inspect the denominators.
The 79 queries per board cost 237,000 predictions on a full card, in addition to play evaluation.
Start with small diagnostic runs. The probe batches requests but repeats board encoding.

## Training protocol

The existing ctok/2 vocabulary and default move training stay unchanged. A second forward and
backward pass uses one independently sampled question for each position, with no gradients from
the prompt tokens as targets. The optimizer sees the main gradient plus the question gradient
scaled by `--question-weight` (default 0.25) before clipping. The training log keeps main and
question losses separate. A separate random stream prevents sampling questions from changing
the training positions. Compare equal wall time and report positions processed as well.

| Flag after `--questions` | Query and target |
| --- | --- |
| `square` | One of 64 squares, piece with colour or empty |
| `state` | Turn, en passant, check or a castling right |
| `material` | Number of a named piece of one colour, using the existing integer tokens from the halfmove range |
| `geometry` | Geometric attack, defence, absolute pin or attacked and undefended |
| `rules` | Candidate legality, capture or giving check |
| `after` | One legal move and a square, then its new occupant |
| `line_square` | Two to four random legal plies, stopping at game end, then a square |
| `exchange` | Signed material change after the forced move and optimal local recaptures |
| `motifs` | Whether a candidate produces a named tactical pattern |
| `pawns` | Pawn properties, file status or island count for a named colour |

The question suffix distinguishes these tasks from ordinary play. For example,
`<moves> <m:e2e4> <m:d7d5> <m:e4d5> </moves> <sq:d5>` asks what remains on d5.
Only the initial board and moves are provided. Half the update questions preferentially sample
changed squares. Legal moves and answers are computed by the rules code. Pinned pieces can
attack squares they cannot legally move to. Attacked and undefended is not a full exchange
evaluation. Mate and stalemate are supervised as effects of moves. No move is requested from a terminal root.

## Deterministic targets

Protocol `square-query/2` keeps the ctok/2 vocabulary. Preserve the order of the motif and pawn
tables in `model/eval/primitives.py` when loading checkpoints. If those indices change, bump the
protocol. All scores below describe standard chess.

**Exchange.** Force the given legal move. Score the material it gains, including promotion,
then subtract the best reply on the contested piece. Recompute legal recaptures after every
capture so exposed lines, pinned attackers and king safety are respected. An en passant
recapture shifts the contest to the capturing pawn's square. Any player can end the local
exchange for zero further gain, even when a check requires a reply elsewhere. Use pawn 1,
knight and bishop 3, rook 5, queen 9. A queen taking a pawn and immediately lost to a pawn
scores −8. The output integer is shifted by 32 into the halfmove alphabet. Sign accuracy
includes invalid predictions as misses. Absolute error reports its valid denominator.
An exchange score cannot settle a sacrifice involving mate, a zwischenzug or another target.

**Motifs.** A fork means a relocated piece attacks at least two enemies, including pawns.
A pin requires a previously unpinned unit to become pinned to its king. A skewer needs a
relocated slider attacking a more valuable enemy before a less valuable enemy on the same
ray. A discovery is a new attack by an unmoved slider. Discovered check, double check,
mate and stalemate have separate labels. The detector returns the participating squares.
A pattern says nothing about whether the move is best. For half the training draws the sampler
searches up to four legal candidates for a positive label. Diagnostics use a uniform legal
move and a uniform motif without enrichment. Check positive and negative denominators.

**Pawns.** Isolated means no friendly pawn on either neighbouring file. Doubled marks every
pawn on a file with at least two friendly pawns. A passer has no enemy pawn ahead on its
file or adjacent files. A pawn protected by another pawn, one beside a pawn on the same
rank, and one connected on an adjacent file within one rank receive separate labels.
Protected and connected passers, opposed pawns directly blocked by each other, pawn capture
levers, open files, half-open files and island counts complete the set. These are structural
facts. A backward pawn or a useful pawn break needs a more contextual definition.

## Whole-board visualization

Add `--read-boards 20 --successor-depths 1 2 4` for a diagnostic. Each depth adds 71 independent
predictions per board. Every query gets the original board and the UCI prefix followed by one
question. A seeded legal walk gives nested prefixes up to 12 plies. Check the line hashes,
actual depths and terminal truncations before comparing cards. A requested four-ply group
also contains positions that ended earlier. The static reading gate stays separate.

Score the entire placement, the seven state fields, changed squares and unchanged squares.
A copied root after a quiet move gets 62 of 64 squares for free. Require improvement on changed
squares without corrupting the rest. The en passant label after a double push is the target
square even when no pawn can capture. Repetition and move clocks are outside this task.

To train exhaustive reconstruction, use `--reconstruct-depth 2` instead of `--questions`.
The trainer averages 71 separate question losses per root before applying the auxiliary
weight. It accumulates gradients one query at a time to bound memory. Budget for 71 extra
passes. Start with sampled updates for throughput. The logged primary loss excludes auxiliary
loss and the main token counter excludes question tokens.

## Decisions before spending a training night

1. Measure the untrained interface. Then compare move-only, move plus square questions and the
   same questions with `--shuffle-questions`. The control shuffles labels within each kind in a
   batch. A singleton or uniform group has no effective shuffle. Use sufficiently large batches.
2. Compare `--board ctok2` with `--board fen` using the same query training and holdout.
   Add state and transitions one at a time. If static reading improves while after-move
   accuracy stalls, prioritize updates before increasing line length.
3. Compare move targets with win chance then move, and with a complete line and verdict.
   Retain auxiliary tasks only if they improve unmasked legality, tactical success, move
   quality or factual coaching under matched budgets. Track cost and variation across seeds.
4. Keep a separate challenge set for promotions, pinned en passant, castling through attack,
   discovered checks and identical placements with different turn or rights. History-dependent
   draws need actual game records. Four-field FEN evaluation shards cannot decide those claims.

The position loader excludes rows whose declared castling rights lack the orthodox king and
rook squares. This changes the seeded sample from earlier cards. Compare hashes before reusing
results. This check cannot identify every variant position after its castling rights disappear.

## First experiment plan

Use the standard-only December sample from PR 20, evaluation seed 43. Keep a manifest and
ordered input hashes for each comparison. Start with the pinned Qwen3.5-0.8B-Base, full
fine-tuning, ctok/2, batch 32, learning rate 0.00002, warmup 50 steps, training seed 42,
equal phase weights and move-only targets. The earlier batch-32 speed test used a different
target and dataset. Measure throughput again before projecting GPU time.

| Run | Change from move-only | Decision |
| --- | --- | --- |
| A0 | None | Measure the raw move and query-format baseline |
| A1 | `--questions square --question-weight 0.25` | Does supervision improve occupied-square recall and play? |
| A2 | A1 plus `--shuffle-questions` | Does the association between square and piece matter? |

First compare 2,000 updates per run (64,000 root positions), saving checkpoints. Record moves
and legality every 250 updates on 200 fixed positions per phase. Use 1,000 holdouts, 300
puzzles and 20 reading boards per phase with successor depths 1, 2 and 4 for the pilot.
The 20-board score cannot pass the reading gate. Count auxiliary work and evaluation time
separately. Compare time-matched learning curves as well as equal updates.

If A1 only learns the query format, look for transfer to changed-square accuracy and puzzle
solutions before paying for an overnight run. Follow with one family at a time, starting
with `after` versus `line_square`. Compare exchange, motifs and pawns on positive examples,
including a separate rare-tactic set. Use exhaustive reconstruction on tiny batches first.
Do not assume that supervising every square is better than sampling the changed ones.

Repeat promising results with another training seed, leaving the evaluation seed fixed.
Before the overnight decision, score all 1,000 reading boards per phase and check the
existing legality and rising-curve gates. Record centipawn loss at the same engine depth.
Every GPU training command still requires explicit owner approval.
