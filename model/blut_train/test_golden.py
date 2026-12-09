"""Golden runs of the move-head training loop (`model.policy_head.joint.train_loop`), CPU only.

Each case runs the loop for 5 optimizer steps at a fixed seed on the tiny random host of
model/policy_head/test_joint.py (a SmolVLM with a character-level fake tokenizer, a LoRA adapter through peft and a
fresh MoveHead), with the CI data module (model/tests/fake_backend.py) on every machine. `tests/golden_joint.json`
holds what main 6009414 computed, before the loop bodies moved to model/blut_train/: every step's metrics, the run
summary and the sha256 of the final trainable weights. The loop must reproduce them bit for bit; a difference is a
behaviour change.

The float results depend on which CPU kernels run, so the cases run in a fresh interpreter with the kernels pinned
(`PINNED_ENV`): ATen's baseline kernels instead of the AVX2/AVX-512 ones the machine would pick, MKL's
processor-independent code branch, one thread. With those, an Intel and an AMD x86_64 machine compute the same bits.

Re-record only for a reviewed, deliberate change, with the `ci` environment (uv.lock's CPU torch):

    .venv/bin/python -m model.blut_train.test_golden --record

Nothing here says anything about chess strength.
"""

import argparse
import hashlib
import json
import os
import platform
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

from model.policy_head import test_joint as J
from model.serve import test_head as T
from model.tests import fake_backend

try:
    import numpy
    import peft
    import torch
except ImportError:
    torch = None

ROOT = Path(__file__).resolve().parents[2]
GOLDEN = Path(__file__).resolve().parent / "tests" / "golden_joint.json"
STEPS = 5
PINNED_ENV = {
    "ATEN_CPU_CAPABILITY": "default",
    "MKL_CBWR": "COMPATIBLE",
    "OMP_NUM_THREADS": "1",
    "MKL_NUM_THREADS": "1",
}

# Each case changes what the loop body branches on: the mode, accumulation, the scheduler and its warmup, the head's
# learning-rate multiplier and loss weight, clipping, the shuffle buffer and dropped (too long) micro-batches.
CASES = {
    "joint": dict(
        J.CFG,
        mode="joint",
        epochs=20,
        batch_size=2,
        grad_accum=2,
        seq_len=3000,  # drops every micro-batch holding one of the two rows longer than 3,000 tokens
        lr=2e-3,
        head_lr_mult=10.0,
        head_weight=0.5,
        warmup_ratio=0.2,
        lr_scheduler="cosine",
        max_grad_norm=1.0,
        seed=3,
        shuffle_buffer=3,
        max_steps=STEPS,
    ),
    "head-only": dict(
        J.CFG,
        mode="head-only",
        epochs=4,
        batch_size=2,
        grad_accum=1,
        lr=1e-3,
        head_lr_mult=5.0,
        warmup_ratio=0.4,
        lr_scheduler="linear",
        max_grad_norm=0.5,
        seed=1,
        shuffle_buffer=1,
        max_steps=STEPS,
    ),
}


def weights_sha256(state):
    """sha256 over every tensor of `resume.trainable_state` (group, name, dtype, shape, then the raw bytes)."""
    digest = hashlib.sha256()
    for group in sorted(state):
        for name in sorted(state[group]):
            tensor = state[group][name].detach().cpu().contiguous()
            digest.update(f"{group}.{name}|{tensor.dtype}|{tuple(tensor.shape)}|".encode())
            digest.update(numpy.ascontiguousarray(tensor.numpy()).tobytes())
    return digest.hexdigest()


def run_case(name):
    """One golden run in this interpreter: the step records the loop emitted (without wall time), the summary and the
    sha256 of the trained adapter and head."""
    from model.policy_head import joint
    from model.policy_head.head import MoveHead
    from model.train import resume as resume_module

    cfg = CASES[name]
    with tempfile.TemporaryDirectory() as tmp:
        shard = Path(tmp) / "train-00000.jsonl"
        shard.write_text("".join(json.dumps(r) + "\n" for r in J.rows()))
        host = T.HostCase().host(0)
        if cfg["mode"] == "joint":
            lora = peft.LoraConfig(r=4, lora_alpha=8, target_modules=r".*text_model.*\.(q_proj|v_proj)", bias="none")
            host = peft.get_peft_model(host, lora)
        torch.manual_seed(0)
        head = MoveHead(T.HostCase.HIDDEN)
        events = []
        summary = joint.train_loop(host, head, J.Processor(), fake_backend, [shard], dict(cfg), events.append)
    drop = lambda record: {k: v for k, v in record.items() if k != "seconds"}  # noqa: E731
    return {
        "steps": [drop(e) for e in events if e["kind"] == "step"],
        "summary": {k: drop(v) if isinstance(v, dict) else v for k, v in summary.items()},
        "weights_sha256": weights_sha256(resume_module.trainable_state(host, head=head)),
    }


