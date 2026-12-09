"""Language-model loop pieces of the reference trainer `model.train.harness`.

Batches of encoded examples (`(prompt_ids, ids)` pairs), their tensors, the token-weighted holdout loss and one
optimizer step on the language loss. `harness.train` runs these functions.
"""

import math

from model.blut_train import common


def batches(examples, batch_size):
    """Consecutive batches of `batch_size` examples, the last one possibly shorter."""
    for start in range(0, len(examples), batch_size):
        yield examples[start : start + batch_size]


def tensors(batch, pad_id, device, *, generate=False):
    """Tensors of one batch of `(prompt_ids, ids)` examples, on `device`.

    Training (default): input_ids, attention_mask and labels, right-padded with pad_id; labels are -100 over the
    prompt and the padding, so only the completion carries loss. generate=True: the prompts alone, left-padded, as
    input_ids and attention_mask for `generate`."""
    import torch

    sequences = [prefix if generate else ids for prefix, ids in batch]
    width = max(map(len, sequences))
    input_ids, attention_mask, labels = [], [], []
    for (prefix, _), ids in zip(batch, sequences, strict=True):
        pad = [pad_id] * (width - len(ids))
        if generate:
            input_ids.append(pad + ids)
            attention_mask.append([0] * len(pad) + [1] * len(ids))
        else:
            input_ids.append(ids + pad)
            attention_mask.append([1] * len(ids) + [0] * len(pad))
            labels.append([-100] * len(prefix) + ids[len(prefix) :] + [-100] * len(pad))
    values = {"input_ids": input_ids, "attention_mask": attention_mask}
    if not generate:
        values["labels"] = labels
    return {key: torch.tensor(value, device=device) for key, value in values.items()}


def holdout_loss(model, examples, batch_size, pad_id, device):
    """The token-weighted mean language loss over `examples`, in inference mode: each batch's mean loss times its
    loss tokens, summed, over all loss tokens. A non-finite result raises."""
    import torch

    with torch.inference_mode():
        loss_sum, tokens = 0.0, 0
        for batch in batches(examples, batch_size):
            inputs = tensors(batch, pad_id, device)
            count = int(inputs["labels"].ne(-100).sum())
            loss_sum += float(model(**inputs, use_cache=False).loss) * count
            tokens += count
        loss = loss_sum / tokens
        if not math.isfinite(loss):
            raise RuntimeError("non-finite holdout loss")
        return loss


def lm_step(model, optimizer, params, inputs, step, max_norm=1.0):
    """One optimizer step on the language loss of one batch of `tensors`: zero the gradients, forward, refuse a
    non-finite loss (naming `step`), backward, clip `params` to max_norm, step. Returns (loss, gradient norm before
    clipping), as floats."""
    optimizer.zero_grad(set_to_none=True)
    loss = model(**inputs, use_cache=False).loss
    loss_value = float(loss.detach())
    if not math.isfinite(loss_value):
        raise RuntimeError(f"non-finite training loss at step {step}")
    loss.backward()
    return loss_value, common.clip_and_step(params, optimizer, max_norm)
