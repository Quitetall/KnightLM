"""The adapter-and-projector loop (`model.encoder.task.train_loop`) as ingredients of BLUT's generic trainer.

It covers the three forms of that loop, named by `form`:
- `masked`: the text-only loop of `model.train.masked`, a LoRA on the host with loss on the spans a row's `segments`
  mark (reasoning v2b, gate A10);
- `joint`: the board-encoder arms (T4, T5), a LoRA and the projector trained together over a frozen board encoder;
- `projector-only`: the same with the host frozen, so the projector alone trains.

`train_model` (blut-cookbooks `blut_core.trainer`) runs them like the move head's (`knightlm_blut.joint`, which says
how the loop and the trainer differ in row order, run length and the LR a step line shows; all of it holds here). The
loop body is the one the standalone loop runs (`model/blut_train/task.py`), so the trainer computes what
`task.train_loop` computes: `model/blut_train/test_task_parity.py` checks it step for step.

- model, `build_model`: host, encoder and projector as one module (`host.*`, `encoder.*`, `projector.*`), whose
  `train()` keeps the encoder, and a frozen host, in eval mode. The factory also sets up `collate`.
- loss, `build_loss`: `blut_train.task.micro_step`, one micro-batch's language loss, token-weighted over the window.
- step, `build_step`: `blut_train.task.window_step` over the trainer's `grad_accum` window, clipping projector then
  adapter.
- collate, `collate`: `task.make_batch`, masks and board planes included. A micro-batch with a row over `seq_len` is
  returned as None, which the trainer skips and counts, as the loop drops it whole.
- export, `build_export`: `task.write_outputs`, the `adapter/`, `projector/` and `task.json` the server loads (the
  board forms; the recipe is `knightlm_encoder`).
- optimizer and scheduler are stock: `adamw` at torch's default weight decay with the projector's `lr_mult` as a
  `param_groups` rule, and `per_step`.

Rows are the ones the standalone entries train on: `rows/train-00000.jsonl` of `model.train.masked`, or the rows
`model.encoder.rows` converts for a board-encoder arm. `train_model_args` turns a loop config (`config_of` of either
entry) into the stage's arguments. The masked form has no recipe or export of its own: `knightlm_board` trains the same
adapter on the same loss spans through stock ingredients.

Imports torch at import time: the trainer's interpreter has it.
"""

from pathlib import Path

import torch

from knightlm_blut import joint as shared
from model.blut_train import common
from model.blut_train import task as task_steps
from model.encoder import task

FORMS = ("masked", "joint", "projector-only")
# The targets `train_model_args` names; the stage's code_dirs must hold this package.
TARGETS = {
    "model": "knightlm_blut.task:build_model",
    "loss": "knightlm_blut.task:build_loss",
    "step": "knightlm_blut.task:build_step",
    "collate": "knightlm_blut.task:collate",
    "export": "knightlm_blut.task:build_export",
}


class TaskModel(torch.nn.Module):
    """The host, and for the board forms the frozen encoder and the projector, as one module for the trainer.

    `train()` keeps the encoder in eval mode, and the host too when it is frozen: the trainer calls it on the whole
    model every epoch. Nothing calls `forward`: the step runs the parts itself."""

    def __init__(self, host, encoder, projector, form):
        super().__init__()
        if form not in FORMS:
            raise ValueError(f"form must be one of {FORMS}, got {form!r}")
        if (form == "masked") != (encoder is None) or (encoder is None) != (projector is None):
            raise ValueError(f"form {form!r}: the board forms need an encoder and a projector, the masked form neither")
        self.host = host
        self.encoder = encoder
        self.projector = projector
        self.form = form
        if encoder is not None:
            for p in encoder.parameters():
                p.requires_grad_(False)

    @property
    def trains_host(self):
        return self.form != "projector-only"

    def train(self, mode=True):
        super().train(mode)
        if self.encoder is not None:
            self.encoder.eval()
        if not self.trains_host:
            self.host.eval()
        return self

    def forward(self, *args, **kwargs):
        raise TypeError("TaskModel has no forward: knightlm_blut.task's step runs the host, encoder and projector")


class TaskCollate:
    """Rows to one micro-batch (`task.make_batch`), or None when a row is longer than `seq_len`."""

    def __init__(self, processor, image_id, n_tokens, seq_len):
        tokenizer = processor.tokenizer
        self.processor = processor
        self.image_id = image_id
        self.n_tokens = int(n_tokens)
        self.seq_len = int(seq_len)
        self.pad_id = tokenizer.pad_token_id if tokenizer.pad_token_id is not None else tokenizer.eos_token_id

    def __call__(self, rows):
        batch = task.make_batch(
            rows,
            self.processor,
            shared.ImageTextData,
            self.image_id,
            self.n_tokens,
            self.seq_len,
            "cpu",
            self.pad_id,
        )
        return batch if batch["fits"] else None


