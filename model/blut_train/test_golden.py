"""Golden runs of the move-head training loop (`model.policy_head.joint.train_loop`), CPU only.

Each case runs the loop for 5 optimizer steps at a fixed seed, on six fixture rows, on the tiny random host of
model/policy_head/test_joint.py (a SmolVLM with a character-level fake tokenizer, a LoRA adapter through peft and a
fresh MoveHead), with the CI data module (model/tests/fake_backend.py) on every machine. `tests/golden_joint.json`
holds what main 6009414 computed, before the loop bodies moved to model/blut_train/: every step's metrics, the run
summary and the sha256 of the final trainable weights. The loop must reproduce them bit for bit; a difference is a
behaviour change.

The float results depend on which CPU kernels run, so the cases run in a fresh interpreter with the kernels pinned
(`PINNED_ENV`): ATen's baseline kernels instead of the AVX2/AVX-512 ones the machine would pick, MKL's reproducible
code branch, one thread. That makes every Intel x86_64 machine compute the same bits, but not an AMD one: MKL's
vector math (torch.sqrt, which AdamW calls every step, among others) takes another code path on AMD whatever
MKL_CBWR says, and on Intel's reproducible branch it is not even correctly rounded. So the golden holds one recording
per kernel class, keyed by `kernel_fingerprint()` (a few primitive ops on fixed inputs), each made from main
6009414's loop; the test compares against the recording whose fingerprint this machine computes, and fails when
there is none.

Record a kernel class from main 6009414's loop (the loop before the refactor), with the `ci` environment (uv.lock's
CPU torch). Recording a changed loop is a behaviour change, and needs review like one:

    .venv/bin/python -m model.blut_train.test_golden --record "Intel x86_64, native"

On a machine without a recording the test fails and its message carries this machine's run as JSON. When that run
is main 6009414's loop (CI on a branch that has not changed the loop yet), save the JSON and record it:

    .venv/bin/python -m model.blut_train.test_golden --record "AMD EPYC (GitHub runner)" --from run.json

User-mode emulation of an AMD CPU (qemu-x86_64 -cpu EPYC-Milan-v1) does not do: it takes MKL's AMD code paths but
computed final weights that GitHub's AMD runner did not.

The other tests pin the factored pieces on their own: the step plan, parameter groups, reading micro-batches and
windows off a stream (torch-free), and the language-model pieces of the CUDA-only reference trainer
(`model.blut_train.lm`) on a tiny CPU model. Nothing here says anything about chess strength.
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
from types import SimpleNamespace

from model.blut_train import common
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
# learning-rate multiplier and loss weight, clipping, the shuffle buffer and dropped (too long) micro-batches. Windows
# of three micro-batches and loss weights that are not powers of two make the golden see the order of the operations
# that weight the losses, not only their values.
CASES = {
    "joint": dict(
        J.CFG,
        mode="joint",
        epochs=50,
        batch_size=2,
        grad_accum=3,
        seq_len=3000,  # drops every micro-batch holding one of the two rows longer than 3,000 tokens
        lr=2e-3,
        head_lr_mult=10.0,
        head_weight=0.7,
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
        batch_size=1,
        grad_accum=3,
        lr=1e-3,
        head_lr_mult=5.0,
        head_weight=1.3,
        warmup_ratio=0.4,
        lr_scheduler="linear",
        max_grad_norm=0.5,
        seed=1,
        shuffle_buffer=1,
        max_steps=STEPS,
    ),
}


def golden_rows():
    """The six fixture rows of test_joint.py, with reasoning of three lengths: 128, 153 or 178 loss tokens a row."""
    from model.eval.fakes import fixture_rows

    out = []
    for i, row in enumerate(fixture_rows()[:6]):
        reasoning = " ".join(["A quiet developing move."] * (1 + i % 3)) + f" I choose {row['target']}."
        out.append(dict(row, reasoning=reasoning))
    return out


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
        shard.write_text("".join(json.dumps(r) + "\n" for r in golden_rows()))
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
        "cpu": cpu_model(),
        **PINNED_ENV,
    }


def cpu_model():
    """The CPU's model name on Linux (for the record only: the fingerprint decides), else the platform's guess."""
    try:
        with open("/proc/cpuinfo") as stream:
            names = [line.split(":", 1)[1].strip() for line in stream if line.startswith("model name")]
    except OSError:
        names = []
    return names[0] if names else platform.processor()


def kernel_fingerprint():
    """sha256 of primitive ops the loop runs (vector math, a matmul, a softmax) on fixed inputs: two machines with the
    same fingerprint take the same CPU code paths. Run it under `PINNED_ENV`, like the cases."""
    gen = torch.Generator().manual_seed(0)
    x = torch.rand(4096, generator=gen) * 3000 + 1e-3
    y = torch.randn(64, 64, generator=gen)
    small = x / 1000
    outs = [x.sqrt(), x.rsqrt(), x.log(), small.exp(), x.cos(), x.sin(), small.tanh(), y @ y, y.softmax(-1)]
    digest = hashlib.sha256()
    for out in outs:
        digest.update(numpy.ascontiguousarray(out.numpy()).tobytes())
    return digest.hexdigest()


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
        same = [h for h in cls.golden["hosts"] if h["fingerprint"] == cls.got["fingerprint"]]
        cls.host = same[0] if same else None

    def check(self, name):
        if self.host is None:
            labels = [h["label"] for h in self.golden["hosts"]]
            self.fail(
                f"no golden for this machine's kernel class (fingerprint {self.got['fingerprint'][:16]}, "
                f"{self.got['environment']}); recorded: {labels}. Record it from main 6009414's loop (module "
                f"docstring); this machine's run: {json.dumps(self.got, sort_keys=True)}"
            )
        want, got = self.host["cases"][name], self.got["cases"][name]
        context = (
            f"recorded on {self.host['label']}, {self.host['environment']}; running with {self.got['environment']}"
        )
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
        for host in self.golden["hosts"]:
            for name, case in host["cases"].items():
                with self.subTest(host=host["label"], case=name):
                    steps = case["steps"]
                    self.assertEqual(case["summary"]["steps"], STEPS)
                    self.assertTrue(any(s["grad_norm"] > CASES[name]["max_grad_norm"] for s in steps))
                    self.assertEqual(len({s["lr"] for s in steps}), STEPS)
                    self.assertEqual(all(s["lm_loss"] is not None for s in steps), name == "joint")
            self.assertGreater(host["cases"]["joint"]["summary"]["dropped_long"], 0)

    def test_every_kernel_class_recorded_the_same_run(self):
        """The recordings differ only in the last bits: the same rows, steps, drops and schedule, and losses within
        1e-4 of each other. A recording of some other run would not be."""
        first = self.golden["hosts"][0]
        for host in self.golden["hosts"][1:]:
            for name in CASES:
                with self.subTest(host=host["label"], case=name):
                    a, b = first["cases"][name], host["cases"][name]
                    for key in ("steps", "total_steps", "rows_consumed", "dropped_long", "resumed_at_step"):
                        self.assertEqual(a["summary"][key], b["summary"][key])
                    self.assertEqual([s["lr"] for s in a["steps"]], [s["lr"] for s in b["steps"]])
                    for x, y in zip(a["steps"], b["steps"]):
                        for key in ("head_loss", "lm_loss", "grad_norm"):
                            if x[key] is not None:
                                self.assertAlmostEqual(x[key], y[key], delta=1e-4 * abs(x[key]))


class Stream:
    """A row stream like `RowStream`: JSON lines, then None."""

    def __init__(self, rows):
        self.lines = [json.dumps(r) + "\n" for r in rows]

    def next_line(self):
        return self.lines.pop(0) if self.lines else None


def build_short(rows):
    """A micro-batch that fits when every row's n is below 5."""
    return {"ns": [r["n"] for r in rows], "fits": all(r["n"] < 5 for r in rows)}


