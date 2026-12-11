"""Parity of the move-head loop run by BLUT's generic trainer with the standalone loop, CPU only.

The standalone loop is `model.policy_head.joint.train_loop`. The generic trainer is blut-cookbooks'
`blut_core.trainer` (the `train_model` stage's Python) with the ingredients of
`apps/blut-knightlm/python/knightlm_blut/joint.py`: the model, loss, step and collate built on `model/blut_train`, a
stock `adamw` with the head's `lr_mult` rule, and the stock `per_step` scheduler. Both run here, in one interpreter, on
the tiny random host of model/policy_head/test_joint.py (a SmolVLM with a character-level fake tokenizer), saved as a
local snapshot that both load through the same model factory, with the same seed. Each case runs 8 optimizer steps
over windows of 2 micro-batches in float32 with deterministic algorithms on. Every step's head loss, head top-1, language
loss and gradient norm are equal, float for float, and so are the trained adapter and head (sha256 over every
trainable tensor). The cases also check:
- the schedule: the LR each trainer step trained at is the LR the loop's previous step left (the first is 0, the start
  of the warmup);
- the dropped micro-batches: a micro-batch holding a row over `seq_len` is dropped whole in the middle of a window, and
  the loop's dropped rows equal the trainer's skipped batches times the batch size.

Two more tests cover what the blut-knightlm recipes add to these arguments: trainable-only weights with the export the
server loads (`knightlm_head`), and the image-text collate read from `board.json` (`knightlm_board`).

The language example is encoded differently on each side: the loop through the CI data module
(model/tests/fake_backend.py), the trainer through blut_core's image-text chat encoding (`blut_core.image_text`), so the
equal losses also say that the two encode these rows to the same ids.

Why the results can be bit-identical: the two runs do the same float operations in the same order. The window step is
the loop's own (`blut_train.head.window_step`), the optimizer groups hold the same parameters in the same order at the
same rates (`lr * lr_mult`, weight decay 0.01), and `per_step`'s LambdaLR computes `transformers.get_scheduler`'s
multipliers with the same expressions. No operation in the loop draws a random number (LoRA, head and host dropout are
0); the loop is still run after reseeding, as the trainer reseeds before training, so a draw would be the seed's on
both sides. The tiny host's sequences are about 3,000 tokens, so a reassociated loss weight or a different clip order
would show in the bits.

`blut_core` is the cargo checkout of the blut-cookbooks rev that apps/blut-knightlm/Cargo.toml pins
(`$CARGO_HOME/git/checkouts/blut-cookbooks-*/<rev>/python`), fetched with `cargo fetch` when it is missing, or
`$BLUT_CORE_PYTHON_DIR`. Without it the tests skip ("not installed"), which `just check-torch` in CI fails on.

`apps/blut-knightlm/tests/parity.rs` runs the same comparison through the `train_model` stage itself, in a separate
trainer process. It uses this module's command line: `--prepare DIR` writes the base snapshot, the rows, the stage's
arguments and the standalone loop's run; `--check DIR --checkpoint model.pt` prints the sha256 of the trainable tensors
the stage saved.
"""

import argparse
import json
import os
import re
import shutil
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path
from unittest import mock

from model.blut_train.test_golden import golden_rows, weights_sha256
from model.policy_head import test_joint as J
from model.serve import test_head as T
from model.tests import (
    _payload,  # noqa: F401  (puts apps/blut-knightlm/python on sys.path)
    fake_backend,
)

try:
    import numpy  # noqa: F401  (weights_sha256)
    import peft  # noqa: F401
    import torch
except ImportError:
    torch = None

ROOT = Path(__file__).resolve().parents[2]
CRATE = ROOT / "apps" / "blut-knightlm"
STEPS = 8
# The six golden rows cycled: with these seq_lens the third row (and only it) is too long, so the second micro-batch
# of every three is dropped: a drop inside every window of the joint case. 50 rows: the 8 steps end inside epoch 1.
N_ROWS = 50
PROCESSOR = "model.policy_head.test_joint:Processor"

