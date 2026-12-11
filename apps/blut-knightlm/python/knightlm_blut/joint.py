"""The move-head loop (arm S1, `model.policy_head.joint.train_loop`) as ingredients of BLUT's generic trainer.

`train_model` (blut-cookbooks `blut_core.trainer`) runs these through its `python` ingredients and `collate`, with
the repository's `model` package, the tool schemas `model.prompt` reads beside it (`crates/contract/schemas`) and
this package in the stage's hashed `code_dirs`. The loop body is the one the standalone loop runs
(`model/blut_train`), so the trainer computes what `joint.train_loop` computes: `model/blut_train/test_parity.py`
checks it step for step.

- model, `build_model`: the host (a LoRA over the base in joint mode, the frozen base in head-only mode) and a fresh
  `MoveHead`, as one module whose `train()` keeps a frozen host in eval mode. The factory also sets up `collate`.
- loss, `build_loss`: `blut_train.head.micro_step` with its head weight: one micro-batch's head loss, row-weighted
  over the window, plus its language loss, token-weighted over the window.
- step, `build_step`: `blut_train.head.window_step` over the trainer's `grad_accum` window (`window = True`): zero
  the gradients, backward each micro-batch's share, clip head then adapter, one optimizer step.
- collate, `collate`: `joint.make_batch` on the processor's serve tokenisation, with the language example encoded
  by blut_core's image-text chat encoding (`blut_core.image_text.encode`). A micro-batch with a row over `seq_len` is
  returned as None, which the trainer skips and counts (`skip_none_batches`), as the loop drops it whole.
- optimizer and scheduler are stock ingredients: `adamw` with weight decay 0.01 (torch's AdamW default, which the
  loop uses) and the head's `lr_mult` as a `param_groups` rule, and the `per_step` scheduler, which advances once per
  optimizer step on `transformers.get_scheduler`'s curves.

- export, `build_export`: `joint.write_outputs`, the `adapter/` and `head/` directories the server loads.

`train_model_args` turns the loop's config (`model.policy_head.train.config_of`) into the stage's arguments.

What differs from the standalone loop, and why the parity test still holds:
- Order. The loop reads one row stream across epochs through a shuffle buffer; the trainer draws each epoch apart,
  in file order when `shuffle_buffer` is 1 (`shuffle: false`) and through a seeded sampler otherwise. With a buffer
  of 1 and every step inside the first epoch, the two read the same micro-batches.
- Run length. Without `max_steps` the loop plans epochs * (rows // (batch_size * grad_accum)) steps and the trainer
  epochs * ceil(batches / grad_accum), flushing each epoch's short last window; set `max_steps` for equal schedules.
- The LR a step line shows: the loop logs the LR after the step, the trainer the LR the step trained at.
- Outputs: the trainer writes `model.pt` (every weight, host included, unless `trainable_only`); the adapter/ and
  head/ layout the server loads comes from the export.

Imports torch at import time: the trainer's interpreter has it.
"""

import torch

from model.blut_train import common
from model.blut_train import head as head_steps
from model.policy_head import joint
from model.policy_head.head import MoveHead

# The targets `train_model_args` names; the stage's code_dirs must hold this package.
TARGETS = {
    "model": "knightlm_blut.joint:build_model",
    "loss": "knightlm_blut.joint:build_loss",
    "step": "knightlm_blut.joint:build_step",
    "collate": "knightlm_blut.joint:collate",
    "export": "knightlm_blut.joint:build_export",
}
# torch.optim.AdamW's default, which `joint.train_loop` builds its optimizer with; blut_core's adamw defaults to 0.
WEIGHT_DECAY = 0.01


class JointModel(torch.nn.Module):
    """The host and the move head as one module (`host.*`, `head.*` parameter names) for the trainer.

    `train()` keeps a frozen host in eval mode: the trainer calls it on the whole model every epoch, and the loop
    trains the host only in joint mode. Nothing calls `forward`: the step runs the host and the head itself."""

    def __init__(self, host, head, loop_mode):
        super().__init__()
        if loop_mode not in joint.MODES:
            raise ValueError(f"mode must be one of {joint.MODES}, got {loop_mode!r}")
        self.host = host
        self.head = head
        self.loop_mode = loop_mode

    def train(self, mode=True):
        super().train(mode)
        if self.loop_mode != "joint":
            self.host.eval()
        return self

    def forward(self, *args, **kwargs):
        raise TypeError("JointModel has no forward: knightlm_blut.joint's step runs the host and the head")


class ImageTextData:
    """The `data.encode` contract `model.train.segments.encode` calls, on blut_core's image-text chat encoding:
    (prompt ids, ids cut after the first end-of-turn token) of the chat-templated prompt and completion."""

    @staticmethod
    def encode(prompt, completion, processor):
        from blut_core import image_text

        prompt_ids, ids, _ = image_text.encode(prompt, [{"text": completion, "loss": True}], processor)
        return prompt_ids, ids


