"""Independent ctok/2 questions. Only the question suffix goes to the predictor."""

import random
from collections import Counter
from dataclasses import dataclass

from model.corpus.lichess_evals import standard_rights
from model.eval.explain import Board
from model.tokenizer import ctok2, vocab

ID = ctok2.ID
EMPTY = ID["<pc:.>"]
PIECES = tuple(range(*ctok2.RANGES["piece"]))
SQUARES = tuple(vocab.SQUARES)
TASKS = ("square", "state", "material", "geometry", "rules", "after", "line_square")
PROTOCOL = "square-query/1"


@dataclass(frozen=True)
class Question:
    kind: str
    suffix: tuple[int, ...]
    answer: int


def square_token(square):
    return ID[f"<sq:{square}>"]


def piece_at(board, square):
    piece = board.pieces.get(square)
    if piece is None:
        return EMPTY
    color, kind = piece
    return ID[f"<pc:{kind if color == 'w' else kind.lower()}>"]


def square_question(board, square):
    return Question("square", (square_token(square),), piece_at(board, square))


def flag(kind, suffix, value):
    return Question(kind, tuple(suffix), ID["<d:1>" if value else "<d:0>"])


def state_questions(board):
    yield Question("turn", (ID["<k:turn>"],), ID[f"<side:{board.turn}>"])
    yield Question("ep", (ID["<k:ep>"],), square_token(board.ep) if board.ep else ctok2.DASH)
    yield flag("check", [ID["<k:check>"]], board.in_check())
    for right in "KQkq":
        yield flag("castle", [ID["<k:castle>"], ID[f"<cr:{right}>"]], right in board.castling)


def material_question(board, piece):
    color = "w" if piece.isupper() else "b"
    count = board.count(color, piece.upper())

    # The existing halfmove range is the unsigned integer alphabet (0..199).
    return Question("count", (ID[f"<pc:{piece}>"],), ID[f"<hm:{count}>"])


def geometry_question(board, kind, square, target=None):
    """Attack is geometric, even for a pinned piece. Hanging here means attacked and undefended."""
    args = [ID[f"<k:{kind}>"], square_token(square)]
    occupied = square in board.pieces
    if kind == "atk":
        return flag(kind, [*args, square_token(target)], occupied and target in board.attacks_from(square))
    test = {"pin": board.pinners, "def": board.defended, "hang": board.hanging}[kind]
    return flag(kind, args, occupied and bool(test(square)))


def terminal_question(board, kind):
    if kind not in ("checkmate", "stalemate"):
        raise ValueError(kind)
    return flag(kind, [ID[f"<term:{kind}>"]], not board.legal_moves() and board.in_check() == (kind == "checkmate"))


def rule_question(board, kind, move):
    token = ctok2.move_token(move)
    if kind == "legal":
        return flag(kind, [ID["<k:moves>"], token], move in board.legal_moves())
    if move not in board.legal_moves():
        raise ValueError("capture and check queries require a legal move")
    marker, test = {"capture": ("x", board.is_capture), "gives_check": ("+", board.gives_check)}[kind]
    return flag(kind, [ID[f"<mv:{marker}>"], token], test(move))


def line_question(board, moves, square):
    """The model receives only the root board and UCI moves, never a successor FEN."""
    if not moves or len(moves) > ctok2.MAX_LINE:
        raise ValueError("line length outside ctok/2 bounds")
    for move in moves:
        if move not in board.legal_moves():
            raise ValueError("cannot advance an illegal move")
        board = board.after(move)
    return Question(
        "after" if len(moves) == 1 else "line_square",
        (ID["<moves>"], *(ctok2.move_token(m) for m in moves), ID["</moves>"], square_token(square)),
        piece_at(board, square),
    )


def after_question(board, move, square):
    return line_question(board, [move], square)


def sample(fen, task, rng):
    """One supervised question per training position. Does not read engine annotations."""
    ctok2.encode_position(fen)
    board = Board(fen)
    if task == "square":
        return square_question(board, rng.choice(SQUARES))
    if task == "material":
        return material_question(board, rng.choice(vocab.PIECES))
    if task == "state":
        return rng.choice(list(state_questions(board)))
    if task == "geometry":
        src = rng.choice(sorted(board.pieces))
        kind = rng.choice(("atk", "pin", "def", "hang"))
        dst = None
        if kind == "atk":
            attacked = sorted(board.attacks_from(src))
            dst = rng.choice(attacked if attacked and rng.randrange(2) else SQUARES)
        return geometry_question(board, kind, src, dst)
    if task == "line_square":
        nxt = board
        moves = []
        for _ in range(rng.randint(2, 4)):
            legal = sorted(nxt.legal_moves())
            if not legal:
                break
            moves.append(rng.choice(legal))
            nxt = nxt.after(moves[-1])
        if not moves:
            return terminal_question(board, "checkmate")
        changed = [s for s in SQUARES if nxt.pieces.get(s) != board.pieces.get(s)]
        square = rng.choice(changed if changed and rng.randrange(2) else SQUARES)
        return line_question(board, moves, square)
    if task not in ("rules", "after"):
        raise ValueError(task)
    legal = sorted(board.legal_moves())
    if not legal:
        return flag("check", [ID["<k:check>"]], board.in_check())
    move = rng.choice(legal)
    if task == "after":
        nxt = board.after(move)
        changed = [s for s in SQUARES if nxt.pieces.get(s) != board.pieces.get(s)]
        return after_question(board, move, rng.choice(changed if rng.randrange(2) else SQUARES))
    kind = rng.choice(("legal", "legal", "capture", "gives_check"))
    if kind == "legal" and rng.randrange(2):
        # A plausible displacement from a friendly piece, sometimes still legal.
        src = rng.choice(sorted(s for s, (color, _) in board.pieces.items() if color == board.turn))
        move = rng.choice(MOVES_BY_SOURCE[src])
    return rule_question(board, kind, move)


