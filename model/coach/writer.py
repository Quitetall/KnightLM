"""The code-written coach: a short explanation built only from rules facts and Stockfish's lines.

Input is one `knightlm position-facts` reply for a position whose `lines` are, in order, the
engine's top lines and (optionally) a tempting move followed by the engine's refutation, plus the
engine's scores. Output is an engine panel (the top lines with their scores, as chess sites show
them) and a few sentences under it:

    💻 SF, depth 18. Scores in pawns, + favours White.
    +0.5 Bb5 Bd7 Nc3 Nge7 O-O O-O h3 Kh8
    +0.4 O-O Nf6 d3 Be7 Nc3 O-O
    -3.4 Bxf7+ Kxf7 Be3 Nf6 Qb3+ d5 Nc3 Ba5 (tempting)

    Equal material; White is slightly better.
    Bb5 is best: it attacks the black knight on c6. O-O and d3 are about as good.
    Bxf7+ looks tempting: it takes the black pawn on f7 with check, but it costs 3.9. After Kxf7, Black is up 2 points.

Nothing here judges a move: which moves are best and how bad the tempting one is come from
Stockfish; what each move does comes from the rules facts. Every sentence is in a form
`model.eval.explain` checks (panel rows as stated lines, "<move> is best: it ..." on the board
after the move, "After <move>, ..." on the board after that move in its line), so the writer's
own text is held to the same claim checker as a model's (stage 1 of docs/one-model.md).
"""

from model.eval.explain import FREES_AT_LEAST, Board, attackers, file_state, freed, kept_out, passed_pawn

VALUES = {"pawn": 1, "knight": 3, "bishop": 3, "rook": 5, "queen": 9, "king": 0}
LINE_PLIES = 8  # a printed line stops here, unless the last move printed captures or checks
LINE_PLIES_MAX = 12
MAX_NOTES = 2
ENGINE = "💻 SF"
MATE = 100.0  # a mate counts as this many pawns when lines are compared
ONLY_MOVE = 1.5  # the next best move is at least this much worse: "the only good move"
AS_GOOD = 0.3  # within this much of the best: "about as good"
WIN = 3.0  # at least this many pawns up: winning
HOME = {("knight", "b1"), ("knight", "g1"), ("bishop", "c1"), ("bishop", "f1")}  # White's; Black's mirror


def other(color):
    return "black" if color == "white" else "white"


def piece(color, kind, square):
    return f"{color} {kind} on {square}"


def material(balance):
    """White's material minus Black's, in points, as a fragment the checker reads."""
    if balance == 0:
        return "material is equal"
    leader = "White" if balance > 0 else "Black"
    n = abs(balance)
    return f"{leader} is up a pawn" if n == 1 else f"{leader} is up {n} points"


def gained(plies, balance):
    """What a line has won so far, said as pieces: "Black has won a bishop for a pawn". Equal
    losses on both sides cancel. Falls back to the material count (`balance`, White's lead) when
    the line promotes, nets nothing of value, or trades too many kinds of piece to say briefly."""
    if any(p["promotion"] for p in plies):
        return material(balance)
    net = {}  # kind -> how many more of it White has taken than Black
    for p in plies:
        if p["capture"]:
            net[p["capture"]] = net.get(p["capture"], 0) + (1 if p["color"] == "white" else -1)
    worth = sum(VALUES[k] * n for k, n in net.items())
    if worth == 0 or sum(1 for n in net.values() if n) > 3:
        return material(balance)
    winner, sign = ("White", 1) if worth > 0 else ("Black", -1)
    won = [(k, n * sign) for k, n in net.items() if n * sign > 0]
    gave = [(k, -n * sign) for k, n in net.items() if n * sign < 0]
    out = f"{winner} has won {counted(won)}"
    return f"{out} for {counted(gave)}" if gave else out


WORDS = {1: "a", 2: "two", 3: "three", 4: "four", 5: "five", 6: "six", 7: "seven", 8: "eight"}


def counted(items):
    """ "a bishop and two pawns" from [("bishop", 1), ("pawn", 2)], most valuable first."""
    items = sorted(items, key=lambda kn: -VALUES[kn[0]])
    return and_list([f"{WORDS[n]} {kind}" + ("s" if n > 1 else "") for kind, n in items])


def capitalise(text):
    return text[:1].upper() + text[1:]


