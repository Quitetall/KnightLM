"""Stage 1's test: does the code-written coach help, on top of the engine lines? (docs/one-model.md)

    python -m model.coach.compare pick --pgn GAMES.pgn.zst --out positions.jsonl [--per-phase 20,20,20] [--seed 7]
    python -m model.coach.build --positions positions.jsonl --out built.jsonl --depth 18
    python -m model.coach.compare page --built built.jsonl --out DIR [--count 17,17,16]
    python -m model.coach.compare tally --votes votes.jsonl --versions DIR/versions.json [--positions 50]

`pick` takes positions from real games: one per game, spread over openings, middlegames and
endgames by the stage 2 phase rule (`model.corpus.lichess_evals.phase_of`). `page` writes
`index.html`: for each position the board, the engine panel (the top lines with their scores, as
chess sites show them) and the coach's explanation under it, with "Helps" / "Doesn't help" and a
notes box. Every move in the lines and the explanation is a button that shows the board after it. `tally` counts the verdicts and lists the notes. The gate: "helps" in at least 30 of 50.
"""

import argparse
import hashlib
import json
import random
import re
import subprocess
import sys
from pathlib import Path

from model import tools
from model.corpus.lichess_evals import phase_of
from model.eval.explain import Board, bare, line_token, resolve

PHASES = ("opening", "middlegame", "endgame")
TEMPLATE = Path(__file__).with_name("compare_page.html")
GATE = 30
MOVE_NUMBER = re.compile(r"^\d+\.+$")
RE_SUBJECT = re.compile(r"^(\S+?)\s+(?:is|looks|also)\b")  # "h3 is best: ...", as the writer begins a move's paragraph
RE_AFTER = re.compile(r"\bafter\s+((?:\d+\.+)?[^\s,.]+(?:\s+(?:\d+\.+)?[^\s,.]+){0,15}?)\s*,", re.I)
RE_LINE_END = re.compile(r"\bat the end of the line\b", re.I)
RESULTS = {"1-0", "0-1", "1/2-1/2", "*"}


# --- pick -------------------------------------------------------------------------------------


def read_games(path):
    text = subprocess.run(["zstd", "-dcq", str(path)], capture_output=True, text=True, check=True, timeout=120).stdout
    games, headers, moves = [], {}, []
    for line in text.splitlines() + ["[Event end]"]:
        if line.startswith("["):
            if moves:
                games.append((headers, moves))
                headers, moves = {}, []
            m = re.match(r'\[(\w+) "(.*)"\]', line)
            if m:
                headers[m.group(1)] = m.group(2)
        elif line.strip():
            moves.extend(line.split())
    return games


def sans_of(tokens):
    text = re.sub(r"\{[^}]*\}", " ", " ".join(tokens))
    while "(" in text:
        text = re.sub(r"\([^()]*\)", " ", text)
    out = []
    for token in text.split():
        if MOVE_NUMBER.match(token) or token in RESULTS or token.startswith("$"):
            continue
        token = re.sub(r"^\d+\.+", "", token).rstrip("!?")
        if token:
            out.append(token)
    return out


def replay(binary, games):
    payload = "".join(json.dumps({"id": gid, "sans": sans}) + "\n" for gid, sans in games)
    done = subprocess.run(
        [str(binary), "replay-lines"], input=payload, capture_output=True, text=True, timeout=600, check=False
    )
    if done.returncode != 0:
        raise RuntimeError(f"replay-lines failed: {done.stderr.strip()[:300]}")
    return [json.loads(line) for line in done.stdout.splitlines() if line.strip()]


def pick(games, per_phase, seed, min_ply=10):
    """{phase: [positions]}: at most one position per game, games never shared across phases."""
    rng = random.Random(seed)
    by_phase = {phase: {} for phase in PHASES}
    for game in games:
        if not game.get("ok"):
            continue
        for ply, fen in enumerate(game["fens"], start=1):
            if ply < min_ply or ply == len(game["fens"]):
                continue
            if not Board(fen).legal_moves():
                continue
            by_phase[phase_of(fen.split()[0])].setdefault(game["id"], []).append((ply, fen))
    used, out = set(), {}
    wanted = dict(zip(PHASES, per_phase, strict=True))
    # The phase with the fewest candidate games picks first, so a scarce phase is not starved.
    for phase in sorted(PHASES, key=lambda ph: (len(by_phase[ph]), PHASES.index(ph))):
        want = wanted[phase]
        ids = sorted(by_phase[phase])
        rng.shuffle(ids)
        chosen = []
        for gid in ids:
            if len(chosen) == want:
                break
            if gid in used:
                continue
            ply, fen = rng.choice(by_phase[phase][gid])
            used.add(gid)
            chosen.append({"id": f"{phase}-{len(chosen) + 1:02d}", "fen": fen, "phase": phase, "game": gid, "ply": ply})
        out[phase] = chosen
    return {phase: out[phase] for phase in PHASES}


