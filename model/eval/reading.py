"""Independent ctok/2 questions. Only the question suffix goes to the predictor."""

import random
from collections import Counter
from dataclasses import dataclass

from model.corpus.lichess_evals import standard_rights
from model.eval import primitives
from model.eval.explain import Board
from model.tokenizer import ctok2, vocab

ID = ctok2.ID
EMPTY = ID["<pc:.>"]
PIECES = tuple(range(*ctok2.RANGES["piece"]))
SQUARES = tuple(vocab.SQUARES)
TASKS = ("square", "state", "material", "geometry", "rules", "after", "line_square", "exchange", "motifs", "pawns")
BOARD_QUESTIONS = 71
PROTOCOL = "square-query/2"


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


def exchange_question(board, move):
    # A local exchange alternates captures, each net gain bounded by queen + promotion.
    gain = primitives.exchange(board, move)
    return Question("exchange", (ID["<k:moves>"], ID["<mv:x>"], ctok2.move_token(move)), ID[f"<hm:{gain + 32}>"])


def motif_question(board, move, kind):
    index = primitives.MOTIFS.index(kind)
    return flag(
        kind, [ID["<k:moves>"], ID[f"<d:{index}>"], ctok2.move_token(move)], kind in primitives.motifs(board, move)
    )


def pawn_question(board, color, kind, target=None):
    facts = primitives.pawn_structure(board, color)
    prefix = [ID["<pc:P>" if color == "w" else "<pc:p>"], ID["<board>"]]
    if kind == "islands":
        return Question("islands", tuple(prefix), ID[f"<d:{facts[kind]}>"])
    if kind in primitives.FILE_FLAGS:
        return flag(
            kind,
            [*prefix, ID["<k:W>" if kind == "open" else "<k:B>"], square_token(target + "1")],
            target in facts[kind],
        )
    index = primitives.PAWN_FLAGS.index(kind)
    return flag(kind, [*prefix, ID[f"<d:{index}>"], square_token(target)], target in facts[kind])


def sample(fen, task, rng, *, enrich=False):
    """One supervised question per training position. Does not read engine annotations."""
    ctok2.encode_position(fen)
    board = Board(fen)
    if task == "pawns":
        color = rng.choice(("w", "b"))
        pawns = sorted(s for s, p in board.pieces.items() if p == (color, "P"))
        kinds = (*primitives.FILE_FLAGS, "islands") + (primitives.PAWN_FLAGS if pawns else ())
        kind = rng.choice(kinds)
        target = rng.choice(pawns if kind in primitives.PAWN_FLAGS else vocab.FILES)
        return pawn_question(board, color, kind, target)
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
    if task not in ("rules", "after", "exchange", "motifs"):
        raise ValueError(task)
    legal = sorted(board.legal_moves())
    if not legal:
        return flag("check", [ID["<k:check>"]], board.in_check())
    if task == "exchange":
        captures = [m for m in legal if board.is_capture(m)]
        return exchange_question(board, rng.choice(captures or legal))
    move = rng.choice(legal)
    if task == "motifs":
        if enrich and rng.randrange(2):
            # Prefer a positive witness when one exists among a bounded
            # sample. The regular diagnostics keep natural frequencies.
            for candidate in rng.sample(legal, min(len(legal), 4)):
                found = primitives.motifs(board, candidate)
                if found:
                    return motif_question(board, candidate, rng.choice(sorted(found)))
        return motif_question(board, move, rng.choice(primitives.MOTIFS))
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


def successor(board, moves):
    """Independent placement and state labels after an explicit legal line."""
    if not 1 <= len(moves) <= ctok2.MAX_LINE:
        raise ValueError("line length outside ctok/2 bounds")
    for move in moves:
        board = primitives.advance(board, move)
    prefix = (ID["<moves>"], *(ctok2.move_token(m) for m in moves), ID["</moves>"])
    questions = [square_question(board, s) for s in SQUARES] + list(state_questions(board))
    return [Question(q.kind, prefix + q.suffix, q.answer) for q in questions]


def successor_lines(rows, depth):
    if not 1 <= depth <= ctok2.MAX_LINE:
        raise ValueError("unsupported successor depth")
    lines = []
    for row in rows:
        board = Board(row["fen"])
        rng = random.Random(f"{PROTOCOL}:{row['fen']}")
        line = []
        for _ in range(depth):
            legal = sorted(board.legal_moves())
            if not legal:
                break
            line.append(rng.choice(legal))
            board = board.after(line[-1])
        if not line:
            raise ValueError("terminal root has no successor")
        lines.append(line)
    return lines