def listing(items, color=None):
    """ "the pawns on c7 and e7 and the rook on a8" from [(kind, square), ...], grouped by kind in
    first-seen order. The colour is left out unless given: a move's targets are the opponent's."""
    kinds = {}
    for kind, square in items:
        kinds.setdefault(kind, []).append(square)
    prefix = f"{color} " if color else ""
    groups = [
        f"the {prefix}{kind} on {sq[0]}" if len(sq) == 1 else f"the {prefix}{kind}s on {and_list(sq)}"
        for kind, sq in kinds.items()
    ]
    return and_list(groups)


def and_list(items):
    return items[0] if len(items) == 1 else ", ".join(items[:-1]) + " and " + items[-1]


def printed(line):
    """The plies of a line worth printing: up to LINE_PLIES, then on while the last move printed
    captures, checks or threatens something, up to LINE_PLIES_MAX."""
    plies = line["plies"]
    n = min(len(plies), LINE_PLIES)
    while n < min(len(plies), LINE_PLIES_MAX) and not quiet(plies[n - 1]):
        n += 1
    return plies[:n]


def quiet(ply):
    """A move after which the material count means something: no capture, check or threat."""
    return not (ply["capture"] or ply["check"] or ply["fork"] or targets(ply))


# --- scores -----------------------------------------------------------------------------------


def value(cp, mate):
    """A line's score for the side to move, in pawns; a mate counts as MATE."""
    if mate:
        return MATE if mate > 0 else -MATE
    return (cp or 0) / 100


def panel_score(cp, mate, side):
    """The score as chess sites print it: pawns from White's side, #N for White mating, #-N for Black."""
    sign = 1 if side == "white" else -1
    if mate:
        n = mate * sign
        return f"#{n}" if n > 0 else f"#-{-n}"
    pawns = round((cp or 0) * sign / 100, 1)
    return "+0.0" if pawns == 0 else f"{pawns:+.1f}"


def standing(ranked, side):
    """How the side to move stands, from the best line's score: (the side it favours or None, the
    phrase)."""
    best = ranked[0]
    us, them = side.capitalize(), other(side).capitalize()
    if best.get("mate"):
        n = best["mate"]
        return (us, f"{us} mates in {n}") if n > 0 else (them, f"{them} mates in {-n}, whatever {us} plays")
    v = value(best.get("cp"), None)
    if v >= WIN:
        return us, f"{us} is winning"
    if v >= 1.5:
        return us, f"{us} is clearly better"
    if v >= 0.5:
        return us, f"{us} is slightly better"
    if v > -0.5:
        return None, "the position is about even"
    if v > -1.5:
        return them, f"{them} is slightly better"
    if v > -WIN:
        return them, f"{them} is clearly better"
    return them, f"even the best line loses for {us}"


def status(balance, ranked, side):
    """ "Equal material; White is slightly better.", "Black is up a pawn and winning.", "White is
    up a pawn, but the position is about even." """
    favoured, phrase = standing(ranked, side)
    if balance == 0:
        return f"Equal material; {phrase}."
    held = material(balance)
    leader = "White" if balance > 0 else "Black"
    if favoured != leader:
        return f"{held}, but {phrase}."
    if phrase.startswith(f"{leader} is "):
        return f"{held} and {phrase[len(leader) + 4 :]}."
    if phrase.startswith(f"{leader} "):
        return f"{held} and {phrase[len(leader) + 1 :]}."
    return f"{held}, and {phrase}."


def verdict(ranked, sans):
    """How the best move stands among the top lines: (its label, a sentence on the others or None).
    The label is "best", "the only good move" or "the only move that mates"."""
    if len(ranked) < 2:
        return "best", None
    vals = [value(line.get("cp"), line.get("mate")) for line in ranked]
    if vals[0] == MATE and vals[1] < MATE:
        return "the only move that mates", None
    if MATE in (abs(vals[0]), abs(vals[1])):
        return "best", None
    if vals[1] >= WIN:  # the next best wins too: a bigger margin is no reason to call it the only move
        also = [san for san, v in zip(sans[1:], vals[1:], strict=True) if v >= WIN]
        return "best", f"{' and '.join(also[:2])} {'also win' if len(also) > 1 else 'also wins'}."
    if vals[0] - vals[1] >= ONLY_MOVE and vals[0] > -WIN:
        return "the only good move", None
    close = [san for san, v in zip(sans[1:], vals[1:], strict=True) if vals[0] - v <= AS_GOOD]
    if len(close) >= 2:
        return "best", f"{close[0]} and {close[1]} are about as good."
    if close:
        return "best", f"{close[0]} is about as good."
    return "best", None