MOVES_BY_SOURCE = {s: [] for s in SQUARES}
for _token in range(ctok2.MOVE_FIRST, ctok2.MOVE_END):
    _move = ctok2.move_of(_token)
    MOVES_BY_SOURCE[_move[:2]].append(_move)


def rate(n, total):
    return n / total if total else None


def measure(rows, predict, batch_size):
    """Query each square independently. Never feed back the answer. Count malformed outputs as misses."""
    if not rows or batch_size < 1:
        raise ValueError("reading needs positions and a positive batch size")
    counts = Counter()
    errors = Counter()
    state_errors = set()
    confusion = Counter()
    misses = Counter()
    state = Counter()
    totals = Counter()
    jobs = []
    for i, row in enumerate(rows):
        ctok2.encode_position(row["fen"])
        if not standard_rights(row["fen"]):
            raise ValueError("nonstandard castling rights in reading sample")
        board = Board(row["fen"])
        jobs.extend((i, square_question(board, s)) for s in SQUARES)
        jobs.extend((i, q) for q in state_questions(board))
    for offset in range(0, len(jobs), batch_size):
        group = jobs[offset : offset + batch_size]
        outputs = list(predict([rows[i]["fen"] for i, _ in group], [list(q.suffix) for _, q in group]))
        if len(outputs) != len(group):
            raise ValueError("predictor returned the wrong number of board answers")
        for (i, q), (top, scores) in zip(group, outputs, strict=True):
            correct = top == q.answer
            if q.kind != "square":
                totals[q.kind] += 1
                state[q.kind] += correct
                if not correct:
                    state_errors.add(i)
                continue
            label = "empty" if q.answer == EMPTY else "occupied"
            counts[label] += 1
            counts[label + "_correct"] += correct
            counts["invalid"] += top not in PIECES
            constrained = max(PIECES, key=scores.__getitem__)
            counts["piece_only"] += constrained == q.answer
            counts["piece_only_occupied"] += constrained == q.answer != EMPTY
            if not correct:
                errors[i] += 1
                actual = ctok2.TOKENS[top][4:-1] if top in PIECES else "invalid"
                expected = ctok2.TOKENS[q.answer][4:-1]
                confusion[f"{expected}->{actual}"] += 1
                misses[ctok2.TOKENS[q.suffix[0]][4:-1]] += 1
    n = len(rows)
    return {
        "boards": n,
        "exact": n - len(errors),
        "exact_rate": rate(n - len(errors), n),
        "squares": 64 * n,
        "square_accuracy": 1 - sum(errors.values()) / (64 * n),
        "occupied_accuracy": rate(counts["occupied_correct"], counts["occupied"]),
        "empty_accuracy": rate(counts["empty_correct"], counts["empty"]),
        "invalid_outputs": counts["invalid"],
        "occupied_squares": counts["occupied"],
        "empty_squares": counts["empty"],
        "always_empty_accuracy": rate(counts["empty"], 64 * n),
        "piece_only_occupied_accuracy": rate(counts["piece_only_occupied"], counts["occupied"]),
        "piece_only_accuracy": rate(counts["piece_only"], 64 * n),
        "placement_and_state_exact": n - len(set(errors) | state_errors),
        "confusion": dict(sorted(confusion.items())),
        "square_errors": dict(sorted(misses.items())),
        "state": {k: {"correct": state[k], "questions": v, "accuracy": rate(state[k], v)} for k, v in totals.items()},
    }


def diagnostics(rows, predict, batch_size):
    """An independent, reproducible sample of one question per family per board."""
    rng = random.Random(PROTOCOL)
    counts = Counter()
    hits = Counter()
    positive = Counter()
    true_positive = Counter()
    binary = set()
    jobs = [
        (r["fen"], sample(r["fen"], task, rng))
        for r in rows
        for task in ("geometry", "rules", "after", "line_square", "material")
    ]
    for offset in range(0, len(jobs), batch_size):
        group = jobs[offset : offset + batch_size]
        replies = predict([fen for fen, _ in group], [list(q.suffix) for _, q in group])
        for (_, q), (top, _) in zip(group, replies, strict=True):
            counts[q.kind] += 1
            hits[q.kind] += top == q.answer
            if q.answer in (ID["<d:0>"], ID["<d:1>"]):
                binary.add(q.kind)
                if q.answer == ID["<d:1>"]:
                    positive[q.kind] += 1
                    true_positive[q.kind] += top == q.answer
    report = {}
    for kind, total in counts.items():
        entry = {"questions": total, "correct": hits[kind], "accuracy": rate(hits[kind], total)}
        if kind in binary:
            entry["positives"] = positive[kind]
            entry["positive_accuracy"] = rate(true_positive[kind], positive[kind])
            entry["negative_accuracy"] = rate(hits[kind] - true_positive[kind], total - positive[kind])
        report[kind] = entry
    return report
