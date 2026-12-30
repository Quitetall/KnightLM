"""Audit saved first choices against an ordered standard-chess holdout. No model or engine calls."""

import argparse
import csv
import json
import re
from collections import Counter
from pathlib import Path

from model.corpus.lichess_evals import standard_rights
from model.eval.explain import Board, other
from model.eval.positions import PHASES, TIE_POLICY, sample_identity, score_rows


def castle_shape(move):
    return move in ("e1g1", "e1c1", "e8g8", "e8c8")


def reason(board, move, legal):
    """First violated requirement. A valid root and its complete legal set are required."""
    if move is None:
        return "non_move"
    if not re.fullmatch(r"[a-h][1-8][a-h][1-8][qrbn]?", move) or move[:2] == move[2:4]:
        return "malformed"
    if move in legal:
        return "legal"
    src, dst = move[:2], move[2:4]
    piece = board.pieces.get(src)
    if piece is None:
        return "empty_origin"
    us, kind = piece
    if us != board.turn:
        return "wrong_side"
    if (len(move) == 5) != (kind == "P" and dst[1] == ("8" if us == "w" else "1")):
        return "promotion"
    if kind == "K" and castle_shape(move) and src[1] == ("1" if us == "w" else "8"):
        short = dst[0] == "g"
        right = "K" if short else "Q"
        if (right if us == "w" else right.lower()) not in board.castling:
            return "castle_right"
        if board.in_check():
            return "castle_in_check"
        if any(f + src[1] in board.pieces for f in ("fg" if short else "bcd")):
            return "castle_blocked"
        if any(board.attacked(f + src[1], other(us)) for f in ("fg" if short else "dc")):
            return "castle_attacked"
        raise ValueError("unexplained illegal castle")
    if board.pieces.get(dst, (None,))[0] == us:
        return "friendly_target"
    dx = abs(ord(dst[0]) - ord(src[0]))
    dy = (int(dst[1]) - int(src[1])) * (1 if us == "w" else -1)
    if kind == "P":
        if dx == 1 and dy == 1:
            if dst not in board.pieces and board.ep != dst:
                return "pawn_missing_capture"
        elif dx == 0 and (dy == 1 or (dy == 2 and src[1] == ("2" if us == "w" else "7"))):
            if dst in board.pieces or dy == 2 and src[0] + ("3" if us == "w" else "6") in board.pieces:
                return "blocked"
        else:
            return "geometry"
    elif dst not in board.attacks_from(src):
        straight = dx == 0 or dy == 0
        diagonal = dx == abs(dy)
        if (kind in "RQ" and straight) or (kind in "BQ" and diagonal):
            return "blocked"
        return "geometry"
    if not board.after(move).in_check(us):
        raise ValueError(f"unexplained illegal move {move}")
    if board.in_check():
        return "missed_evasion"
    if kind == "K":
        return "king_into_check"
    return "exposes_king"


def audit(rows, answers):
    for index, (row, answer) in enumerate(zip(rows, answers, strict=True)):
        fen = row["fen"]
        board = Board(fen)
        legal = set(board.legal_moves())
        raw = answer["unmasked"]
        if row["phase"] not in PHASES or not standard_rights(fen) or row["move"] not in legal:
            raise ValueError(f"invalid holdout row {index}")
        if answer["legal_unmasked"] is not (raw in legal) or answer["move"] not in legal:
            raise ValueError(f"legality mismatch at row {index}")
        if answer["move"] != min(answer["tied"]) or not set(answer["tied"]) <= legal:
            raise ValueError(f"masked selection mismatch at row {index}")
        src = (raw or "")[:2]
        yield dict(
            index=index,
            phase=row["phase"],
            fen=fen,
            side=board.turn,
            in_check=board.in_check(),
            reference=row["move"],
            raw=raw,
            masked=answer["move"],
            reason=reason(board, raw, legal),
            castle_shape=castle_shape(raw),
            origin_mobile=any(m.startswith(src) for m in legal) if src else False,
            reference_origin=src == row["move"][:2],
            legal_options=len(legal),
        )


def summarize(decisions):
    errors = [d for d in decisions if d["reason"] != "legal"]
    return dict(
        rows=len(decisions),
        illegal=len(errors),
        reasons=dict(Counter(d["reason"] for d in decisions)),
        top_moves=Counter(d["raw"] for d in decisions).most_common(10),
        unique_moves=len({d["raw"] for d in decisions if d["raw"]}),
        illegal_castle_shapes=sum(d["castle_shape"] for d in errors),
        errors_in_check=sum(d["in_check"] for d in errors),
        positions_in_check=sum(d["in_check"] for d in decisions),
        mobile_origin=sum(d["origin_mobile"] for d in decisions),
        reference_origin=sum(d["reference_origin"] for d in decisions),
    )


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--holdout", type=Path, required=True)
    parser.add_argument("--comparison", type=Path, required=True)
    parser.add_argument("--receipt", type=Path, required=True)
    parser.add_argument("--out", type=Path, required=True)
    args = parser.parse_args()
    rows = [json.loads(line) for line in args.holdout.read_text().splitlines()]
    identity = sample_identity(rows)
    if not rows or identity != json.loads(args.receipt.read_text())["identity"]["inputs"]["holdout"]:
        parser.error("holdout missing or ordered sample digest mismatch")
    report = {"holdout": identity, "tie_policy": TIE_POLICY, "models": {}}
    all_rows = []
    for path in sorted(args.comparison.glob("*-decisions.json")):
        arm = path.name.removesuffix("-decisions.json")
        answers = json.loads(path.read_text())["answers"]
        decisions = list(audit(rows, answers))
        card = json.loads((args.comparison / (arm + ".json")).read_text())
        if card["tie_policy"] != TIE_POLICY or card["holdout"] != score_rows(rows, answers):
            parser.error(f"{arm}: scorecard mismatch")
        report["models"][arm] = {
            "all": summarize(decisions),
            **{p: summarize([d for d in decisions if d["phase"] == p]) for p in PHASES},
        }
        all_rows.extend({"arm": arm, **d} for d in decisions)
    if not all_rows:
        parser.error("no saved decisions")
    report["all"] = summarize(all_rows)
    args.out.mkdir(parents=True, exist_ok=False)
    with (args.out / "decisions.csv").open("w", newline="") as f:
        writer = csv.DictWriter(f, fieldnames=list(all_rows[0]))
        writer.writeheader()
        writer.writerows(all_rows)
    (args.out / "report.json").write_text(json.dumps(report, indent=2, allow_nan=False) + "\n")
    print(json.dumps(report["all"]))


if __name__ == "__main__":
    main()
