"""Loop pieces every KnightLM trainer shares.

The step plan, the optimizer's parameter groups, the per-step scheduler, micro-batches and accumulation windows read
off a row stream, and the clipped optimizer step. This module imports no other model module; torch and transformers
are imported inside the functions that need them, so the torch-free entry points (`model.train.run`) can import it.
"""

import json
import math


def plan_steps(n_rows, epochs, batch_size, grad_accum, max_steps=None):
    """Optimizer steps of a run: `max_steps` when set, else `epochs` times the whole steps of
    batch_size * grad_accum rows in `n_rows`."""
    per_step = batch_size * grad_accum
    return int(max_steps or epochs * (n_rows // per_step))


def trainable(module):
    """The parameters of `module` that take gradients, in registration order."""
    return [p for p in module.parameters() if p.requires_grad]


def build_param_groups(lr, parts):
    """Optimizer parameter groups, one per `(params, lr_mult)` in `parts` and in that order, each at lr * lr_mult (at
    lr itself when lr_mult is None). A part without parameters gets no group."""
    groups = []
    for params, lr_mult in parts:
        params = list(params)
        if params:
            groups.append({"params": params, "lr": lr if lr_mult is None else lr * lr_mult})
    return groups


def make_scheduler(optimizer, name, warmup_ratio, total):
    """transformers' `get_scheduler(name)` over `total` optimizer steps, with ceil(warmup_ratio * total) warmup steps.
    Step it once per optimizer step, not per epoch or micro-batch."""
    from transformers import get_scheduler

    return get_scheduler(
        name,
        optimizer,
        num_warmup_steps=math.ceil(warmup_ratio * total),
        num_training_steps=total,
    )


def next_micro(stream, batch_size, build):
    """The next micro-batch that fits, read off a row stream (`next_line()` gives a JSON line, None at the end).

    `build(rows)` turns `batch_size` parsed rows into a micro-batch dict whose `fits` says whether every row is within
    the sequence length. A micro-batch that does not fit is dropped whole, never truncated, and the reading goes on.
    Returns (micro-batch, or None when the stream ended first; rows dropped on the way)."""
    dropped = 0
    while True:
        rows = []
        while len(rows) < batch_size:
            line = stream.next_line()
            if line is None:
                return None, dropped
            rows.append(json.loads(line))
        micro = build(rows)
        if micro["fits"]:
            return micro, dropped
        dropped += len(rows)


def next_window(stream, batch_size, grad_accum, build):
    """One accumulation window: up to `grad_accum` micro-batches from `next_micro`. A window shorter than grad_accum
    means the stream ended; no optimizer step is taken on it. Returns (window, rows dropped on the way)."""
    window, dropped = [], 0
    for _ in range(grad_accum):
        micro, skipped = next_micro(stream, batch_size, build)
        dropped += skipped
        if micro is None:
            break
        window.append(micro)
    return window, dropped


def clip_and_step(params, optimizer, max_norm, scheduler=None):
    """Clip the global gradient norm of `params` to `max_norm` (a non-finite norm raises), step the optimizer, then
    the scheduler when one is given. Returns the norm before clipping, as a float."""
    import torch

    norm = float(torch.nn.utils.clip_grad_norm_(params, max_norm, error_if_nonfinite=True))
    optimizer.step()
    if scheduler is not None:
        scheduler.step()
    return norm