# --- what a move does -------------------------------------------------------------------------


def targets(ply, king=True):
    """What a move newly threatens: its fork if any, else attacked pieces that are loose or worth more.
    `king=False` leaves the king out, for a move whose check is already said."""
    if ply["fork"]:
        chosen = [t for t in ply["fork"] if king or t["piece"] != "king"]
    else:
        chosen = [
            t
            for t in ply["attacks"]
            if t["piece"] != "king" and (not t["defended"] or VALUES[t["piece"]] > VALUES[ply["piece"]])
        ]
    return [(t["piece"], t["square"]) for t in chosen[:3]]


def strong_uncover(u):
    """A discovered attack worth naming: on the king, on a piece worth more than the attacker, or on
    a loose piece (not a pawn)."""
    if u["piece"] == "king" or VALUES[u["piece"]] > VALUES[u["by_piece"]]:
        return True
    return not u["defended"] and u["piece"] != "pawn"


def takes(ply):
    """ "it takes the pawn on f7 with check", "it gives check", or None."""
    if ply["capture"]:
        out = f"it takes the {ply['capture']} on {ply['captured_at']}"
        return out + " with check" if ply["check"] else out
    return "it gives check" if ply["check"] else None


KINDS = {"P": "pawn", "N": "knight", "B": "bishop", "R": "rook", "Q": "queen", "K": "king"}


def escape(fen, ply):
    """ "it steps out of the check from the queen on c6" (a king move) or "it blocks the check from
    ..." (any other move that does not take the checker), when the side to move is in check once.
    `reasons` shortens it to "it steps out of the check" when its next clause names the checker."""
    if not fen or ply["capture"]:
        return []
    before = Board(fen)
    us, them = before.turn, "b" if before.turn == "w" else "w"
    checkers = attackers(before, before.king(us), them) if before.in_check() else []
    if len(checkers) != 1:
        return []
    by = f"the {KINDS[before.pieces[checkers[0]][1]]} on {checkers[0]}"
    verb = "steps out of" if before.pieces[ply["uci"][:2]][1] == "K" else "blocks"
    return [f"it {verb} the check from {by}"]


def supports(before, after, dst, said):
    """What a move does for its own side's threatened pieces: it defends a piece that is pinned or
    attacked more times than defended (not by a cheaper piece, which wins it anyway), or a pawn move
    defends a knight in the opponent's half (an outpost); it attacks a piece that pins one of ours.
    Squares already in `said` are left out."""
    us, them = before.turn, "b" if before.turn == "w" else "w"
    mover = after.pieces[dst]
    half = "5678" if us == "w" else "1234"
    defends = []
    for t in sorted(after.attacks_from(dst)):
        p = after.pieces.get(t)
        if not p or p[0] != us or p[1] in "PK" or before.pieces.get(t) != p or f"on {t}" in said:
            continue
        hit, cover = attackers(before, t, them), attackers(before, t, us)
        cheaper = any(VALUES[KINDS[before.pieces[a][1]]] < VALUES[KINDS[p[1]]] for a in hit)
        threatened = hit and not cheaper and (before.pinners(t) or len(hit) > len(cover))
        outpost = mover[1] == "P" and p[1] == "N" and t[1] in half
        if threatened or outpost:
            defends.append((KINDS[p[1]], t))
    out = [f"it defends {listing(defends)}"] if defends else []
    pins = {
        e
        for sq, p in after.pieces.items()
        if p[0] == us and p[1] != "K"
        for e in after.pinners(sq)
        if e in after.attacks_from(dst) and f"on {e}" not in said
    }
    if pins:
        e = min(pins)
        out.append(f"it attacks the {KINDS[after.pieces[e][1]]} on {e}")
    return out


