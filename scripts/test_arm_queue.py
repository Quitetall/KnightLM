"""scripts/arm_queue.py: what counts as config or code, what a run refuses, and the DAG it queues."""

import json
import os
import sys
import tempfile
import tomllib
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import arm  # noqa: E402
import arm_queue as q  # noqa: E402

WT = Path("/mnt/4tb/tmp/knightlm-worktrees/arm-pr-1-abcdef0")
CHECKOUT = Path("/home/someone/KnightLM")
VARS = q.variables(WT, CHECKOUT)


def step(**over):
    base = {
        "stage": "train",
        "step": "recipe",
        "env": {},
        "module": "model.train.run",
        "args": ["--corpus", "$C/some-corpus", "--run", "r1"],
        "gpu": True,
        "optional": False,
        "label": None,
    }
    base.update(over)
    return base


def vet(steps, run="r1"):
    return q.vet(steps, run, VARS, (WT, CHECKOUT))


class Classify(unittest.TestCase):
    def test_arm_files_only_are_config(self):
        info = q.classify(["arms/lower-lr/arm.toml", "arms/lower-lr/README.md"])
        self.assertEqual((info["arms"], q.kind(info)), (["lower-lr"], "config"))

    def test_any_other_file_is_code(self):
        for extra in ("arms/lower-lr/patch.py", "model/train/run.py", "scripts/arm.py", "arms/README.md"):
            with self.subTest(extra=extra):
                info = q.classify(["arms/lower-lr/arm.toml", extra])
                self.assertEqual(q.kind(info), "code")
                self.assertEqual(info["code"], [extra])

    def test_main_is_a_promotion(self):
        self.assertEqual(q.kind(q.classify(["arms/main/arm.toml"])), "main")

    def test_a_readme_alone_requests_nothing(self):
        self.assertEqual(q.classify(["arms/lower-lr/README.md"])["arms"], [])


class Expand(unittest.TestCase):
    def test_known_variables_nest(self):
        self.assertEqual(q.expand("$KNIGHTLM_BIN", VARS), "/mnt/4tb/venvs/blut-hf-image-text/bin/knightlm")
        self.assertEqual(q.expand("${C}/x", VARS), arm.SHELL_VARS["C"] + "/x")

    def test_shell_is_refused(self):
        for text in ("$(reboot)", "`id`", "$(dirname $BASE)/x"):
            with self.subTest(text=text), self.assertRaises(q.Refused):
                q.expand(text, VARS)

    def test_unknown_variable_is_refused(self):
        with self.assertRaises(q.Refused):
            q.expand("$HOME/.ssh", VARS)


class Vet(unittest.TestCase):
    def test_a_plain_arm_passes_and_is_an_argument_list(self):
        errors, attention, nodes = vet([step()])
        self.assertEqual((errors, attention), ([], []))
        self.assertEqual(nodes[0]["run"][:3], [arm.SHELL_VARS["PY"], "-m", "model.train.run"])
        self.assertIn(arm.SHELL_VARS["C"] + "/some-corpus", nodes[0]["run"])

    def test_a_value_with_shell_characters_stays_one_argument(self):
        errors, _, nodes = vet([step(args=["--note", "a; rm -rf ~ > x"])])
        self.assertEqual(errors, [])
        self.assertIn("a; rm -rf ~ > x", nodes[0]["run"])

    def test_env_only_knightlm_variables(self):
        for key in ("LD_PRELOAD", "PYTHONPATH", "PATH"):
            with self.subTest(key=key):
                errors, _, _ = vet([step(env={key: "/tmp/x"})])
                self.assertTrue(any(key in e for e in errors))
        errors, _, nodes = vet([step(env={"KNIGHTLM_ADAPTER_DIR": "$R/r1/adapter"})])
        self.assertEqual(errors, [])
        self.assertEqual(nodes[0]["env"]["KNIGHTLM_ADAPTER_DIR"], arm.SHELL_VARS["R"] + "/r1/adapter")

    def test_run_name_cannot_climb(self):
        for run in ("../keep", "a/b", "", None):
            with self.subTest(run=run):
                self.assertTrue(vet([step()], run=run)[0])

    def test_paths_outside_the_usual_places_need_a_read(self):
        for arg in ("/home/someone/.bashrc", "--out=/etc/x", "$K/../../../home/x"):
            with self.subTest(arg=arg):
                errors, attention, _ = vet([step(args=["--out", arg])])
                self.assertEqual(errors, [])
                self.assertTrue(attention)
        self.assertEqual(vet([step(args=["--out", "$K/eval-x", "--bin", "$KNIGHTLM_BIN"])])[1], [])

    def test_predictor_must_be_repo_code(self):
        errors, _, _ = vet([step(module="model.eval.run", args=["--predictor", "os:system"])])
        self.assertTrue(any("predictor" in e for e in errors))

    def test_only_model_modules(self):
        self.assertTrue(vet([step(module="subprocess")])[0])

    def test_optional_steps_are_skipped(self):
        _, _, nodes = vet([step(step="a", optional=True), step(step="b")])
        self.assertEqual([n["step"] for n in nodes], ["b"])