class JointCollate:
    """Rows to one micro-batch (`joint.make_batch`), or None when a row is longer than `seq_len`."""

    def __init__(self, processor, loop_mode, seq_len):
        tokenizer = processor.tokenizer
        self.processor = processor
        self.loop_mode = loop_mode
        self.seq_len = int(seq_len)
        self.pad_id = tokenizer.pad_token_id if tokenizer.pad_token_id is not None else tokenizer.eos_token_id
        self.stub = joint.serve_stub(processor)

    def __call__(self, rows):
        batch = joint.make_batch(
            rows, self.processor, ImageTextData, self.stub, self.loop_mode, self.seq_len, "cpu", self.pad_id
        )
        return batch if batch["fits"] else None


# Set by `build_model`: the trainer names the collate as a bare function and builds the model first.
_COLLATE = None


def collate(rows):
    """The trainer's collate: `JointCollate` with the processor, mode and seq_len `build_model` was given."""
    if _COLLATE is None:
        raise RuntimeError(
            "knightlm_blut.joint:collate is set up by the model factory knightlm_blut.joint:build_model, which has "
            "not run in this process (DataLoader workers started with spawn or forkserver do not inherit it: use "
            "num_workers 0, or the fork start method)"
        )
    return _COLLATE(rows)


def load_processor(base_dir, processor=None):
    """The base's processor (`AutoProcessor`, offline), or `processor()` for a `package.module:attribute` target."""
    if processor:
        from blut_core.custom import resolve

        return resolve(processor)()
    from transformers import AutoProcessor

    return AutoProcessor.from_pretrained(base_dir, local_files_only=True)


def load_host(base_dir, loop_mode, dtype, base_sha256, lora_rank, lora_alpha, lora_target_regex):
    """Joint mode: blut_core's `hf_image_text_lora` loader (base hash pin, the architecture's LoRA targets, no
    dropout). Head-only mode: the base alone, every parameter frozen."""
    from blut_core import image_text

    if loop_mode == "joint":
        host = image_text.load_image_text_lora(
            str(base_dir),
            base_sha256=base_sha256,
            dtype=dtype,
            lora_rank=lora_rank,
            lora_alpha=lora_alpha,
            lora_target_regex=lora_target_regex,
        )
        if not common.trainable(host):
            raise joint.Refused("no trainable adapter parameters: joint mode needs a peft-wrapped host")
        return host
    from pathlib import Path

    from transformers import AutoModelForImageTextToText

    if base_sha256:
        got = image_text.sha256_file(Path(base_dir) / "model.safetensors")
        if got != base_sha256:
            raise ValueError(f"base weights sha256 {got} != expected {base_sha256}")
    host = AutoModelForImageTextToText.from_pretrained(
        base_dir, local_files_only=Path(base_dir).is_dir(), dtype=getattr(torch, dtype)
    )
    for p in host.parameters():
        p.requires_grad_(False)
    return host.eval()


def build_model(
    base_dir,
    mode="joint",
    seq_len=2048,
    dtype="bfloat16",
    base_sha256=None,
    lora_rank=16,
    lora_alpha=32,
    lora_target_regex=None,
    processor=None,
    deterministic=False,
):
    """The model ingredient: `JointModel(host, MoveHead(hidden size))`, built in the order the standalone run builds
    it (host, adapter, head), so the same seed gives the same initial weights. Also sets up `collate` with the
    processor, `mode` and `seq_len`. `deterministic` turns on torch's deterministic algorithms for the process (the
    parity runs; on CUDA it also needs `CUBLAS_WORKSPACE_CONFIG`, set here when absent)."""
    global _COLLATE
    if mode not in joint.MODES:
        raise ValueError(f"mode must be one of {joint.MODES}, got {mode!r}")
    if deterministic:
        import os

        os.environ.setdefault("CUBLAS_WORKSPACE_CONFIG", ":4096:8")
        torch.use_deterministic_algorithms(True)
    host = load_host(base_dir, mode, dtype, base_sha256, lora_rank, lora_alpha, lora_target_regex)
    head = MoveHead(host.config.text_config.hidden_size)
    _COLLATE = JointCollate(load_processor(base_dir, processor), mode, seq_len)
    return JointModel(host, head, mode)


class JointLoss:
    """`micro_step` with the head's loss weight: called on one micro-batch of a window whose `window_totals` are
    `totals`, it returns the micro-batch's weighted share of the window loss and its parts."""

    def __init__(self, head_weight):
        self.head_weight = float(head_weight)

    def cfg(self, model):
        return {"mode": model.loop_mode, "head_weight": self.head_weight}

    def __call__(self, model, batch, totals):
        return head_steps.micro_step(model.host, model.head, batch, self.cfg(model), totals)


def build_loss(head_weight=1.0):
    return JointLoss(head_weight)


