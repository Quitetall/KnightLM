import random
import unittest

from model.eval import primitives as facts
from model.eval import reading
from model.eval.explain import Board
from model.tokenizer import ctok2
from model.train import positions as train


class Exchange(unittest.TestCase):
    def test_material(self):
        for fen, move, score in [
            ("4k3/8/8/3q4/4P3/8/8/4K3 w - -", "e4d5", 9),
            ("4k3/8/2p5/3p4/4Q3/8/8/4K3 w - -", "e4d5", -8),
            ("4k3/8/2p5/3p4/4P3/8/8/4K3 w - -", "e4d5", 0),
            ("4k3/8/8/3pP3/8/8/8/4K3 w - d6", "e5d6", 1),
            ("4k3/8/8/8/3p4/8/4P3/4K3 w - -", "e2e4", -1),
            ("1r2k3/P7/8/8/8/8/8/4K3 w - -", "a7b8q", 13),
            ("4k3/8/8/8/8/8/1p6/4K3 b - -", "b2b1n", 2),
            ("4k3/8/2p5/8/4Q3/8/8/4K3 w - -", "e4d5", -9),
        ]:
            with self.subTest(fen=fen):
                b = Board(fen)
                before = b.pieces.copy()
                self.assertEqual(facts.exchange(b, move), score)
                self.assertEqual(b.pieces, before)

    def test_pin_xray_and_refusal(self):
        pinned = Board("2k5/8/2p5/3p4/4Q3/8/8/2R1K3 w - -")
        self.assertEqual(facts.exchange(pinned, "e4d5"), 1)
        xray = Board("4k3/8/2p5/3p4/4P3/5B2/8/4K3 w - -")
        self.assertEqual(facts.exchange(xray, "e4d5"), 1)
        with self.assertRaises(ValueError):
            facts.exchange(pinned, "e4f7")


class Motifs(unittest.TestCase):
    def test_fork_and_pin(self):
        still_pinned = Board("r2q1rk1/ppp1bpp1/3p1n1p/4p2b/2BnP3/P1NP1P1N/1PP3PP/R1BQ1RK1 w - -")
        self.assertNotIn("pin", facts.motifs(still_pinned, "c4a2"))
        fork = Board("4k3/7q/8/8/4N3/8/8/K7 w - -")
        self.assertIn(("f6", ["e8", "h7"]), facts.motifs(fork, "e4f6")["fork"])
        pin = Board("4k3/4n3/8/8/8/8/8/K2R4 w - -")
        self.assertEqual(facts.motifs(pin, "d1e1")["pin"], [("e1", "e7")])
        self.assertNotIn("pin", facts.motifs(pin, "d1d2"))

    def test_skewer_stops_at_first_blocker(self):
        b = Board("4r3/8/4k3/8/8/8/8/K2R4 w - -")
        self.assertIn(("e1", "e6", "e8"), facts.motifs(b, "d1e1")["skewer"])
        b = Board("4r3/4P3/4k3/8/8/8/8/K2R4 w - -")
        self.assertNotIn("skewer", facts.motifs(b, "d1e1"))

    def test_discovery_and_double_check(self):
        b = Board("4k3/8/8/8/8/8/4B3/K3R3 w - -")
        result = facts.motifs(b, "e2b5")
        self.assertEqual(result["double_check"], ["b5", "e1"])
        self.assertEqual(result["discovered_check"], ["e1"])
        self.assertNotIn("double_check", facts.motifs(b, "e2f3"))

    def test_en_passant_discovery_and_terminals(self):
        b = Board("8/8/8/R2pP2k/8/8/8/K7 w - d6")
        self.assertEqual(facts.motifs(b, "e5d6")["discovered_check"], ["a5"])
        b = Board("7k/5K2/8/6Q1/8/8/8/8 w - -")
        self.assertIn("mate", facts.motifs(b, "g5g7"))
        self.assertIn("stalemate", facts.motifs(b, "g5g6"))


class Structure(unittest.TestCase):
    def test_islands_files_and_passers(self):
        b = Board("4k3/7p/8/P2P4/P3P3/8/8/4K3 w - -")
        w = facts.pawn_structure(b, "w")
        self.assertEqual(w["islands"], 2)
        self.assertEqual(w["isolated"], {"a4", "a5"})
        self.assertEqual(w["doubled"], {"a4", "a5"})
        self.assertEqual(w["protected_passer"], {"d5"})
        self.assertEqual(w["connected_passer"], {"d5", "e4"})
        self.assertEqual(w["open"], set("bcfg"))
        self.assertEqual(w["half_open"], {"h"})
        self.assertEqual(facts.pawn_structure(b, "b")["half_open"], set("ade"))

    def test_direction_and_edges(self):
        b = Board("4k3/8/8/pp5p/PP5P/8/8/4K3 w - -")
        for color, rank in [("w", "4"), ("b", "5")]:
            s = facts.pawn_structure(b, color)
            self.assertEqual(s["rammed"], {f + rank for f in "abh"})
            self.assertEqual(s["lever"], {f + rank for f in "ab"})
            self.assertEqual(s["phalanx"], s["lever"])
            self.assertFalse(s["passed"])
            self.assertEqual(s["isolated"], {"h" + rank})
        s = facts.pawn_structure(Board("4k3/8/8/8/8/8/8/4K3 w - -"), "b")
        self.assertEqual(s["islands"], 0)
        self.assertEqual(s["open"], set("abcdefgh"))