def cmd_pick(args):
    binary = tools.find_knightlm(args.knightlm_bin)
    games = []
    for headers, tokens in read_games(args.pgn):
        elo = [headers.get("WhiteElo", "?"), headers.get("BlackElo", "?")]
        if not all(e.isdigit() and int(e) >= args.min_elo for e in elo):
            continue
        sans = sans_of(tokens)
        if len(sans) >= 2 * args.min_ply:
            games.append((headers.get("Site", f"game-{len(games)}"), sans))
    picked = pick(replay(binary, games), args.per_phase, args.seed, args.min_ply)
    with args.out.open("w") as stream:
        for phase in PHASES:
            for row in picked[phase]:
                stream.write(json.dumps(row) + "\n")
    print({phase: len(rows) for phase, rows in picked.items()}, file=sys.stderr)
    return 0 if all(len(picked[p]) == n for p, n in zip(PHASES, args.per_phase, strict=True)) else 1


# --- page -------------------------------------------------------------------------------------


def choose(built, counts):
    """The first `counts` written positions of each phase, in file order."""
    out = []
    for phase, want in zip(PHASES, counts, strict=True):
        rows = [r for r in built if r.get("status") == "ok" and r["id"].startswith(phase)]
        if len(rows) < want:
            raise SystemExit(f"only {len(rows)} written {phase} positions, {want} wanted")
        out += rows[:want]
    return out


def placement(board):
    """The first FEN field of a board."""
    rows = []
    for rank in "87654321":
        row, empty = "", 0
        for file in "abcdefgh":
            piece = board.pieces.get(file + rank)
            if piece is None:
                empty += 1
                continue
            row += (str(empty) if empty else "") + (piece[1] if piece[0] == "w" else piece[1].lower())
            empty = 0
        rows.append(row + (str(empty) if empty else ""))
    return "/".join(rows)


def steps(fen, moves):
    """The board after each move of a line: [{san, board, from, to}], up to the first move that is not legal."""
    board, out = Board(fen), []
    for move in moves:
        token = line_token(move)
        found = resolve(board, board.legal_moves(), token) if token else []
        if len(found) != 1:
            break
        board = board.after(found[0])
        out.append({"san": bare(move), "board": placement(board), "from": found[0][:2], "to": found[0][2:4]})
    return out


def find(lines, current, sans):
    """(line, first ply) of the moves `sans` played in a row: the line the text is about first, then the others."""
    order = ([current] if current is not None else []) + [i for i in range(len(lines)) if i != current]
    for i in order:
        names = [s["san"] for s in lines[i]]
        for at in range(len(names) - len(sans) + 1):
            if names[at : at + len(sans)] == sans:
                return i, at
    return None


def links(fen, panel, prose):
    """The lines a page can step through, and where the explanation names their moves.

    Returns (lines, spans): lines[i] is `steps` of panel row i, and after those, one per move the
    text names that starts no row. spans holds one list per paragraph of [start, end, line, ply]:
    the paragraph's first move, each move of "after X Y,", read in the line the paragraph is about
    as the checker reads it, and "At the end of the line", the last board of that line."""
    lines = [steps(fen, row["moves"]) for row in panel]
    spans = []
    for text in prose.split("\n\n"):
        found, current = [], None
        if (m := RE_SUBJECT.match(text)) and (first := steps(fen, [m.group(1)])):
            san = first[0]["san"]
            current = next((i for i, ln in enumerate(lines) if ln and ln[0]["san"] == san), None)
            if current is None:
                lines.append(first)
                current = len(lines) - 1
            found.append([m.start(1), m.end(1), current, 0])
        marks = sorted(
            [(m.start(), "after", m) for m in RE_AFTER.finditer(text)]
            + [(m.start(), "end", m) for m in RE_LINE_END.finditer(text)],
            key=lambda x: x[0],
        )
        for _, kind, m in marks:
            if kind == "end":
                if current is not None and lines[current]:
                    found.append([m.start(), m.end(), current, len(lines[current]) - 1])
                continue
            words = [w for w in re.finditer(r"\S+", m.group(1)) if not MOVE_NUMBER.match(w.group())]
            at = find(lines, current, [bare(w.group()) for w in words])
            if at is None:
                continue
            current, ply = at
            start = m.start(1)
            found += [[start + w.start(), start + w.end(), current, ply + k] for k, w in enumerate(words)]
        spans.append(found)
    return lines, spans