class CommonTests(unittest.TestCase):
    def test_the_step_plan(self):
        from model.policy_head import joint

        self.assertEqual(common.plan_steps(10, 2, 2, 2), 4)  # 2 epochs x (10 // 4) whole steps
        self.assertEqual(common.plan_steps(10, 2, 2, 2, max_steps=7), 7)
        self.assertEqual(common.plan_steps(3, 1, 2, 2), 0)
        self.assertIs(joint.plan_steps, common.plan_steps)  # model.encoder.task calls it through joint

    def test_parameter_groups_keep_their_order_and_multipliers(self):
        groups = common.build_param_groups(0.1, [(iter(["h1", "h2"]), 10.0), ([], None), (["a"], None)])
        self.assertEqual(groups, [{"params": ["h1", "h2"], "lr": 0.1 * 10.0}, {"params": ["a"], "lr": 0.1}])

    def test_a_micro_batch_that_does_not_fit_is_dropped_whole_and_counted(self):
        stream = Stream([{"n": 1}, {"n": 9}, {"n": 2}, {"n": 3}, {"n": 4}])
        self.assertEqual(common.next_micro(stream, 2, build_short), ({"ns": [2, 3], "fits": True}, 2))
        self.assertEqual(common.next_micro(stream, 2, build_short), (None, 0))  # one row left: not a micro-batch

    def test_a_window_is_short_only_when_the_stream_ends(self):
        rows = [{"n": n} for n in (1, 2, 7, 1, 3, 4, 1)]
        stream = Stream(rows)
        window, dropped = common.next_window(stream, 2, 2, build_short)
        self.assertEqual(([m["ns"] for m in window], dropped), ([[1, 2], [3, 4]], 2))
        window, dropped = common.next_window(stream, 2, 2, build_short)
        self.assertEqual((window, dropped), ([], 0))


