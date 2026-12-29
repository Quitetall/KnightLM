"""Stage 2 data: Lichess evaluations and puzzles (CC0) into compact, audited shards.

    python3 -m model.corpus.lichess_evals build --evals E.jsonl.zst --puzzles P.csv.zst --out DIR
    python3 -m model.corpus.lichess_evals audit DIR
    python3 -m model.corpus.lichess_evals sample DIR --per-phase 100 --split holdout --seed 1 --out FILE

Reads and writes through the `zstd` command line tool. See docs/evals-data.md.
"""

import argparse
import csv
import hashlib
import json
import math
import multiprocessing
import os
import random
import re
import subprocess
import sys
from collections import Counter, deque
from concurrent.futures import ThreadPoolExecutor
from itertools import islice
from pathlib import Path

from model import tools
from model.corpus.pipeline import sha256_file
from model.eval.explain import Board

FORMAT = "knightlm-evals/1"
MANIFEST = "manifest.json"
PUZZLE_FILE = "puzzles-holdout.jsonl.zst"
SPLITS = ("train", "holdout")
PHASES = ("opening", "middlegame", "endgame")
LICENCE = "CC0-1.0"
URL = "https://database.lichess.org/"
ZSTD = "zstd"
EVAL_CHUNK = 20000
PUZZLE_CHUNK = 2000
CHUNK_TIMEOUT = 3600
MAX_PLY = 12
KEY_DEFINITION = "first 16 hex chars of sha256('<placement> <side> <castling>'); en passant left out on purpose"
PHASE_RULE = (
    "p = N + B + 2*R + 4*Q over both sides, capped at 24; pawns = all pawns. "
    "endgame if p <= 8; opening if p == 24 and pawns >= 14; else middlegame"
)
SKIP_REASONS = (
    "malformed_json",
    "malformed_fen",
    "impossible_position",
    "no_evals",
    "low_depth",
    "empty_pvs",
    "empty_line",
    "no_score",
)

PLACEMENT_CHARS = frozenset("pnbrqkPNBRQK")
CASTLING = re.compile(r"-|K?Q?k?q?")
EP_SQUARE = re.compile(r"-|[a-h][36]")


def key_of_fen(fen):
    """The position key: sha256 of placement, side and castling (not en passant), 16 hex chars."""
    return hashlib.sha256(" ".join(fen.split()[:3]).encode()).hexdigest()[:16]


def in_holdout_permille(key, permille):
    return int(key[:8], 16) % 1000 < permille


def phase_of(placement):
    p = min(
        24,
        placement.count("n")
        + placement.count("N")
        + placement.count("b")
        + placement.count("B")
        + 2 * (placement.count("r") + placement.count("R"))
        + 4 * (placement.count("q") + placement.count("Q")),
    )
    pawns = placement.count("p") + placement.count("P")
    if p <= 8:
        return "endgame"
    if p == 24 and pawns >= 14:
        return "opening"
    return "middlegame"


def white_chance(cp=None, mate=None):
    if cp is not None:
        cp = max(-10000, min(10000, cp))
        return 0.5 + 0.5 * (2 / (1 + math.exp(-0.00368208 * cp)) - 1)
    return 1.0 if mate > 0 else 0.0


def side_chance(side, cp=None, mate=None):
    white = white_chance(cp, mate)
    return round(white if side == "w" else 1 - white, 4)


def parse_fen(text):
    """(4-field FEN, side, placement) or None when the FEN is not well formed."""
    fields = text.split()
    if len(fields) < 4:
        return None
    placement, side, castling, ep = fields[:4]
    ranks = placement.split("/")
    if len(ranks) != 8 or side not in ("w", "b") or not CASTLING.fullmatch(castling) or not EP_SQUARE.fullmatch(ep):
        return None
    for rank in ranks:
        width = 0
        for ch in rank:
            if ch in PLACEMENT_CHARS:
                width += 1
            elif ch in "12345678":
                width += int(ch)
            else:
                return None
        if width != 8:
            return None
    if placement.count("K") != 1 or placement.count("k") != 1:
        return None
    return f"{placement} {side} {castling} {ep}", side, placement