def version(record):
    """A short hash of what the reader sees: a verdict counts only for the wording it was given to."""
    seen = json.dumps([record["panel"], record["prose"]], ensure_ascii=False, sort_keys=True)
    return hashlib.sha1(seen.encode()).hexdigest()[:12]


def item(record):
    side = record["fen"].split()[1]
    lines, spans = links(record["fen"], record["panel"], record["prose"])
    return {
        "version": version(record),
        "id": record["id"],
        "fen": record["fen"],
        "side": "White" if side == "w" else "Black",
        "depth": record["engine"]["depth"],
        "panel": record["panel"],
        "prose": record["prose"],
        "lines": lines,
        "links": spans,
    }


def cmd_page(args):
    built = [json.loads(line) for line in args.built.read_text().splitlines() if line.strip()]
    rows = choose(built, args.count)
    items = [item(r) for r in rows]
    claims = sum(r["check"]["checkable_total"] for r in rows)
    failed = sum(r["check"]["failed_total"] for r in rows)
    args.out.mkdir(parents=True, exist_ok=True)
    data = json.dumps(items, ensure_ascii=False).replace("<", "\\u003c")
    (args.out / "index.html").write_text(TEMPLATE.read_text().replace("/*ITEMS*/[]", data))
    versions = {i["id"]: i["version"] for i in items}
    (args.out / "versions.json").write_text(json.dumps(versions, indent=2) + "\n")
    print(f"{len(items)} positions; {claims} checkable claims, {failed} failed", file=sys.stderr)
    return 1 if failed else 0


# --- tally ------------------------------------------------------------------------------------


def tally(votes, positions, versions=None):
    """Votes are {id, verdict: helps|no|null, note, version}. With `versions` (the page's
    versions.json), a verdict given to an earlier wording counts as stale, not as an answer.
    Returns the counts, the notes and whether the gate passed."""
    out = {"helps": 0, "no": 0, "stale": 0}
    answered, notes = set(), {}
    for v in votes:
        current = versions is None or v.get("version") == versions.get(v["id"])
        if v.get("verdict") in ("helps", "no"):
            if current:
                out[v["verdict"]] += 1
                answered.add(v["id"])
            else:
                out["stale"] += 1
        if (v.get("note") or "").strip():
            notes[v["id"]] = v["note"].strip() + ("" if current else " [earlier wording]")
    out["missing"] = positions - len(answered)
    gate = f"helps in at least {GATE} of {positions}"
    return {**out, "gate": gate, "passed": out["helps"] >= GATE, "notes": dict(sorted(notes.items()))}


def cmd_tally(args):
    votes = [json.loads(line) for line in args.votes.read_text().splitlines() if line.strip()]
    versions = json.loads(args.versions.read_text()) if args.versions else None
    result = tally(votes, args.positions, versions)
    print(json.dumps(result, indent=2, ensure_ascii=False))
    return 0 if result["passed"] else 1


def holdout_fens(args):
    """The page's positions as a `--holdout-fens` file for the stage 2 build."""
    with args.out.open("w") as stream:
        for line in args.positions.read_text().splitlines():
            if line.strip():
                stream.write(json.dumps({"fen": json.loads(line)["fen"]}) + "\n")
    return 0


def main(argv=None):
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    sub = p.add_subparsers(dest="cmd", required=True)
    one = sub.add_parser("pick")
    one.add_argument("--pgn", type=Path, required=True)
    one.add_argument("--out", type=Path, required=True)
    one.add_argument("--per-phase", type=lambda s: [int(x) for x in s.split(",")], default=[20, 20, 20])
    one.add_argument("--seed", type=int, default=7)
    one.add_argument("--min-ply", type=int, default=10)
    one.add_argument("--min-elo", type=int, default=1400)
    one.add_argument("--knightlm-bin")
    two = sub.add_parser("page")
    two.add_argument("--built", type=Path, required=True)
    two.add_argument("--out", type=Path, required=True)
    two.add_argument("--count", type=lambda s: [int(x) for x in s.split(",")], default=[17, 17, 16])
    three = sub.add_parser("tally")
    three.add_argument("--votes", type=Path, required=True)
    three.add_argument("--positions", type=int, default=50)
    three.add_argument("--versions", type=Path, help="the page's versions.json: verdicts on older wording do not count")
    four = sub.add_parser("holdout")
    four.add_argument("--positions", type=Path, required=True)
    four.add_argument("--out", type=Path, required=True)
    args = p.parse_args(argv)
    return {"pick": cmd_pick, "page": cmd_page, "tally": cmd_tally, "holdout": holdout_fens}[args.cmd](args)


if __name__ == "__main__":
    sys.exit(main())
