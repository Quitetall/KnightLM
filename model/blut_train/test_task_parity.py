"""Parity of the adapter-and-projector loop run by BLUT's generic trainer with the standalone loop, CPU only.

The standalone loop is `model.encoder.task.train_loop`, in its three forms: the masked text-only adapter of
`model.train.masked`, and the board-encoder arms in joint and projector-only mode. The generic trainer runs the
ingredients of `apps/blut-knightlm/python/knightlm_blut/task.py`. The set-up is the one `test_parity.py` describes for
the move head: the tiny random host saved as a snapshot, one model factory and one seed for both sides, 8 optimizer
steps over windows of 2 micro-batches, float32, deterministic algorithms. Every step's loss, gradient norm and LR are
equal, float for float, and so is every trained tensor (sha256). Each case drops micro-batches with a row over
`seq_len` and clips its gradients.

The masked rows carry tool results that take no loss. `test_the_mask_reaches_the_trainer` trains the same rows without
the mask and gets other losses, so equal losses say that both sides apply it.

Nothing here says anything about chess strength.
"""

import json
import tempfile
import unittest
from pathlib import Path

from model import prompt
from model.blut_train import test_parity as P
from model.blut_train.test_golden import weights_sha256
from model.encoder import rows as rows_module
from model.encoder.test_task import Processor, s0_rows
from model.serve import test_head as T
from model.tests import fake_backend
from model.train.test_masked import b_rows

torch = P.torch
STEPS = 8
N_ROWS = 50
PROCESSOR = "model.encoder.test_task:Processor"
CFG = dict(
    mode="joint",
    epochs=1,
    batch_size=2,
    grad_accum=2,
    lr=2e-3,
    projector_lr_mult=5.0,
    rank=4,
    alpha=8,
    warmup_ratio=0.2,
    lr_scheduler="cosine",
    max_grad_norm=0.03,  # the tiny random host's norms are about 0.04, so this clips
    seed=3,
    shuffle_buffer=1,
    max_steps=STEPS,
    save_steps=0,
    logging_steps=1,
)
CASES = {
    "masked": CFG,
    "joint": dict(CFG, seed=1, warmup_ratio=0.4, lr_scheduler="linear"),
    "projector-only": dict(CFG, mode="projector-only", lr=1e-3, projector_lr_mult=3.0, max_grad_norm=0.001),
}


def lengthen(row, text):
    """`row` with `text` at the head of its final reasoning, so that it is longer than the other rows."""
    old = row["completion"]
    call = row["segments"][-1]["text"] if row.get("segments") else old
    parsed = prompt.parse_play_completion(call)
    new = prompt.format_play_completion(f"{text} {parsed['reasoning']}", parsed["move"])
    out = dict(row, completion=old[: len(old) - len(call)] + new)
    if row.get("segments"):
        out["segments"] = [*row["segments"][:-1], dict(row["segments"][-1], text=new)]
    return out


def case_rows(form):
    """Rows cycled so that one micro-batch in three holds a much longer row, and the seq_len that drops it."""
    rows = b_rows(6) if form == "masked" else rows_module.convert(s0_rows(6), "play-enc")
    lengths = [len(Processor.tokenizer.encode(r["prompt"] + r["completion"])) for r in rows]
    extra = max(lengths) - min(lengths) + 400
    rows[2] = lengthen(rows[2], "x" * extra)
    return [rows[i % 6] for i in range(N_ROWS)], max(lengths) + 100