def impossible(placement):
    """True for material no game can reach, which the Lichess analysis board allows and the rules
    code refuses: a pawn on the first or last rank, more than 8 pawns or 16 pieces a side, or more
    promoted pieces than missing pawns. A promoted piece is a second queen, a third rook or knight,
    or a second bishop on the same square colour."""
    ranks = placement.split("/")
    if any(ch in "Pp" for ch in ranks[0] + ranks[7]):
        return True
    bishops = {"B": [0, 0], "b": [0, 0]}  # [dark, light] squares
    for row, rank in enumerate(ranks):
        col = 0
        for ch in rank:
            if ch.isdigit():
                col += int(ch)
                continue
            if ch in bishops:
                bishops[ch][(col + 7 - row) % 2] += 1  # a1 (col 0, rank index 0) is dark
            col += 1
    for pawn, queen, rook, bishop, knight in ("PQRBN", "pqrbn"):
        pawns = placement.count(pawn)
        promoted = (
            max(0, placement.count(queen) - 1)
            + max(0, placement.count(rook) - 2)
            + max(0, placement.count(knight) - 2)
            + sum(max(0, n - 1) for n in bishops[bishop])
        )
        if pawns + promoted > 8:
            return True
    return False


def board_fen(board):
    """A 4-field FEN for a Board. En passant is written only when a legal en passant capture exists."""
    ranks = []
    for row in range(7, -1, -1):
        text, empty = "", 0
        for col in "abcdefgh":
            piece = board.pieces.get(col + str(row + 1))
            if piece is None:
                empty += 1
                continue
            text += (str(empty) if empty else "") + (piece[1] if piece[0] == "w" else piece[1].lower())
            empty = 0
        ranks.append(text + (str(empty) if empty else ""))
    ep = "-"
    if board.ep and any(
        m[2:4] == board.ep and board.pieces.get(m[:2], ("", ""))[1] == "P" and m[0] != m[2] for m in board.legal_moves()
    ):
        ep = board.ep
    return f"{'/'.join(ranks)} {board.turn} {board.castling or '-'} {ep}"


def standard_rights(fen):
    """Reject rights incompatible with orthodox chess. Blocked castling is still a right."""
    rights = fen.split()[2]
    if rights == "-":
        return True
    if not CASTLING.fullmatch(rights):
        return False
    if parse_fen(fen) is None:
        raise ValueError("malformed FEN with castling rights")
    pieces = Board(fen).pieces
    for right in rights:
        side, rank = ("w", "1") if right.isupper() else ("b", "8")
        rook = ("h" if right.lower() == "k" else "a") + rank
        if pieces.get("e" + rank) != (side, "K") or pieces.get(rook) != (side, "R"):
            return False
    return True


def standard_castling(placement, moves):
    """The line with castling written as the king's two-square move (`e1g1`).

    Lichess evaluation lines write castling as the king taking its own rook (`e1h1`, `e8a8`); ctok
    and the legal-move lists use `e1g1` and `e8c8`, and `<m:e1h1>` is a different (rook) move. The
    line is replayed on a bare placement (no legality checks) to know which piece stands where; a
    move from an empty square leaves the rest of the line as it is.
    """
    board = {}
    for row, rank in enumerate(placement.split("/")):
        col = 0
        for ch in rank:
            if ch.isdigit():
                col += int(ch)
            else:
                board["abcdefgh"[col] + str(8 - row)] = ch
                col += 1
    out = []
    for i, move in enumerate(moves):
        start, end, promotion = move[:2], move[2:4], move[4:]
        piece = board.get(start)
        if piece is None:
            return out + moves[i:]
        if piece in "Kk" and start[1] == end[1]:
            rook = "R" if piece == "K" else "r"
            kingside = end[0] > start[0]
            rook_from = None
            if board.get(end) == rook:  # the king onto its own rook
                rook_from, end = end, ("g" if kingside else "c") + start[1]
                move = start + end
            elif abs(ord(end[0]) - ord(start[0])) == 2:
                rook_from = ("h" if kingside else "a") + start[1]
            if rook_from:
                board.pop(rook_from, None)
                board[("f" if kingside else "d") + start[1]] = rook
        if piece in "Pp" and start[0] != end[0] and end not in board:  # en passant
            board.pop(end[0] + start[1], None)
        board.pop(start)
        board[end] = (promotion.upper() if piece.isupper() else promotion.lower()) if promotion else piece
        out.append(move)
    return out


# --- Workers (module level so every start method can pickle them) -----------------------------


