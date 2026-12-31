"""Stage 3 trainer: a plain LLM learns positions from Stockfish-scored boards (docs/one-model.md).

    python -m model.train.positions --data DIR --out DIR [--mode lora|full] [--targets wc,move] ...        # CPU preflight
    python -m model.train.positions --data DIR --out DIR --gpu --max-minutes 10 ...                      # a GPU run

Each row is one ctok/2 board (`model/tokenizer/ctok2.py`) from the stage 2 shards
(`model/corpus/lichess_evals.py`), followed by its targets: by default the side to move's win chance
(`<wc:NN>`), then Stockfish's best move (`<m:uci>`); `--targets line` is Stockfish's best line ending in
its win chance instead, and `--board fen` writes the board as the FEN in ordinary text (the raw-fen arm).
The loss covers the target tokens only. The
host model's text decoder runs on the board and the output layer is applied only where a target
is predicted, so the 248k-token vocabulary costs almost nothing. Phases (opening, middlegame,
endgame) are drawn with equal weight unless `--phase-weights` says otherwise.

Without `--gpu` this is the preflight: it loads the real base on the CPU, checks the data and the
rows, and takes two optimiser steps at batch 2; nothing is launched. With `--gpu` it trains until
`--max-steps`, `--max-positions` or `--max-minutes`, logs speed, and writes `summary.json`
(positions per second, and what one night buys) and `scorecard.json`, the stage 4 card per game
stage (`model/eval/positions.py`: moves, legality, win chance, puzzles and, with `--cpl-depth`,
centipawn loss). `--score-every N` also scores a small fixed holdout every N steps, the curve.
`--save` also writes the model.

It follows BLUT's program contract, so a `blut exp` arm can run it: `BLUT_OUT_DIR` and `BLUT_SEED`
are honoured, `BLUT_SMOKE=1` caps it at 20 steps, and progress goes to stdout as `BLUT_STATUS`.
Every GPU run needs the owner's go on the exact command.
"""

import argparse
import glob
import hashlib
import json
import math
import os
import random
import subprocess
import sys
import threading
import time
from collections import Counter
from datetime import UTC, datetime
from pathlib import Path
from queue import Queue

from model.corpus.lichess_evals import standard_rights
from model.eval import positions as card
from model.eval import reading
from model.tokenizer import ctok2
from model.train import grounding, legality

PHASES = ("opening", "middlegame", "endgame")
NIGHT_HOURS = 10
LORA_TARGETS = (
    r"model\.language_model\.layers\.\d+\."
    r"(linear_attn\.(out_proj|in_proj_qkv|in_proj_z)|mlp\.(gate_proj|up_proj|down_proj)|"
    r"self_attn\.(q_proj|k_proj|v_proj|o_proj))"
)


class Refused(Exception):
    pass


def status(kind, **fields):
    print("BLUT_STATUS " + json.dumps({"kind": kind, **fields}, separators=(",", ":")), flush=True)


# --- data -------------------------------------------------------------------------------------


def shard_files(data, split, phase):
    return sorted(glob.glob(str(Path(data) / f"{split}-{phase}-*.jsonl.zst")))


def read_shard(path):
    proc = subprocess.Popen(["zstd", "-dcq", path], stdout=subprocess.PIPE, text=True)
    try:
        for line in proc.stdout:
            if line.strip():
                yield json.loads(line)
    finally:
        proc.stdout.close()
        proc.kill()
        proc.wait()


def phase_stream(files, rng, buffer_rows):
    """Endless records of one phase: shards in a shuffled order each pass, through a shuffle buffer."""
    if not files:
        return
    buffer = []
    while True:
        order = list(files)
        rng.shuffle(order)
        for path in order:
            for record in read_shard(path):
                if len(buffer) < buffer_rows:
                    buffer.append(record)
                    continue
                i = rng.randrange(len(buffer))
                yield buffer[i]
                buffer[i] = record


def mixed_stream(data, split, weights, seed, buffer_rows=20000):
    rng = random.Random(seed)
    streams, kept = [], []
    for phase, weight in zip(PHASES, weights, strict=True):
        files = shard_files(data, split, phase)
        if weight > 0 and files:
            streams.append(phase_stream(files, random.Random(f"{seed}-{phase}"), buffer_rows))
            kept.append(weight)
    if not streams:
        raise Refused(f"no {split} shards in {data}")
    while True:
        yield next(rng.choices(streams, weights=kept)[0])