def environment():
    import transformers

    return {
        "torch": torch.__version__,
        "transformers": transformers.__version__,
        "peft": peft.__version__,
        "machine": platform.machine(),
        **PINNED_ENV,
    }


def run_pinned():
    """Every case in a fresh interpreter with `PINNED_ENV` (the kernels are chosen when torch first runs them)."""
    with tempfile.TemporaryDirectory() as tmp:
        out = Path(tmp) / "cases.json"
        proc = subprocess.run(
            [sys.executable, "-m", "model.blut_train.test_golden", "--emit", str(out)],
            cwd=ROOT,
            env=dict(os.environ, **PINNED_ENV),
            capture_output=True,
            text=True,
            timeout=1800,
        )
        if proc.returncode != 0:
            raise RuntimeError(f"golden run failed ({proc.returncode}):\n{proc.stderr[-4000:]}")
        return json.loads(out.read_text())


@unittest.skipIf(torch is None, "torch, numpy or peft not installed")
@unittest.skipIf(
    platform.machine() not in ("x86_64", "AMD64"),
    f"the golden pins x86_64 kernels (ATen baseline, MKL); this machine is {platform.machine()}",
)
class JointGolden(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.golden = json.loads(GOLDEN.read_text())
        cls.got = run_pinned()

    def check(self, name):
        want, got = self.golden["cases"][name], self.got["cases"][name]
        context = f"recorded with {self.golden['environment']}, running with {self.got['environment']}"
        self.assertEqual(len(got["steps"]), STEPS)
        self.assertEqual(got["steps"], want["steps"], context)  # exact: every float bit for bit
        self.assertEqual(got["summary"], want["summary"], context)
        self.assertEqual(got["weights_sha256"], want["weights_sha256"], context)

    def test_joint_mode_matches_the_golden(self):
        self.check("joint")

    def test_head_only_mode_matches_the_golden(self):
        self.check("head-only")

    def test_the_golden_cases_exercise_what_they_claim(self):
        """A dropped micro-batch, clipped steps, a scheduler that moves every step, both losses in joint mode."""
        for name, case in self.golden["cases"].items():
            with self.subTest(case=name):
                steps = case["steps"]
                self.assertEqual(case["summary"]["steps"], STEPS)
                self.assertTrue(any(s["grad_norm"] > CASES[name]["max_grad_norm"] for s in steps))
                self.assertEqual(len({s["lr"] for s in steps}), STEPS)
                self.assertEqual(all(s["lm_loss"] is not None for s in steps), name == "joint")
        self.assertGreater(self.golden["cases"]["joint"]["summary"]["dropped_long"], 0)


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    action = parser.add_mutually_exclusive_group(required=True)
    action.add_argument("--record", action="store_true", help=f"write tests/{GOLDEN.name} from this checkout")
    action.add_argument("--emit", type=Path, metavar="PATH", help="run the cases here and write them to PATH")
    args = parser.parse_args()
    if args.emit:
        unpinned = {k: v for k, v in PINNED_ENV.items() if os.environ.get(k) != v}
        if unpinned:
            parser.error(f"--emit runs under the pinned environment only; set {unpinned}")
        torch.set_num_threads(1)
        out = {"environment": environment(), "cases": {name: run_case(name) for name in CASES}}
        args.emit.write_text(json.dumps(out, sort_keys=True) + "\n")
        return
    GOLDEN.parent.mkdir(exist_ok=True)
    GOLDEN.write_text(json.dumps(run_pinned(), indent=1, sort_keys=True) + "\n")
    print(f"wrote {GOLDEN}")


if __name__ == "__main__":
    main()
