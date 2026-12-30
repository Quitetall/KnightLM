import unittest

from model.eval.explain import Board
from model.eval.illegal import audit, reason, summarize

START = "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq -"
OPEN = "4k3/8/8/8/8/8/8/4K2R w K -"


class Reasons(unittest.TestCase):
    def check(self, fen, move, expected):
        board = Board(fen)
        self.assertEqual(reason(board, move, set(board.legal_moves())), expected, (fen, move))

    def test_origin_target_and_motion(self):
        for move, expected in [
            (None, "non_move"),
            ("a1a1", "malformed"),
            ("x1g1", "malformed"),
            ("e4e5", "empty_origin"),
            ("e7e5", "wrong_side"),
            ("e2e4", "legal"),
            ("g1e2", "friendly_target"),
            ("f1b5", "blocked"),
            ("e2d3", "pawn_missing_capture"),
            ("a2a5", "geometry"),
            ("g1g3", "geometry"),
            ("a2a4q", "promotion"),
        ]:
            self.check(START, move, expected)
        self.check("7k/P7/8/8/8/8/8/K7 w - -", "a7a8", "promotion")
        self.check("7k/P7/8/8/8/8/8/K7 w - -", "a7a8n", "legal")
        self.check("7k/8/8/8/8/4N3/4P3/K7 w - -", "e2e4", "blocked")

    def test_only_a_home_king_can_castle(self):
        self.check(START, "e1g1", "castle_blocked")
        self.check(OPEN, "e1g1", "legal")
        self.check(OPEN.replace(" K ", " - "), "e1g1", "castle_right")
        self.check("4kr2/8/8/8/8/8/8/4K2R w K -", "e1g1", "castle_attacked")
        self.check("k3r3/8/8/8/8/8/8/4K2R w K -", "e1g1", "castle_in_check")
        self.check("k7/8/8/8/8/8/8/K3R3 w - -", "e1g1", "legal")
        self.check("4K3/8/8/8/8/8/8/k7 w - -", "e8g8", "geometry")

    def test_king_safety_and_en_passant(self):
        self.check("k3r3/8/8/8/8/8/8/R3K3 w - -", "a1a2", "missed_evasion")
        self.check("k4r2/8/8/8/8/8/8/4K3 w - -", "e1f1", "king_into_check")
        self.check("k3r3/8/8/3pP3/8/8/8/4K3 w - d6", "e5d6", "exposes_king")
        self.check("k7/8/8/3pP3/8/8/8/4K3 w - d6", "e5d6", "legal")

    def test_alignment_masking_and_denominators(self):
        rows = [dict(fen=START, phase="opening", move="e2e4")]
        entry = dict(unmasked="e1g1", legal_unmasked=False, move="a2a3", tied=["a2a3", "e2e4"])
        result = summarize(list(audit(rows, [entry])))
        self.assertEqual(result["reasons"], {"castle_blocked": 1})
        self.assertEqual(result["illegal"], 1)
        for answers in (
            [],
            [entry, entry],
            [dict(entry, legal_unmasked=True)],
            [dict(entry, move="e2e4")],
            [dict(entry, tied=["a2a3", "e1g1"])],
        ):
            with self.assertRaises(ValueError):
                list(audit(rows, answers))