IGNORE = -100  # the label of a padded target position; cross-entropy skips it


def encode_batch(records, targets, base, pad_id, board=None):
    """(input_ids, attention_mask, target_positions, target_ids) as nested lists, right-padded.

    `board(fen)` gives the model's ids for a board (`model.eval.positions.board_view`); the default is the ctok/2 row.
    A `line` target has a length of its own, so shorter rows repeat their last target position with an ignored label.
    """
    board = board or card.board_view("ctok2", base)
    rows, positions, labels = [], [], []
    for record in records:
        _, wanted = ctok2.encode_row(record, targets)
        ids = board(record["fen"])
        rows.append(ids + [base + t for t in wanted[:-1]])
        first = len(ids) - 1  # the hidden state at the board's last token predicts the first target
        positions.append([first + k for k in range(len(wanted))])
        labels.append([base + t for t in wanted])
    width = max(len(r) for r in rows)
    mask = [[1] * len(r) + [0] * (width - len(r)) for r in rows]
    rows = [r + [pad_id] * (width - len(r)) for r in rows]
    most = max(len(p) for p in positions)
    positions = [p + [p[-1]] * (most - len(p)) for p in positions]
    labels = [lab + [IGNORE] * (most - len(lab)) for lab in labels]
    return rows, mask, positions, labels


def question_batch(records, tasks, rng, base, pad_id, board, shuffle_rng=None):
    """One independent query per row. Only the queried answer contributes loss."""
    questions = [reading.sample(r["fen"], rng.choice(tasks), rng, enrich=True) for r in records]
    return pack_questions(records, questions, base, pad_id, board, shuffle_rng)


def pack_questions(records, questions, base, pad_id, board, shuffle_rng=None):
    rows = [board(r["fen"]) + [base + t for t in q.suffix] for r, q in zip(records, questions, strict=True)]
    width = max(map(len, rows))
    mask = [[1] * len(row) + [0] * (width - len(row)) for row in rows]
    positions = [[len(row) - 1] for row in rows]
    rows = [row + [pad_id] * (width - len(row)) for row in rows]
    labels = [[base + q.answer] for q in questions]
    if shuffle_rng is not None:
        # Shuffle within the answer type. Never substitute a piece for a check flag.
        groups = {}
        for index, question in enumerate(questions):
            groups.setdefault(question.kind, []).append(index)
        for indices in groups.values():
            shuffled = [labels[i] for i in indices]
            shuffle_rng.shuffle(shuffled)
            for i, label in zip(indices, shuffled, strict=True):
                labels[i] = label
    return rows, mask, positions, labels


def reconstruction_batches(records, depth, rng, base, pad_id, board):
    """One independent forward pass per query, at most the main batch size at once."""
    from model.eval.explain import Board

    by_row = []
    for record in records:
        root = Board(record["fen"])
        nxt = root
        moves = []
        for _ in range(depth):
            legal = sorted(nxt.legal_moves())
            if not legal:
                break
            moves.append(rng.choice(legal))
            nxt = nxt.after(moves[-1])
        by_row.append(reading.successor(root, moves))
    for group in zip(*by_row, strict=True):
        yield pack_questions(records, group, base, pad_id, board)


def batches(stream, batch_size, targets, base, pad_id, skipped, board=None):
    while True:
        records = []
        while len(records) < batch_size:
            record = next(stream)
            try:
                ctok2.encode_row(record, targets)
            except ctok2.EncodeError:
                skipped["encode"] += 1
                continue
            if not standard_rights(record["fen"]):
                skipped["nonstandard_castling"] = skipped.get("nonstandard_castling", 0) + 1
                continue
            records.append(record)
        yield records, encode_batch(records, targets, base, pad_id, board)


def prefetch(iterator, depth=8):
    queue = Queue(maxsize=depth)

    def fill():
        try:
            for item in iterator:
                queue.put(item)
        except Exception as error:  # surfaced in the training thread
            queue.put(error)

    threading.Thread(target=fill, daemon=True).start()
    while True:
        item = queue.get()
        if isinstance(item, Exception):
            raise item
        yield item


