"""Group C. Only the training loss sees these sets, never the board input or decoder."""

import hashlib
import random
from collections import defaultdict
from functools import cache
from itertools import islice

from model.eval.positions import legal_moves
from model.tokenizer import ctok2

PROTOCOL = "move-mass/1"


@cache
def by_origin():
    groups = defaultdict(list)
    for token in range(ctok2.MOVE_FIRST, ctok2.MOVE_END):
        move = ctok2.move_of(token)
        if ctok2.move_token(move) != token:
            raise ValueError("move vocabulary failed round trip")
        groups[move[:2]].append(token)
    return dict(groups)


def targets(record):
    moves = sorted(set(legal_moves(record["fen"])))
    if not moves or record["move"] not in moves:
        raise ValueError("terminal position or illegal reference")
    return tuple(sorted(ctok2.move_token(m) for m in moves))


def expand(tokens, kind):
    if kind == "legal":
        return tokens
    if kind != "origin":
        raise ValueError("unknown move objective")
    origins = sorted({ctok2.move_of(t)[:2] for t in tokens})
    return tuple(t for src in origins for t in by_origin()[src])


def donors(rows, seed):
    """Rotate whole sets within phase and side. Group duplicate placements to avoid self-pairs."""
    strata = defaultdict(lambda: defaultdict(list))
    for i, (phase, fen, _) in enumerate(rows):
        placement, side, *_ = fen.split()
        strata[phase, side][placement].append(i)
    rng = random.Random(f"{seed}-move-mass")
    result = [None] * len(rows)
    for groups in strata.values():
        blocks = list(groups.values())
        rng.shuffle(blocks)
        indices = [i for block in blocks for i in block]
        shift = max(map(len, blocks))
        if 2 * shift > len(indices):
            raise ValueError("cannot shuffle distinct boards within phase and side")
        for i, j in zip(indices, indices[shift:] + indices[:shift], strict=True):
            result[i] = j
    return result


def collect(feed, steps):
    rows = []
    for records, _ in islice(feed, steps):
        rows.extend((r["phase"], r["fen"], targets(r)) for r in records)
    return rows


def plan(rows, kind, shuffle, seed):
    order = donors(rows, seed) if shuffle else range(len(rows))
    inputs, labels = hashlib.sha256(), hashlib.sha256()
    changed = hits = overlap = size = 0
    for i, (phase, fen, legal) in enumerate(rows):
        assigned = rows[order[i]][2]
        selected = set(expand(assigned, kind))
        inputs.update(f"{phase} {fen} {legal}\n".encode())
        labels.update(f"{order[i]} {sorted(selected)}\n".encode())
        changed += selected != set(expand(legal, kind))
        hits += bool(selected.intersection(legal))
        overlap += len(selected.intersection(legal))
        size += len(selected)
    return order, dict(
        protocol=PROTOCOL,
        kind=kind,
        shuffled=shuffle,
        rows=len(rows),
        inputs_sha256=inputs.hexdigest(),
        labels_sha256=labels.hexdigest(),
        changed_sets=changed,
        rows_with_legal_overlap=hits,
        legal_overlap=overlap,
        selected_tokens=size,
    )


def penalty(logits, token_sets, base):
    """Mean negative log probability of the selected set under the full softmax."""
    import torch

    if len(token_sets) != len(logits) or not token_sets or not all(token_sets):
        raise ValueError("expected one nonempty set per row")
    width = max(map(len, token_sets))
    padded = [list(tokens) + [-1] * (width - len(tokens)) for tokens in token_sets]
    ids = torch.tensor(padded, device=logits.device)
    scores = logits.float()
    selected = scores.gather(1, base + ids.clamp_min(0)).masked_fill(ids < 0, -torch.inf)
    loss = (scores.logsumexp(1) - selected.logsumexp(1)).mean()
    if not torch.isfinite(loss):
        raise ValueError("nonfinite move penalty")
    return loss


def objective(logits, labels, token_sets=None, base=0, weight=0.0):
    import torch

    ce = torch.nn.functional.cross_entropy(logits, labels)
    if not weight:
        return ce, None, ce.detach()
    extra = penalty(logits, token_sets, base)
    total = ce + weight * extra
    if not torch.isfinite(total):
        raise ValueError("nonfinite move objective")
    return total, extra.detach(), ce.detach()
