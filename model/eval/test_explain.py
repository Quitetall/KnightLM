import json
import unittest
from pathlib import Path

from model.eval import fakes
from model.eval.explain import CLAIM_TYPES, UNCHECKED_REASONS, Board, aggregate, check_explanation

FIXTURES = json.loads((Path(__file__).parent / "fixtures" / "explanations.json").read_text())["items"]
ROWS = fakes.fixture_rows()


def run(item):
    if "fen" in item:
        return check_explanation(item["fen"], Board(item["fen"]).legal_moves(), item["text"], item["move"])
    packet = ROWS[item["row"]]["packet"]
    return check_explanation(packet["fen"], packet["legal_moves"], item["text"], item["move"])


def counts(result):
    return {k: [v["checkable"], v["failed"]] for k, v in result["claim_types"].items() if v["checkable"]}


class FixtureTests(unittest.TestCase):
    def test_every_fixture_matches_its_expected_counts(self):
        for item in FIXTURES:
            with self.subTest(item["name"]):
                result = run(item)
                self.assertEqual(counts(result), item["expect"])
                self.assertEqual({k: v for k, v in result["unchecked"].items() if v}, item.get("unchecked", {}))

    def test_every_claim_type_has_a_planted_refusal(self):
        planted = {item["planted"] for item in FIXTURES if item["planted"]}
        self.assertEqual(planted, set(CLAIM_TYPES))
        for item in FIXTURES:
            if item["planted"]:
                with self.subTest(item["name"]):
                    self.assertGreaterEqual(run(item)["claim_types"][item["planted"]]["failed"], 1)

    def test_true_explanations_fail_nothing(self):
        for item in FIXTURES:
            if item["name"].startswith("true-") or item["name"] == "castling-and-promotion-forms":
                with self.subTest(item["name"]):
                    self.assertEqual(run(item)["failed_total"], 0)
                    self.assertGreater(run(item)["checkable_total"], 0)

    def test_failures_name_the_claim_and_the_reason(self):
        item = next(i for i in FIXTURES if i["name"] == "planted-piece-on-square")
        failure = run(item)["failures"][0]
        self.assertEqual(failure["type"], "piece_on_square")
        self.assertIn("d4", failure["claim"])
        self.assertIn("white pawn", failure["reason"])

    def test_unknown_inputs_do_not_crash(self):
        packet = ROWS[0]["packet"]
        self.assertEqual(check_explanation(packet["fen"], packet["legal_moves"], "", None)["checkable_total"], 0)
        self.assertEqual(check_explanation(packet["fen"], packet["legal_moves"], None, None)["checkable_total"], 0)
        with self.assertRaises(ValueError):
            check_explanation("not a fen", [], "text")


ITALIAN = "r1bqkbnr/pppp1ppp/2n5/4p3/2B1P3/5N2/PPPP1PPP/RNBQK2R b KQkq - 3 3"


def check(text, fen=ITALIAN):
    result = check_explanation(fen, Board(fen).legal_moves(), text)
    return counts(result), [f["claim"] for f in result["failures"]]