def check_data(data):
    manifest = Path(data) / "manifest.json"
    if not manifest.exists():
        raise Refused(f"no manifest.json in {data} (build it with model.corpus.lichess_evals)")
    meta = json.loads(manifest.read_text())
    if meta.get("format") != "knightlm-evals/1":
        raise Refused(f"{manifest}: format {meta.get('format')!r}, expected knightlm-evals/1")
    counts = {phase: len(shard_files(data, "train", phase)) for phase in PHASES}
    if not any(counts.values()):
        raise Refused(f"no train shards in {data}")
    return meta, counts


# --- model ------------------------------------------------------------------------------------


FAST_KERNELS = (
    "FusedRMSNormGated",
    "causal_conv1d_fn",
    "causal_conv1d_update",
    "chunk_gated_delta_rule",
    "fused_recurrent_gated_delta_rule",
)


def use_torch_kernels():
    """The CPU preflight: Qwen3.5's fast kernels are CUDA-only, so use the torch fallback."""
    try:
        import transformers.models.qwen3_5.modeling_qwen3_5 as qwen
    except ImportError:
        return
    for name in FAST_KERNELS:
        if hasattr(qwen, name):
            setattr(qwen, name, None)
    qwen.is_fast_path_available = False


def load(base_dir, mode, device, rank, alpha, seed):
    import torch
    from transformers import AutoModelForImageTextToText, AutoTokenizer

    from model.tokenizer import hf

    if device == "cpu":
        use_torch_kernels()

    tokenizer = AutoTokenizer.from_pretrained(base_dir, local_files_only=True)
    dtype = torch.bfloat16 if device == "cuda" else torch.float32
    model = AutoModelForImageTextToText.from_pretrained(base_dir, dtype=dtype, local_files_only=True)
    base = hf.extend_tokenizer(tokenizer, ctok2.TOKENS)
    model.resize_token_embeddings(len(tokenizer), pad_to_multiple_of=64, mean_resizing=False)
    embed = model.get_input_embeddings().weight
    hf.init_new_rows(embed.data, tokenizer, base, seed=seed, tokens=ctok2.TOKENS)
    tied = model.get_output_embeddings().weight.data_ptr() == embed.data_ptr()
    if not tied:
        hf.init_new_rows(model.get_output_embeddings().weight.data, tokenizer, base, seed=seed, tokens=ctok2.TOKENS)
    for p in model.model.visual.parameters():
        p.requires_grad_(False)
    if mode == "lora":
        from peft import LoraConfig, get_peft_model

        config = LoraConfig(
            r=rank,
            lora_alpha=alpha,
            target_modules=LORA_TARGETS,
            trainable_token_indices={"embed_tokens": list(range(base, base + ctok2.SIZE))},
        )
        model = get_peft_model(model, config)
        core = model.get_base_model()
    else:
        core = model
    model.to(device)
    return model, core, tokenizer, base, tied


def forward_targets(core, input_ids, attention_mask, positions):
    """Logits at the target positions only: (rows * targets, vocab)."""
    import torch

    hidden = core.model(input_ids=input_ids, attention_mask=attention_mask).last_hidden_state
    rows = torch.arange(hidden.shape[0], device=hidden.device).unsqueeze(1).expand_as(positions)
    picked = hidden[rows, positions]  # (B, T, H)
    return core.lm_head(picked).float().reshape(-1, core.lm_head.weight.shape[0])


def to_tensors(batch, device):
    import torch

    rows, mask, positions, labels = batch
    return (
        torch.tensor(rows, device=device),
        torch.tensor(mask, device=device),
        torch.tensor(positions, device=device),
        torch.tensor(labels, device=device).reshape(-1),
    )


# --- scoring ----------------------------------------------------------------------------------


# --- training ---------------------------------------------------------------------------------


def lr_at(step, total, peak, warmup):
    if step < warmup:
        return peak * (step + 1) / warmup
    if not total:
        return peak
    progress = min(1.0, (step - warmup) / max(1, total - warmup))
    return peak * 0.5 * (1 + math.cos(math.pi * progress))