def eval_row(line, min_depth):
    """(key, phase, json text) or a skip reason string."""
    try:
        data = json.loads(line)
        fen_text, evals = data["fen"], data.get("evals")
    except (ValueError, KeyError, TypeError):
        return "malformed_json"
    parsed = parse_fen(fen_text) if isinstance(fen_text, str) else None
    if parsed is None:
        return "malformed_fen"
    fen, side, placement = parsed
    if impossible(placement):
        return "impossible_position"
    if not standard_rights(fen):
        return "nonstandard_castling"
    if not isinstance(evals, list) or not evals:
        return "no_evals"
    try:
        best = max(evals, key=lambda e: (e.get("depth") or 0, e.get("knodes") or 0))
        depth, knodes = int(best.get("depth") or 0), int(best.get("knodes") or 0)
        if depth < min_depth:
            return "low_depth"
        pvs = best.get("pvs")
        if not pvs:
            return "empty_pvs"
        pv = pvs[0]
        moves = (pv.get("line") or "").split()
        if not moves:
            return "empty_line"
        cp, mate = pv.get("cp"), pv.get("mate")
        if cp is not None:
            cp, mate = int(cp), None
        elif mate:
            mate = int(mate)
        else:
            return "no_score"
    except (AttributeError, TypeError, ValueError):
        return "malformed_json"
    moves = standard_castling(placement, moves[:MAX_PLY])
    key = key_of_fen(fen)
    phase = phase_of(placement)
    row = {
        "fen": fen,
        "key": key,
        "phase": phase,
        "depth": depth,
        "knodes": knodes,
        "cp": cp,
        "mate": mate,
        "wc": side_chance(side, cp, mate),
        "move": moves[0],
        "line": " ".join(moves),
    }
    return key, phase, json.dumps(row, separators=(",", ":"))


def eval_chunk(job):
    lines, min_depth = job
    rows, skips = [], Counter()
    for line in lines:
        if not line.strip():
            continue
        result = eval_row(line, min_depth)
        if isinstance(result, str):
            skips[result] += 1
        else:
            rows.append(result)
    return rows, skips


def puzzle_row(fields):
    if len(fields) < 8:
        return "malformed_row"
    puzzle_id, fen_text, moves_text, rating, themes = fields[0], fields[1], fields[2], fields[3], fields[7]
    moves = moves_text.split()
    try:
        rating = int(rating)
    except ValueError:
        return "malformed_row"
    parsed = parse_fen(fen_text)
    if len(moves) < 2 or parsed is None:
        return "malformed_fen" if parsed is None else "malformed_row"
    if not standard_rights(parsed[0]):
        return "nonstandard_castling"
    board = Board(parsed[0])
    if moves[0] not in board.legal_moves():
        return "illegal_opponent_move"
    board = board.after(moves[0])
    if moves[1] not in board.legal_moves():
        return "illegal_solution"
    fen = board_fen(board)
    key = key_of_fen(fen)
    phase = phase_of(fen.split()[0])
    row = {
        "id": puzzle_id,
        "fen": fen,
        "key": key,
        "phase": phase,
        "rating": rating,
        "themes": themes.split(),
        "move": moves[1],
        "solution": moves[1:],
    }
    return key, phase, json.dumps(row, separators=(",", ":"))


def puzzle_chunk(lines):
    rows, skips = [], Counter()
    for fields in csv.reader(lines):
        if not fields:
            continue
        try:
            result = puzzle_row(fields)
        except Exception:  # noqa: BLE001 - a row the pure-Python board cannot handle is skipped and counted
            result = "malformed_row"
        if isinstance(result, str):
            skips[result] += 1
        else:
            rows.append(result)
    return rows, skips


# --- zstd pipes -------------------------------------------------------------------------------


class ZstdReader:
    """Iterate the lines of a .zst file (or a plain file) through `zstd -dc`."""

    def __init__(self, path):
        path = Path(path)
        if path.suffix == ".zst":
            self.proc = subprocess.Popen([ZSTD, "-dc", "-q", str(path)], stdout=subprocess.PIPE, bufsize=1 << 20)
            self.stream = self.proc.stdout
        else:
            self.proc, self.stream = None, path.open("rb")

    def __iter__(self):
        return iter(self.stream)

    def close(self):
        self.stream.close()
        if self.proc is not None:
            code = self.proc.wait()
            if code != 0:
                raise RuntimeError(f"zstd -dc failed with exit code {code}")

    def __enter__(self):
        return self

    def __exit__(self, kind, *_):
        if kind is None:
            self.close()
        else:
            self.stream.close()
            if self.proc is not None:
                self.proc.kill()
                self.proc.wait()


