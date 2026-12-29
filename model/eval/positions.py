"""Stage 4 scorecard: a position model's play, scored per game stage (docs/one-model.md).

    python -m model.eval.positions --model DIR --data DIR --out DIR [--rows N] [--puzzles N] [--cpl-depth D] [--gpu]

Every target is predicted from the model's own earlier outputs, never from the true ones, so a win chance said before
the move cannot leak into the move's score. For each game stage (opening, middlegame, endgame) it reports:

- `move_top1`: the move it plays (illegal moves masked) is Stockfish's best move in the data;
- `legal_unmasked`: its first choice over its whole vocabulary is a legal move;
- `wc_mean_abs_error`: how far its win chance is from Stockfish's, when it says one;
- `cpl`: the centipawn loss of the move it plays, at a fixed Stockfish depth (`--cpl-depth`; 0 turns it off);
- `puzzles`: Lichess puzzles from the holdout, played with its own moves against the puzzle's replies: the first move
  right, and the whole puzzle solved (on the last move any mate counts, as on Lichess);
- for the `line` target: `line_clean` (every first choice in its line was a legal move, then a win chance),
  `line_plies` (how long its lines are) and `line_agrees` (how many of its first moves match Stockfish's line).
  The rules code replays the line as it is written, so each move is masked to the legal ones of its own position.

With `--games N` it also plays N games against Stockfish at `--opponent-depth` (stage 5), through `model.eval.player`,
once for each `--lookahead` setting, so strength on instinct and with search are reported apart.

Use --read-boards N for N independent 64-square tests per phase (0: disabled). The trainer (`model/train/positions.py`) calls `scorecard`
at the end of a run and, with `--score-every`, during it for the curve. Stockfish only scores; it never chooses a move.
"""

import argparse
import hashlib
import json
import os
import random
import statistics
import subprocess
import sys
from pathlib import Path

from model.corpus.lichess_evals import board_fen, standard_rights
from model.eval import reading
from model.eval.explain import Board
from model.tokenizer import ctok2

PHASES = ("opening", "middlegame", "endgame")
TARGETS = ("wc", "move")
BOARD_VIEWS = ("ctok2", "fen")
GATE_LEGAL_PERCENT = 99
RATING_BANDS = ((0, 1500), (1500, 2000), (2000, 4000))


# --- predicting -------------------------------------------------------------------------------


def board_view(view, base, tokenizer=None):
    """`fen -> ids` for the model: the ctok/2 row, or (`fen`, the raw-fen arm) the FEN as plain text and a newline."""
    if view == "ctok2":
        return lambda fen: [base + i for i in ctok2.encode_position(fen)]
    if view == "fen":
        return lambda fen: tokenizer.encode(f"{fen}\n", add_special_tokens=False)
    raise ValueError(f"unknown board view {view!r}")


def legal_moves(fen):
    return Board(fen).legal_moves()


def mates(board, move):
    after = board.after(move)
    return after.in_check() and not after.legal_moves()


def decode(fens, targets, predict, batch_size=64):
    """The model's free-running answers for each FEN: one dict per FEN with `move`, `unmasked`, `legal_unmasked`, `wc`.

    `predict(fens, fed)` gets each board and the target tokens (local ctok/2 ids) fed after it so far, and returns
    for each `(top, scores)`: the local id of the model's first choice over its whole vocabulary (None when that is
    not a ctok/2 token) and its scores over the ctok/2 tokens. How the board is written is the predictor's business.
    Each target is predicted after the model's own earlier ones: the move it played, the win chance it said.
    """
    out = []
    for i in range(0, len(fens), batch_size):
        chunk = fens[i : i + batch_size]
        fed = [[] for _ in chunk]
        legal = [legal_moves(fen) for fen in chunk]
        answers = [{} for _ in chunk]
        for target in targets:
            if target == "line":
                decode_line(chunk, fed, legal, answers, predict)
                continue
            for j, (top, scores) in enumerate(predict(chunk, fed)):
                if target == "move":
                    token = first_move(top, scores, legal[j], answers[j])
                elif target == "wc":
                    token = best_wc(scores)
                    answers[j]["wc"] = ctok2.wc_value(token)
                else:
                    raise ValueError(f"unknown target {target!r}")
                fed[j] = fed[j] + [token]
        out.extend(answers)
    return out