def train(args):
    import torch

    device = "cuda" if args.gpu else "cpu"
    if args.gpu and not torch.cuda.is_available():
        raise Refused("--gpu but CUDA is not available")
    meta, shard_counts = check_data(args.data)
    scorer = None
    if args.cpl_depth:  # find Stockfish now, not after an hour of training
        from model.eval.engine import StockfishScorer

        try:
            scorer = StockfishScorer(depth=args.cpl_depth)
        except FileNotFoundError as error:
            raise Refused(f"--cpl-depth needs Stockfish and the knightlm binary: {error}") from error
    torch.manual_seed(args.seed)
    model, core, tokenizer, base, tied = load(args.base_dir, args.mode, device, args.rank, args.alpha, args.seed)
    pad_id = tokenizer.pad_token_id if tokenizer.pad_token_id is not None else tokenizer.eos_token_id
    trainable = [p for p in model.parameters() if p.requires_grad]
    n_trainable = sum(p.numel() for p in trainable)
    optimizer = torch.optim.AdamW(trainable, lr=args.lr, weight_decay=0.0, fused=device == "cuda")
    skipped = {"encode": 0}
    board = card.board_view(args.board, base, tokenizer)

    def training_batches(counts):
        stream = mixed_stream(args.data, "train", args.phase_weights, args.seed)
        return batches(stream, args.batch_size, args.targets, base, pad_id, counts, board)

    move_plan = None
    if args.move_weight:
        rows = legality.collect(training_batches(Counter()), args.max_steps)
        order, move_plan = legality.plan(rows, args.move_mass, args.shuffle_mass, args.seed)
    feed = prefetch(training_batches(skipped))
    query_rng = random.Random(f"{args.seed}-questions")
    reconstruction_rng = random.Random(f"{args.seed}-reconstruction")
    shuffle_rng = random.Random(f"{args.seed}-shuffle") if args.shuffle_questions or args.shuffle_transitions else None
    supervision = Counter()
    question_inputs = hashlib.sha256()
    sample_seed = args.seed + 1 if args.eval_seed is None else args.eval_seed
    holdout = card.holdout_rows(args.data, args.holdout_rows, sample_seed)
    puzzles = card.puzzle_rows(args.data, args.puzzles, sample_seed)
    curve_rows = [r for phase in PHASES for r in [x for x in holdout if x["phase"] == phase][: args.curve_rows]]
    predict = card.TorchPredict(core, base, pad_id, device, board)
    curve, paused = [], 0.0
    total = args.max_steps
    if args.max_positions:
        total = min(total or 10**12, math.ceil(args.max_positions / args.batch_size))
    header = {
        "started": datetime.now(UTC).isoformat(timespec="seconds"),
        "device": torch.cuda.get_device_name() if args.gpu else "cpu",
        "mode": args.mode,
        "targets": list(args.targets),
        "board": args.board,
        "read_boards_per_stage": args.read_boards,
        "move_mass": move_plan,
        "move_weight": args.move_weight,
        "shuffle_questions": args.shuffle_questions,
        "shuffle_transitions": args.shuffle_transitions,
        "grounding_protocol": grounding.PROTOCOL if set(args.questions) & set(grounding.TASKS) else None,
        "tie_policy": card.TIE_POLICY,
        "successor_depths": args.successor_depths,
        "reconstruct_depth": args.reconstruct_depth,
        "question_tasks": list(args.questions),
        "question_weight": args.question_weight if args.questions or args.reconstruct_depth else 0,
        "question_protocol": reading.PROTOCOL if args.questions or args.reconstruct_depth else None,
        "batch_size": args.batch_size,
        "lr": args.lr,
        "rank": args.rank if args.mode == "lora" else None,
        "trainable_parameters": n_trainable,
        "tied_embeddings": tied,
        "ctok_base": base,
        "ctok_vocab_sha256": ctok2.vocab_sha256(),
        "data": str(args.data),
        "data_counts": meta.get("counts"),
        "train_shards": shard_counts,
        "phase_weights": list(args.phase_weights),
        "seed": args.seed,
        "holdout_rows_per_stage": args.holdout_rows,
        "puzzles_per_stage": args.puzzles,
        "cpl_depth": args.cpl_depth or None,
    }
    print(json.dumps(header), flush=True)
    metrics = args.out / "metrics.jsonl"
    metrics.write_text("")

    def record_metric(entry):
        with metrics.open("a") as log:
            log.write(json.dumps(entry) + "\n")

    model.train()
    step, positions, start, timed_start, timed_positions = 0, 0, time.perf_counter(), None, 0
    limit_s = args.max_minutes * 60 if args.max_minutes else None
    while True:
        if total and step >= total:
            break
        if limit_s and time.perf_counter() - start >= limit_s:
            break
        records, batch = next(feed)
        ids, mask, pos, labels = to_tensors(batch, device)
        lr = lr_at(step, total, args.lr, args.warmup_steps)
        for group in optimizer.param_groups:
            group["lr"] = lr
        logits = forward_targets(core, ids, mask, pos)
        sets = None
        if move_plan:
            sets = []
            for i, r in enumerate(records, positions):
                if rows[i][:2] != (r["phase"], r["fen"]):
                    raise Refused("move supervision stream changed")
                sets.append(legality.expand(rows[order[i]][2], args.move_mass))
        loss, extra = legality.objective(logits, labels, sets, base, args.move_weight)
        loss.backward()
        del logits
        if args.questions:
            if args.questions[0] in grounding.TASKS:
                qs, counts = grounding.batch(records, args.questions[0], query_rng, shuffle_rng)
                supervision.update(counts)
                for record, query in zip(records, qs, strict=True):
                    question_inputs.update(
                        json.dumps([record["fen"], query.suffix], separators=(",", ":")).encode() + b"\n"
                    )
                aux = pack_questions(records, qs, base, pad_id, board)
            else:
                aux = question_batch(records, args.questions, query_rng, base, pad_id, board, shuffle_rng)
            qids, qmask, qpos, qlabels = to_tensors(aux, device)
            qloss = torch.nn.functional.cross_entropy(forward_targets(core, qids, qmask, qpos), qlabels)
            (args.question_weight * qloss).backward()
        if args.reconstruct_depth:
            reconstruction_loss = 0.0
            for aux in reconstruction_batches(records, args.reconstruct_depth, reconstruction_rng, base, pad_id, board):
                qids, qmask, qpos, qlabels = to_tensors(aux, device)
                part = (
                    torch.nn.functional.cross_entropy(forward_targets(core, qids, qmask, qpos), qlabels)
                    / reading.BOARD_QUESTIONS
                )
                (args.question_weight * part).backward()
                reconstruction_loss = reconstruction_loss + part.detach()
        torch.nn.utils.clip_grad_norm_(trainable, 1.0)
        optimizer.step()
        optimizer.zero_grad(set_to_none=True)
        step += 1
        positions += len(batch[0])
        if step == args.warmup_timing_steps:
            if device == "cuda":
                torch.cuda.synchronize()
                torch.cuda.reset_peak_memory_stats()
            timed_start, timed_positions = time.perf_counter(), positions
        if step % args.log_every == 0 or (total and step == total):
            if device == "cuda":
                torch.cuda.synchronize()
            now = time.perf_counter()
            busy = now - timed_start - paused if timed_start else 0
            rate = (positions - timed_positions) / busy if busy > 0 else None
            vram = round(torch.cuda.max_memory_allocated() / 2**20) if device == "cuda" else 0
            row = {
                "step": step,
                "positions": positions,
                "loss": round(loss.item(), 4),
                "lr": lr,
                "positions_per_s": round(rate, 1) if rate else None,
                "elapsed_s": round(now - start, 1),
                "vram_mb": vram,
            }
            if extra is not None:
                row["move_penalty"] = round(extra.item(), 6)
                row["move_ce"] = round(loss.item() - args.move_weight * extra.item(), 6)
            if args.questions:
                row["question_loss"] = round(qloss.item(), 4)
                if supervision:
                    row["supervision"] = dict(supervision)
                    if args.shuffle_transitions:
                        row["transition_changed_fraction"] = (
                            supervision["labels_changed"] / supervision["transition_rows"]
                        )
            if args.reconstruct_depth:
                row["reconstruction_loss"] = round(reconstruction_loss.item(), 4)
            record_metric(row)
            status("step", step=step, total=total or 0, loss=row["loss"], lr=lr, vram_mb=vram)
        if args.score_every and step % args.score_every == 0 and curve_rows:
            began = time.perf_counter()
            point = {"step": step, "positions": positions, **curve_point(curve_rows, args.targets, predict)}
            curve.append(point)
            record_metric({"curve": point})
            status("eval", **point)
            if timed_start:  # the speed clock leaves out the time spent scoring
                paused += time.perf_counter() - began
    if device == "cuda":
        torch.cuda.synchronize()
    end = time.perf_counter()
    timed = (end - timed_start - paused) if timed_start else None
    rate = (positions - timed_positions) / timed if timed else None
    tokens_per_row = sum(len(r) for r in batch[0]) / len(batch[0])
    if args.save:  # before the card, so a failure while scoring cannot lose the run
        save(model, tokenizer, base, args.out / "model", args.mode, args.targets, args.board)
    scores = None
    if holdout and {"move", "line"} & set(args.targets):  # every run plays a move
        status("eval", rows=len(holdout), puzzles=len(puzzles))
        scores = card.scorecard(
            holdout,
            args.targets,
            predict,
            puzzles=puzzles,
            cpl_depth=args.cpl_depth,
            scorer=scorer,
            read_boards=args.read_boards,
            successor_depths=args.successor_depths,
        )
        scores["sample_seed"] = sample_seed
        scores["curve"] = curve
        scores["gates"]["curve_rising"] = rising(curve)
        (args.out / "scorecard.json").write_text(json.dumps(scores, indent=2) + "\n")
    summary = {
        **header,
        "finished": datetime.now(UTC).isoformat(timespec="seconds"),
        "steps": step,
        "positions": positions,
        "wall_s": round(end - start, 1),
        "timed_from_step": args.warmup_timing_steps if timed_start else None,
        "positions_per_s": round(rate, 1) if rate else None,
        "tokens_per_s": round(rate * tokens_per_row) if rate else None,
        "padded_tokens_per_row": round(tokens_per_row, 1),
        f"positions_per_{NIGHT_HOURS}h_night": round(rate * 3600 * NIGHT_HOURS) if rate else None,
        "peak_vram_mb": round(torch.cuda.max_memory_allocated() / 2**20) if device == "cuda" else None,
        "final_loss": round(loss.item(), 4),
        "skipped_rows": skipped,
        "supervision": dict(supervision),
        "question_input_sha256": question_inputs.hexdigest() if supervision else None,
        "holdout": scores,
    }
    if args.save:
        summary["saved"] = str(args.out / "model")
    (args.out / "summary.json").write_text(json.dumps(summary, indent=2) + "\n")
    print(json.dumps(summary), flush=True)
    status("done")
    return summary