def measure(rows, predict, batch_size, lines=None):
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
    if lines is not None and len(lines) != len(rows):
        raise ValueError("one successor line per position required")
    jobs = []
    changed = set()
    transitions = {}
    groups = Counter()
    hits = Counter()
    for i, row in enumerate(rows):
        ctok2.encode_position(row["fen"])
        if not standard_rights(row["fen"]):
            raise ValueError("nonstandard castling rights in reading sample")
        board = Board(row["fen"])
        if lines is not None:
            questions = successor(board, lines[i])
            for square, q in zip(SQUARES, questions[:64], strict=True):
                old = piece_at(board, square)
                key = (i, q.suffix[-1])
                if old != q.answer:
                    changed.add(key)
                    kind = "vacated" if q.answer == EMPTY else ("arrival" if old == EMPTY else "capture")
                    if (
                        len(lines[i]) == 1
                        and kind == "vacated"
                        and board.pieces[square][1] == "P"
                        and square != lines[i][0][:2]
                    ):
                        kind = "ep_removal"
                else:
                    kind = "stable_empty" if old == EMPTY else "stable_piece"
                transitions[key] = kind
            jobs.extend((i, q) for q in questions)
            continue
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
            if lines is not None:
                kind = transitions[i, q.suffix[-1]]
                groups[kind] += 1
                hits[kind] += correct
                counts["changed_correct" if (i, q.suffix[-1]) in changed else "unchanged_correct"] += correct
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
                misses[ctok2.TOKENS[q.suffix[-1]][4:-1]] += 1
    n = len(rows)
    report = {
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

    if lines is not None:
        report.update(
            by_change={
                k: {"squares": groups[k], "correct": hits[k], "accuracy": rate(hits[k], groups[k])}
                for k in ("vacated", "arrival", "capture", "ep_removal", "stable_empty", "stable_piece")
            },
            changed_squares=len(changed),
            changed_accuracy=rate(counts["changed_correct"], len(changed)),
            unchanged_accuracy=rate(counts["unchanged_correct"], 64 * n - len(changed)),
            copy_root_accuracy=1 - len(changed) / (64 * n),
            actual_depths=dict(Counter(map(len, lines))),
        )
    return report


def diagnostics(rows, predict, batch_size):
    """An independent, reproducible sample of one question per family per board."""
    rng = random.Random(PROTOCOL)
    counts = Counter()
    hits = Counter()
    positive = Counter()
    true_positive = Counter()
    binary = set()
    exchange_sign = 0
    exchange_errors = []
    jobs = [
        (r["fen"], sample(r["fen"], task, rng))
        for r in rows
        for task in ("geometry", "rules", "after", "line_square", "material", "exchange", "motifs", "pawns")
    ]
    for offset in range(0, len(jobs), batch_size):
        group = jobs[offset : offset + batch_size]
        replies = predict([fen for fen, _ in group], [list(q.suffix) for _, q in group])
        for (_, q), (top, _) in zip(group, replies, strict=True):
            counts[q.kind] += 1
            hits[q.kind] += top == q.answer
            if (
                q.kind == "exchange"
                and top is not None
                and ctok2.RANGES["halfmove"][0] <= top < ctok2.RANGES["halfmove"][1]
            ):
                zero = ID["<hm:32>"]
                # Only signed scores in the representable material range count.
                if -17 <= top - zero <= 17:
                    exchange_sign += (top < zero, top > zero) == (q.answer < zero, q.answer > zero)
                    exchange_errors.append(abs(top - q.answer))
            if q.kind != "islands" and q.answer in (ID["<d:0>"], ID["<d:1>"]):
                binary.add(q.kind)
                if q.answer == ID["<d:1>"]:
                    positive[q.kind] += 1
                    true_positive[q.kind] += top == q.answer
    report = {}
    for kind, total in counts.items():
        entry = {"questions": total, "correct": hits[kind], "accuracy": rate(hits[kind], total)}
        if kind == "exchange":
            entry["sign_accuracy"] = rate(exchange_sign, total)
            entry["valid_scores"] = len(exchange_errors)
            entry["mean_abs_error_valid"] = rate(sum(exchange_errors), len(exchange_errors))
        if kind in binary:
            entry["positives"] = positive[kind]
            entry["positive_accuracy"] = rate(true_positive[kind], positive[kind])
            entry["negative_accuracy"] = rate(hits[kind] - true_positive[kind], total - positive[kind])
        report[kind] = entry
    return report