class ZstdWriter:
    def __init__(self, path):
        self.path = Path(path)
        self.file = self.path.open("wb")
        self.proc = subprocess.Popen([ZSTD, "-q", "-c"], stdin=subprocess.PIPE, stdout=self.file, bufsize=1 << 20)
        self.rows = 0

    def write(self, text):
        self.proc.stdin.write(text.encode())
        self.proc.stdin.write(b"\n")
        self.rows += 1

    def close(self):
        self.proc.stdin.close()
        code = self.proc.wait()
        self.file.close()
        if code != 0:
            raise RuntimeError(f"zstd -c failed with exit code {code}")


def ordered_map(pool, func, jobs, inflight):
    """pool.imap with a bound on queued jobs (imap alone would read the whole input ahead)."""
    pending = deque()
    for job in jobs:
        pending.append(pool.apply_async(func, (job,)))
        if len(pending) >= inflight:
            yield pending.popleft().get(CHUNK_TIMEOUT)
    while pending:
        yield pending.popleft().get(CHUNK_TIMEOUT)


def chunks(stream, size):
    while block := list(islice(stream, size)):
        yield block


# --- build ------------------------------------------------------------------------------------


def git_info():
    root = Path(__file__).resolve().parents[2]
    try:
        head = subprocess.run(
            ["git", "rev-parse", "HEAD"], cwd=root, capture_output=True, text=True, check=True, timeout=30
        ).stdout.strip()
        dirty = bool(
            subprocess.run(
                ["git", "status", "--porcelain"], cwd=root, capture_output=True, text=True, check=True, timeout=60
            ).stdout.strip()
        )
    except (OSError, subprocess.SubprocessError):
        return {"module": "model.corpus.lichess_evals", "git_head": None, "dirty": None}
    return {"module": "model.corpus.lichess_evals", "git_head": head, "dirty": dirty}


def source_entry(path):
    path = Path(path)
    return {
        "name": path.name,
        "url": URL + path.name,
        "bytes": path.stat().st_size,
        "sha256": sha256_file(path),
        "licence": LICENCE,
    }


def holdout_file_keys(path):
    keys = set()
    rows = 0
    with ZstdReader(path) as reader:
        for line in reader:
            if line.strip():
                keys.add(key_of_fen(json.loads(line)["fen"]))
                rows += 1
    return keys, rows