# Set by `build_model`: the trainer names the collate as a bare function and builds the model first.
_COLLATE = None


def collate(rows):
    """The trainer's collate: `TaskCollate` with the processor, board tokens and seq_len `build_model` was given."""
    if _COLLATE is None:
        raise RuntimeError(
            "knightlm_blut.task:collate is set up by the model factory knightlm_blut.task:build_model, which has not "
            "run in this process (use num_workers 0, or the fork start method)"
        )
    return _COLLATE(rows)


def load_board(encoder_dir, projector_dir, host_hidden):
    """The frozen encoder, and the projector from `projector_dir` or a fresh one, refused when their sizes differ."""
    from model.encoder.encoder import Projector, load_encoder, load_projector

    encoder = load_encoder(encoder_dir)
    d_encoder = encoder.cfg.d_model
    projector = load_projector(projector_dir) if projector_dir else Projector(d_encoder, host_hidden)
    if (projector.d_encoder, projector.host_hidden) != (d_encoder, host_hidden):
        raise task.Refused(
            f"projector maps {projector.d_encoder}->{projector.host_hidden}; encoder {d_encoder}, host {host_hidden}"
        )
    return encoder.eval(), projector


def build_model(
    base_dir,
    form,
    encoder_dir=None,
    projector_dir=None,
    seq_len=2048,
    dtype="bfloat16",
    base_sha256=None,
    encoder_sha256=None,
    projector_sha256=None,
    lora_rank=8,
    lora_alpha=16,
    lora_target_regex=None,
    processor=None,
    deterministic=False,
):
    """The model ingredient, built in the order the standalone runs build it (host, adapter, encoder, projector), so
    the same seed gives the same initial weights. Also sets up `collate`. The `*_sha256` arguments pin the files the
    run starts from; `deterministic` is the parity runs' (see `knightlm_blut.joint.build_model`)."""
    global _COLLATE
    if form not in FORMS:
        raise ValueError(f"form must be one of {FORMS}, got {form!r}")
    if (form == "masked") == bool(encoder_dir) or (projector_dir and not encoder_dir):
        raise ValueError(f"form {form!r}: the board forms need encoder_dir, the masked form takes no board parts")
    if deterministic:
        import os

        os.environ.setdefault("CUBLAS_WORKSPACE_CONFIG", ":4096:8")
        torch.use_deterministic_algorithms(True)
    loop_mode = "head-only" if form == "projector-only" else "joint"  # load_host's names: a frozen host, or a LoRA
    host = shared.load_host(base_dir, loop_mode, dtype, base_sha256, lora_rank, lora_alpha, lora_target_regex)
    encoder = projector = None
    if encoder_dir:
        for directory, name, want in (
            (encoder_dir, "encoder", encoder_sha256),
            (projector_dir, "projector", projector_sha256),
        ):
            if want:
                got = task.sha256_file(Path(directory) / f"{name}.pt")
                if got != want:
                    raise ValueError(f"{name} sha256 {got} != expected {want}")
        encoder, projector = load_board(encoder_dir, projector_dir, host.config.text_config.hidden_size)
    n_tokens = encoder.cfg.n_tokens if encoder is not None else 0
    _COLLATE = TaskCollate(shared.load_processor(base_dir, processor), host.config.image_token_id, n_tokens, seq_len)
    return TaskModel(host, encoder, projector, form)


class TaskLoss:
    """`micro_step` on one micro-batch of a window whose `window_tokens` are `n_tok`."""

    def __call__(self, model, batch, n_tok):
        return task_steps.micro_step(model.host, model.encoder, model.projector, batch, n_tok)


def build_loss():
    return TaskLoss()


class TaskWindowStep:
    """The step ingredient: `window_step` over one accumulation window (a single micro-batch when the run sets no
    `grad_accum`). The loss is the window's token-weighted language loss; also reports grad_norm (before clipping)."""

    window = True

    def __init__(self, max_grad_norm):
        self.max_grad_norm = float(max_grad_norm)

    def __call__(self, model, optimizer, loss_fn, window):
        if not isinstance(loss_fn, TaskLoss):
            raise TypeError(f"the task step needs the task loss (knightlm_blut.task:build_loss), got {loss_fn!r}")
        if isinstance(window, dict):
            window = [window]
        # The loop's clip order: the projector, then the adapter.
        params = [] if model.projector is None else list(model.projector.parameters())
        if model.trains_host:
            params += common.trainable(model.host)
        metrics = task_steps.window_step(
            model.host,
            model.encoder,
            model.projector,
            window,
            {"max_grad_norm": self.max_grad_norm},
            optimizer,
            shared._SteppedByTheOptimizer(optimizer),
            params,
            shared.steps_taken(optimizer, params),
        )
        return {"loss": metrics["lm_loss"], "grad_norm": metrics["grad_norm"]}


