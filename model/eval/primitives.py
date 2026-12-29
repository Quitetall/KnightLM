"""Standard chess labels for training and evaluation. No engine or model calls."""

from model.eval.explain import FILES, VALUES, attackers, other, passed_pawn


def advance(board, move):
    if move not in board.legal_moves():
        raise ValueError(f"illegal move: {move}")
    return board.after(move)


def exchange(board, move):
    """Material gain for the mover under optimal optional recaptures of the last mover.

    The initial move is forced. Stopping is always worth zero, even in check:
    this measures a local trade, not forced play or mate. A double push may
    be captured en passant, shifting the exchange to the capture destination.
    """
    memo = {}

    def gain(before, uci, after):
        side = before.turn
        old, new = before.material(), after.material()
        immediate = new[side] - old[side] + old[after.turn] - new[after.turn]
        return immediate - replies(after, uci[2:4])

    def replies(pos, square):
        key = (tuple(sorted(pos.pieces.items())), pos.turn, pos.ep, square)
        if key in memo:
            return memo[key]
        best = 0
        for reply in pos.legal_moves():
            dst = reply[2:4]
            if dst != square and not (dst == pos.ep and dst[0] + reply[1] == square):
                continue
            if pos.is_capture(reply):
                best = max(best, gain(pos, reply, pos.after(reply)))
        memo[key] = best
        return best

    return gain(board, move, advance(board, move))


MOTIFS = ("fork", "pin", "skewer", "discovery", "discovered_check", "double_check", "mate", "stalemate")


def skewers(board, source):
    """Pairs of enemy targets on a slider ray, more valuable one in front."""
    us, kind = board.pieces[source]
    if kind not in "RBQ":
        return set()
    result = set()
    for front in board.attacks_from(source):
        if front not in board.pieces or board.pieces[front][0] == us:
            continue
        dx = FILES.index(front[0]) - FILES.index(source[0])
        dy = int(front[1]) - int(source[1])
        dx, dy = (dx > 0) - (dx < 0), (dy > 0) - (dy < 0)
        x, y = FILES.index(front[0]) + dx, int(front[1]) + dy
        while 0 <= x < 8 and 1 <= y <= 8:
            rear = FILES[x] + str(y)
            if rear in board.pieces:
                color, back = board.pieces[rear]
                first = board.pieces[front][1]
                if color != us and back != "K" and (first == "K" or VALUES[first] > VALUES[back]):
                    result.add((front, rear))
                break
            x += dx
            y += dy
    return result


def motifs(board, move):
    """Geometric effects of a legal move, with witnesses. No claim that the tactic wins."""
    nxt = advance(board, move)
    us, them = board.turn, nxt.turn
    king = nxt.king(them)
    checkers = attackers(nxt, king, us)
    result = {}
    if len(checkers) >= 2:
        result["double_check"] = checkers
    if not nxt.legal_moves():
        result["mate" if checkers else "stalemate"] = [king]
    for src, piece in sorted(nxt.pieces.items()):
        if piece[0] != us:
            continue
        targets = {sq for sq in nxt.attacks_from(src) if sq in nxt.pieces and nxt.pieces[sq][0] == them}
        if board.pieces.get(src) != piece:
            # Both relocated pieces count in castling.
            if len(targets) >= 2:
                result.setdefault("fork", []).append((src, sorted(targets)))
            for pair in sorted(skewers(nxt, src)):
                result.setdefault("skewer", []).append((src, *pair))
        elif piece[1] in "BRQ":
            for target in sorted(targets - board.attacks_from(src)):
                result.setdefault("discovery", []).append((src, target))
                if target == king:
                    result["discovered_check"] = [src]
    for target, (color, kind) in sorted(nxt.pieces.items()):
        if color == them and kind != "K" and not board.pinners(target):
            for src in sorted(nxt.pinners(target)):
                result.setdefault("pin", []).append((src, target))
    return result


PAWN_FLAGS = (
    "isolated",
    "doubled",
    "passed",
    "protected",
    "phalanx",
    "connected",
    "rammed",
    "lever",
    "protected_passer",
    "connected_passer",
)
FILE_FLAGS = ("open", "half_open")


def pawn_structure(board, color):
    """White advances up the ranks. Ranks and files stay absolute for both sides."""
    if color not in ("w", "b"):
        raise ValueError(color)
    own = {sq for sq, p in board.pieces.items() if p == (color, "P")}
    enemy = {sq for sq, p in board.pieces.items() if p == (other(color), "P")}
    own_files = {sq[0] for sq in own}
    enemy_files = {sq[0] for sq in enemy}
    islands = sum(file in own_files and (i == 0 or FILES[i - 1] not in own_files) for i, file in enumerate(FILES))
    result = {name: set() for name in PAWN_FLAGS}
    result.update(islands=islands, open=set(FILES) - own_files - enemy_files, half_open=enemy_files - own_files)
    for sq in own:
        file = sq[0]
        adjacent = {s for s in own if abs(FILES.index(s[0]) - FILES.index(file)) == 1}
        if not adjacent:
            result["isolated"].add(sq)
        if any(s != sq and s[0] == file for s in own):
            result["doubled"].add(sq)
        if passed_pawn(board, sq):
            result["passed"].add(sq)
        if any(sq in board.attacks_from(s) for s in adjacent):
            result["protected"].add(sq)
        if any(s[1] == sq[1] for s in adjacent):
            result["phalanx"].add(sq)
        if any(abs(int(s[1]) - int(sq[1])) <= 1 for s in adjacent):
            result["connected"].add(sq)
        if file + str(int(sq[1]) + (1 if color == "w" else -1)) in enemy:
            result["rammed"].add(sq)
        if board.attacks_from(sq) & enemy:
            result["lever"].add(sq)
    result["protected_passer"] = result["protected"] & result["passed"]
    result["connected_passer"] = {
        sq
        for sq in result["passed"]
        if any(
            abs(FILES.index(s[0]) - FILES.index(sq[0])) == 1 and abs(int(s[1]) - int(sq[1])) <= 1
            for s in result["passed"]
        )
    }
    return result
