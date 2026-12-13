"""The code-written coach: plain sentences built only from rules facts and Stockfish's lines.

Input is one `knightlm position-facts` reply for a position whose `lines` are, in order, the
engine's best line and (optionally) a tempting move followed by the engine's refutation, plus
the engine's verdicts. Output is a short explanation. Nothing here judges a move: which move is
best and how bad the tempting one is come from Stockfish; what each move does comes from the
rules facts. Every sentence is written in a form `model.eval.explain` can check, so the writer's
own text is held to the same claim checker as a model's (stage 1 of docs/model/one-model.md).
"""

VALUES = {"pawn": 1, "knight": 3, "bishop": 3, "rook": 5, "queen": 9, "king": 0}
LINE_PLIES = 8  # a printed line stops here, unless the last move printed captures or checks
LINE_PLIES_MAX = 12
MAX_NOTES = 3


def other(color):
    return "black" if color == "white" else "white"


def piece(color, kind, square):
    return f"{color} {kind} on {square}"


def material(balance):
    """White's material minus Black's, in points, as a sentence fragment the checker reads."""
    if balance == 0:
        return "material is level"
    leader = "White" if balance > 0 else "Black"
    n = abs(balance)
    return f"{leader} is up a pawn" if n == 1 else f"{leader} is up {n} points"


def capitalise(text):
    return text[:1].upper() + text[1:]


def verdict(engine, side):
    depth = engine.get("depth")
    by = f"Stockfish (depth {depth})" if depth else "Stockfish"
    mate = engine["best"].get("mate")
    if mate:
        if mate > 0:
            return f"{by} finds mate in {mate} for {side.capitalize()}."
        return f"{by} finds that {other(side).capitalize()} mates in {-mate}."
    cp = engine["best"].get("cp") or 0
    return f"{by} scores it {cp / 100:+.1f} for {side.capitalize()}, in pawns."


def printed(line):
    """The plies of a line worth printing: up to LINE_PLIES, then on to a quiet move."""
    plies = line["plies"]
    n = min(len(plies), LINE_PLIES)
    while n < min(len(plies), LINE_PLIES_MAX) and (plies[n - 1]["capture"] or plies[n - 1]["check"]):
        n += 1
    return plies[:n]


def first_occurrence(plies, i):
    """True when ply `i`'s SAN is the first with that text, so "After <SAN>," names it."""
    san = plies[i]["san"].rstrip("+#")
    return all(p["san"].rstrip("+#") != san for p in plies[:i])


def targets(ply):
    """What a move newly threatens: its fork if any, else attacked pieces that are loose or worth more."""
    color = other(ply["color"])
    if ply["fork"]:
        chosen = ply["fork"]
    else:
        chosen = [
            t
            for t in ply["attacks"]
            if t["piece"] != "king" and (not t["defended"] or VALUES[t["piece"]] > VALUES[ply["piece"]])
        ]
    return [piece(color, t["piece"], t["square"]) for t in chosen[:3]]


def listing(items):
    items = [f"the {i}" for i in items]
    return items[0] if len(items) == 1 else ", ".join(items[:-1]) + " and " + items[-1]


def ply_sentences(plies, i):
    """What ply `i` of a printed line sets up, said on the board after it."""
    if not first_occurrence(plies, i):
        return []
    ply, out = plies[i], []
    lead = f"After {ply['san']},"
    if ply["checkmate"]:
        return [f"{lead} it is checkmate."]
    hit = targets(ply)
    if hit:
        mover = piece(ply["color"], ply["piece"], ply["to"])
        out.append(f"{lead} the {mover} attacks {listing(hit)}.")
    for u in ply["uncovers"][:1]:
        if u["piece"] == "king" or not u["defended"] or VALUES[u["piece"]] > VALUES[u["by_piece"]]:
            by = piece(ply["color"], u["by_piece"], u["by"])
            out.append(f"{lead} the {by} attacks the {piece(other(ply['color']), u['piece'], u['square'])}.")
    for h in ply["hangs"][:1]:
        out.append(f"{lead} the {piece(ply['color'], h['piece'], h['square'])} is hanging.")
    return out