def build(args):
    out = Path(args.out)
    if out.exists() and (not out.is_dir() or any(out.iterdir())):
        raise SystemExit(f"refusing to write into a non-empty output: {out}")
    out.mkdir(parents=True, exist_ok=True)
    workers = args.workers or max(1, min((os.cpu_count() or 2) - 2, 24))
    inflight = max(2, workers * 3)

    with ThreadPoolExecutor(max_workers=2) as threads:
        eval_source = threads.submit(source_entry, args.evals)
        puzzle_source = threads.submit(source_entry, args.puzzles)
        forced_keys, forced_files = set(), []
        for path in args.holdout_fens:
            keys, rows = holdout_file_keys(path)
            forced_keys |= keys
            forced_files.append({"path": str(path), "sha256": sha256_file(Path(path)), "rows": rows, "keys": len(keys)})

        pool = multiprocessing.Pool(workers)
        try:
            skipped_puzzles, puzzle_keys, puzzle_phases = Counter(), set(), Counter()
            writer = ZstdWriter(out / PUZZLE_FILE)
            with ZstdReader(args.puzzles) as reader:
                stream = iter(reader)
                next(stream, None)  # header
                text_stream = (line.decode() for line in stream)
                for rows, skips in ordered_map(pool, puzzle_chunk, chunks(text_stream, PUZZLE_CHUNK), inflight):
                    skipped_puzzles.update(skips)
                    for key, phase, text in rows:
                        writer.write(text)
                        puzzle_keys.add(key)
                        puzzle_phases[phase] += 1
            writer.close()

            holdout_keys = puzzle_keys | forced_keys
            writers, shard_log = {}, []
            counts = {split: Counter() for split in SPLITS}
            skipped = Counter()
            seen = 0

            def close_writer(split, phase):
                shard = writers.pop((split, phase))
                shard.close()
                shard_log.append(
                    {
                        "file": shard.path.name,
                        "split": split,
                        "phase": phase,
                        "rows": shard.rows,
                        "sha256": sha256_file(shard.path),
                    }
                )

            numbers = Counter()
            with ZstdReader(args.evals) as reader:
                lines = iter(reader)
                if args.limit is not None:
                    lines = islice(lines, args.limit)
                jobs = ((block, args.min_depth) for block in chunks(lines, EVAL_CHUNK))
                for rows, skips in ordered_map(pool, eval_chunk, jobs, inflight):
                    skipped.update(skips)
                    for key, phase, text in rows:
                        seen += 1
                        held = key in holdout_keys or in_holdout_permille(key, args.holdout_permille)
                        split = "holdout" if held else "train"
                        shard = writers.get((split, phase))
                        if shard is None:
                            name = f"{split}-{phase}-{numbers[(split, phase)]:05d}.jsonl.zst"
                            numbers[(split, phase)] += 1
                            shard = writers[(split, phase)] = ZstdWriter(out / name)
                        shard.write(text)
                        counts[split][phase] += 1
                        if shard.rows >= args.shard_rows:
                            close_writer(split, phase)
            for split, phase in sorted(writers):
                close_writer(split, phase)
        finally:
            pool.terminate()
            pool.join()

        manifest = {
            "format": FORMAT,
            "sources": [eval_source.result(), puzzle_source.result()],
            "converter": git_info(),
            "min_depth": args.min_depth,
            "phase_rule": PHASE_RULE,
            "holdout": {
                "permille": args.holdout_permille,
                "forced_files": forced_files,
                "key": KEY_DEFINITION,
                "rule": "holdout if the key is a puzzle key, is in a forced file, or "
                "int(key[:8], 16) % 1000 < permille; else train",
            },
            "limit": args.limit,
            "counts": {split: {phase: counts[split][phase] for phase in PHASES} for split in SPLITS},
            "rows": sum(sum(c.values()) for c in counts.values()),
            "puzzles": {
                "file": PUZZLE_FILE,
                "rows": sum(puzzle_phases.values()),
                "phases": {phase: puzzle_phases[phase] for phase in PHASES},
                "sha256": sha256_file(out / PUZZLE_FILE),
                "skipped": dict(sorted(skipped_puzzles.items())),
            },
            "skipped": {reason: skipped[reason] for reason in SKIP_REASONS},
            "shards": sorted(shard_log, key=lambda s: s["file"]),
        }
    (out / MANIFEST).write_text(json.dumps(manifest, indent=2) + "\n")
    print(f"wrote {manifest['rows']} rows in {len(shard_log)} shards, {manifest['puzzles']['rows']} puzzles: {out}")
    return 0


# --- audit and sample -------------------------------------------------------------------------


def load_manifest(root):
    manifest = json.loads((Path(root) / MANIFEST).read_text())
    if manifest.get("format") != FORMAT:
        raise SystemExit(f"not a {FORMAT} directory: {root}")
    return manifest


def shard_rows(path):
    with ZstdReader(path) as reader:
        for line in reader:
            if line.strip():
                yield line


def key_of_line(line):
    start = line.find(b'"key":"') + 7
    return line[start : start + 16].decode()


def pick_indices(rng, total, count):
    return set(rng.sample(range(total), min(count, total)))


