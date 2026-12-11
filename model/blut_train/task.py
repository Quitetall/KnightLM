"""The loop body of `model.encoder.task.train_loop`: the board-encoder arms (T4, T5) and the masked text-only adapter.

One micro-batch's language loss (`micro_step`) and one optimizer step over an accumulation window (`window_step`), on
micro-batches from `task.make_batch`. The loss is token-weighted over the window: each micro-batch adds its mean loss
* its loss tokens / the window's loss tokens. With an encoder and a projector the host reads the projected board tokens
in its `<image>` slots; with both None it is the text-only loop of `model.train.masked`. `task.train_loop` runs these
functions; a recipe that calls them trains the same way.
"""

from model.blut_train import common


def param_parts(model, projector, cfg):
    """The `(params, lr_mult)` parts for `common.build_param_groups`: the projector at projector_lr_mult (none when
    `projector` is None), then in joint mode the host's trainable (adapter) parameters at the base rate. Returns
    (parts, adapter parameters)."""
    adapter = common.trainable(model) if cfg["mode"] == "joint" else []
    parts = [] if projector is None else [(projector.parameters(), cfg["projector_lr_mult"])]
    return [*parts, (adapter, None)], adapter


def window_tokens(window):
    """The window's loss tokens, the denominator of its token-weighted loss."""
    return sum(m["lm_tokens"] for m in window)


def micro_step(model, encoder, projector, batch, n_tok):
    """Forward one micro-batch. `n_tok` is `window_tokens` of its window; the encoder runs without gradients.

    Returns {"loss": the batch's weighted share of the window loss (call backward on it), "parts": {"lm_loss": its
    mean language loss, as a float}}."""
    import torch

    from model.encoder.inject import host_forward

    if encoder is None:
        lm_loss = model(**batch["lm"], use_cache=False).loss
    else:
        with torch.no_grad():
            tokens = encoder(batch["planes"])
        lm_loss = host_forward(
            model,
            batch["lm"]["input_ids"],
            projector(tokens),
            attention_mask=batch["lm"]["attention_mask"],
            labels=batch["lm"]["labels"],
            use_cache=False,
        ).loss
    return {"loss": lm_loss * (batch["lm_tokens"] / n_tok), "parts": {"lm_loss": float(lm_loss.detach())}}


def window_step(model, encoder, projector, window, cfg, optimizer, scheduler, params, step):
    """One optimizer step over an accumulation window: zero the gradients, then for each micro-batch `micro_step` and
    backward (a non-finite loss raises before it), then clip `params` to max_grad_norm and step the optimizer and the
    scheduler. `step` is the number of steps already taken; errors name the step this one would be.

    Returns the step's metrics: lm_loss (token-weighted mean), grad_norm (before clipping), lr (the first group's,
    after the scheduler step) and rows."""
    import torch

    n_tok = window_tokens(window)
    optimizer.zero_grad(set_to_none=True)
    lm_sum = 0.0
    for m in window:
        out = micro_step(model, encoder, projector, m, n_tok)
        if not torch.isfinite(out["loss"]):
            raise RuntimeError(f"non-finite loss at step {step + 1}")
        out["loss"].backward()
        lm_sum += out["parts"]["lm_loss"] * m["lm_tokens"]
    norm = common.clip_and_step(params, optimizer, cfg["max_grad_norm"], scheduler)
    return {
        "lm_loss": lm_sum / n_tok,
        "grad_norm": norm,
        "lr": scheduler.get_last_lr()[0],
        "rows": sum(m["rows"] for m in window),
    }
