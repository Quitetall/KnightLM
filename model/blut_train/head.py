"""The move-head (arm S1) loop body of `model.policy_head.joint.train_loop`.

One micro-batch's losses (`micro_step`) and one optimizer step over an accumulation window (`window_step`), on
micro-batches from `joint.make_batch`. The head loss is row-weighted over the window and the language loss
token-weighted: each micro-batch adds head_weight * its head loss * its rows / the window's rows, plus its language
loss * its loss tokens / the window's loss tokens (`window_totals`). `loss_segments` gives the completion spans that
carry the language loss. `joint.train_loop` runs these functions; a recipe that calls them trains the same way.
"""

from model.blut_train import common
from model.policy_head.joint import head_forward, loss_segments, make_batch

__all__ = [
    "head_forward",
    "loss_segments",
    "make_batch",
    "micro_step",
    "param_parts",
    "window_step",
    "window_totals",
]


def param_parts(model, head, cfg, joint):
    """The `(params, lr_mult)` parts for `common.build_param_groups`: the head at head_lr_mult, then in joint mode
    the host's trainable (adapter) parameters at the base rate. Returns (parts, adapter parameters)."""
    adapter = common.trainable(model) if joint else []
    return [(head.parameters(), cfg["head_lr_mult"]), (adapter, None)], adapter


def window_totals(window):
    """The window's denominators: its rows (the head loss is row-weighted) and its loss tokens (the language loss is
    token-weighted)."""
    return sum(m["rows"] for m in window), sum(m["lm_tokens"] for m in window)


def micro_step(model, head, batch, cfg, totals):
    """Forward one micro-batch: the head's legal-masked cross-entropy on the head-read ids and, in joint mode, the
    host's language loss on the conditioned example. `totals` is `window_totals` of the batch's window.

    Returns {"loss": the batch's weighted share of the window loss (call backward on it), "parts": {"head_loss",
    "hits", "lm_loss"}}: the batch's mean head loss, its correct masked argmaxes and its mean language loss, as
    floats (lm_loss is None in head-only mode)."""
    import torch.nn.functional as F

    from model.policy_head.head import mask_logits

    joint = cfg["mode"] == "joint"
    n_row, n_tok = totals
    ids, attn = batch["read"]
    raw = head_forward(model, head, ids, attn, train_host=joint)
    masked = mask_logits(raw, batch["mask"])
    h_loss = F.cross_entropy(masked, batch["target"])
    loss = cfg["head_weight"] * h_loss * (batch["rows"] / n_row)
    parts = {
        "head_loss": float(h_loss.detach()),
        "hits": float((masked.argmax(-1) == batch["target"]).sum()),
        "lm_loss": None,
    }
    if joint:
        lm_loss = model(**batch["lm"], use_cache=False).loss
        loss = loss + lm_loss * (batch["lm_tokens"] / n_tok)
        parts["lm_loss"] = float(lm_loss.detach())
    return {"loss": loss, "parts": parts}


def window_step(model, head, window, cfg, optimizer, scheduler, params, step):
    """One optimizer step over an accumulation window: zero the gradients, then for each micro-batch `micro_step` and
    backward (a non-finite loss raises before it), then clip `params` to max_grad_norm and step the optimizer and the
    scheduler. `step` is the number of steps already taken; errors name the step this one would be.

    Returns the step's metrics: head_loss (row-weighted mean), head_top1, lm_loss (token-weighted mean, None in
    head-only mode), grad_norm (before clipping) and lr (the head group's, after the scheduler step)."""
    import torch

    joint = cfg["mode"] == "joint"
    totals = n_row, n_tok = window_totals(window)
    optimizer.zero_grad(set_to_none=True)
    lm_sum = head_sum = hit = 0.0
    for m in window:
        out = micro_step(model, head, m, cfg, totals)
        head_sum += out["parts"]["head_loss"] * m["rows"]
        hit += out["parts"]["hits"]
        if joint:
            lm_sum += out["parts"]["lm_loss"] * m["lm_tokens"]
        if not torch.isfinite(out["loss"]):
            raise RuntimeError(f"non-finite loss at step {step + 1}")
        out["loss"].backward()
    norm = common.clip_and_step(params, optimizer, cfg["max_grad_norm"], scheduler)
    return {
        "head_loss": head_sum / n_row,
        "head_top1": hit / n_row,
        "lm_loss": (lm_sum / n_tok) if joint else None,
        "grad_norm": norm,
        "lr": scheduler.get_last_lr()[0],
    }