TIE_POLICY = "exact-max-uci-ascending/1"


def legal_maxima(moves, scores):
    """Preserve exact ties, including those introduced by low precision."""
    ranked = [(scores[ctok2.move_token(m)], m) for m in moves]
    best = max(score for score, _ in ranked)
    return sorted(m for score, m in ranked if score == best)


def best_legal(moves, scores):
    return legal_maxima(moves, scores)[0]


def first_move(top, scores, legal, answer):
    """Play the best legal move and note whether the unmasked first choice was legal; the move's token."""
    unmasked = ctok2.move_of(top) if top is not None and ctok2.is_move(top) else None
    tied = legal_maxima(legal, scores)
    played = tied[0]
    answer.update(move=played, tied=tied, unmasked=unmasked, legal_unmasked=unmasked in legal)
    return ctok2.move_token(played)


def best_wc(scores):
    window = scores[ctok2.WC_FIRST : ctok2.WC_FIRST + ctok2.WC_STEPS]
    return ctok2.WC_FIRST + max(range(ctok2.WC_STEPS), key=window.__getitem__)


def decode_line(fens, fed, legal, answers, predict):
    """The `line` target: a first move, more moves while a move outscores every win chance, then the win chance.

    Each move is masked to the legal moves of the position the line has reached; the line is clean when every
    unmasked first choice was such a move, or the closing win chance.
    """
    boards = [Board(fen) for fen in fens]
    for j in range(len(fens)):
        answers[j].update(line=[], line_clean=True)
    active = list(range(len(fens)))
    for ply in range(ctok2.MAX_LINE + 1):
        if not active:
            break
        still = []
        for j, (top, scores) in zip(active, predict([fens[j] for j in active], [fed[j] for j in active]), strict=True):
            answer, ends = answers[j], False
            if ply == 0:
                token = first_move(top, scores, legal[j], answer)
                answer["line_clean"] = answer["legal_unmasked"]
            else:
                moves = boards[j].legal_moves()
                best = best_legal(moves, scores) if moves else None
                wc = best_wc(scores)
                ends = best is None or ply == ctok2.MAX_LINE or scores[wc] >= scores[ctok2.move_token(best)]
                token = wc if ends else ctok2.move_token(best)
                clean = top == wc if ends else top is not None and ctok2.is_move(top) and ctok2.move_of(top) in moves
                answer["line_clean"] = answer["line_clean"] and clean
                if ends:
                    answer["wc"] = ctok2.wc_value(wc)
            fed[j] = fed[j] + [token]
            if ends:
                continue
            move = ctok2.move_of(token)
            answer["line"].append(move)
            boards[j] = boards[j].after(move)
            still.append(j)
        active = still


def solve_puzzles(puzzles, targets, predict, batch_size=64):
    """Each puzzle played out: `first` (its first move right) and `solved` (every move right)."""
    boards = [Board(p["fen"]) for p in puzzles]
    steps = [0] * len(puzzles)
    results = [{"first": None, "solved": None} for _ in puzzles]
    active = list(range(len(puzzles)))
    while active:
        fens = [puzzles[i]["fen"] if steps[i] == 0 else board_fen(boards[i]) for i in active]
        answers = decode(fens, targets, predict, batch_size)
        still = []
        for i, answer in zip(active, answers, strict=True):
            solution, step, played = puzzles[i]["solution"], steps[i], answer["move"]
            last = step + 1 >= len(solution)
            right = played == solution[step] or (last and mates(boards[i], played))
            if step == 0:
                results[i]["first"] = right
            if not right or last:
                results[i]["solved"] = right
                continue
            boards[i] = boards[i].after(played).after(solution[step + 1])
            steps[i] = step + 2
            if steps[i] >= len(solution):  # the puzzle ended on the opponent's move
                results[i]["solved"] = True
                continue
            still.append(i)
        active = still
    return results


# --- scoring ----------------------------------------------------------------------------------


def mean(values, digits=4):
    values = list(values)
    return round(sum(values) / len(values), digits) if values else None