@unittest.skipIf(torch is None, "torch, numpy or peft not installed")
class TaskTrainerParity(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        path = P.locate_blut_core()
        if path is None:
            raise unittest.SkipTest(
                f"blut_core (blut-cookbooks python at rev {P.pinned_rev()[:7]}) not installed: run `cargo fetch "
                "--manifest-path apps/blut-knightlm/Cargo.toml` or set BLUT_CORE_PYTHON_DIR"
            )
        P.use_blut_core(path)
        from model.encoder import manifest
        from model.encoder.encoder import BoardEncoder, EncoderConfig, save_encoder

        cls.tmp = tempfile.TemporaryDirectory()
        cls.addClassCleanup(cls.tmp.cleanup)
        cls.dir = Path(cls.tmp.name)
        cls.base, cls.encoder_dir = cls.dir / "base", cls.dir / "encoder"
        T.HostCase().host(0).save_pretrained(cls.base)
        torch.manual_seed(1)
        save_encoder(cls.encoder_dir, BoardEncoder(EncoderConfig.tiny()).eval())
        manifest.write_encoder_manifest(cls.encoder_dir)
        cls.addClassCleanup(torch.use_deterministic_algorithms, torch.are_deterministic_algorithms_enabled())
        torch.use_deterministic_algorithms(True)

    def prepare(self, form, rows=None):
        """(loop config, stage arguments, rows file) of a case."""
        from knightlm_blut import task as ingredients

        made, seq_len = case_rows(form)
        cfg = dict(CASES[form], seq_len=seq_len)
        path = self.dir / f"{self.id().rsplit('.', 1)[-1]}-{form}.jsonl"
        path.write_text("".join(json.dumps(r) + "\n" for r in (rows or made)))
        args = ingredients.train_model_args(
            cfg,
            self.base,
            encoder_dir=None if form == "masked" else self.encoder_dir,
            device="cpu",
            dtype="float32",
            processor=PROCESSOR,
            deterministic=True,
        )
        return cfg, args, path

    @staticmethod
    def sha(model):
        return weights_sha256({"all": {n: p.detach().clone() for n, p in model.named_parameters()}})

    def native(self, cfg, args, path):
        """The standalone loop on the model the factory builds (the trainer's seeding before and after the build)."""
        from blut_core.trainer import seed_everything
        from knightlm_blut import task as ingredients

        from model.encoder import task

        seed_everything(cfg["seed"])
        model = ingredients.build_model(**args["model"]["config"]["kwargs"])
        before = {n: p.detach().clone() for n, p in model.named_parameters()}
        seed_everything(cfg["seed"])
        events = []
        summary = task.train_loop(
            model.host, model.encoder, model.projector, Processor(), fake_backend, [path], dict(cfg), events.append
        )
        moved = {n.split(".")[0] for n, p in model.named_parameters() if not torch.equal(p, before[n])}
        return [e for e in events if e["kind"] == "step"], summary, self.sha(model), moved

    def trainer(self, args, path, out, **more):
        from blut_core import trainer

        config = dict(args, dataset_path=str(path), output_dir=str(self.dir / out), **more)
        trainer.seed_everything(config["seed"])
        ingredients = trainer.build_all_ingredients(config)
        records = []
        ingredients["logging"] = lambda record, *, kind="epoch", phase=None: records.append(dict(record, kind=kind))
        trainer.train_loop(config, ingredients, trainer.load_dataset(config))
        steps = [r for r in records if r["kind"] == "step"]
        (epoch,) = [r for r in records if r["kind"] == "epoch"]
        self.trained = ingredients["model"]
        return steps, epoch, self.sha(self.trained)

    def check(self, form, trains):
        cfg, args, path = self.prepare(form)
        native, summary, native_sha, moved = self.native(cfg, args, path)
        steps, epoch, sha = self.trainer(args, path, f"out-{form}")
        self.assertEqual(moved, trains)
        self.assertEqual(summary["steps"], STEPS)
        want = [
            # The trainer logs the LR a step trained at, the loop the LR after it.
            (s["step"], s["lm_loss"], s["grad_norm"], native[i - 1]["lr"] if i else 0.0)
            for i, s in enumerate(native)
        ]
        got = [(s["step"], s["loss"], s["grad_norm"], s["lr"]) for s in steps]
        self.assertEqual(got, want)  # float for float
        self.assertEqual(sha, native_sha)

        # What the cases exercise: a schedule that moves every step, clipped steps, dropped micro-batches.
        lrs = [s["lr"] for s in native]
        self.assertTrue(all(a != b for a, b in zip(lrs, lrs[1:])), lrs)
        self.assertTrue(any(s["grad_norm"] > cfg["max_grad_norm"] for s in native), [s["grad_norm"] for s in native])
        self.assertGreater(epoch["skipped_batches"], 0)
        self.assertEqual(summary["dropped_long"], epoch["skipped_batches"] * cfg["batch_size"])
        return steps

    def test_the_masked_adapter_trains_the_same_under_the_trainer(self):
        self.check("masked", {"host"})

    def test_the_joint_board_arm_trains_the_same_under_the_trainer(self):
        self.check("joint", {"host", "projector"})

    def test_the_projector_alone_trains_the_same_under_the_trainer(self):
        self.check("projector-only", {"projector"})

    def test_the_export_is_what_the_server_loads(self):
        """The knightlm_encoder recipe's outputs: `model.pt` without the frozen parts, and the adapter, projector and
        `task.json`, reloaded through the serving predictor, against the model that was trained."""
        from knightlm_blut import task as ingredients

        from model.encoder import manifest, task

        base_sha = task.sha256_file(self.base / "model.safetensors")
        for form in ("joint", "projector-only"):
            with self.subTest(form=form):
                _, args, path = self.prepare(form)
                kwargs = {"kind": "play-enc", "encoder_dir": str(self.encoder_dir), "base_sha256": base_sha}
                export = {"target": ingredients.TARGETS["export"], "kwargs": kwargs}
                out = self.dir / f"export-{form}"
                self.trainer(
                    dict(args, max_steps=2),
                    path,
                    out.name,
                    trainable_only=True,
                    export={"kind": "checkpoint", "name": "python", "config": export},
                )
                model = self.trained
                saved = set(torch.load(out / "model.pt", map_location="cpu", weights_only=True)["model"])
                self.assertFalse(saved & {n for n, p in model.named_parameters() if not p.requires_grad})
                self.assertEqual((out / "export/adapter").is_dir(), form == "joint")
                record = manifest.read_task(out / "export")
                self.assertEqual((record["base_sha256"], record["prompt_kind"]), (base_sha, "play-enc"))
                self.assertEqual(record["train"], {"mode": form, "steps": 2})
                worst = task.reload_equivalence(
                    T.HostCase().host(0),
                    out / "export",
                    self.encoder_dir,
                    model.host,
                    model.encoder,
                    model.projector,
                    [json.loads(line) for line in path.read_text().splitlines()[:2]],
                    Processor(),
                    base_sha,
                    "play-enc",
                )
                self.assertLess(worst, 1e-4)

    def test_the_mask_reaches_the_trainer(self):
        rows, _ = case_rows("masked")
        whole = [dict(r, segments=[{"text": r["completion"], "loss": True}]) for r in rows]
        losses = []
        for name, use in (("mask", rows), ("whole", whole)):
            _, args, path = self.prepare("masked", use)
            steps, _, _ = self.trainer(dict(args, max_steps=1), path, f"out-{name}")
            losses.append(steps[0]["loss"])
        self.assertNotEqual(*losses)


@unittest.skipIf(torch is None, "torch, numpy or peft not installed")
class TaskIngredientTests(unittest.TestCase):
    """The pieces the parity rests on, without a training run."""

    def test_the_stage_arguments_carry_the_loops_settings(self):
        from knightlm_blut import task as ingredients

        cfg = dict(CASES["joint"], seq_len=900)
        masked = ingredients.train_model_args(cfg, "/base", base_sha256="ab" * 32)
        kwargs = masked["model"]["config"]["kwargs"]
        self.assertEqual((kwargs["form"], kwargs["seq_len"], kwargs["lora_rank"]), ("masked", 900, 4))
        self.assertEqual(kwargs["base_sha256"], "ab" * 32)
        self.assertNotIn("encoder_dir", kwargs)
        self.assertEqual(masked["optimizer"]["config"], {"lr": 2e-3, "weight_decay": 0.01})
        self.assertEqual((masked["grad_accum"], masked["max_steps"], masked["shuffle"]), (2, STEPS, False))

        board = ingredients.train_model_args(dict(cfg, mode="projector-only"), "/base", encoder_dir="/enc")
        self.assertEqual(board["model"]["config"]["kwargs"]["form"], "projector-only")
        self.assertEqual(board["optimizer"]["config"]["param_groups"], [{"match": "projector.", "lr_mult": 5.0}])
        with self.assertRaisesRegex(ValueError, "needs encoder_dir"):
            ingredients.train_model_args(dict(cfg, mode="projector-only"), "/base")

    def test_the_configs_of_both_entries_are_accepted(self):
        from knightlm_blut import task as ingredients

        from model.encoder import task
        from model.train import masked

        a = masked.build_parser().parse_args(["--corpus", "c"])
        self.assertEqual(
            ingredients.train_model_args(masked.config_of(a), "/b")["model"]["config"]["kwargs"]["form"], "masked"
        )
        b = task.build_parser().parse_args(["--corpus", "c", "--kind", "play-enc"])
        args = ingredients.train_model_args(task.config_of(b), "/b", encoder_dir="/e")
        self.assertEqual(args["model"]["config"]["kwargs"]["form"], b.mode)
        self.assertNotIn("max_steps", args)

    def test_frozen_parts_stay_in_eval_mode_when_the_trainer_calls_train(self):
        from knightlm_blut import task as ingredients

        from model.encoder.encoder import BoardEncoder, EncoderConfig, Projector

        cfg = EncoderConfig.tiny()
        for form, host_trains in (("joint", True), ("projector-only", False)):
            model = ingredients.TaskModel(
                T.HostCase().host(0), BoardEncoder(cfg), Projector(cfg.d_model, T.HostCase.HIDDEN), form
            )
            model.train()
            self.assertFalse(any(m.training for m in model.encoder.modules()))
            self.assertFalse(any(p.requires_grad for p in model.encoder.parameters()))
            self.assertTrue(model.projector.training)
            self.assertEqual(all(m.training for m in model.host.modules()), host_trains)

    def test_mismatched_parts_and_losses_are_refused(self):
        from knightlm_blut import task as ingredients

        with self.assertRaisesRegex(ValueError, "need an encoder"):
            ingredients.TaskModel(None, None, None, "joint")
        with self.assertRaisesRegex(ValueError, "takes no board parts"):
            ingredients.build_model("/base", "masked", encoder_dir="/enc")
        with self.assertRaisesRegex(TypeError, "needs the task loss"):
            ingredients.build_step(1.0)(None, None, lambda *a: 0.0, [])


if __name__ == "__main__":
    unittest.main()
