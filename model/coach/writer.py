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


def capitalise(text):
    return text[:1].upper() + text[1:]


def listing(items):
    items = [f"the {i}" for i in items]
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
    """How the side to move stands, from the best line's score."""
    best = ranked[0]
    us, them = side.capitalize(), other(side).capitalize()
    if best.get("mate"):
        n = best["mate"]
        return f"{us} mates in {n}" if n > 0 else f"{them} mates in {-n}, whatever {us} plays"
    v = value(best.get("cp"), None)
    if v >= WIN:
        return f"{us} is winning"
    if v >= 1.5:
        return f"{us} is clearly better"
    if v >= 0.5:
        return f"{us} is slightly better"
    if v > -0.5:
        return "the position is about even"
    if v > -1.5:
        return f"{us} is slightly worse"
    if v > -WIN:
        return f"even the best line leaves {us} clearly worse"
    return f"even the best line loses for {us}"


def breadth(ranked, sans):
    """One sentence on how many moves are good, from the top lines' scores, or None."""
    if len(ranked) < 2:
        return None
    vals = [value(line.get("cp"), line.get("mate")) for line in ranked]
    if vals[0] == MATE and vals[1] < MATE:
        return "It is the only move that mates."
    if MATE in (abs(vals[0]), abs(vals[1])):
        return None
    if vals[1] >= WIN:  # the next best wins too: a bigger margin is no reason to call it the only move
        also = [san for san, v in zip(sans[1:], vals[1:], strict=True) if v >= WIN]
        return f"{' and '.join(also[:2])} {'also win' if len(also) > 1 else 'also wins'}."
    if vals[0] - vals[1] >= ONLY_MOVE and vals[0] > -WIN:
        return f"It is the only good move: {sans[1]}, the next best, is {vals[0] - vals[1]:.1f} worse."
    close = [san for san, v in zip(sans[1:], vals[1:], strict=True) if vals[0] - v <= AS_GOOD]
    if len(close) >= 2:
        return f"{close[0]} and {close[1]} are about as good."
    if close:
        return f"{close[0]} is about as good."
    return None


# --- what a move does -------------------------------------------------------------------------


def targets(ply, king=True):
    """What a move newly threatens: its fork if any, else attacked pieces that are loose or worth more.
    `king=False` leaves the king out, for a move whose check is already said."""
    color = other(ply["color"])
    if ply["fork"]:
        chosen = [t for t in ply["fork"] if king or t["piece"] != "king"]
    else:
        chosen = [
            t
            for t in ply["attacks"]
            if t["piece"] != "king" and (not t["defended"] or VALUES[t["piece"]] > VALUES[ply["piece"]])
        ]
    return [piece(color, t["piece"], t["square"]) for t in chosen[:3]]


def strong_uncover(u):
    """A discovered attack worth naming: on the king, on a piece worth more than the attacker, or on
    a loose piece (not a pawn)."""
    if u["piece"] == "king" or VALUES[u["piece"]] > VALUES[u["by_piece"]]:
        return True
    return not u["defended"] and u["piece"] != "pawn"


def takes(ply):
    """ "it takes the black pawn on f7 with check", "it gives check", or None."""
    if ply["capture"]:
        out = f"it takes the {piece(other(ply['color']), ply['capture'], ply['captured_at'])}"
        return out + " with check" if ply["check"] else out
    return "it gives check" if ply["check"] else None


def reasons(ply):
    """Up to two clauses on what a move does, each in a form the checker reads after the move."""
    out = []
    if first := takes(ply):
        out.append(first)
    if hit := targets(ply, king=not ply["check"]):
        out.append(f"it attacks {listing(hit)}")
    for u in ply["uncovers"][:1]:
        if strong_uncover(u):
            by = piece(ply["color"], u["by_piece"], u["by"])
            out.append(f"the {by} now attacks the {piece(other(ply['color']), u['piece'], u['square'])}")
    for s in ply["saves"][:1]:
        if s["square"] == ply["from"] and ply["capture"]:
            continue  # "it takes ..." already says the piece left its square
        if s["square"] == ply["from"]:
            out.append(f"it moves the {s['piece']} out of attack")
        else:
            out.append(f"it defends the {piece(ply['color'], s['piece'], s['square'])}")
    if ply["castle"]:
        out.append("it castles")
    elif (ply["piece"], ply["from"].replace("8", "1")) in HOME:
        out.append(f"it develops the {ply['piece']}")
    return out[:2]