def score_rows(rows, answers, cpls=None):
    """Per game stage: rows, move_top1, legal_unmasked, wc_mean_abs_error and, given `cpls`, centipawn loss."""
    card = {}
    for phase in PHASES:
        picked = [(i, r, a) for i, (r, a) in enumerate(zip(rows, answers, strict=True)) if r["phase"] == phase]
        if not picked:
            continue
        entry = {
            "rows": len(picked),
            "move_top1": mean(a["move"] == r["move"] for _, r, a in picked),
            "legal_unmasked": mean(a["legal_unmasked"] for _, r, a in picked),
            "legal_count": sum(a["legal_unmasked"] for _, _, a in picked),
            "wc_mean_abs_error": mean(abs(a["wc"] - r["wc"]) for _, r, a in picked if "wc" in a),
        }
        if all("tied" in a for _, _, a in picked):
            entry["tie_rows"] = sum(len(a["tied"]) > 1 for _, _, a in picked)
            entry["tie_expected_top1"] = mean((r["move"] in a["tied"]) / len(a["tied"]) for _, r, a in picked)
        if all("line" in a for _, _, a in picked):
            entry["line_clean"] = mean(a["line_clean"] for _, _, a in picked)
            entry["line_plies"] = mean((len(a["line"]) for _, _, a in picked), 2)
            entry["line_agrees"] = mean((agreed(a["line"], r.get("line", "").split()) for _, r, a in picked), 2)
        if cpls is not None:
            losses = [cpls[i] for i, _, _ in picked if cpls[i] is not None]
            entry["cpl_mean"] = mean(losses, 1)
            entry["cpl_median"] = statistics.median(losses) if losses else None
            entry["cpl_scored"] = len(losses)
        card[phase] = entry
    return card


def agreed(line, stockfish):
    """How many first moves of `line` are Stockfish's."""
    n = 0
    for a, b in zip(line, stockfish, strict=False):
        if a != b:
            break
        n += 1
    return n


def score_puzzles(puzzles, results):
    card = {}
    for phase in PHASES:
        picked = [(p, r) for p, r in zip(puzzles, results, strict=True) if p["phase"] == phase]
        if not picked:
            continue
        bands = {}
        for low, high in RATING_BANDS:
            band = [r for p, r in picked if low <= p["rating"] < high]
            if band:
                bands[f"{low}-{high}"] = {"puzzles": len(band), "solved": mean(r["solved"] for r in band)}
        card[phase] = {
            "puzzles": len(picked),
            "first_move": mean(r["first"] for _, r in picked),
            "solved": mean(r["solved"] for _, r in picked),
            "mean_rating": round(sum(p["rating"] for p, _ in picked) / len(picked)),
            "by_rating": bands,
        }
    return card


def cpl_of(rows, answers, depth, workers=8, scorer=None):
    """The centipawn loss of each played move at `depth` (None where Stockfish gave none)."""
    if scorer is None:
        from model.eval.engine import StockfishScorer

        scorer = StockfishScorer(depth=depth, workers=workers)
    pairs = [(r["fen"], a["move"]) for r, a in zip(rows, answers, strict=True)]
    scored = scorer.score_moves(pairs)
    return [scored[pair].get("cpl") if scored.get(pair, {}).get("status") == "scored" else None for pair in pairs]


def gates(card):
    """The stage 4 gates this card can decide; the rest are None (not measured here)."""
    phases = [card["holdout"][p] for p in PHASES if p in card["holdout"]]
    legal = len(phases) == len(PHASES) and all(
        e["rows"] > 0 and 100 * e["legal_count"] >= GATE_LEGAL_PERCENT * e["rows"] for e in phases
    )
    read = None
    if "reading" in card:
        report = card["reading"]
        complete = all(
            p in report and p in card["holdout"] and report[p]["boards"] == card["holdout"][p]["rows"] > 0
            for p in PHASES
        )
        if complete:
            read = all(100 * report[p]["exact"] >= 99 * report[p]["boards"] for p in PHASES)
    return {"legal_unmasked_99_every_stage": legal, "board_read_99_every_stage": read, "curve_rising": None}