class Dag(unittest.TestCase):
    def test_steps_run_in_order_from_the_worktree(self):
        _, _, nodes = vet(
            [step(), step(stage="eval", step="play", module="model.eval.run", label="r1", env={"KNIGHTLM_X": "1"})]
        )
        parsed = tomllib.loads(q.dag(nodes, WT))
        self.assertEqual(parsed["version"], 1)
        self.assertEqual(parsed["defaults"]["cwd"], str(WT))
        first, second = parsed["node"]
        self.assertNotIn("after", first)
        self.assertEqual(second["after"], [first["id"]])
        self.assertEqual(second["env"], {"KNIGHTLM_X": "1"})
        self.assertRegex(first["id"], r"^[a-z0-9_-]+$")

    def test_quotes_survive(self):
        _, _, nodes = vet([step(args=["--note", 'say "hi" \\ there'])])
        self.assertIn('say "hi" \\ there', tomllib.loads(q.dag(nodes, WT))["node"][0]["run"])

    def test_the_real_main_arm_becomes_a_dag(self):
        errors, attention, nodes = vet(arm.run_steps("main"), run=arm.resolve("main")["run"])
        self.assertEqual((errors, attention), ([], []))
        self.assertEqual([n["stage"] for n in nodes], ["train", "eval"])
        self.assertEqual(nodes[1]["label"], arm.resolve("main")["run"])
        tomllib.loads(q.dag(nodes, WT))

    def test_run_steps_match_the_printed_commands(self):
        printed = [c for c in arm.commands("main") if c[0] != "compare"]
        steps = arm.run_steps("main")
        self.assertEqual(len(printed), len(steps))
        for (_, _, line, _), s in zip(printed, steps, strict=True):
            self.assertEqual(line, arm.render(s["env"], s["module"], s["args"]))


class Records(unittest.TestCase):
    def setUp(self):
        self.dir = Path(tempfile.mkdtemp(prefix="arm-queue-test-"))

    def tearDown(self):
        for p in sorted(self.dir.rglob("*"), reverse=True):
            p.unlink() if p.is_file() else p.rmdir()
        self.dir.rmdir()

    def write(self, tag, **record):
        (self.dir / tag).mkdir()
        (self.dir / tag / "request.json").write_text(json.dumps(record))

    def test_state(self):
        self.assertEqual(q.state(7, "a" * 40, self.dir), "new")
        self.write("pr-7-aaaaaaa", sha="a" * 40, status="done", queued_at="2026-12-13T01:00:00Z")
        self.assertEqual(q.state(7, "a" * 40, self.dir), "done")
        self.assertEqual(q.state(7, "b" * 40, self.dir), "done at aaaaaaa; new commits")
        self.assertEqual(q.state(70, "a" * 40, self.dir), "new")  # pr-7 is not pr-70

    def test_newest_scorecard_matches_the_label_exactly(self):
        for name in ("eval-r1-20261213T010000Z", "eval-r1-20261213T020000Z", "eval-r1-base-20261213T030000Z"):
            (self.dir / name).mkdir()
        self.assertEqual(q.newest_scorecard("r1", 0, self.dir).name, "eval-r1-20261213T020000Z")
        self.assertEqual(q.newest_scorecard("r1-base", 0, self.dir).name, "eval-r1-base-20261213T030000Z")
        old = self.dir / "eval-r1-20261213T020000Z"
        os.utime(old, (1, 1))
        os.utime(self.dir / "eval-r1-20261213T010000Z", (1, 1))
        self.assertIsNone(q.newest_scorecard("r1", 1000, self.dir))  # written before the run started


class JobId(unittest.TestCase):
    def test_the_id_not_the_summary(self):
        log = "x INFO containment: blut-cmd-01 exited\ndone \u2014 1 ingredients, 0 cache hits\ndone 20261214-043452-765338425\n"
        self.assertEqual(q.job_id(log), "20261214-043452-765338425")
        self.assertIsNone(q.job_id("error: spec invalid\n"))


class Go(unittest.TestCase):
    def test_the_go_is_the_arm_name(self):
        self.assertTrue(q.confirm("lower-lr", "lower-lr", False))
        self.assertFalse(q.confirm("lower-lr", "yes", False))
        self.assertFalse(q.confirm("lower-lr", None, False))  # no terminal, no flag: no go


class Report(unittest.TestCase):
    def test_report_names_the_commit_and_the_comparison(self):
        record = {
            "arm": "lower-lr",
            "sha": "abcdef0123",
            "main_sha": "1234567abc",
            "mode": "config",
            "queued_by": "owner",
            "queued_at": "t0",
            "ended_at": "t1",
            "job": "j1",
            "compare": "main",
        }
        text = q.report_text(record, "done", {"r1": "/k/eval-r1-x"}, "axis  A  B")
        self.assertTrue(text.startswith(q.MARKER))
        for part in ("abcdef0", "main 1234567", "j1", "axis  A  B", "/k/eval-r1-x"):
            self.assertIn(part, text)


if __name__ == "__main__":
    unittest.main()
