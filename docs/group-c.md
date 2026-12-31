# From reading the position to choosing a move

## Reproduce the audit

Use the ordered holdout, a verification receipt for that sample and the rescored comparison
directory containing each arm's scorecard and saved decisions. Choose a fresh output directory.

```sh
python -m model.eval.illegal --holdout "$HOLDOUT" --comparison "$COMPARISON" \
    --receipt "$RECEIPT" --out "$OUTPUT"
```

The audit checks the ordered sample digest, legal choices, UCI tie selection and aggregate scores.
It trusts the pairing of each saved prediction with its row. It writes decisions.csv and report.json.
The raw choice is the unmasked top token. Each error gets one reason, checking token form,
origin, promotion, castling conditions, destination, movement and king safety in order.
In-check and castling-coordinate flags overlap these reasons. A rook moving from e1 to g1
can be legal. Only a king on its home square gets castling diagnostics.

## What failed

Six runs at 2,000 updates on the same 3,000 positions, 1,000 per phase. Counts pool
predictions across arms. The 18,000 observations share positions and training data.

| Arm | Raw legal | Empty origin | Castle path blocked | Legal in check / 201 | Masked reference match, tie adjusted |
|---|---:|---:|---:|---:|---:|
| A0 | 29.93% | 1242 | 446 | 10 | 9.48% |
| A1 | 29.80% | 1183 | 453 | 9 | 9.43% |
| A2 | 28.17% | 1221 | 447 | 5 | 9.46% |
| A3 | 29.03% | 1203 | 445 | 5 | 9.38% |
| B1 | 27.97% | 1271 | 452 | 5 | 9.66% |
| B2 | 28.17% | 1283 | 447 | 7 | 9.43% |

| Phase | Errors / 6000 | Empty origin | Castle path blocked | Legal while in check |
|---|---:|---:|---:|---:|
| Opening | 3721 | 846 | 2385 | 0/132 |
| Middlegame | 4106 | 2697 | 305 | 11/468 |
| Endgame | 4981 | 3860 | 0 | 30/606 |

Empty origins and blocked castles explain 10,093 of 12,808 errors. Of 4,450 home-king
castling attempts, 1,452 were legal. Among the others, 2,690 had blocked paths, 161
started in check, 95 lacked rights and 52 crossed or landed on an attacked square.
Only 9,392 choices started on a square with any legal move. Of these, 5,192 were legal.

Replaying the seed 42 stream gave 666 kingside castles by coordinates in 20,999 opening
labels (3.17%). The same coordinates account for 2.50% of opening references and 60.78%
of opening predictions. Removing castling would also lose valid moves. Track legal castle
recovery separately.

For each arm and position, average legality over every other prediction in the same phase
and side to move, excluding the position's own row. This gives 20.83% expected legality
versus 28.84% observed. Always playing the most frequent training label for that phase
and side gives 14.43%. The models respond to the position but often fall back on frequent
moves. A3's 94.41% occupied-square recall on a separate prompted probe coexists with
1,203 empty origins in move selection. The probes alone cannot establish transfer.

## Group C proposal

Test whether supervision on the normal move logits transfers better. Keep the base weights,
move cross-entropy, input, optimizer, 2,000 updates, batch of 32, phase mix and seed 42
as in A0. Use legal moves as training labels only. Never add the legal list to the prompt.
Keep the legal mask for the separate constrained evaluation.

For each nonterminal row, compute a penalty in float32 equal to logsumexp over the full
vocabulary minus logsumexp over a selected set of move tokens. Add 0.25 times its batch
mean to move cross-entropy. Fix this pilot weight before looking at results.

| Arm | Selected set or control | Question |
|---|---|---|
| C0 | Replay A0 with zero penalty | Does the new path preserve scores and gradients? |
| C1 | Every move token starting at an origin with any legal move | Can it select a mobile piece? |
| C2 | C1 sets reassigned within phase and side | Does C1 need the correct position? |
| C3 | All legal moves in this position | Does destination supervision help beyond C1? |
| C4 | C3 sets reassigned within phase and side | How much comes from token frequency alone? |
| C5 | Repeat the strongest supported treatment alongside its control and A0 at seed 44 | Does it replicate? |

First verify C0 on a short deterministic replay. Reuse A0 only if the zero-weight path
matches. For each shuffled control, rotate sets within each phase and side across the
fixed training stream, preserving order of input rows and marginal set sizes. Check for
identical positions and avoid self-pairing. Record incidental legal overlap. Before training,
test token round trips, promotions, castling, en passant, pins and evasions. Reject empty
sets, unmapped legal moves and nonfinite loss. Check gradients against a small hand
calculation. Run C1/C2 first, then C3/C4. Each GPU command requires separate approval.

Use the existing sample for development. Report paired differences with 95% bootstrap
intervals over positions stratified by phase, using the same indices across arms. Track
raw legality, mobile origins, legal moves given mobile origin, errors by phase, check
evasions, legal castle selections when available, raw reference match and tie-adjusted
masked match. Also track the gap to the same-phase, same-side swap baseline.

Advance a treatment to replication if raw legality improves by at least 3 percentage points
over A0 and its shuffled control, both paired intervals exclude zero, and masked match
drops by at most 0.5 points versus A0. Prefer C1 if both qualify and C3 adds less than
one point of legality. Inspect phase regressions and valid castle suppression before
advancing. If neither qualifies, inspect probability mass and rank on legal moves before
scaling. Confirm on untouched games after selection. Legality alone cannot establish playing strength.

## Training switches

Use `--targets move --move-mass origin --move-weight 0.25` for C1. Add
`--shuffle-mass` for C2. C3 and C4 use `legal` in place of `origin`.
Omitting these flags keeps the original cross-entropy path. Use a fixed positive
step count. The trainer makes a deterministic first pass over accepted training
rows to form the sets, then verifies the phase and FEN on replay. Each control
rotates randomly ordered blocks of equal piece placements within phase and side
by the largest block size. Impossible strata fail before optimization. The
summary records ordered input and assignment digests, changed sets, overlap with
legal moves and total selected tokens. Metrics report combined loss, move
cross-entropy and unweighted penalty. The CPU preflight uses two batches of 16
for these objectives to provide same-stratum donors for the pilot seed.