class CoachFormTests(unittest.TestCase):
    """The coach's engine panel and move-led sentences (model/coach/writer.py)."""

    def test_panel_rows_are_stated_lines(self):
        got, failed = check(
            "💻 SF, depth 18. Scores in pawns, + favours White.\n+0.3 Nf6 d3 Bc5\n-1.2 d5 exd5 Nd4 (tempting)"
        )
        self.assertEqual(got, {"line_legal": [2, 0]})
        got, failed = check("+0.3 Nf6 Qh8 Bc5")  # no white queen reaches h8
        self.assertEqual(got, {"line_legal": [1, 1]})

    def test_after_a_move_in_any_stated_line(self):
        text = "+0.3 Nf6 d3 Bc5\n-1.2 d5 exd5 Nd4\n\nAfter Nf6, the black knight on f6 attacks the white pawn on e4. After exd5, White is up a pawn."
        got, failed = check(text)
        self.assertEqual(failed, [])
        self.assertEqual(got["attack"], [1, 0])
        self.assertEqual(got["material"], [1, 0])

    def test_move_led_sentence_is_said_after_the_move(self):
        got, failed = check("Nf6 is best: it attacks the white pawn on e4.")
        self.assertEqual((got["attack"], failed), ([1, 0], []))
        got, failed = check("Nf6 is best: it attacks the white bishop on c4.")
        self.assertEqual(got["attack"], [1, 1])

    def test_a_capture_is_said_before_the_move(self):
        fen = "r1bqkb1r/pppp1ppp/2n2n2/4p3/2B1P3/5N2/PPPP1PPP/RNBQK2R w KQkq - 4 4"
        got, failed = check("Bxf7+ looks tempting: it takes the black pawn on f7 with check, but it costs 3.9.", fen)
        self.assertEqual(failed, [])
        self.assertEqual(got["capture_target"], [1, 0])
        self.assertEqual(got["move_check"], [1, 0])
        got, failed = check("Bxf7+ looks tempting: it takes the black knight on f7.", fen)
        self.assertEqual(got["capture_target"], [1, 1])

    def test_a_long_after_without_a_comma_is_quick(self):
        """A run of numbered moves with no comma must not backtrack exponentially."""
        import time

        from model.eval.explain import RE_AFTER

        text = "after " + " ".join(f"{i}.e4 e5" for i in range(1, 40)) + " and so on"
        start = time.monotonic()
        RE_AFTER.match(text)
        self.assertLess(time.monotonic() - start, 0.5)

    def test_after_reads_numbered_moves(self):
        fen = "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1"
        text = "+0.3 e4 e5 Nf3 Nc6. After 1.e4 e5 2.Nf3, the knight on f3 attacks the pawn on e5."
        result = check_explanation(fen, Board(fen).legal_moves(), text)
        self.assertEqual(result["claim_types"]["attack"], {"checkable": 1, "failed": 0})

    def test_and_attacks_is_said_of_the_moved_piece(self):
        got, failed = check("Nf6 is best: it develops the knight and attacks the pawn on e4.")
        self.assertEqual((got["attack"], failed), ([1, 0], []))
        got, failed = check("Nf6 is best: it develops the knight and attacks the bishop on c4.")
        self.assertEqual(got["attack"], [1, 1])

    def test_also_takes_names_the_tempting_line(self):
        fen = "r1bqkb1r/pppp1ppp/2n2n2/4p3/2B1P3/5N2/PPPP1PPP/RNBQK2R w KQkq - 4 4"
        text = "+0.5 O-O Nxe4\n-3.9 Bxf7+ Kxf7 Nxe5+ Nxe5\n\nBxf7+ also takes the pawn on f7, but it costs 4.4. At the end of the line, Black has won a bishop and a knight for two pawns."
        got, failed = check(text, fen)
        self.assertEqual(failed, [])
        self.assertEqual((got["capture_target"], got["trade"]), ([1, 0], [1, 0]))
        got, failed = check(text.replace("a bishop and a knight", "a bishop"), fen)
        self.assertEqual(got["trade"], [1, 1])

    def test_end_of_its_line_follows_the_named_move(self):
        text = "+0.3 Nf6 d3 Bc5\n-1.2 d5 exd5 Nd4\n\nNf6 is best. At the end of its line, material is equal."
        got, failed = check(text)
        self.assertEqual((got["material"], failed), ([1, 0], []))
        got, failed = check(text.replace("Nf6 is best.", "d5 is best."))  # its line: d5 exd5 Nd4, White up a pawn
        self.assertEqual(got["material"], [1, 1])


