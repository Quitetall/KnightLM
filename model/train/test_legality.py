import contextlib
import io
import math
import unittest

from model.tokenizer import ctok2
from model.train import legality as l
from model.train.positions import parse

try:
    import torch
except ImportError:
    torch = None


class MoveSets(unittest.TestCase):
    def test_origin_and_exact(self):
        for fen, move, excluded in [
            ("4k3/8/8/8/8/8/8/4K2R w K -", "e1g1", "e1c1"),
            ("k7/8/8/3pP3/8/8/8/4K3 w - d6", "e5d6", "e5f6"),
            ("7k/P7/8/8/8/8/8/K7 w - -", "a7a8n", "a7b8q"),
            ("k3r3/8/8/8/8/8/8/R3K3 w - -", "e1d1", "e1e2"),
        ]:
            tokens = l.targets(dict(fen=fen, move=move))
            exact = set(l.expand(tokens, "legal"))
            broad = set(l.expand(tokens, "origin"))
            self.assertIn(ctok2.move_token(move), exact)
            self.assertIn(ctok2.move_token(excluded), broad - exact)
            self.assertLess(exact, broad)
            self.assertEqual({ctok2.move_of(t)[:2] for t in exact}, {ctok2.move_of(t)[:2] for t in broad})
        pinned = l.targets(dict(fen="k3r3/8/8/8/8/8/4N3/4K3 w - -", move="e1d1"))
        self.assertNotIn(ctok2.move_token("e2c3"), l.expand(pinned, "origin"))
        with self.assertRaises(ValueError):
            l.targets(dict(fen="k7/1Q6/2K5/8/8/8/8/8 b - -", move="a8b8"))

    def test_control(self):
        rows = [
            (phase, f"{p} {side} - -", (ctok2.move_token(m),))
            for phase in ("opening", "endgame")
            for side in "wb"
            for p, m in zip("aabc", ("a1a2", "a1a2", "b1b2", "c1c2"), strict=True)
        ]
        for kind in ("origin", "legal"):
            _, real = l.plan(rows, kind, False, 42)
            order, control = l.plan(rows, kind, True, 42)
            self.assertEqual(order, l.donors(rows, 42))
            self.assertEqual(sorted(order), list(range(len(rows))))
            self.assertEqual(control["changed_sets"], len(rows))
            self.assertEqual(control["inputs_sha256"], real["inputs_sha256"])
            self.assertEqual(control["selected_tokens"], real["selected_tokens"])
            for i, j in enumerate(order):
                self.assertEqual(i // 4, j // 4)
                self.assertNotEqual(rows[i][1], rows[j][1])
        with self.assertRaises(ValueError):
            l.donors(rows[:3], 42)

    def test_flags(self):
        args = "--data data --out out --gpu --max-steps 2 --targets move".split()
        for flags in (
            "--shuffle-mass",
            "--move-weight nan",
            "--move-mass origin",
            "--move-mass legal --move-weight .25 --targets wc",
            "--move-mass origin --move-weight .25 --max-minutes 1",
        ):
            with contextlib.redirect_stderr(io.StringIO()), self.assertRaises(SystemExit):
                parse(args + flags.split())


@unittest.skipIf(torch is None, "torch unavailable")
class Gradients(unittest.TestCase):
    def test_zero_weight_replay(self):
        x = torch.randn(3, 7, generator=torch.Generator().manual_seed(42), requires_grad=True)
        y = torch.tensor([1, 2, 3])
        for _ in range(3):
            ref = torch.nn.functional.cross_entropy(x, y)
            got, extra, ce = l.objective(x, y)
            self.assertIsNone(extra)
            self.assertTrue(torch.equal(ref, ce))
            self.assertTrue(torch.equal(ref, got))
            grad = torch.autograd.grad(got, x)[0]
            self.assertTrue(torch.equal(grad, torch.autograd.grad(ref, x)[0]))
            x = (x.detach() - 0.1 * grad).requires_grad_()

    def test_full_gradient_and_padding(self):
        x = torch.tensor([[1.0, 2.0, 3.0, 4.0], [4.0, 3.0, 2.0, 1.0]]).log().requires_grad_()
        y = torch.tensor([1, 3])
        loss, extra, ce = l.objective(x, y, [(0, 2), (1,)], 1, 0.25)
        self.assertTrue(torch.equal(ce, torch.nn.functional.cross_entropy(x, y)))
        self.assertAlmostEqual(extra.item(), -(math.log(0.6) + math.log(0.2)) / 2, places=6)
        full = x.detach().exp() / 10
        inside = torch.tensor([[0, 1 / 3, 0, 2 / 3], [0, 0, 1, 0]])
        expected = (full - torch.nn.functional.one_hot(y, 4) + 0.25 * (full - inside)) / 2
        torch.testing.assert_close(torch.autograd.grad(loss, x)[0], expected, rtol=1e-6, atol=1e-7)
        for bad, sets in [(x, [(), (0,)]), (x * float("nan"), [(0,), (1,)])]:
            with self.assertRaises(ValueError):
                l.penalty(bad, sets, 1)
