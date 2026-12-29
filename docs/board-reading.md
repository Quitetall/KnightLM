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

The `primitives` section samples one question each for counts, geometry, rules, one-ply updates
and short lines per board. Its binary rates include separate positive and negative accuracy so
an always-no predictor cannot hide behind a high aggregate score. Inspect the denominators.
The 76 queries per board cost 228,000 predictions on a full card, in addition to play evaluation.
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

The question suffix distinguishes these tasks from ordinary play. For example,
`<moves> <m:e2e4> <m:d7d5> <m:e4d5> </moves> <sq:d5>` asks what remains on d5.
Only the initial board and moves are provided. Half the update questions preferentially sample
changed squares. Legal moves and answers are computed by the rules code. Pinned pieces can
attack squares they cannot legally move to. Attacked and undefended is not a full exchange
evaluation. Mate and stalemate labels are available as rule helpers. The ordinary move corpus
excludes terminal boards, so positive terminal supervision needs its own examples.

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