def first_occurrence(plies, i):
    """True when ply `i`'s SAN is the first with that text, so "After <SAN>," names it."""
    san = plies[i]["san"].rstrip("+#")
    return all(p["san"].rstrip("+#") != san for p in plies[:i])


def punishment(plies):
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
            target = piece(other(ply["color"]), u["piece"], u["square"])
            return [f"{lead} a discovered attack: the {by} attacks the {target}."], ply
        if ply["capture"]:
            return [f"{lead} {material(ply['balance'])}."], ply
        if hit := targets(ply):
            return [f"{lead} the {name} attacks {listing(hit)}."], ply
    return [], None


# --- the explanation --------------------------------------------------------------------------


def position_notes(facts):
    """Loose pieces (the opponent's first) and pins in the position as it stands, one sentence each."""
    by_square = {p["square"]: p for p in facts["pieces"]}
    us = facts["turn"]
    notes = []
    loose = [p for p in facts["pieces"] if p["hanging"]]
    loose.sort(key=lambda p: (p["color"] == us, -VALUES[p["piece"]], p["square"]))
    for p in loose:
        attacker = min((by_square[s] for s in p["attackers"]), key=lambda a: (VALUES[a["piece"]] or 100, a["square"]))
        notes.append(
            f"The {piece(p['color'], p['piece'], p['square'])} is hanging "
            f"(attacked by the {piece(attacker['color'], attacker['piece'], attacker['square'])})."
        )
    for p in facts["pieces"]:
        if p["pinned_by"]:
            pinner = by_square[p["pinned_by"]]
            notes.append(
                f"The {piece(p['color'], p['piece'], p['square'])} is pinned by the "
                f"{piece(pinner['color'], pinner['piece'], pinner['square'])}."
            )
    return notes[:MAX_NOTES]


def cost(ranked, trap_index, tempting):
    """What the tempting move gives up, in the panel's own numbers: "it costs 3.9", "it misses
    the mate", "it allows mate in 2"."""
    best = ranked[0]
    if trap_index < len(ranked):
        trap = ranked[trap_index]
        cp, mate = trap.get("cp"), trap.get("mate")
    else:
        cp, mate = tempting.get("played_cp"), None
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


def write(facts, engine):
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
        panel.append({"score": panel_score(played, None, side), "moves": moves, "tempting": True})

    stands = standing(ranked, side)
    if facts["balance"] == 0:
        status = f"Equal material; {stands}."
    else:
        held = material(facts["balance"])
        subject = held.split(" is ")[0] + " is "
        status = f"{held} and {stands[len(subject) :]}." if stands.startswith(subject) else f"{held}; {stands}."
    opening = [status, *position_notes(facts)]
    if facts["checkers"]:
        opening.insert(0, f"{side.capitalize()} is in check.")

    best_plies = printed(lines[0])
    first = best_plies[0]
    if first["checkmate"]:
        move = [f"{first['san']} is best: it is checkmate."]
    else:
        why = reasons(first)
        move = [f"{first['san']} is best: {', and '.join(why)}." if why else f"{first['san']} is best."]
        end = best_plies[-1]
        if end["balance"] != facts["balance"] and not end["checkmate"] and quiet(end):
            move.append(f"At the end of its line, {material(best_plies[-1]['balance'])}.")
    sans = [lines[i]["plies"][0]["san"] for i in range(len(ranked))]
    if more := breadth(ranked, sans):
        move.append(more)
    paragraphs = [opening, move]

    if trap_index is not None:
        plies = printed(lines[trap_index])
        t = plies[0]
        why = takes(t) or "it looks active"
        trap = [f"{t['san']} looks tempting: {why}, but {cost(ranked, trap_index, tempting)}."]
        tactic, at = punishment(plies)
        trap += tactic
        end = plies[-1]
        if not (end["checkmate"] or (at and at["checkmate"])) and quiet(end):
            if end["balance"] != (at["balance"] if at else facts["balance"]):
                trap.append(f"At the end of the line, {material(end['balance'])}.")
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