def sample_identity(records):
    """Hash ordered inputs including reference labels. Ignore JSON object key order."""
    data = json.dumps(records, sort_keys=True, separators=(",", ":"), allow_nan=False)
    return {"rows": len(records), "sha256": hashlib.sha256(data.encode()).hexdigest()}


def scorecard(
    rows, targets, predict, puzzles=(), cpl_depth=0, batch_size=64, scorer=None, read_boards=0, successor_depths=()
):
    """The whole card for holdout `rows` (stage 2 records) and optional `puzzles` (stage 2 puzzle records)."""
    if not {"move", "line"} & set(targets):
        raise ValueError("a scorecard needs the move or line target")
    if successor_depths and not read_boards:
        raise ValueError("successors require a reading sample")
    answers = decode([r["fen"] for r in rows], targets, predict, batch_size)
    cpls = cpl_of(rows, answers, cpl_depth, scorer=scorer) if cpl_depth else None
    card = {"targets": list(targets), "holdout": score_rows(rows, answers, cpls), "cpl_depth": cpl_depth or None}
    card["tie_policy"] = TIE_POLICY
    card["inputs"] = {"holdout": sample_identity(rows), "puzzles": sample_identity(puzzles)}
    if puzzles:
        card["puzzles"] = score_puzzles(puzzles, solve_puzzles(puzzles, targets, predict, batch_size))
    if read_boards:
        if read_boards < 0:
            raise ValueError("negative board sample size")
        selected = {p: [r for r in rows if r["phase"] == p][:read_boards] for p in PHASES}
        if any(len(group) != read_boards for group in selected.values()):
            raise ValueError("insufficient holdout boards for reading")
        card["reading"] = {p: reading.measure(group, predict, batch_size) for p, group in selected.items()}
        card["inputs"]["reading"] = sample_identity([r for group in selected.values() for r in group])
        card["reading_protocol"] = reading.PROTOCOL
        card["primitives"] = {p: reading.diagnostics(group, predict, batch_size) for p, group in selected.items()}
        if successor_depths:
            card["successors"] = {}
            for depth in successor_depths:
                by_phase = {}
                for phase, group in selected.items():
                    lines = reading.successor_lines(group, depth)
                    report = reading.measure(group, predict, batch_size, lines)
                    report["lines"] = sample_identity(lines)
                    by_phase[phase] = report
                card["successors"][str(depth)] = by_phase
    card["gates"] = gates(card)
    return card


# --- data -------------------------------------------------------------------------------------


def read_jsonl_zst(path):
    proc = subprocess.Popen(["zstd", "-dcq", str(path)], stdout=subprocess.PIPE, text=True)
    try:
        yield from proc.stdout
        if code := proc.wait(timeout=30):
            raise subprocess.CalledProcessError(code, proc.args)
    finally:
        proc.stdout.close()
        if proc.poll() is None:
            proc.kill()
            proc.wait(timeout=10)


def holdout_rows(data, per_phase, seed):
    """`per_phase` holdout records of each game stage, drawn evenly from all of its shards; the same for one seed."""
    if per_phase < 0:
        raise ValueError("negative holdout sample size")
    if not per_phase:
        return []
    rows = []
    for phase in PHASES:
        rng = random.Random(f"{seed}-holdout-{phase}")
        picked, seen = [], 0
        for path in sorted(Path(data).glob(f"holdout-{phase}-*.jsonl.zst")):
            for line in read_jsonl_zst(path):
                if not line.strip():
                    continue
                # Older stage 2 shards include positions with Chess960 rights.
                record = json.loads(line)
                if not standard_rights(record["fen"]):
                    continue
                seen += 1
                if len(picked) < per_phase:
                    picked.append(record)
                elif (k := rng.randrange(seen)) < per_phase:  # reservoir sampling: every row equally likely
                    picked[k] = record
        if len(picked) != per_phase:
            raise ValueError(f"{phase}: requested {per_phase} holdout rows, found {len(picked)}")
        for record in picked:
            if record["phase"] != phase:
                raise ValueError(f"{phase}: wrong phase in holdout shard")
            rows.append(record)
    return rows