@unittest.skipIf(torch is None, "torch, numpy or peft not installed")
class LanguageModelTests(unittest.TestCase):
    """`model.blut_train.lm`, the loop body of the CUDA-only reference trainer, on a tiny CPU model."""

    def tiny(self, seed=0):
        from torch import nn

        class TinyLM(nn.Module):
            def __init__(self):
                super().__init__()
                torch.manual_seed(seed)
                self.embed, self.out = nn.Embedding(16, 8), nn.Linear(8, 16)

            def forward(self, input_ids, attention_mask, labels=None, use_cache=None):
                logits = self.out(self.embed(input_ids))
                loss = torch.nn.functional.cross_entropy(logits.view(-1, 16), labels.view(-1), ignore_index=-100)
                return SimpleNamespace(loss=loss, logits=logits)

        return TinyLM()

    EXAMPLES = [([1, 2], [1, 2, 3, 4, 5]), ([6], [6, 7]), ([8, 9, 10], [8, 9, 10, 11, 12, 13])]

    def test_training_tensors_pad_right_and_carry_loss_on_the_completion_only(self):
        from model.blut_train import lm

        got = lm.tensors(self.EXAMPLES[:2], 0, "cpu")
        self.assertEqual(got["input_ids"].tolist(), [[1, 2, 3, 4, 5], [6, 7, 0, 0, 0]])
        self.assertEqual(got["attention_mask"].tolist(), [[1, 1, 1, 1, 1], [1, 1, 0, 0, 0]])
        self.assertEqual(got["labels"].tolist(), [[-100, -100, 3, 4, 5], [-100, 7, -100, -100, -100]])
        prompts = lm.tensors(self.EXAMPLES[:2], 0, "cpu", generate=True)
        self.assertEqual(set(prompts), {"input_ids", "attention_mask"})
        self.assertEqual(prompts["input_ids"].tolist(), [[1, 2], [0, 6]])
        self.assertEqual(prompts["attention_mask"].tolist(), [[1, 1], [0, 1]])
        self.assertEqual([len(b) for b in lm.batches(self.EXAMPLES, 2)], [2, 1])

    def test_the_holdout_loss_is_token_weighted(self):
        from model.blut_train import lm

        model = self.tiny()
        whole = lm.holdout_loss(model, self.EXAMPLES, 3, 0, "cpu")  # one batch: the mean over all 7 loss tokens
        per_row = lm.holdout_loss(model, self.EXAMPLES, 1, 0, "cpu")  # three batches of 3, 1 and 3 loss tokens
        self.assertAlmostEqual(per_row, whole, places=5)
        means = [float(model(**lm.tensors([e], 0, "cpu")).loss.detach()) for e in self.EXAMPLES]
        self.assertNotAlmostEqual(per_row, sum(means) / len(means), places=3)  # not the plain mean of batch means

    def test_a_step_trains_and_a_non_finite_loss_names_its_step(self):
        from model.blut_train import lm

        model = self.tiny()
        params = list(model.parameters())
        before = [p.detach().clone() for p in params]
        inputs = lm.tensors(self.EXAMPLES, 0, "cpu")
        expected = float(model(**inputs).loss.detach())
        optimizer = torch.optim.AdamW(params, lr=0.01)
        loss, norm = lm.lm_step(model, optimizer, params, inputs, 1, max_norm=1.0)
        self.assertEqual(loss, expected)
        self.assertGreater(norm, 0.0)
        self.assertTrue(any(not torch.equal(a, p) for a, p in zip(before, params)))
        with torch.no_grad():
            model.out.bias.fill_(float("nan"))
        with self.assertRaisesRegex(RuntimeError, "non-finite training loss at step 7"):
            lm.lm_step(model, optimizer, params, inputs, 7)