def build_step(max_grad_norm=1.0):
    return TaskWindowStep(max_grad_norm)


def build_export(kind, encoder_dir, base_sha256, corpus_manifest_sha256=None, compiler_sha256=None, train=None):
    """The export of the board forms, as the standalone run writes it: `adapter/` (joint), `projector/` and the
    `task.json` that binds them to the base, the encoder and the prompt kind, which the server checks. The
    projector's `final_loss` is the trainer's, the mean of the last epoch; the standalone run writes the last step's."""

    def export(model, export_dir, summary):
        if model.projector is None:
            raise task.Refused("the masked form has no board parts to export; knightlm_board trains and exports it")
        device = next(model.projector.parameters()).device
        outputs = task.write_outputs(
            export_dir,
            model.host,
            model.projector,
            encoder_dir,
            mode=model.form,
            kind=kind,
            base_sha256=base_sha256,
            n_board_tokens=model.encoder.cfg.n_tokens,
            corpus_manifest_sha256=corpus_manifest_sha256,
            compiler_sha256=compiler_sha256,
            train=dict(train or {}, steps=summary["optimizer_steps"]),
            final_loss=summary.get("final_loss"),
            steps=summary["optimizer_steps"],
        )
        model.projector.to(device)  # write_outputs moved it to the CPU
        return outputs

    return export


def train_model_args(
    cfg,
    base_dir,
    *,
    encoder_dir=None,
    projector_dir=None,
    device="cuda",
    dtype="bfloat16",
    base_sha256=None,
    encoder_sha256=None,
    processor=None,
    deterministic=False,
    lora_target_regex=None,
):
    """`train_model` arguments for a loop config `cfg` (`config_of` of `model.train.masked` or `model.encoder.task`).
    Without `encoder_dir` it is the masked form; with it, `cfg["mode"]` names the board form. The stage's `code_dirs`
    and `code_sha256` are the caller's, as for `knightlm_blut.joint.train_model_args`."""
    form = cfg["mode"] if encoder_dir else "masked"
    if not encoder_dir and cfg["mode"] != "joint":
        raise ValueError(f"mode {cfg['mode']!r} trains a projector: it needs encoder_dir")
    kwargs = {
        "base_dir": str(base_dir),
        "form": form,
        "seq_len": cfg["seq_len"],
        "dtype": dtype,
        "lora_rank": cfg["rank"],
        "lora_alpha": cfg["alpha"],
    }
    optional = {
        "encoder_dir": encoder_dir and str(encoder_dir),
        "projector_dir": projector_dir and str(projector_dir),
        "base_sha256": base_sha256,
        "encoder_sha256": encoder_sha256,
        "processor": processor,
        "lora_target_regex": lora_target_regex,
        "deterministic": deterministic or None,
    }
    kwargs.update({k: v for k, v in optional.items() if v is not None})
    optimizer = {"lr": cfg["lr"], "weight_decay": shared.WEIGHT_DECAY}
    if encoder_dir:
        optimizer["param_groups"] = [{"match": "projector.", "lr_mult": cfg["projector_lr_mult"]}]

    def python(kind, **kw):
        return {"kind": kind, "name": "python", "config": {"target": TARGETS[kind], "kwargs": kw}}

    args = {
        "model": python("model", **kwargs),
        "loss": python("loss"),
        "step": python("step", max_grad_norm=cfg["max_grad_norm"]),
        "optimizer": {"kind": "optimizer", "name": "adamw", "config": optimizer},
        "scheduler": {
            "kind": "scheduler",
            "name": "per_step",
            "config": {"schedule": cfg["lr_scheduler"], "warmup_ratio": cfg["warmup_ratio"]},
        },
        "collate": TARGETS["collate"],
        "epochs": cfg["epochs"],
        "batch_size": cfg["batch_size"],
        "grad_accum": cfg["grad_accum"],
        "seed": cfg["seed"],
        "device": device,
        "shuffle": cfg["shuffle_buffer"] > 1,
        "skip_none_batches": True,
        "log_every_steps": cfg.get("logging_steps", 10),
    }
    if cfg.get("max_steps"):
        args["max_steps"] = cfg["max_steps"]
    return args