def curve_point(rows, targets, predict):
    """Move agreement and the unmasked legal rate per game stage on a fixed holdout: one point of the curve."""
    answers = card.decode([r["fen"] for r in rows], targets, predict)
    scored = card.score_rows(rows, answers)
    return {phase: {k: e[k] for k in ("move_top1", "legal_unmasked")} for phase, e in scored.items()}


def rising(curve):
    """Whether move agreement, averaged over the stages, is higher at the last point than halfway; None if too short.

    Every point scores the same rows, so the comparison is paired. The whole curve is in the card to judge by eye.
    """
    if len(curve) < 3:
        return None

    def level(point):
        return sum(point[p]["move_top1"] for p in PHASES if p in point) / sum(p in point for p in PHASES)

    return level(curve[-1]) > level(curve[len(curve) // 2])


def save(model, tokenizer, base, out, mode, targets, board="ctok2"):
    out.mkdir(parents=True, exist_ok=True)
    model.save_pretrained(out)
    tokenizer.save_pretrained(out)
    manifest = {**ctok2.manifest(), "base": base, "mode": mode, "targets": list(targets), "board": board}
    (out / "ctok-manifest.json").write_text(json.dumps(manifest, indent=2, sort_keys=True) + "\n")


def parse(argv=None):
    from model.train.bases import BASES

    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("--data", type=Path, required=True, help="a stage 2 directory (knightlm-evals/1)")
    p.add_argument("--out", type=Path, default=os.environ.get("BLUT_OUT_DIR"), help="a new directory")
    p.add_argument("--base", default="qwen3_5-0.8b", choices=sorted(BASES))
    p.add_argument("--base-dir", type=Path, help="default: the pinned directory of --base")
    p.add_argument("--mode", choices=("lora", "full"), default="lora")
    p.add_argument(
        "--targets", default="wc,move", help="wc and/or move, in output order; or line alone (best line, then verdict)"
    )
    p.add_argument("--board", choices=card.BOARD_VIEWS, default="ctok2", help="fen: the FEN as ordinary text")
    p.add_argument("--batch-size", type=int, default=128)
    p.add_argument("--lr", type=float, default=None, help="default 2e-4 (lora) or 2e-5 (full)")
    p.add_argument("--rank", type=int, default=16)
    p.add_argument("--alpha", type=int, default=32)
    p.add_argument("--warmup-steps", type=int, default=50)
    p.add_argument("--max-steps", type=int, default=0)
    p.add_argument("--max-positions", type=int, default=0)
    p.add_argument("--max-minutes", type=float, default=0)
    p.add_argument("--phase-weights", default="1,1,1", help="opening,middlegame,endgame")
    p.add_argument(
        "--questions",
        nargs="+",
        choices=reading.TASKS + grounding.TASKS,
        default=[],
        help="one uniformly sampled auxiliary task per training row",
    )
    p.add_argument(
        "--shuffle-questions", action="store_true", help="negative control: shuffle labels within each kind in a batch"
    )
    p.add_argument(
        "--shuffle-transitions",
        action="store_true",
        help="shuffle only the after-move answers in the transition recipe",
    )
    p.add_argument("--question-weight", type=float, default=0.25, help="multiplier on mean question cross-entropy")
    p.add_argument(
        "--read-boards",
        type=int,
        default=0,
        help="holdout boards per phase to read (0: off, match --holdout-rows to gate)",
    )
    p.add_argument(
        "--successor-depths",
        type=int,
        nargs="+",
        choices=range(1, ctok2.MAX_LINE + 1),
        default=[],
        help="also score full successors for these ply depths",
    )
    p.add_argument(
        "--reconstruct-depth",
        type=int,
        choices=range(ctok2.MAX_LINE + 1),
        default=0,
        help="train on all 71 successor queries at this depth per row (expensive)",
    )
    p.add_argument("--holdout-rows", type=int, default=1000, help="holdout positions per game stage, scored at the end")
    p.add_argument("--puzzles", type=int, default=300, help="holdout puzzles per game stage, scored at the end")
    p.add_argument("--cpl-depth", type=int, default=0, help="Stockfish depth for centipawn loss at the end (0: off)")
    p.add_argument("--score-every", type=int, default=0, help="score the curve rows every N steps (0: off)")
    p.add_argument("--curve-rows", type=int, default=200, help="holdout positions per game stage for the curve")
    p.add_argument("--log-every", type=int, default=20)
    p.add_argument("--warmup-timing-steps", type=int, default=10, help="steps before the speed clock starts")
    p.add_argument("--eval-seed", type=int, help="fixed holdout and puzzle seed (default: training seed + 1)")
    p.add_argument("--seed", type=int, default=int(os.environ.get("BLUT_SEED", "42")))
    p.add_argument("--save", action="store_true")
    p.add_argument("--gpu", action="store_true", help="train on the GPU; without it, the CPU preflight")
    p.add_argument("--move-mass", choices=("origin", "legal"), help="reward probability on this move set")
    p.add_argument("--move-weight", type=float, default=0.0, help="move set penalty coefficient")
    p.add_argument("--shuffle-mass", action="store_true", help="reassign sets within phase and side")
    args = p.parse_args(argv)
    if args.out is None:
        p.error("--out (or BLUT_OUT_DIR) is required")
    if not 0 <= args.read_boards <= args.holdout_rows:
        p.error("require 0 <= --read-boards <= --holdout-rows")
    if not math.isfinite(args.question_weight) or args.question_weight <= 0:
        p.error("--question-weight must be finite and positive")
    if args.successor_depths and not args.read_boards:
        p.error("--successor-depths requires --read-boards")
    if args.reconstruct_depth and args.questions:
        p.error("choose either full reconstruction or sampled questions")
    if args.shuffle_questions and not args.questions:
        p.error("--shuffle-questions requires --questions")
    if len(set(args.questions)) != len(args.questions):
        p.error("duplicate --questions task")
    if set(args.questions) & set(grounding.TASKS):
        if len(args.questions) != 1 or args.shuffle_questions:
            p.error("balanced and transition are standalone recipes; use --shuffle-transitions for B2")
        multiple = 16 if args.questions == ["transition"] else 2
        if args.batch_size <= 0 or args.batch_size % multiple:
            p.error(f"this recipe requires a positive batch multiple of {multiple}")
    if args.shuffle_transitions and args.questions != ["transition"]:
        p.error("--shuffle-transitions requires --questions transition")
    args.targets = tuple(t.strip() for t in args.targets.split(",") if t.strip())
    known = all(t in ctok2.TARGETS for t in args.targets)
    if not args.targets or not known or len(set(args.targets)) < len(args.targets):
        p.error("--targets takes wc and/or move, or line")
    if "line" in args.targets and len(args.targets) > 1:
        p.error("--targets line stands alone: it starts with the move and ends with the win chance")
    if not math.isfinite(args.move_weight) or args.move_weight < 0:
        p.error("--move-weight must be finite and nonnegative")
    if bool(args.move_mass) != bool(args.move_weight) or args.shuffle_mass and not args.move_mass:
        p.error("--move-mass requires a positive --move-weight and vice versa, including for --shuffle-mass")
    if args.move_mass:
        if args.targets != ("move",) or args.questions or args.reconstruct_depth:
            p.error("--move-mass requires move only, without auxiliary questions")
        if args.max_steps <= 0 or args.max_minutes or args.max_positions or args.batch_size <= 0:
            p.error("--move-mass requires a fixed positive batch size and --max-steps only")
    args.phase_weights = tuple(float(w) for w in args.phase_weights.split(","))
    if len(args.phase_weights) != 3 or min(args.phase_weights) < 0 or not any(args.phase_weights):
        p.error("--phase-weights takes three non-negative numbers, not all zero")
    args.base_dir = args.base_dir or Path(BASES[args.base]["dir"])
    if args.lr is None:
        args.lr = 2e-4 if args.mode == "lora" else 2e-5
    if os.environ.get("BLUT_SMOKE") == "1":
        args.max_steps = min(args.max_steps or 20, 20)
    if not args.gpu:  # the preflight: two steps at batch 2 on the CPU, a small holdout check
        # Hide the GPU before torch is imported: some kernel libraries open a CUDA context on import.
        os.environ["CUDA_VISIBLE_DEVICES"] = ""
        args.batch_size, args.max_steps, args.max_minutes, args.max_positions = 2, 2, 0, 0
        args.holdout_rows, args.log_every, args.warmup_timing_steps, args.warmup_steps = 2, 1, 1, 1
        if args.questions == ["transition"]:
            args.batch_size = 16
        if args.move_mass:
            args.batch_size = 16  # two batches need enough donors for all six strata
        args.read_boards = min(args.read_boards, args.holdout_rows)
        args.puzzles, args.cpl_depth, args.score_every, args.curve_rows = 1, 0, 1, 1
    return args


def main(argv=None):
    args = parse(argv)
    try:
        if not (args.base_dir / "config.json").exists():
            raise Refused(f"base weights not found: {args.base_dir}")
        if args.out.exists() and any(args.out.iterdir()):
            raise Refused(f"{args.out} is not empty; use a new --out")
        args.out.mkdir(parents=True, exist_ok=True)
        summary = train(args)
    except Refused as error:
        print(f"REFUSED: {error}", file=sys.stderr)
        status("failed", reason=str(error))
        return 2
    if not args.gpu:
        print("preflight: ok (nothing was launched; add --gpu to train)", file=sys.stderr)
    return 0 if summary["steps"] else 3


if __name__ == "__main__":
    sys.exit(main())