def line_sentences(line):
    plies = printed(line)
    out = [f"Line: {' '.join(p['san'] for p in plies)}."]
    return plies, out


def end_sentence(plies):
    if plies[-1]["checkmate"]:
        return []
    return [f"At the end of the line, {material(plies[-1]['balance'])}."]


def position_notes(facts):
    """Loose pieces (the opponent's first) and pins in the position as it stands."""
    by_square = {p["square"]: p for p in facts["pieces"]}
    us = facts["turn"]
    notes = []
    loose = [p for p in facts["pieces"] if p["hanging"]]
    loose.sort(key=lambda p: (p["color"] == us, -VALUES[p["piece"]], p["square"]))
    for p in loose:
        attacker = min((by_square[s] for s in p["attackers"]), key=lambda a: (VALUES[a["piece"]] or 100, a["square"]))
        target = piece(p["color"], p["piece"], p["square"])
        notes.append(
            [
                f"The {piece(attacker['color'], attacker['piece'], attacker['square'])} attacks the {target}.",
                f"The {target} is hanging.",
            ]
        )
    for p in facts["pieces"]:
        if p["pinned_by"]:
            pinner = by_square[p["pinned_by"]]
            notes.append(
                [
                    f"The {piece(p['color'], p['piece'], p['square'])} is pinned to its king by the "
                    f"{piece(pinner['color'], pinner['piece'], pinner['square'])}."
                ]
            )
    return [s for note in notes[:MAX_NOTES] for s in note]


def write(facts, engine):
    """The explanation, as a list of paragraphs (each a list of sentences).

    `engine`: {"depth", "best": {"cp", "mate"}, "tempting": {"cpl"} or None}; `facts["lines"]`
    holds the best line, then the tempting line when `engine["tempting"]` is set."""
    if not facts.get("ok"):
        raise ValueError(f"position-facts refused the position: {facts.get('error')}")
    side = facts["turn"]
    lines = facts["lines"]
    if not lines or not lines[0]["plies"]:
        raise ValueError("no best line")
    for line in lines:
        if line["error"]:
            raise ValueError(f"an engine line broke: {line['error']}")

    opening = [f"{capitalise(material(facts['balance']))}.", *position_notes(facts)]
    if facts["checkers"]:
        opening.insert(0, f"{side.capitalize()} is in check.")

    best_plies, best = line_sentences(lines[0])
    first = best_plies[0]
    move = [f"The best move for {side.capitalize()} is {first['san']}.", verdict(engine, side)]
    if first["capture"]:
        move.append(f"It takes the {piece(other(side), first['capture'], first['captured_at'])}.")
    move += best
    for i in range(min(2, len(best_plies))):
        move += ply_sentences(best_plies, i)
    move += end_sentence(best_plies)
    paragraphs = [opening, move]

    tempting = engine.get("tempting")
    if tempting and len(lines) > 1 and lines[1]["plies"]:
        plies, said = line_sentences(lines[1])
        t = plies[0]
        if t["capture"]:
            why = f"it takes the {piece(other(side), t['capture'], t['captured_at'])}"
        elif t["check"]:
            why = "it gives check"
        else:
            why = "it looks active"
        trap = [
            f"{t['san']} is tempting, because {why}.",
            f"Stockfish rates it {tempting['cpl'] / 100:.1f} pawns worse than {first['san']}.",
            *said,
        ]
        for i in range(min(3, len(plies))):
            trap += ply_sentences(plies, i)
            if i == 1 and plies[1]["capture"] and first_occurrence(plies, 1) and not plies[1]["checkmate"]:
                trap.append(f"After {plies[1]['san']}, {material(plies[1]['balance'])}.")
        trap += end_sentence(plies)
        paragraphs.append(trap)
    return paragraphs


def text(paragraphs):
    return "\n\n".join(" ".join(p) for p in paragraphs)