CASES = {
    "joint": dict(
        J.CFG,
        mode="joint",
        epochs=1,
        batch_size=2,
        grad_accum=2,
        seq_len=3200,
        lr=2e-3,
        head_lr_mult=10.0,
        head_weight=0.7,
        rank=4,
        alpha=8,
        warmup_ratio=0.2,
        lr_scheduler="cosine",
        max_grad_norm=1.0,
        seed=3,
        shuffle_buffer=1,
        max_steps=STEPS,
        logging_steps=1,
    ),
    "head-only": dict(
        J.CFG,
        mode="head-only",
        epochs=1,
        batch_size=1,
        grad_accum=2,
        seq_len=3000,
        lr=1e-3,
        head_lr_mult=5.0,
        head_weight=1.3,
        rank=4,
        alpha=8,
        warmup_ratio=0.4,
        lr_scheduler="linear",
        max_grad_norm=0.5,
        seed=1,
        shuffle_buffer=1,
        max_steps=STEPS,
        logging_steps=1,
    ),
}


# --- where blut_core is -----------------------------------------------------------------------


def pinned_rev():
    """The blut-cookbooks rev apps/blut-knightlm/Cargo.toml pins (the same line model/train/preflight.py reads)."""
    found = re.search(r'blut-cookbooks\.git", rev = "([0-9a-f]{40})"', (CRATE / "Cargo.toml").read_text())
    if not found:
        raise RuntimeError(f"no blut-cookbooks rev in {CRATE / 'Cargo.toml'}")
    return found.group(1)


def cargo_checkout(rev):
    """The `python` directory of cargo's checkout of `rev`, or None."""
    home = Path(os.environ.get("CARGO_HOME") or Path.home() / ".cargo")
    for path in sorted(home.glob(f"git/checkouts/blut-cookbooks-*/{rev[:7]}/python")):
        if (path / "blut_core" / "trainer.py").is_file():
            return path
    return None


def locate_blut_core(fetch=True):
    """The directory holding `blut_core`: $BLUT_CORE_PYTHON_DIR, else cargo's checkout of the pinned rev, fetched
    (`cargo fetch` of the blut-knightlm crate) when it is not there yet. None when neither works."""
    env = os.environ.get("BLUT_CORE_PYTHON_DIR")
    if env:
        return Path(env) if (Path(env) / "blut_core" / "trainer.py").is_file() else None
    rev = pinned_rev()
    found = cargo_checkout(rev)
    if found is None and fetch and shutil.which("cargo"):
        subprocess.run(
            ["cargo", "fetch", "--locked", "--manifest-path", str(CRATE / "Cargo.toml")],
            capture_output=True,
            timeout=900,
            check=False,
        )
        found = cargo_checkout(rev)
    return found


def use_blut_core(path):
    if str(path) not in sys.path:
        sys.path.insert(0, str(path))


# --- the fixture --------------------------------------------------------------------------------


def write_fixture(directory):
    """The tiny host as a local snapshot (`base/`) and the rows (`train.jsonl`). Returns (base_dir, rows_path)."""
    directory = Path(directory)
    base = directory / "base"
    T.HostCase().host(0).save_pretrained(base)
    rows = directory / "train.jsonl"
    cycle = golden_rows()
    rows.write_text("".join(json.dumps(cycle[i % len(cycle)]) + "\n" for i in range(N_ROWS)))
    return base, rows


def stage_args(name, base_dir):
    """The `train_model` arguments of a case: what knightlm_blut.joint gives for the loop's config, on the CPU in
    float32, with the fake processor."""
    from knightlm_blut import joint as ingredients

    return ingredients.train_model_args(
        CASES[name], base_dir, device="cpu", dtype="float32", processor=PROCESSOR, deterministic=True
    )


def build(args):
    """The model ingredient of `args`, built like the trainer builds it: after seeding with the run's seed."""
    from blut_core.trainer import seed_everything
    from knightlm_blut import joint as ingredients

    seed_everything(args["seed"])
    return ingredients.build_model(**args["model"]["config"]["kwargs"])


def trained_sha(model):
    from model.train import resume as resume_module

    return weights_sha256(resume_module.trainable_state(model.host, head=model.head))


# --- the two runs -------------------------------------------------------------------------------


def run_native(name, base_dir, rows):
    """The standalone loop on the model the factory builds (the trainer's seeding before and after the build)."""
    from blut_core.trainer import seed_everything

    from model.policy_head import joint

    cfg = CASES[name]
    model = build(stage_args(name, base_dir))
    seed_everything(cfg["seed"])
    events = []
    summary = joint.train_loop(model.host, model.head, J.Processor(), fake_backend, [rows], dict(cfg), events.append)
    return {
        "steps": [{k: v for k, v in e.items() if k != "seconds"} for e in events if e["kind"] == "step"],
        "summary": summary,
        "weights_sha256": trained_sha(model),
    }


