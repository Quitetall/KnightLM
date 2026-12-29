import contextlib
import io
import random
import unittest
from collections import Counter

from model.eval import reading
from model.eval.explain import Board
from model.tokenizer import ctok2
from model.train import grounding, positions

START = "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq -"
EP = "4k3/8/8/3pP3/8/8/8/4K3 w - d6"
CASTLE = "4k3/8/8/8/8/8/8/4K2R w K -"
CAPTURE = "1r2k3/P7/8/8/8/8/8/4K3 w - -"


class Grounding(unittest.TestCase):
    def test_exact_quota_independent_of_material(self):
        for fen in (START, EP):
            rows = [{"fen": fen}] * 32
            questions, c = grounding.batch(rows, "balanced", random.Random(42))
            self.assertEqual(c, {"square_empty": 16, "square_occupied": 16})
            self.assertEqual(sum(q.answer == reading.EMPTY for q in questions), 16)
            for q in questions:
                self.assertEqual(q, reading.square_question(Board(fen), ctok2.TOKENS[q.suffix[0]][4:-1]))

    def test_paired_control(self):
        rows = [{"fen": f} for f in [START, EP, CASTLE, CAPTURE] * 8]
        real, control, shuffle = random.Random(43), random.Random(43), random.Random(19)
        for _ in range(5):
            a, c = grounding.batch(rows, "transition", real)
            b, d = grounding.batch(rows, "transition", control, shuffle)
            self.assertEqual((c["square_empty"], c["square_occupied"], c["transition_rows"]), (8, 8, 16))
            self.assertEqual([x.suffix for x in a], [x.suffix for x in b])
            self.assertEqual([x for x in a if x.kind == "square"], [x for x in b if x.kind == "square"])
            self.assertEqual(Counter(x.answer for x in a), Counter(x.answer for x in b))
            self.assertGreater(d["labels_changed"], 0)
            self.assertEqual(d["labels_changed"], sum(x != y for x, y in zip(a, b, strict=True)))
            self.assertEqual(sum(n for k, n in c.items() if k.startswith("after_")), 16)
            for row, q in zip(rows, a, strict=True):
                if q.kind == "after":
                    move = ctok2.move_of(q.suffix[1])
                    sq = ctok2.TOKENS[q.suffix[-1]][4:-1]
                    self.assertEqual(q.answer, reading.piece_at(Board(row["fen"]).after(move), sq))

    def test_special_moves_and_fallbacks(self):
        for fen, move, kind, squares in [
            (EP, "e5d6", "vacated", ["d5", "e5"]),
            (CAPTURE, "a7b8q", "capture", ["b8"]),
            (CASTLE, "e1g1", "arrival", ["f1", "g1"]),
        ]:
            b = Board(fen)
            self.assertEqual(sorted(grounding.buckets(b, b.after(move))[kind]), squares)
        kind, q = grounding.transition(Board(EP), "ep", random.Random(0))
        self.assertEqual(kind, "ep_removal")
        self.assertEqual(q, reading.after_question(Board(EP), "e5d6", "d5"))
        _, c = grounding.batch([{"fen": START}] * 32, "transition", random.Random(1))
        self.assertEqual((c["destination_fallbacks"], c["after_arrival"], c["after_vacated"]), (4, 6, 6))

    def test_breakdown(self):
        rows = [{"fen": EP}, {"fen": CAPTURE}, {"fen": CASTLE}]

        def empty(fens, suffixes):
            return [(reading.EMPTY, {p: int(p == reading.EMPTY) for p in reading.PIECES}) for _ in fens]

        report = reading.measure(rows, empty, 7, [["e5d6"], ["a7b8n"], ["e1g1"]])
        groups = report["by_change"]
        self.assertEqual(sum(s["squares"] for s in groups.values()), 192)
        self.assertEqual([groups[k]["squares"] for k in ("vacated", "arrival", "capture", "ep_removal")], [4, 3, 1, 1])
        self.assertEqual(groups["vacated"]["accuracy"], 1)
        self.assertEqual(groups["arrival"]["accuracy"], 0)

    def test_cli(self):
        base = ["--gpu", "--data", "unused", "--out", "unused", "--questions"]
        for opts in [
            ["balanced", "state"],
            ["transition", "--batch-size", "8"],
            ["square", "--shuffle-transitions"],
            ["transition", "--shuffle-questions"],
        ]:
            with self.assertRaises(SystemExit), contextlib.redirect_stderr(io.StringIO()):
                positions.parse(base + opts)