@unittest.skipIf(torch is None, "torch, numpy or peft not installed")
class HeadStepTests(T.HostCase):
    def test_window_totals_and_the_head_only_parameter_parts(self):
        from model.blut_train import head as head_steps
        from model.policy_head.head import MoveHead

        window = [{"rows": 2, "lm_tokens": 30}, {"rows": 1, "lm_tokens": 12}]
        self.assertEqual(head_steps.window_totals(window), (3, 42))
        host, head = self.host(), MoveHead(self.HIDDEN)
        parts, adapter = head_steps.param_parts(host, head, {"head_lr_mult": 4.0}, joint=False)
        self.assertEqual(adapter, [])
        groups = common.build_param_groups(0.5, parts)
        self.assertEqual([g["lr"] for g in groups], [2.0])
        self.assertEqual(groups[0]["params"], list(head.parameters()))


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    action = parser.add_mutually_exclusive_group(required=True)
    action.add_argument(
        "--record", metavar="LABEL", help=f"add (or replace) this machine's kernel class in tests/{GOLDEN.name}"
    )
    action.add_argument("--emit", type=Path, metavar="PATH", help="run the cases here and write them to PATH")
    parser.add_argument("--from", dest="source", type=Path, metavar="PATH", help="--record a run --emit wrote")
    args = parser.parse_args()
    if args.emit:
        unpinned = {k: v for k, v in PINNED_ENV.items() if os.environ.get(k) != v}
        if unpinned:
            parser.error(f"--emit runs under the pinned environment only; set {unpinned}")
        torch.set_num_threads(1)
        out = {
            "environment": environment(),
            "fingerprint": kernel_fingerprint(),
            "cases": {name: run_case(name) for name in CASES},
        }
        args.emit.write_text(json.dumps(out, sort_keys=True) + "\n")
        return
    run = json.loads(args.source.read_text()) if args.source else run_pinned()
    golden = json.loads(GOLDEN.read_text()) if GOLDEN.is_file() else {"hosts": []}
    hosts = [h for h in golden["hosts"] if h["fingerprint"] != run["fingerprint"]]
    golden["hosts"] = [*hosts, {"label": args.record, **run}]
    GOLDEN.parent.mkdir(exist_ok=True)
    GOLDEN.write_text(json.dumps(golden, indent=1, sort_keys=True) + "\n")
    print(f"recorded {args.record!r} (fingerprint {run['fingerprint'][:16]}) in {GOLDEN}")


if __name__ == "__main__":
    main()