def run_trainer(name, base_dir, rows, out_dir, **more):
    """`blut_core.trainer`'s `main` on the stage's arguments, in this interpreter, with its metric lines captured.
    `more` sets further arguments."""
    from blut_core import trainer

    config = dict(stage_args(name, base_dir), dataset_path=str(rows), output_dir=str(out_dir), **more)
    trainer.seed_everything(config["seed"])
    ingredients = trainer.build_all_ingredients(config)
    records = []

    def emit(record, *, kind="epoch", phase=None):
        records.append(dict(record, kind=kind))

    ingredients["logging"] = emit
    trainer.train_loop(config, ingredients, trainer.load_dataset(config))
    return {
        "steps": [r for r in records if r["kind"] == "step"],
        "epochs": [r for r in records if r["kind"] == "epoch"],
        "weights_sha256": trained_sha(ingredients["model"]),
        "model": ingredients["model"],
    }


def expected_trainer_steps(name, native):
    """What the trainer's step lines must say, from the loop's run: the loss (head_weight * head_loss + lm_loss) and the
    LR the step trained at (0 for the first, the start of the warmup; then the LR the loop's previous step left)."""
    cfg = CASES[name]
    out = []
    for i, step in enumerate(native["steps"]):
        loss = cfg["head_weight"] * step["head_loss"] + (step["lm_loss"] if cfg["mode"] == "joint" else 0.0)
        out.append({"step": step["step"], "loss": loss, "lr": 0.0 if i == 0 else native["steps"][i - 1]["lr"]})
    return out


# --- the tests ----------------------------------------------------------------------------------


