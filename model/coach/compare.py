"""Stage 1's blind test: the code-written coach against a plain engine readout (docs/one-model.md).

    python -m model.coach.compare pick --pgn GAMES.pgn.zst --out positions.jsonl [--per-phase 20,20,20] [--seed 7]
    python -m model.coach.build --positions positions.jsonl --out built.jsonl --depth 18
    python -m model.coach.compare page --built built.jsonl --out DIR [--count 17,17,16] [--seed 7]
    python -m model.coach.compare tally --key DIR/key.json --votes votes.jsonl

`pick` takes positions from real games: one per game, spread over openings, middlegames and
endgames by the stage 2 phase rule (`model.corpus.lichess_evals.phase_of`). `page` pairs each
written explanation with a readout of the same engine facts (the score, the best line, the
tempting move and its refutation, in the same notation) and writes `index.html`, the two texts in
a seeded random order, plus `key.json`, which says which side is ours and must stay off the page.
`tally` unblinds the votes. The gate: ours preferred in at least 30 of 50.
"""

import argparse
import json
import random
import re
import subprocess
import sys
from pathlib import Path

from model import tools
from model.coach import build, writer
from model.corpus.lichess_evals import phase_of
from model.eval.explain import Board

PHASES = ("opening", "middlegame", "endgame")
TEMPLATE = Path(__file__).with_name("compare_page.html")
GATE = 30
MOVE_NUMBER = re.compile(r"^\d+\.+$")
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


def pawns(cp):
    return f"{cp / 100:+.1f}"


def readout(record, facts):
    """The plain engine readout: the same score, best line and tempting move, no explanation."""
    engine, side = record["engine"], facts["turn"]
    best = engine["best"]
    by = f"Stockfish (depth {engine['depth']})"
    if best["mate"] is not None:
        score = f"mate in {abs(best['mate'])} for {(side if best['mate'] > 0 else writer.other(side)).capitalize()}"
    else:
        score = f"{pawns(best['cp'])} for {side.capitalize()}"
    lines = [f"{by}: {score}.", f"Best line: {' '.join(p['san'] for p in writer.printed(facts['lines'][0]))}."]
    trap = engine.get("tempting")
    if trap and len(facts["lines"]) > 1:
        plies = writer.printed(facts["lines"][1])
        lines.append(
            f"{plies[0]['san']} scores {trap['cpl'] / 100:.1f} pawns worse: {' '.join(p['san'] for p in plies)}."
        )
    return "\n".join(lines)


def choose(built, counts):
    """The first `counts` written positions of each phase, in file order."""
    out = []
    for phase, want in zip(PHASES, counts, strict=True):
        rows = [r for r in built if r.get("status") == "ok" and r["id"].startswith(phase)]
        if len(rows) < want:
            raise SystemExit(f"only {len(rows)} written {phase} positions, {want} wanted")
        out += rows[:want]
    return out


def cmd_page(args):
    built = [json.loads(line) for line in args.built.read_text().splitlines() if line.strip()]
    rows = choose(built, args.count)
    requests = [
        {
            "fen": r["fen"],
            "lines": [r["engine"]["best"]["line"]]
            + ([r["engine"]["tempting"]["line"]] if r["engine"].get("tempting") else []),
        }
        for r in rows
    ]
    facts = build.position_facts(tools.find_knightlm(args.knightlm_bin), requests)
    rng = random.Random(args.seed)
    items, key, claims = [], {}, {"checkable": 0, "failed": 0}
    for row, fact in zip(rows, facts, strict=True):
        ours, plain = row["text"], readout(row, fact)
        ours_first = rng.random() < 0.5
        key[row["id"]] = "A" if ours_first else "B"
        a, b = (ours, plain) if ours_first else (plain, ours)
        side = row["fen"].split()[1]
        items.append({"id": row["id"], "fen": row["fen"], "side": "White" if side == "w" else "Black", "a": a, "b": b})
        claims["checkable"] += row["check"]["checkable_total"]
        claims["failed"] += row["check"]["failed_total"]
    args.out.mkdir(parents=True, exist_ok=True)
    data = json.dumps(items, ensure_ascii=False).replace("<", "\\u003c")
    (args.out / "index.html").write_text(TEMPLATE.read_text().replace("/*ITEMS*/[]", data))
    (args.out / "key.json").write_text(
        json.dumps({"ours": key, "seed": args.seed, "positions": len(items), "claims": claims}, indent=2) + "\n"
    )
    print(
        f"{len(items)} positions; ours: {claims['checkable']} checkable claims, {claims['failed']} failed",
        file=sys.stderr,
    )
    return 0


# --- tally ------------------------------------------------------------------------------------


def tally(key, votes):
    """Votes are {id, choice: A|B|same}. Returns counts and whether the gate passed."""
    out = {"ours": 0, "readout": 0, "same": 0, "missing": 0}
    by_id = {v["id"]: v["choice"] for v in votes}
    for pid, ours in key["ours"].items():
        choice = by_id.get(pid)
        if choice is None:
            out["missing"] += 1
        elif choice == "same":
            out["same"] += 1
        else:
            out["ours" if choice == ours else "readout"] += 1
    gate = f"ours preferred in at least {GATE} of {key['positions']}"
    return {**out, "gate": gate, "passed": out["ours"] >= GATE}


def cmd_tally(args):
    key = json.loads(args.key.read_text())
    votes = [json.loads(line) for line in args.votes.read_text().splitlines() if line.strip()]
    result = tally(key, votes)
    print(json.dumps(result, indent=2))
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
    two.add_argument("--seed", type=int, default=7)
    two.add_argument("--knightlm-bin")
    three = sub.add_parser("tally")
    three.add_argument("--key", type=Path, required=True)
    three.add_argument("--votes", type=Path, required=True)
    four = sub.add_parser("holdout")
    four.add_argument("--positions", type=Path, required=True)
    four.add_argument("--out", type=Path, required=True)
    args = p.parse_args(argv)
    return {"pick": cmd_pick, "page": cmd_page, "tally": cmd_tally, "holdout": holdout_fens}[args.cmd](args)


if __name__ == "__main__":
    sys.exit(main())