def audit(root, knightlm=None, sample=2000, seed=0, out=print):
    """Return the list of failures; print what was checked."""
    root = Path(root)
    manifest = load_manifest(root)
    failures = []

    def fail(message):
        failures.append(message)
        out(f"FAIL {message}")

    listed = {shard["file"] for shard in manifest["shards"]} | {manifest["puzzles"]["file"], MANIFEST}
    extra = {p.name for p in root.iterdir()} - listed
    if extra:
        fail(f"files not in the manifest: {sorted(extra)}")

    # Puzzle file: hash, count, keys.
    entry = manifest["puzzles"]
    puzzle_keys, puzzle_rows = set(), 0
    path = root / entry["file"]
    if not path.is_file() or sha256_file(path) != entry["sha256"]:
        fail(f"{entry['file']}: sha256 differs from the manifest")
    else:
        for line in shard_rows(path):
            puzzle_keys.add(key_of_line(line))
            puzzle_rows += 1
        if puzzle_rows != entry["rows"]:
            fail(f"{entry['file']}: {puzzle_rows} rows, manifest says {entry['rows']}")
    out(f"puzzles: {puzzle_rows} rows, sha256 checked, {len(puzzle_keys)} keys")

    # Forced holdout files, when still on disk with the same bytes: their keys must not be in train.
    forced_keys = set()
    for forced in manifest["holdout"]["forced_files"]:
        forced_path = Path(forced["path"])
        if forced_path.is_file() and sha256_file(forced_path) == forced["sha256"]:
            keys, _ = holdout_file_keys(forced_path)
            forced_keys |= keys
            out(f"forced file {forced_path.name}: {len(keys)} keys, checked against train")
        else:
            out(f"note: forced file {forced['path']} is gone or changed; its keys are not re-checked")

    # Shards: hash, recount, phase per file, keys.
    totals = Counter()
    holdout_keys = set()
    train_keys_seen = 0
    permille = manifest["holdout"]["permille"]
    picks = {}
    for split in SPLITS:
        total = sum(manifest["counts"][split].values())
        picks[split] = pick_indices(random.Random(f"{seed}-{split}"), total, sample)
    sampled = {split: [] for split in SPLITS}
    position = Counter()
    ordered = sorted(manifest["shards"], key=lambda s: (s["split"] != "holdout", s["file"]))  # holdout first
    for shard in ordered:
        path = root / shard["file"]
        if not path.is_file():
            fail(f"{shard['file']}: missing")
            continue
        if sha256_file(path) != shard["sha256"]:
            fail(f"{shard['file']}: sha256 differs from the manifest")
            continue
        split, rows = shard["split"], 0
        for line in shard_rows(path):
            key = key_of_line(line)
            if split == "holdout":
                holdout_keys.add(key)
            else:
                train_keys_seen += 1
                if key in holdout_keys:
                    fail(f"{shard['file']}: key {key} is also in holdout")
                if key in puzzle_keys or key in forced_keys:
                    fail(f"{shard['file']}: puzzle or forced-holdout key {key} is in train")
                if in_holdout_permille(key, permille):
                    fail(f"{shard['file']}: train key {key} falls in the holdout permille")
            if position[split] in picks[split]:
                sampled[split].append((shard, line))
            position[split] += 1
            rows += 1
        if rows != shard["rows"]:
            fail(f"{shard['file']}: {rows} rows, manifest says {shard['rows']}")
        totals[(split, shard["phase"])] += rows
    for split in SPLITS:
        for phase in PHASES:
            if totals[(split, phase)] != manifest["counts"][split][phase]:
                fail(
                    f"{split}/{phase}: {totals[(split, phase)]} rows, manifest says {manifest['counts'][split][phase]}"
                )
    out(
        f"shards: {len(manifest['shards'])} files re-hashed; rows recounted per split and phase; "
        f"{len(holdout_keys)} holdout keys, {train_keys_seen} train rows streamed: "
        "no train key in holdout, puzzle or forced files"
    )

    # Sampled rows: phase, wc, key, then legality.
    checked = Counter()
    fens = []
    for split in SPLITS:
        for shard, line in sampled[split]:
            row = json.loads(line)
            problem = check_row(row, shard["phase"], manifest["min_depth"])
            if problem:
                fail(f"{shard['file']}: {row['fen']}: {problem}")
            checked[split] += 1
            fens.append((row["fen"], row["move"]))
    out(f"sampled rows (seed {seed}): {dict(checked)}; recomputed key, phase, wc and move/line shape")
    binary = tools.find_knightlm(str(knightlm) if knightlm else None)
    if binary is None:
        out("note: no knightlm binary found; the legal-move check was skipped")
    else:
        bad = legal_move_failures(binary, fens)
        for fen, move, why in bad:
            fail(f"{fen}: move {move}: {why}")
        out(f"legal moves: {len(fens)} sampled moves checked with {binary.name} board-labels, {len(bad)} failures")
    out("audit " + ("FAILED" if failures else "passed"))
    return failures