def purposes(fen, ply, quiet=True, said=""):
    """What a quiet move does, from the rules board (the definitions are the checker's own): a pawn
    move challenges a defended pawn, keeps an enemy piece out of a square, pushes a passed pawn or
    frees a bishop, rook or queen; a rook or queen goes to an open or half-open file. `quiet` is
    False when the move already takes or attacks something: then the file is not worth a clause."""
    if not fen:
        return []
    before, after = Board(fen), Board(ply["fen_after"])
    us, them = before.turn, "b" if before.turn == "w" else "w"
    src, dst = ply["uci"][:2], ply["uci"][2:4]
    kind = before.pieces[src][1]
    out = supports(before, after, dst, said)
    if kind == "P":
        hit = [
            ("pawn", t)
            for t in sorted(after.attacks_from(dst))
            if after.pieces.get(t) == (them, "P") and after.defended(t)
        ]
        if hit:
            out.append(f"it challenges {listing(hit)}")
        own_pawns = [sq for sq, p in before.pieces.items() if p == (us, "P")]
        covered = {t for sq in own_pawns for t in before.attacks_from(sq)}
        options = [
            (-VALUES[KINDS[p[1]]], t, sq)
            for t in sorted(after.attacks_from(dst) - covered)
            for sq, p in before.pieces.items()
            if p[0] == them and p[1] in "NBQ" and kept_out(before, after, dst, sq, t)
        ]
        if options:
            _, t, sq = min(options)
            out.append(f"it keeps the {KINDS[before.pieces[sq][1]]} on {sq} out of {t}")
        if not ply["capture"] and passed_pawn(after, dst):
            out.append("it pushes the passed pawn")
    if quiet and kind in "RQ" and src[0] != dst[0] and (state := file_state(after, dst[0], us)):
        out.append(f"it puts the {KINDS[kind]} on the {state} {dst[0]}-file")
    if kind == "P":
        gains = [
            (-freed(before, after, sq), sq)
            for sq, p in before.pieces.items()
            if p[0] == us and p[1] in "BRQ" and sq != src and after.pieces.get(sq) == p
        ]
        gains = [g for g in gains if -g[0] >= FREES_AT_LEAST]
        if gains:
            sq = min(gains)[1]
            out.append(f"it frees the {KINDS[before.pieces[sq][1]]} on {sq}")
    return out


def reasons(ply, fen=None):
    """Up to two clauses on what a move does, each in a form the checker reads after the move.
    `fen`, the position before the move, adds the quiet-move purposes."""
    out = escape(fen, ply)
    if first := takes(ply):
        out.append(first)
    if hit := targets(ply, king=not ply["check"]):
        out.append(f"it attacks {listing(hit)}")
    for u in ply["uncovers"][:1]:
        if strong_uncover(u):
            by = piece(ply["color"], u["by_piece"], u["by"])
            out.append(f"the {by} now attacks the {u['piece']} on {u['square']}")
    for s in ply["saves"][:1]:
        if s["square"] == ply["from"] and ply["capture"]:
            continue  # "it takes ..." already says the piece left its square
        if s["square"] == ply["from"]:
            out.append(f"it moves the {s['piece']} out of attack")
        else:
            out.append(f"it defends the {s['piece']} on {s['square']}")
    out += purposes(fen, ply, quiet=not out, said=" ".join(out))
    if out and " the check from " in out[0]:
        named = out[0].rsplit(" on ", 1)[1]
        if any(f"on {named}" in c for c in out[1:2]):  # the next clause names the checker: say it once
            out[0] = out[0].split(" from ")[0]
    if not ply["castle"] and (ply["piece"], ply["from"].replace("8", "1")) in HOME:
        out.append(f"it develops the {ply['piece']}")
    return out[:2]


def joined(clauses):
    """ "it takes the pawn on e5 and attacks the bishop on f4": later clauses that start with "it"
    share the first one's subject; a clause with its own subject keeps it."""
    if not clauses:
        return ""
    out = clauses[0]
    for c in clauses[1:]:
        out += f" and {c[3:]}" if c.startswith("it ") else f", and {c}"
    return out


def first_occurrence(plies, i):
    """True when ply `i`'s SAN is the first with that text, so "After <SAN>," names it."""
    san = plies[i]["san"].rstrip("+#")
    return all(p["san"].rstrip("+#") != san for p in plies[:i])


