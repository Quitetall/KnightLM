"""scripts/arm.py: every arm in arms/ resolves and is valid, and each rule refuses what it should."""

import shutil
import sys
import tempfile
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import arm  # noqa: E402

MAIN = (arm.ARMS / "main" / "arm.toml").read_text()


class RealArms(unittest.TestCase):
    def test_every_arm_is_valid(self):
        names = arm.names()
        self.assertIn("main", names)
        for name in names:
            with self.subTest(arm=name):
                self.assertEqual(arm.check(name), [])

    def test_every_arm_reaches_main(self):
        for name in arm.names():
            with self.subTest(arm=name):
                self.assertEqual(arm.chain(name)[-1], "main")

    def test_only_main_defines_suites(self):
        for name in arm.names():
            if name != "main":
                with self.subTest(arm=name):
                    self.assertNotIn("suites", arm.load(name).get("eval", {}))

    def test_an_arm_inherits_what_it_does_not_change(self):
        spec = arm.resolve("s0-t2")
        self.assertEqual(spec["view"]["kind"], "play-cgt")  # its own
        self.assertEqual(spec["eval"]["suite"], "s0")  # from s0-t0
        self.assertEqual(spec["train"]["hp"], arm.resolve("main")["train"]["hp"])  # from main
        self.assertNotEqual(spec["results"], arm.load("s0-t0")["results"])  # results are never inherited
        self.assertEqual(spec["compare"], "s0-t0")

    def test_the_diff_lists_only_changes(self):
        self.assertEqual({k for k, _, _ in arm.diff("s0-t2")}, {"data.corpus", "view.kind"})

    def test_commands_cover_train_eval_and_compare(self):
        stages = [stage for stage, *_ in arm.commands("t4-encoder")]
        self.assertEqual(stages, ["train", "train", "train", "eval", "compare"])
        task = arm.commands("t4-encoder")[2][2]
        self.assertIn("--max-steps 625", task)  # main's budget reaches a trainer that did not set it
        self.assertIn("$R/encoder-p0-a/encoder", task)  # {run:p0-encoder}


class Refusals(unittest.TestCase):
    """Plant one fault in a copy of arms/ and check that it is refused, by message."""

    def setUp(self):
        self.tmp = Path(tempfile.mkdtemp(prefix="arm-test-"))
        self.addCleanup(shutil.rmtree, self.tmp)
        shutil.copytree(arm.ARMS / "main", self.tmp / "main")

    def plant(self, body, name="x"):
        (self.tmp / name).mkdir()
        (self.tmp / name / "arm.toml").write_text(
            f'name = "{name}"\nextends = "main"\nstatus = "proposed"\nhypothesis = "h"\n' + body
        )
        return " | ".join(arm.check(name, self.tmp))

    def test_a_minimal_arm_is_valid(self):
        self.assertEqual(self.plant(""), "")

    def test_unknown_key(self):
        self.assertIn("unknown key `learning_rate`", self.plant("[train.hp]\nlearning_rate = 1\n"))

    def test_suite_outside_main(self):
        self.assertIn("suites are defined only in main", self.plant('[eval.suites.easy]\nargs = ["--rows", "10"]\n'))

    def test_locked_eval_flag(self):
        self.assertIn("--rows, which main's suite decides", self.plant('[eval]\nextra = ["--rows", "10"]\n'))

    def test_eval_inside_training(self):
        step = '[[train.steps]]\nname = "r"\nmodule = "model.train.run"\nargs = ["--run", "{run}", "--eval-arg=--rows=5"]\n'
        self.assertIn("evaluates inside training", self.plant(step))

    def test_flag_the_trainer_does_not_accept(self):
        step = '[[train.steps]]\nname = "r"\nmodule = "model.train.run"\nargs = ["--warp-speed"]\n'
        self.assertIn("does not accept", self.plant(step))

    def test_module_that_is_not_an_entry_point(self):
        step = '[[train.steps]]\nname = "r"\nmodule = "os.system"\n'
        self.assertIn("not a model entry point", self.plant(step))

    def test_unknown_prompt_kind_and_base(self):
        out = self.plant('[view]\nkind = "telepathy"\n[model]\nbase = "gpt-9"\n')
        self.assertIn("not a prompt kind", out)
        self.assertIn("not in model/train/bases.py", out)

    def test_placeholder_that_does_not_resolve(self):
        step = '[[train.steps]]\nname = "r"\nmodule = "model.train.run"\nargs = ["--run", "{data.nothing}"]\n'
        self.assertIn("{data.nothing} does not resolve", self.plant(step))

    def test_extends_loop_and_missing_parent(self):
        (self.tmp / "a").mkdir()
        (self.tmp / "a" / "arm.toml").write_text('name = "a"\nextends = "b"\nstatus = "proposed"\nhypothesis = "h"\n')
        (self.tmp / "b").mkdir()
        (self.tmp / "b" / "arm.toml").write_text('name = "b"\nextends = "a"\nstatus = "proposed"\nhypothesis = "h"\n')
        self.assertIn("loops", " ".join(arm.check("a", self.tmp)))
        (self.tmp / "y").mkdir()
        (self.tmp / "y" / "arm.toml").write_text(
            'name = "y"\nextends = "nope"\nstatus = "proposed"\nhypothesis = "h"\n'
        )
        self.assertIn("no arm 'nope'", " ".join(arm.check("y", self.tmp)))

    def test_compare_across_suites(self):
        self.assertIn("scored on suite", self.plant('compare = "main"\n[eval]\nsuite = "s0"\n'))

    def test_status_and_todo_hypothesis(self):
        (self.tmp / "z").mkdir()
        (self.tmp / "z" / "arm.toml").write_text(
            'name = "z"\nextends = "main"\nstatus = "main"\nhypothesis = "TODO: x"\n'
        )
        out = " ".join(arm.check("z", self.tmp))
        self.assertIn("only the arm `main`", out)
        self.assertIn("write the hypothesis", out)

    def test_new_scaffolds_an_arm_that_checks_once_written(self):
        arm.scaffold("try-lr", "main", self.tmp, owner="someone")
        self.assertIn("write the hypothesis", " ".join(arm.check("try-lr", self.tmp)))
        path = self.tmp / "try-lr" / "arm.toml"
        path.write_text(
            path.read_text().replace('"TODO: one sentence', '"A lower learning rate; one sentence')
            + "\n[train.hp]\nlr = 1e-4\n"
        )
        self.assertEqual(arm.check("try-lr", self.tmp), [])
        self.assertEqual(arm.diff("try-lr", self.tmp), [("train.hp.lr", 2e-4, 1e-4)])
        with self.assertRaises(arm.ArmError):
            arm.scaffold("try-lr", "main", self.tmp)


if __name__ == "__main__":
    unittest.main()