@unittest.skipIf(torch is None, "torch, numpy or peft not installed")
class TrainerParity(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        path = locate_blut_core()
        if path is None:
            raise unittest.SkipTest(
                f"blut_core (blut-cookbooks python at rev {pinned_rev()[:7]}) not installed: run `cargo fetch "
                "--manifest-path apps/blut-knightlm/Cargo.toml` or set BLUT_CORE_PYTHON_DIR"
            )
        use_blut_core(path)
        cls.tmp = tempfile.TemporaryDirectory()
        cls.dir = Path(cls.tmp.name)
        cls.base, cls.rows = write_fixture(cls.dir)
        cls.deterministic = torch.are_deterministic_algorithms_enabled()
        torch.use_deterministic_algorithms(True)

    @classmethod
    def tearDownClass(cls):
        torch.use_deterministic_algorithms(cls.deterministic)
        cls.tmp.cleanup()

    def check(self, name):
        cfg = CASES[name]
        native = run_native(name, self.base, self.rows)
        blut = run_trainer(name, self.base, self.rows, self.dir / f"out-{name}")
        self.assertEqual(native["summary"]["steps"], STEPS)
        self.assertEqual([s["step"] for s in blut["steps"]], list(range(1, STEPS + 1)))
        keys = ["head_loss", "head_top1", "grad_norm"] + (["lm_loss"] if cfg["mode"] == "joint" else [])
        for got, want in zip(blut["steps"], native["steps"]):
            with self.subTest(step=want["step"]):
                self.assertEqual({k: got[k] for k in keys}, {k: want[k] for k in keys})  # float for float
        for got, want in zip(blut["steps"], expected_trainer_steps(name, native)):
            with self.subTest(step=want["step"]):
                self.assertEqual((got["loss"], got["lr"]), (want["loss"], want["lr"]))
        self.assertEqual(blut["weights_sha256"], native["weights_sha256"])

        # What the cases exercise: a schedule that moves every step, clipped steps, dropped micro-batches.
        lrs = [s["lr"] for s in native["steps"]]
        self.assertTrue(all(a != b for a, b in zip(lrs, lrs[1:])), lrs)
        self.assertTrue(any(s["grad_norm"] > cfg["max_grad_norm"] for s in native["steps"]))
        (epoch,) = blut["epochs"]
        self.assertGreater(epoch["skipped_batches"], 0)
        self.assertEqual(native["summary"]["dropped_long"], epoch["skipped_batches"] * cfg["batch_size"])
        consumed = (epoch["n_batches"] + epoch["skipped_batches"]) * cfg["batch_size"]
        self.assertEqual(native["summary"]["rows_consumed"], consumed)
        return native, blut

    def test_joint_mode_trains_the_same_under_the_trainer(self):
        native, _ = self.check("joint")
        self.assertTrue(all(s["lm_loss"] is not None for s in native["steps"]))

    def test_head_only_mode_trains_the_same_under_the_trainer(self):
        native, _ = self.check("head-only")
        self.assertTrue(all(s["lm_loss"] is None for s in native["steps"]))

    def test_the_export_is_what_the_server_loads(self):
        """The knightlm_head recipe's outputs: `model.pt` without the frozen host, and the adapter and head
        directories, reloaded through the serving predictor, against the model that was trained."""
        from knightlm_blut import joint as ingredients

        from model.policy_head import joint, manifest

        base_sha = joint.sha256_file(self.base / "model.safetensors")
        packets = [row["packet"] for row in golden_rows()[:2]]
        for name in CASES:
            with self.subTest(case=name):
                kwargs = {"base_sha256": base_sha, "corpus_manifest_sha256": "c" * 64, "train": {"config": "x"}}
                export = {"target": ingredients.TARGETS["export"], "kwargs": kwargs}
                run = run_trainer(
                    name,
                    self.base,
                    self.rows,
                    self.dir / f"export-{name}",
                    max_steps=2,
                    trainable_only=True,
                    export={"kind": "checkpoint", "name": "python", "config": export},
                )
                out, model = self.dir / f"export-{name}", run["model"]
                saved = set(torch.load(out / "model.pt", map_location="cpu", weights_only=True)["model"])
                frozen = {n for n, p in model.named_parameters() if not p.requires_grad}
                self.assertTrue(frozen)
                self.assertFalse(saved & frozen)

                head_dir, adapter_dir = out / "export/head", out / "export/adapter"
                self.assertEqual(adapter_dir.is_dir(), name == "joint")
                record = manifest.read(head_dir)
                self.assertEqual((record["base_sha256"], record["corpus_manifest_sha256"]), (base_sha, "c" * 64))
                self.assertEqual(record["train"], {"config": "x", "mode": name, "steps": 2})
                worst = joint.reload_equivalence(
                    T.HostCase().host(0),
                    adapter_dir if name == "joint" else None,
                    head_dir,
                    model.host,
                    model.head,
                    packets,
                    J.Processor(),
                    base_sha256=base_sha,
                )
                self.assertLess(worst, 1e-4)

    def test_the_board_collate_reads_its_settings_beside_it(self):
        from knightlm_blut import board

        self.addCleanup(board.image_text_chat.cache_clear)
        with mock.patch.object(board, "CONFIG", self.dir / "absent.json"):
            with self.assertRaisesRegex(FileNotFoundError, "knightlm_board recipe writes it"):
                board.collate([])
        config = self.dir / "board.json"
        config.write_text(json.dumps({"processor": "fake", "seq_len": 40, "long_rows": "drop_row"}))
        call, result, move = "read e2\n", "a pawn\n", "submit e4"
        spans = [{"text": call, "loss": True}, {"text": result, "loss": False}, {"text": move, "loss": True}]
        rows = [
            {"prompt": "play", "completion": call + result + move, "segments": spans},
            {"prompt": "x" * 40, "completion": "too long"},
        ]
        with (
            mock.patch.object(board, "CONFIG", config),
            mock.patch("transformers.AutoProcessor.from_pretrained", return_value=J.Processor()),
        ):
            batch = board.collate(rows)
            self.assertIsNone(board.collate(rows[1:]))
        (labels,) = batch["labels"].tolist()  # the long row is left out
        self.assertEqual("".join(chr(t) for t in labels if 0 <= t < 256), call + move)


@unittest.skipIf(torch is None, "torch, numpy or peft not installed")
class IngredientTests(unittest.TestCase):
    """The pieces the parity rests on, without a training run."""

    def test_the_stage_arguments_carry_the_loops_settings(self):
        from knightlm_blut import joint as ingredients

        args = ingredients.train_model_args(CASES["joint"], "/base", base_sha256="ab" * 32)
        model = args["model"]["config"]["kwargs"]
        self.assertEqual(model["base_sha256"], "ab" * 32)
        self.assertEqual(
            (model["mode"], model["seq_len"], model["lora_rank"], model["lora_alpha"]), ("joint", 3200, 4, 8)
        )
        self.assertEqual(
            args["optimizer"]["config"],
            {"lr": 2e-3, "weight_decay": 0.01, "param_groups": [{"match": "head.", "lr_mult": 10.0}]},
        )
        self.assertEqual(args["scheduler"]["config"], {"schedule": "cosine", "warmup_ratio": 0.2})
        self.assertEqual((args["grad_accum"], args["max_steps"], args["shuffle"]), (2, STEPS, False))
        self.assertTrue(args["skip_none_batches"])
        self.assertEqual(args["collate"], "knightlm_blut.joint:collate")
        self.assertTrue(ingredients.train_model_args(dict(CASES["joint"], shuffle_buffer=1000), "/b")["shuffle"])
        self.assertNotIn("max_steps", ingredients.train_model_args(dict(CASES["joint"], max_steps=None), "/b"))

    def test_a_frozen_host_stays_in_eval_mode_when_the_trainer_calls_train(self):
        from knightlm_blut import joint as ingredients

        from model.policy_head.head import MoveHead

        host = T.HostCase().host(0)
        model = ingredients.JointModel(host, MoveHead(T.HostCase.HIDDEN), "head-only")
        model.train()
        self.assertTrue(model.head.training)
        self.assertFalse(any(m.training for m in model.host.modules()))
        model = ingredients.JointModel(host, MoveHead(T.HostCase.HIDDEN), "joint")
        model.train()
        self.assertTrue(all(m.training for m in model.modules()))
        with self.assertRaises(ValueError):
            ingredients.JointModel(host, MoveHead(T.HostCase.HIDDEN), "both")

    def test_the_step_refuses_another_loss(self):
        from knightlm_blut import joint as ingredients

        with self.assertRaisesRegex(TypeError, "needs the joint loss"):
            ingredients.build_step(1.0)(None, None, lambda *a: 0.0, [])


# --- the command line apps/blut-knightlm/tests/parity.rs runs --------------------------------------


def prepare(directory, name):
    """Write a case for the stage: `base/`, `train.jsonl`, `args.json` (the stage's arguments without code_dirs) and
    `native.json` (the loop's step losses and LRs in the trainer's form, and its trained-weights sha256)."""
    directory = Path(directory)
    directory.mkdir(parents=True, exist_ok=True)
    base, rows = write_fixture(directory)
    args = stage_args(name, base)
    native = run_native(name, base, rows)
    (directory / "args.json").write_text(json.dumps(args, indent=1) + "\n")
    record = {
        "case": name,
        "steps": expected_trainer_steps(name, native),
        "weights_sha256": native["weights_sha256"],
        "dropped_long": native["summary"]["dropped_long"],
    }
    (directory / "native.json").write_text(json.dumps(record, indent=1) + "\n")


def check(directory, checkpoint):
    """The sha256 of the trainable tensors in the stage's `model.pt`, as `trained_sha` computes it."""
    args = json.loads((Path(directory) / "args.json").read_text())
    model = build(args)
    state = torch.load(checkpoint, map_location="cpu", weights_only=True)["model"]
    model.load_state_dict(state)
    return {"weights_sha256": trained_sha(model)}


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    action = parser.add_mutually_exclusive_group(required=True)
    action.add_argument("--prepare", type=Path, metavar="DIR", help="write a case for the stage into DIR")
    action.add_argument("--check", type=Path, metavar="DIR", help="the trained sha256 of DIR's stage checkpoint")
    parser.add_argument("--case", choices=sorted(CASES), default="joint")
    parser.add_argument("--checkpoint", type=Path, help="with --check: the stage's model.pt")
    args = parser.parse_args()
    try:
        import blut_core  # noqa: F401  (on PYTHONPATH, as the stage's trainer finds it)
    except ImportError:
        path = locate_blut_core(fetch=False)
        if path is None:
            parser.error("blut_core not found: put blut-cookbooks' python on PYTHONPATH or set BLUT_CORE_PYTHON_DIR")
        use_blut_core(path)
    if args.prepare:
        prepare(args.prepare, args.case)
        return
    if args.checkpoint is None:
        parser.error("--check needs --checkpoint")
    print(json.dumps(check(args.check, args.checkpoint)))


if __name__ == "__main__":
    main()