def punishment(plies, balance):
    """How a tempting line goes wrong: (sentences, the reply they are said after), from the first
    reply that does something. A reply whose SAN came earlier in the line is not named, since
    "After <SAN>," would point at the earlier move."""
    for i in range(1, min(4, len(plies)), 2):  # the opponent's replies
        ply = plies[i]
        if not first_occurrence(plies, i):
            return [], None
        name = piece(ply["color"], ply["piece"], ply["to"])
        lead = f"After {ply['san']},"
        if ply["checkmate"]:
            return [f"{lead} it is checkmate."], ply
        if ply["fork"]:
            return [f"{lead} a fork: the {name} attacks {listing(targets(ply))}."], ply
        if ply["uncovers"] and strong_uncover(ply["uncovers"][0]):
            u = ply["uncovers"][0]
            by = piece(ply["color"], u["by_piece"], u["by"])
            return [f"{lead} a discovered attack: the {by} attacks the {u['piece']} on {u['square']}."], ply
        if ply["capture"]:
            sign = 1 if plies[0]["color"] == "white" else -1
            if ply["balance"] * sign >= balance * sign:  # the tempted side is no worse off: no punishment
                continue
            return [f"{lead} {gained(plies[: i + 1], ply['balance'])}."], ply
        if hit := targets(ply):
            return [f"{lead} the {name} attacks {listing(hit)}."], ply
    return [], None


# --- the explanation --------------------------------------------------------------------------


def position_notes(facts):
    """Loose pieces (the opponent's first, grouped by kind) and pins in the position as it stands."""
    by_square = {p["square"]: p for p in facts["pieces"]}
    us = facts["turn"]
    notes = []
    loose = [p for p in facts["pieces"] if p["hanging"]]
    loose.sort(key=lambda p: (p["color"] == us, -VALUES[p["piece"]], p["square"]))
    groups = {}
    for p in loose:
        attacker = min((by_square[s] for s in p["attackers"]), key=lambda a: (VALUES[a["piece"]] or 100, a["square"]))
        groups.setdefault((p["color"], p["piece"]), []).append((p["square"], attacker["square"]))
    for (color, kind), found in groups.items():
        at = [sq for sq, _ in found]
        what = f"The {color} {kind} on {at[0]} is" if len(at) == 1 else f"The {color} {kind}s on {and_list(at)} are"
        attackers = {a for _, a in found}
        by = ""
        if len(attackers) == 1:
            a = by_square[attackers.pop()]
            by = f" (attacked by the {piece(a['color'], a['piece'], a['square'])})"
        notes.append(f"{what} hanging{by}.")
    for p in facts["pieces"]:
        if p["pinned_by"]:
            pinner = by_square[p["pinned_by"]]
            notes.append(
                f"The {piece(p['color'], p['piece'], p['square'])} is pinned by the "
                f"{piece(pinner['color'], pinner['piece'], pinner['square'])}."
            )
    return notes[:MAX_NOTES]


def line_mate(plies):
    """A line that ends in checkmate as a mate score for the side to move: N when it mates in N,
    -N when it is mated in N; None for any other line."""
    if not plies or not plies[-1]["checkmate"]:
        return None
    n = len(plies)
    return (n + 1) // 2 if n % 2 else -(n // 2)


def cost(ranked, trap_index, tempting, mate=None):
    """What the tempting move gives up, in the panel's own numbers: "it costs 3.9", "it misses
    the mate", "it allows mate in 2". `mate` is the tempting line's own mate (`line_mate`), for a
    line scored outside the top lines, whose score is capped and carries no mate."""
    best = ranked[0]
    if trap_index < len(ranked):
        trap = ranked[trap_index]
        cp, mate = trap.get("cp"), trap.get("mate")
    else:
        cp = tempting.get("played_cp")
        if cp is None:
            cp = (best.get("cp") or 0) - tempting["cpl"]
    if mate is not None and mate < 0:
        return f"it allows mate in {-mate}"
    if (best.get("mate") or 0) > 0 and not (mate and mate > 0):
        return "it misses the mate"
    lost = value(best.get("cp"), best.get("mate")) - value(cp, mate)
    if lost <= 0:
        lost = tempting["cpl"] / 100
    return f"it costs {lost:.1f}"


def engine_lines(engine):
    return engine.get("lines") or [engine["best"]]