def check_row(row, shard_phase, min_depth):
    parsed = parse_fen(row["fen"])
    if parsed is None or parsed[0] != row["fen"]:
        return "fen is not a well-formed 4-field FEN"
    fen, side, placement = parsed
    if row["key"] != key_of_fen(fen):
        return "key does not match the fen"
    if row["phase"] != phase_of(placement) or row["phase"] != shard_phase:
        return "phase does not match the rule or the shard"
    if row["depth"] < min_depth:
        return "depth below min_depth"
    if (row["cp"] is None) == (row["mate"] is None):
        return "exactly one of cp and mate must be set"
    if row["wc"] != side_chance(side, row["cp"], row["mate"]):
        return "wc does not match the score"
    moves = row["line"].split()
    if not moves or len(moves) > MAX_PLY or moves[0] != row["move"]:
        return "line does not start with move or is too long"
    return None


def legal_move_failures(binary, fens):
    if not fens:
        return []
    stdin = "".join(json.dumps({"fen": fen}) + "\n" for fen, _ in fens)
    proc = subprocess.run(
        [str(binary), "board-labels"], input=stdin, capture_output=True, text=True, timeout=1800, check=False
    )
    answers = proc.stdout.splitlines()
    if proc.returncode != 0 or len(answers) != len(fens):
        return [(fen, move, f"board-labels gave {len(answers)} lines for {len(fens)}") for fen, move in fens[:1]]
    bad = []
    for (fen, move), answer in zip(fens, answers, strict=True):
        label = json.loads(answer)
        if not label.get("ok"):
            bad.append((fen, move, "board-labels rejected the FEN"))
        elif move not in label["legal_moves"]:
            bad.append((fen, move, "not a legal move"))
    return bad


def sample(root, per_phase, split, seed, out_path):
    root = Path(root)
    manifest = load_manifest(root)
    chosen = {}
    for phase in PHASES:
        total = manifest["counts"][split][phase]
        chosen[phase] = pick_indices(random.Random(f"{seed}-{split}-{phase}"), total, per_phase)
    position, rows = Counter(), []
    for shard in sorted(manifest["shards"], key=lambda s: s["file"]):
        if shard["split"] != split:
            continue
        phase = shard["phase"]
        for line in shard_rows(root / shard["file"]):
            if position[phase] in chosen[phase]:
                rows.append(line.decode().rstrip("\n"))
            position[phase] += 1
    out_path = Path(out_path)
    if out_path.suffix == ".zst":
        writer = ZstdWriter(out_path)
        for row in rows:
            writer.write(row)
        writer.close()
    else:
        out_path.write_text("".join(row + "\n" for row in rows))
    print(f"wrote {len(rows)} {split} rows to {out_path}")
    return 0


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    commands = parser.add_subparsers(dest="command", required=True)
    make = commands.add_parser("build", help="convert the evaluations and puzzles into shards")
    make.add_argument("--evals", type=Path, required=True, help="lichess_db_eval.jsonl.zst")
    make.add_argument("--puzzles", type=Path, required=True, help="lichess_db_puzzle.csv.zst")
    make.add_argument("--out", type=Path, required=True, help="new, empty directory")
    make.add_argument("--min-depth", type=int, default=20)
    make.add_argument("--holdout-permille", type=int, default=10)
    make.add_argument("--holdout-fens", type=Path, nargs="*", default=[], help="JSONL files with a fen field")
    make.add_argument("--shard-rows", type=int, default=1_000_000)
    make.add_argument("--limit", type=int, help="read only the first N evaluation lines")
    make.add_argument("--workers", type=int, help="parsing processes (default: cores minus 2, at most 24)")
    check = commands.add_parser("audit", help="re-check a directory against its manifest")
    check.add_argument("dir", type=Path)
    check.add_argument("--knightlm", type=Path, help="default: model.tools.find_knightlm()")
    check.add_argument("--sample", type=int, default=2000, help="rows per split to re-derive")
    pick = commands.add_parser("sample", help="a seeded sample per phase")
    pick.add_argument("dir", type=Path)
    pick.add_argument("--per-phase", type=int, required=True)
    pick.add_argument("--split", choices=SPLITS, default="holdout")
    pick.add_argument("--seed", type=int, default=0)
    pick.add_argument("--out", type=Path, required=True)
    args = parser.parse_args(argv)
    if args.command == "build":
        return build(args)
    if args.command == "audit":
        return 1 if audit(args.dir, args.knightlm, args.sample) else 0
    return sample(args.dir, args.per_phase, args.split, args.seed, args.out)


if __name__ == "__main__":
    sys.exit(main())