def puzzle_rows(data, per_phase, seed, every=64):
    """`per_phase` puzzles of each game stage from `puzzles-holdout.jsonl.zst`, chosen by a hash of the line.

    The file holds about 6M puzzles in the order of their random Lichess ids, so the first ones that pass the hash
    are a fair sample, and the read stops once every stage has its share.
    """
    path = Path(data) / "puzzles-holdout.jsonl.zst"
    if per_phase < 0:
        raise ValueError("negative puzzle sample size")
    if not per_phase:
        return []
    picked = {phase: [] for phase in PHASES}
    salt = f"{seed}".encode()
    for line in read_jsonl_zst(path):
        if not line.strip() or int(hashlib.sha1(salt + line.encode()).hexdigest()[:8], 16) % every:
            continue
        record = json.loads(line)
        if not standard_rights(record["fen"]):
            continue
        if len(picked[record["phase"]]) < per_phase:
            picked[record["phase"]].append(record)
        if all(len(v) >= per_phase for v in picked.values()):
            break
    for phase, group in picked.items():
        if len(group) != per_phase:
            raise ValueError(f"{phase}: requested {per_phase} puzzles, sampled {len(group)}")
    return [r for phase in PHASES for r in picked[phase]]


# --- the model --------------------------------------------------------------------------------


class TorchPredict:
    """`predict` for a Hugging Face model whose vocabulary holds ctok/2 from id `base` on.

    `board(fen)` gives the model's ids for a board (`board_view`); the default is the ctok/2 row.
    """

    def __init__(self, core, base, pad_id, device, board=None):
        self.core, self.base, self.pad_id, self.device = core, base, pad_id, device
        self.board = board or board_view("ctok2", base)

    def __call__(self, fens, fed):
        import torch

        prefixes = [self.board(fen) + [self.base + t for t in tail] for fen, tail in zip(fens, fed, strict=True)]
        width = max(len(p) for p in prefixes)
        ids = [p + [self.pad_id] * (width - len(p)) for p in prefixes]
        mask = [[1] * len(p) + [0] * (width - len(p)) for p in prefixes]
        last = torch.tensor([len(p) - 1 for p in prefixes], device=self.device)
        was_training = self.core.training
        self.core.eval()
        try:
            with torch.no_grad():
                hidden = self.core.model(
                    input_ids=torch.tensor(ids, device=self.device),
                    attention_mask=torch.tensor(mask, device=self.device),
                ).last_hidden_state
                picked = hidden[torch.arange(len(prefixes), device=self.device), last]
                logits = self.core.lm_head(picked).float()
        finally:
            self.core.train(was_training)
        top = logits.argmax(-1).tolist()
        local = logits[:, self.base : self.base + ctok2.SIZE].tolist()
        end = self.base + ctok2.SIZE
        return [(t - self.base if self.base <= t < end else None, s) for t, s in zip(top, local, strict=True)]


def load_saved(model_dir, device):
    """(core, base, pad_id, targets, board) for a model the trainer wrote with `--save`."""
    import torch
    from transformers import AutoModelForImageTextToText, AutoTokenizer

    manifest = json.loads((model_dir / "ctok-manifest.json").read_text())
    if manifest.get("vocab_sha256") != ctok2.vocab_sha256():
        raise SystemExit(f"{model_dir} was trained on a different ctok/2 vocabulary")
    if device == "cpu":
        from model.train.positions import use_torch_kernels

        use_torch_kernels()
    dtype = torch.bfloat16 if device == "cuda" else torch.float32
    tokenizer = AutoTokenizer.from_pretrained(model_dir, local_files_only=True)
    if manifest["mode"] == "full":
        core = AutoModelForImageTextToText.from_pretrained(model_dir, dtype=dtype, local_files_only=True)
    else:
        from peft import PeftConfig, PeftModel

        config = PeftConfig.from_pretrained(model_dir)
        base_model = AutoModelForImageTextToText.from_pretrained(
            config.base_model_name_or_path, dtype=dtype, local_files_only=True
        )
        base_model.resize_token_embeddings(len(tokenizer), pad_to_multiple_of=64, mean_resizing=False)
        core = PeftModel.from_pretrained(base_model, model_dir).get_base_model()
    core.to(device)
    pad_id = tokenizer.pad_token_id if tokenizer.pad_token_id is not None else tokenizer.eos_token_id
    board = board_view(manifest.get("board", "ctok2"), manifest["base"], tokenizer)
    return core, manifest["base"], pad_id, tuple(manifest.get("targets") or TARGETS), board