def write(facts, engine, fen=None):
    """The engine panel and the explanation: {"panel": [rows], "paragraphs": [[sentences]], "depth"}.

    `engine`: {"depth", "lines": [{"cp", "mate"}, ...] (or just "best"), "tempting": {"cpl",
    "played_cp", "pv"} or None}. `facts["lines"]` holds the engine's lines in order, then the
    tempting line when there is one and it is not already one of them (`tempting["pv"]` is its
    index when it is)."""
    if not facts.get("ok"):
        raise ValueError(f"position-facts refused the position: {facts.get('error')}")
    side = facts["turn"]
    ranked = engine_lines(engine)
    lines = facts["lines"]
    if not lines or not lines[0]["plies"]:
        raise ValueError("no best line")
    for line in lines:
        if line["error"]:
            raise ValueError(f"an engine line broke: {line['error']}")
    if len(lines) < len(ranked) or not all(line["plies"] for line in lines[: len(ranked)]):
        raise ValueError(f"{len(ranked)} engine lines but facts for fewer")

    tempting = engine.get("tempting")
    trap_index = None
    if tempting:
        trap_index = tempting.get("pv")
        if trap_index is None and len(lines) > len(ranked) and lines[len(ranked)]["plies"]:
            trap_index = len(ranked)

    panel = []
    for i, line in enumerate(ranked):
        moves = [p["san"] for p in printed(lines[i])]
        score = panel_score(line.get("cp"), line.get("mate"), side)
        panel.append({"score": score, "moves": moves, "tempting": i == trap_index})
    if trap_index is not None and trap_index >= len(ranked):
        played = tempting.get("played_cp")
        if played is None:
            played = (ranked[0].get("cp") or 0) - tempting["cpl"]
        moves = [p["san"] for p in printed(lines[trap_index])]
        mate = line_mate(lines[trap_index]["plies"])
        panel.append({"score": panel_score(played, mate, side), "moves": moves, "tempting": True})

    opening = [status(facts["balance"], ranked, side), *position_notes(facts)]
    if facts["checkers"]:
        opening.insert(0, f"{side.capitalize()} is in check.")

    best_plies = printed(lines[0])
    first = best_plies[0]
    sans = [lines[i]["plies"][0]["san"] for i in range(len(ranked))]
    label, others = verdict(ranked, sans)
    if first["checkmate"]:
        move = [f"{first['san']} is checkmate."]
    else:
        why = joined(reasons(first, fen))
        move = [f"{first['san']} is {label}: {why}." if why else f"{first['san']} is {label}."]
        end = best_plies[-1]
        moved = end["balance"] not in (first["balance"], facts["balance"])  # not where it started
        if moved and not end["checkmate"] and quiet(end):
            move.append(f"At the end of its line, {gained(best_plies, end['balance'])}.")
        if others:
            move.append(others)
    paragraphs = [opening, move]

    if trap_index is not None:
        plies = printed(lines[trap_index])
        t = plies[0]
        mate = line_mate(lines[trap_index]["plies"]) if trap_index >= len(ranked) else None
        lost = cost(ranked, trap_index, tempting, mate)
        if t["capture"] and first["capture"] and t["captured_at"] == first["captured_at"]:
            trap = [f"{t['san']} also takes the {t['capture']} on {t['captured_at']}, but {lost}."]
        else:
            trap = [f"{t['san']} looks tempting: {takes(t) or 'it looks active'}, but {lost}."]
        tactic, at = punishment(plies, facts["balance"])
        trap += tactic
        end = plies[-1]
        traded = at is not None and " has won " in tactic[0]  # the punishment already says the material
        if not (traded or end["checkmate"] or (at and at["checkmate"])) and quiet(end):
            if end["balance"] != (at["balance"] if at else facts["balance"]):
                trap.append(f"At the end of the line, {gained(plies, end['balance'])}.")
        paragraphs.append(trap)
    return {"panel": panel, "paragraphs": paragraphs, "depth": engine.get("depth")}


def panel_text(written):
    depth = written.get("depth")
    head = f"{ENGINE}, depth {depth}." if depth else f"{ENGINE}."
    rows = [f"{r['score']} {' '.join(r['moves'])}" + (" (tempting)" if r["tempting"] else "") for r in written["panel"]]
    return "\n".join([f"{head} Scores in pawns, + favours White.", *rows])


def prose(written):
    return "\n\n".join(" ".join(p) for p in written["paragraphs"])


def text(written):
    """The whole explanation as checked and as a model would learn it: the panel, then the prose."""
    return f"{panel_text(written)}\n\n{prose(written)}"
