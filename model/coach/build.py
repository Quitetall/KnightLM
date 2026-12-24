"""Write the code-written coach's explanation for each position, and check it.

    python -m model.coach.build --positions IN.jsonl --out OUT.jsonl [--depth 14]

IN rows are `{"id", "fen"}`. For each position: Stockfish's top lines (`knightlm rank-positions
--lines N`, `--lines` here, default 3);
the tempting move, the capture or check other than the best move that grabs the most and that
Stockfish scores at least `--tempting-cpl` worse (`knightlm score-moves`, whose reply line is the
refutation); the rules facts of both lines (`knightlm position-facts`); the writer's text; and the
claim checker's verdict on that text. Stockfish only scores and supplies lines: the words come
from the rules facts (model/coach/writer.py).
"""

import argparse
import json
import subprocess
import sys
from pathlib import Path

from model.coach import writer
from model.eval.engine import StockfishScorer
from model.eval.explain import VALUES, Board, check_explanation


def tempting_candidates(fen, best):
    """Captures and checks other than the best move, the most natural-looking first: a capture
    that looks free (the target undefended, or worth more than the capturer), then by material
    grabbed, then checks."""
    board = Board(fen)
    out = []
    for mv in board.legal_moves():
        if mv == best:
            continue
        capture = board.is_capture(mv)
        check = board.gives_check(mv)
        if not (capture or check):
            continue
        taken = (board.pieces.get(mv[2:4]) or (None, "P"))[1] if capture else None
        mover = board.pieces[mv[:2]][1]
        looks_free = capture and (
            mv[2:4] not in board.pieces or not board.defended(mv[2:4]) or VALUES[taken] > VALUES[mover]
        )
        out.append((not looks_free, -(VALUES[taken] if taken else 0), not check, mv))
    return [mv for *_, mv in sorted(out)]


def pick_tempting(fen, best, scores, min_cpl):
    for mv in tempting_candidates(fen, best):
        record = scores.get((fen, mv))
        if record and record["status"] == "scored" and (record["cpl"] or 0) >= min_cpl and record["reply_line"]:
            return mv, record
    return None, None


def position_facts(binary, requests):
    payload = "".join(json.dumps(r, separators=(",", ":")) + "\n" for r in requests)
    done = subprocess.run(
        [str(binary), "position-facts"], input=payload, capture_output=True, text=True, timeout=600, check=False
    )
    if done.returncode != 0:
        raise RuntimeError(f"position-facts failed: {done.stderr.strip()[:500]}")
    return [json.loads(line) for line in done.stdout.splitlines() if line.strip()]


def build(rows, scorer, min_cpl=150, top=3):
    fens = [row["fen"] for row in rows]
    ranks = scorer.rank(fens, lines=top)
    pairs = []
    for fen in fens:
        rank = ranks[fen]
        if rank["status"] == "ranked":
            pairs += [(fen, mv) for mv in tempting_candidates(fen, rank["best_move"])]
    scores = scorer.score_moves(pairs)
    requests, plans = [], []
    for row in rows:
        fen, rank = row["fen"], ranks[row["fen"]]
        if rank["status"] != "ranked":
            plans.append({"id": row.get("id"), "fen": fen, "status": rank["status"]})
            requests.append({"fen": fen})
            continue
        ranked = [
            {"move": line["move"], "cp": line["cp"], "mate": line["mate"], "line": line["line"]}
            for line in rank["lines"]
            if line["line"]
        ]
        best = ranked[0]
        lines = [line["line"] for line in ranked]
        tempting, record = pick_tempting(fen, rank["best_move"], scores, min_cpl)
        trap = None
        if tempting and record:
            pv = next((i for i, line in enumerate(ranked) if line["move"] == tempting), None)
            line = ranked[pv]["line"] if pv is not None else [tempting, *record["reply_line"]]
            if pv is None:
                lines.append(line)
            trap = {
                "move": tempting,
                "cpl": record["cpl"],
                "played_cp": record.get("played_cp"),
                "pv": pv,
                "line": line,
            }
        requests.append({"fen": fen, "lines": lines})
        plans.append(
            {
                "id": row.get("id"),
                "fen": fen,
                "status": "ok",
                "engine": {"depth": scorer.depth, "best": best, "lines": ranked, "tempting": trap},
            }
        )
    out = []
    for plan, facts in zip(plans, position_facts(scorer.binary, requests), strict=True):
        if plan["status"] != "ok":
            out.append(plan)
            continue
        try:
            written = writer.write(facts, plan["engine"], plan["fen"])
        except ValueError as error:
            out.append({**plan, "status": "not_written", "error": str(error)})
            continue
        text = writer.text(written)
        check = check_explanation(plan["fen"], Board(plan["fen"]).legal_moves(), text)
        out.append({**plan, "panel": written["panel"], "prose": writer.prose(written), "text": text, "check": check})
    return out


def main(argv=None):
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("--positions", type=Path, required=True)
    p.add_argument("--out", type=Path, required=True)
    p.add_argument("--depth", type=int, default=14)
    p.add_argument("--workers", type=int, default=4)
    p.add_argument("--tempting-cpl", type=int, default=150, help="how much worse a tempting move must score")
    p.add_argument("--lines", type=int, default=3, help="engine lines in the panel")
    p.add_argument("--knightlm-bin")
    p.add_argument("--stockfish")
    args = p.parse_args(argv)
    rows = [json.loads(line) for line in args.positions.read_text().splitlines() if line.strip()]
    scorer = StockfishScorer(depth=args.depth, workers=args.workers, binary=args.knightlm_bin, stockfish=args.stockfish)
    out = build(rows, scorer, args.tempting_cpl, args.lines)
    with args.out.open("w") as stream:
        for record in out:
            stream.write(json.dumps({**record, "scorer": scorer.info()}) + "\n")
    written = [r for r in out if r["status"] == "ok"]
    failed = sum(r["check"]["failed_total"] for r in written)
    checked = sum(r["check"]["checkable_total"] for r in written)
    print(f"{len(written)}/{len(out)} written; {checked} checkable claims, {failed} failed", file=sys.stderr)
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main())
