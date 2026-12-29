"""Fixed batch quotas for A3 and the paired B1/B2 intervention."""

from collections import Counter
from dataclasses import replace

from model.eval import reading
from model.eval.explain import Board

TASKS = ("balanced", "transition")
PROTOCOL = "balanced-transition/1"


def sample_board(board, occupied, rng):
    squares = [s for s in reading.SQUARES if (s in board.pieces) == occupied]
    if not squares:
        raise ValueError("missing requested occupancy class")
    return reading.square_question(board, rng.choice(squares))


def buckets(before, after):
    """Classify by actual board differences, including secondary squares of special moves."""
    groups = {name: [] for name in ("vacated", "arrival", "capture", "stable_piece", "stable_empty")}
    for square in reading.SQUARES:
        old, new = before.pieces.get(square), after.pieces.get(square)
        if old == new:
            kind = "stable_piece" if old else "stable_empty"
        elif not new:
            kind = "vacated"
        else:
            kind = "capture" if old else "arrival"
        groups[kind].append(square)
    return groups


def transition(board, request, rng):
    legal = sorted(board.legal_moves())
    if not legal:
        raise ValueError("transition requires a nonterminal position")
    # Prefer available captures without filtering or reordering root positions.
    if request == "ep":
        preferred = [m for m in legal if board.is_capture(m) and m[2:4] not in board.pieces]
    elif request in ("capture", "arrival"):
        preferred = [m for m in legal if (m[2:4] in board.pieces) == (request == "capture")]
    else:
        preferred = []
    move = rng.choice(preferred or legal)
    if request == "ep" and preferred:
        target = move[2] + move[1]
        kind = "ep_removal"
    elif request in ("ep", "vacated"):
        target = move[:2]
        kind = "vacated"
    elif request in ("arrival", "capture"):
        target = move[2:4]
        kind = "capture" if target in board.pieces else "arrival"
    else:
        groups = buckets(board, board.after(move))
        target = rng.choice(groups[request])
        kind = request
    question = reading.after_question(board, move, target)
    return kind, question


def batch(records, task, rng, shuffle_rng=None):
    """Return one query per position and counters for requested versus realized treatment."""
    n = len(records)
    if task == "balanced" and n % 2 == 0:
        plan = ["occupied", "empty"] * (n // 2)
    elif task == "transition" and n % 16 == 0:
        plan = (
            ["occupied", "empty"] * 4
            + ["vacated", "vacated", "ep", "arrival", "capture", "capture", "stable_piece", "stable_empty"]
        ) * (n // 16)
    else:
        raise ValueError("balanced requires even batches and transition requires multiples of 16")
    rng.shuffle(plan)
    questions = []
    indices = []
    counts = Counter()
    for rec, request in zip(records, plan, strict=True):
        board = Board(rec["fen"])
        if request in ("occupied", "empty"):
            q = sample_board(board, request == "occupied", rng)
            counts["square_" + request] += 1
        else:
            kind, q = transition(board, request, rng)
            indices.append(len(questions))
            counts["after_" + kind] += 1
            counts["transition_rows"] += 1
            if kind != request and request != "ep":
                counts["destination_fallbacks"] += 1
        questions.append(q)
    if shuffle_rng is not None:
        if not indices:
            raise ValueError("no transitions to shuffle")
        labels = [questions[i].answer for i in indices]
        shuffle_rng.shuffle(labels)
        for i, label in zip(indices, labels, strict=True):
            counts["labels_changed"] += int(questions[i].answer != label)
            questions[i] = replace(questions[i], answer=label)
    return questions, counts