class Reconstruction(unittest.TestCase):
    def test_root_copy_and_exact(self):
        fen = "r3k2r/8/8/8/8/8/8/R3K2R w KQkq -"
        rows = [{"fen": fen}]
        moves = ["e1g1", "e8c8"]
        prefix = [reading.ID["<moves>"], *(ctok2.move_token(m) for m in moves), reading.ID["</moves>"]]

        def predictor(position):
            answers = {q.suffix: q.answer for q in reading.state_questions(position)}
            answers.update({(reading.square_token(s),): reading.piece_at(position, s) for s in reading.SQUARES})

            def predict(fens, suffixes):
                for root, suffix in zip(fens, suffixes, strict=True):
                    self.assertEqual(root, fen)
                    self.assertEqual(suffix[: len(prefix)], prefix)
                    t = answers[tuple(suffix[len(prefix) :])]
                    yield t, {k: int(k == t) for k in reading.PIECES}

            return predict

        copied = reading.measure(rows, predictor(Board(fen)), 5, [moves])
        self.assertEqual(copied["changed_squares"], 8)
        self.assertEqual(copied["changed_accuracy"], 0)
        self.assertEqual(copied["unchanged_accuracy"], 1)
        self.assertEqual(copied["square_accuracy"], copied["copy_root_accuracy"])
        self.assertEqual(copied["exact"], 0)
        actual = Board("2kr3r/8/8/8/8/8/8/R4RK1 w - -")
        report = reading.measure(rows, predictor(actual), 13, [moves])
        self.assertEqual(report["placement_and_state_exact"], 1)
        self.assertEqual(report["changed_accuracy"], 1)

    def test_prefixes_training_and_validation(self):
        rows = [{"fen": "4k3/8/8/3pP3/8/8/8/4K3 w - d6"}]
        line = reading.successor_lines(rows, 4)
        self.assertEqual(line[0][:2], reading.successor_lines(rows, 2)[0])
        batches = list(train.reconstruction_batches(rows, 2, random.Random(7), 0, 0, ctok2.encode_position))
        self.assertEqual(len(batches), 71)
        self.assertEqual(len({tuple(batch[0][0]) for batch in batches}), 71)
        for moves in ([], ["e5e6", "e5e4"], ["a1a2"] * 13):
            with self.assertRaises(ValueError):
                reading.successor(Board(rows[0]["fen"]), moves)

    def test_special_successors(self):
        cases = [
            ("4k3/8/8/3pP3/8/8/8/4K3 w - d6", "e5d6", "4k3/8/3P4/8/8/8/8/4K3 b - -"),
            ("4k3/P7/8/8/8/8/8/4K3 w - -", "a7a8n", "N3k3/8/8/8/8/8/8/4K3 b - -"),
            ("4k3/8/8/8/3p4/8/4P3/4K3 w - -", "e2e4", "4k3/8/8/8/3pP3/8/8/4K3 b - e3"),
        ]
        for fen, m, expected in cases:
            qs = reading.successor(Board(fen), [m])
            board = Board(expected)
            self.assertEqual([q.answer for q in qs[:64]], [reading.piece_at(board, s) for s in reading.SQUARES])
            self.assertEqual([q.answer for q in qs[64:]], [q.answer for q in reading.state_questions(board)])


class Labels(unittest.TestCase):
    def test_stable_and_unambiguous_suffixes(self):
        board = Board("4k3/8/2p5/3p4/4Q3/8/8/4K3 w - -")
        move = "e4d5"
        see = reading.exchange_question(board, move)
        self.assertEqual(see.answer, reading.ID["<hm:24>"])
        questions = [see, reading.rule_question(board, "legal", move)]
        questions.extend(reading.motif_question(board, move, k) for k in facts.MOTIFS)
        for k in facts.PAWN_FLAGS:
            questions.append(reading.pawn_question(board, "b", k, "d5"))
        for k in facts.FILE_FLAGS:
            questions.append(reading.pawn_question(board, "b", k, "d"))
        questions.append(reading.pawn_question(board, "b", "islands"))
        self.assertEqual(len(set(q.suffix for q in questions)), len(questions))
        self.assertEqual(questions[-1].answer, reading.ID["<d:1>"])

    def test_depth_truncation(self):
        board = Board("8/8/8/8/8/8/5k2/7K w - -")
        with self.assertRaises(ValueError):
            reading.successor_lines([{"fen": "7k/6Q1/6K1/8/8/8/8/8 b - -"}], 3)
        for n in [0, 13]:
            with self.assertRaises(ValueError):
                reading.successor_lines([], n)
        self.assertEqual(len(reading.successor(board, ["h1h2"])), 71)