def play_games(predict, targets, args):
    """Games against Stockfish at a fixed depth, once per look-ahead setting: instinct and search apart."""
    from model.eval import games
    from model.eval.player import Player

    out = {}
    for plies in args.lookahead:
        server, url = games.serve_predictor(Player(predict, targets, plies, args.batch_size))
        try:
            summary = games.run_games(url, args.games, args.game_mode, opponent_depth=args.opponent_depth)
        finally:
            server.shutdown()
            server.server_close()
        out[f"lookahead_{plies}"] = games.games_axis(summary)
    return out


def main(argv=None):
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("--model", type=Path, required=True, help="a directory the trainer wrote with --save")
    p.add_argument("--data", type=Path, required=True, help="a stage 2 directory (knightlm-evals/1)")
    p.add_argument("--out", type=Path, default=os.environ.get("BLUT_OUT_DIR"), help="where scorecard.json goes")
    p.add_argument(
        "--successor-depths",
        type=int,
        nargs="+",
        choices=range(1, ctok2.MAX_LINE + 1),
        default=[],
        help="also reconstruct all squares and state after N plies",
    )
    p.add_argument("--read-boards", type=int, default=0, help="boards to read per phase (0: off, match --rows to gate)")
    p.add_argument("--rows", type=int, default=1000, help="holdout positions per game stage")
    p.add_argument("--puzzles", type=int, default=300, help="holdout puzzles per game stage (0: none)")
    p.add_argument("--cpl-depth", type=int, default=12, help="Stockfish depth for centipawn loss (0: off)")
    p.add_argument("--games", type=int, default=0, help="games against Stockfish, an even number (0: none)")
    p.add_argument("--opponent-depth", type=int, default=1, help="Stockfish's fixed search depth in the games")
    p.add_argument("--game-mode", choices=("constrained", "raw"), default="constrained", help="raw: illegal moves lose")
    p.add_argument("--lookahead", default="0", help="plies the model looks ahead in the games, e.g. 0,1 to play both")
    p.add_argument("--batch-size", type=int, default=64)
    p.add_argument("--seed", type=int, default=int(os.environ.get("BLUT_SEED", "42")))
    p.add_argument("--gpu", action="store_true")
    args = p.parse_args(argv)
    if args.out is None:
        p.error("--out (or BLUT_OUT_DIR) is required")
    if not 0 <= args.read_boards <= args.rows or args.batch_size < 1:
        p.error("require 0 <= --read-boards <= --rows and a positive batch size")
    if args.successor_depths and not args.read_boards:
        p.error("--successor-depths requires --read-boards")
    if args.games % 2:
        p.error("--games must be even: every opening is played with both colours")
    args.lookahead = [int(n) for n in args.lookahead.split(",")]
    if not args.gpu:
        os.environ["CUDA_VISIBLE_DEVICES"] = ""
    device = "cuda" if args.gpu else "cpu"
    core, base, pad_id, targets, board = load_saved(args.model, device)
    predict = TorchPredict(core, base, pad_id, device, board)
    card = {"targets": list(targets)}
    if args.rows:
        card = scorecard(
            holdout_rows(args.data, args.rows, args.seed),
            targets,
            predict,
            puzzles=puzzle_rows(args.data, args.puzzles, args.seed),
            cpl_depth=args.cpl_depth,
            batch_size=args.batch_size,
            read_boards=args.read_boards,
            successor_depths=args.successor_depths,
        )
    if args.rows:
        card["sample_seed"] = args.seed
    if args.games:
        card["games"] = play_games(predict, targets, args)
    card["tie_policy"] = TIE_POLICY
    card["model"] = str(args.model)
    args.out.mkdir(parents=True, exist_ok=True)
    (args.out / "scorecard.json").write_text(json.dumps(card, indent=2) + "\n")
    print(json.dumps(card), flush=True)
    return 0


if __name__ == "__main__":
    sys.exit(main())