class _SteppedByTheOptimizer:
    """What `window_step` asks of a scheduler when the trainer's `per_step` scheduler advances from an optimizer
    post-step hook: nothing to step, and the groups' LRs after the step."""

    def __init__(self, optimizer):
        self.optimizer = optimizer

    def step(self):
        pass

    def get_last_lr(self):
        return [group["lr"] for group in self.optimizer.param_groups]


def steps_taken(optimizer, params):
    """Optimizer steps already taken, from the first parameter's state (restored on resume), else 0."""
    state = optimizer.state.get(params[0], {}) if params else {}
    return int(state["step"]) if "step" in state else 0


class JointWindowStep:
    """The step ingredient: `window_step` over one accumulation window (a single micro-batch when the run sets no
    `grad_accum`). Its loss is the loss `JointLoss` gives each micro-batch, summed over the window: head_weight *
    head_loss + lm_loss. Reports head_loss, head_top1, lm_loss (joint mode) and grad_norm (before clipping)."""

    window = True

    def __init__(self, max_grad_norm):
        self.max_grad_norm = float(max_grad_norm)

    def __call__(self, model, optimizer, loss_fn, window):
        if not isinstance(loss_fn, JointLoss):
            raise TypeError(f"the joint step needs the joint loss (knightlm_blut.joint:build_loss), got {loss_fn!r}")
        if isinstance(window, dict):
            window = [window]
        host, head = model.host, model.head
        is_joint = model.loop_mode == "joint"
        # The loop's clip order: the head, then the adapter.
        params = list(head.parameters()) + (common.trainable(host) if is_joint else [])
        cfg = dict(loss_fn.cfg(model), max_grad_norm=self.max_grad_norm)
        metrics = head_steps.window_step(
            host,
            head,
            window,
            cfg,
            optimizer,
            _SteppedByTheOptimizer(optimizer),
            params,
            steps_taken(optimizer, params),
        )
        out = {
            "loss": cfg["head_weight"] * metrics["head_loss"] + (metrics["lm_loss"] if is_joint else 0.0),
            "head_loss": metrics["head_loss"],
            "head_top1": metrics["head_top1"],
            "grad_norm": metrics["grad_norm"],
        }
        if is_joint:
            out["lm_loss"] = metrics["lm_loss"]
        return out


def build_step(max_grad_norm=1.0):
    return JointWindowStep(max_grad_norm)


def build_export(base_sha256, corpus_manifest_sha256=None, train=None, compiler_sha256=None):
    """The export: `adapter/` (joint mode) and `head/`, as the standalone run writes them, with `train` and the steps
    trained in the head's manifest. `base_sha256` is the base's weights, which the server checks against its own."""

    def export(model, export_dir, summary):
        return joint.write_outputs(
            export_dir,
            model.host,
            model.head,
            mode=model.loop_mode,
            base_sha256=base_sha256,
            corpus_manifest_sha256=corpus_manifest_sha256,
            compiler_sha256=compiler_sha256,
            train=dict(train or {}, steps=summary["optimizer_steps"]),
        )

    return export


def train_model_args(
    cfg, base_dir, *, device="cuda", dtype="bfloat16", base_sha256=None, processor=None, deterministic=False, **lora
):
    """`train_model` arguments for the loop's config `cfg` (`model.policy_head.train.config_of`): the ingredients
    above, adamw with the head's lr_mult, the per-step scheduler, the window and the step count. `lora` may set
    `lora_target_regex`. The stage's `code_dirs` and `code_sha256` are the caller's: they say where this package, the
    `model` package and the tool schemas beside it (`crates/contract/schemas`) are."""
    unknown = sorted(set(lora) - {"lora_target_regex"})
    if unknown:
        raise TypeError(f"unknown arguments {unknown}")
    model_kwargs = {
        "base_dir": str(base_dir),
        "mode": cfg["mode"],
        "seq_len": cfg["seq_len"],
        "dtype": dtype,
        "lora_rank": cfg["rank"],
        "lora_alpha": cfg["alpha"],
    }
    for key, value in (("base_sha256", base_sha256), ("processor", processor), *lora.items()):
        if value is not None:
            model_kwargs[key] = value
    if deterministic:
        model_kwargs["deterministic"] = True
    args = {
        "model": {"kind": "model", "name": "python", "config": {"target": TARGETS["model"], "kwargs": model_kwargs}},
        "loss": {
            "kind": "loss",
            "name": "python",
            "config": {"target": TARGETS["loss"], "kwargs": {"head_weight": cfg["head_weight"]}},
        },
        "step": {
            "kind": "step",
            "name": "python",
            "config": {"target": TARGETS["step"], "kwargs": {"max_grad_norm": cfg["max_grad_norm"]}},
        },
        "optimizer": {
            "kind": "optimizer",
            "name": "adamw",
            "config": {
                "lr": cfg["lr"],
                "weight_decay": WEIGHT_DECAY,
                "param_groups": [{"match": "head.", "lr_mult": cfg["head_lr_mult"]}],
            },
        },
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