class AggregateTests(unittest.TestCase):
    def test_counts_per_type_and_no_composite(self):
        per_row = [run(item) for item in FIXTURES] + [None]
        axis = aggregate(per_row)
        self.assertEqual(axis["n"], len(FIXTURES) + 1)
        self.assertEqual(axis["explanations_missing"], 1)
        self.assertEqual(
            axis["claim_types"]["move_legal"],
            {
                "checkable": sum(i["expect"].get("move_legal", [0, 0])[0] for i in FIXTURES),
                "failed": sum(i["expect"].get("move_legal", [0, 0])[1] for i in FIXTURES),
            },
        )
        self.assertEqual(axis["explanations_without_checkable_claims"], 3)
        self.assertEqual(set(axis["unchecked_claims"]), set(UNCHECKED_REASONS))
        flat = json.dumps(axis)
        self.assertNotIn("composite_score", flat)
        self.assertNotIn("score", axis)
        self.assertEqual(axis["checkable_total"], sum(v["checkable"] for v in axis["claim_types"].values()))


class BoardAgainstPythonChess(unittest.TestCase):
    """The small board here is checked against python-chess when it is installed (it is not a dependency)."""

    def test_check_capture_and_material_agree_for_every_legal_move(self):
        try:
            import chess
        except ImportError:
            self.skipTest("python-chess is not installed")
        values = {chess.PAWN: 1, chess.KNIGHT: 3, chess.BISHOP: 3, chess.ROOK: 5, chess.QUEEN: 9, chess.KING: 0}
        checked = 0
        for row in ROWS:
            packet = row["packet"]
            reference, board = chess.Board(packet["fen"]), Board(packet["fen"])
            self.assertEqual({m.uci() for m in reference.legal_moves}, set(packet["legal_moves"]))
            for move in reference.legal_moves:
                self.assertEqual(board.gives_check(move.uci()), reference.gives_check(move), move.uci())
                self.assertEqual(board.is_capture(move.uci()), reference.is_capture(move), move.uci())
                checked += 1
            totals = board.material()
            for color, key in ((chess.WHITE, "w"), (chess.BLACK, "b")):
                self.assertEqual(
                    totals[key], sum(values[p.piece_type] for p in reference.piece_map().values() if p.color == color)
                )
        self.assertGreater(checked, 200)

    def test_moves_attacks_pins_and_loose_pieces_agree_along_random_games(self):
        try:
            import chess
        except ImportError:
            self.skipTest("python-chess is not installed")
        import random

        rng = random.Random(7)
        starts = [row["packet"]["fen"] for row in ROWS] + [chess.STARTING_FEN, FIXTURES[-1]["fen"]]
        positions = 0
        for start in starts:
            for _ in range(12):
                reference, board = chess.Board(start), Board(start)
                for _ in range(60):
                    self.compare(chess, reference, board)
                    positions += 1
                    moves = sorted(m.uci() for m in reference.legal_moves)
                    if not moves:
                        self.assertEqual(board.is_mate(), reference.is_checkmate())
                        break
                    move = rng.choice(moves)
                    reference.push_uci(move)
                    board = board.after(move)
        self.assertGreater(positions, 4000)

    def compare(self, chess, reference, board):
        fen = reference.fen()
        self.assertEqual(sorted(board.legal_moves()), sorted(m.uci() for m in reference.legal_moves), fen)
        self.assertEqual(board.in_check(), reference.is_check(), fen)
        for square, piece in reference.piece_map().items():
            name = chess.square_name(square)
            attacks = {chess.square_name(s) for s in reference.attacks(square)}
            self.assertEqual(board.attacks_from(name), attacks, (fen, name))
            enemy = reference.attackers(not piece.color, square)
            own = reference.attackers(piece.color, square)
            self.assertEqual(board.defended(name), bool(own), (fen, name))
            hanging = piece.piece_type != chess.KING and bool(enemy) and not own
            self.assertEqual(board.hanging(name), hanging, (fen, name))
            self.assertEqual(
                bool(board.pinners(name)),
                piece.piece_type != chess.KING and reference.is_pinned(piece.color, square),
                (fen, name),
            )


if __name__ == "__main__":
    unittest.main()
