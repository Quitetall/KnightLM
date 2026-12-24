"""The code-written coach: its text passes the claim checker, and a wrong fact does not get past it."""

import copy
import json
import os
import shutil
import tempfile
import unittest
from pathlib import Path

from model.coach import build, writer
from model.eval.explain import Board, check_explanation

CASES = json.loads((Path(__file__).parent / "fixtures" / "cases.json").read_text())["cases"]


def checked(case, facts=None):
    text = writer.text(writer.write(facts or case["facts"], case["engine"], case["fen"]))
    return text, check_explanation(case["fen"], Board(case["fen"]).legal_moves(), text)


class WriterTests(unittest.TestCase):
    def test_every_case_is_written_and_every_claim_holds(self):
        for case in CASES:
            with self.subTest(case["id"]):
                text, result = checked(case)
                self.assertEqual(result["failures"], [], text)
                self.assertGreaterEqual(result["checkable_total"], 7, text)
                self.assertEqual(result["claim_types"]["line_legal"]["failed"], 0)
                lines = 1 + bool(case["engine"]["tempting"])
                self.assertEqual(result["claim_types"]["line_legal"]["checkable"], lines, text)

    def test_panel_first_then_brief_active_prose(self):
        case = next(c for c in CASES if c["id"] == 1)
        text, _ = checked(case)
        panel, prose = text.split("\n\n", 1)
        self.assertEqual(
            panel.splitlines(),
            [
                "💻 SF, depth 12. Scores in pawns, + favours White.",
                "+3.9 f4 exf4 Bxf4 Kg8 Nxc7 Rb8 Qd3 Qe7",
                "+0.0 Nxf6 Bxf6 f4 Kg7 Bxf6+ Qxf6 fxe5 Qxe5 h3 (tempting)",
            ],
        )
        self.assertTrue(prose.startswith("Equal material; the white pawn on e4 is hanging."), prose)
        best = "f4 is best: it challenges the pawn on e5 and frees the rook on f1"
        self.assertIn(f"{best}, and after exf4 Bxf4 Kg8 Nxc7, White is winning and has won a pawn.", prose)
        self.assertTrue(prose.endswith("Nxf6 looks tempting: it takes the knight on f6, but it costs 3.9."), prose)
        for word in ("Stockfish", "in pawns", "The best move for"):
            self.assertNotIn(word, prose)

    def test_says_what_the_best_move_does_and_states_the_pin(self):
        case = next(c for c in CASES if c["id"] == "pin")
        text, result = checked(case)
        self.assertIn("a3 is best: it attacks the bishop on b4, and after Bxc3+ bxc3", text)
        self.assertIn("Equal material; the white knight on c3 is pinned.", text)
        self.assertEqual(result["claim_types"]["pin"], {"checkable": 1, "failed": 0})
        self.assertEqual(result["claim_types"]["attack"], {"checkable": 1, "failed": 0})

    def test_a_wrong_fact_is_written_and_then_caught(self):
        """The checker does not trust the writer: a planted false fact fails a claim."""
        case = next(c for c in CASES if c["id"] == "pin")
        facts = copy.deepcopy(case["facts"])
        e5 = next(p for p in facts["pieces"] if p["square"] == "e5")
        e5["hanging"], e5["attackers"] = True, ["c3"]  # e5 is not attacked at all
        text, result = checked(case, facts)
        self.assertIn("the black pawn on e5 is hanging", text)
        self.assertEqual(result["claim_types"]["loose_piece"]["failed"], 1)

        facts = copy.deepcopy(case["facts"])
        facts["lines"][0]["plies"][1]["san"] = "Bxd2+"  # not the move the engine line played
        text, result = checked(case, facts)
        self.assertEqual(result["claim_types"]["line_legal"]["failed"], 1, text)

    def test_refuses_a_broken_or_missing_line(self):
        case = CASES[0]
        facts = copy.deepcopy(case["facts"])
        facts["lines"][0]["error"] = "move 3: illegal move"
        with self.assertRaises(ValueError):
            writer.write(facts, case["engine"])
        with self.assertRaises(ValueError):
            writer.write({**case["facts"], "lines": []}, case["engine"])
        with self.assertRaises(ValueError):
            writer.write({"ok": False, "error": "bad fen"}, case["engine"])

    def test_material_wording_is_what_the_checker_reads(self):
        self.assertEqual(writer.material(0), "material is equal")
        self.assertEqual(writer.material(1), "White is up a pawn")
        self.assertEqual(writer.material(-3), "Black is up 3 points")


class ScoreTests(unittest.TestCase):
    def test_panel_scores_are_pawns_from_whites_side(self):
        self.assertEqual(writer.panel_score(53, None, "white"), "+0.5")
        self.assertEqual(writer.panel_score(53, None, "black"), "-0.5")
        self.assertEqual(writer.panel_score(-4, None, "white"), "+0.0")
        self.assertEqual(writer.panel_score(9170, None, "white"), "+91.7")  # decisive, no mate count
        self.assertEqual(writer.panel_score(None, 3, "white"), "#3")
        self.assertEqual(writer.panel_score(None, 3, "black"), "#-3")
        self.assertEqual(writer.panel_score(None, -2, "black"), "#2")

    def test_status_joins_material_and_standing(self):
        line = lambda cp, mate=None: [{"cp": cp, "mate": mate}]  # noqa: E731
        self.assertEqual(writer.status(0, line(60), "white"), "Equal material; White is slightly better.")
        self.assertEqual(writer.status(1, line(20), "black"), "White is up a pawn, but the position is about even.")
        self.assertEqual(writer.status(-1, line(400), "black"), "Black is up a pawn and winning.")
        self.assertEqual(writer.status(-2, line(-200), "black"), "Black is up 2 points, but White is clearly better.")
        self.assertEqual(writer.status(8, line(None, 4), "white"), "White is up 8 points and mates in 4.")
        self.assertEqual(
            writer.status(-4, line(-450), "white"), "Black is up 4 points, and even the best line loses for White."
        )
        self.assertEqual(
            writer.status(3, line(None, -2), "white"),
            "White is up 3 points, but Black mates in 2, whatever White plays.",
        )

    def test_trap_cost_uses_the_panel_numbers(self):
        ranked = [{"cp": 120, "mate": None}, {"cp": -210, "mate": None}]
        self.assertEqual(writer.cost(ranked, 1, {"cpl": 400}), "it costs 3.3")  # not the separate 4.0
        self.assertEqual(writer.cost(ranked, 2, {"cpl": 400, "played_cp": -280}), "it costs 4.0")
        self.assertEqual(
            writer.cost([{"cp": None, "mate": 1}], 1, {"cpl": 410, "played_cp": 820}), "it misses the mate"
        )
        self.assertEqual(writer.cost(ranked + [{"cp": None, "mate": -2}], 2, {"cpl": 900}), "it allows mate in 2")

    def test_how_the_best_move_stands_among_the_top_lines(self):
        sans = ["Bf4", "Nc3", "h3"]
        lines = lambda *cps: [{"cp": cp, "mate": None} for cp in cps]  # noqa: E731
        v = writer.verdict
        self.assertEqual(v(lines(120, -60, -80), sans), ("the only good move", None))
        self.assertEqual(v(lines(50, 40, 30), sans), ("best", "Nc3 and h3 are about as good."))
        self.assertEqual(v(lines(50, 40, -30), sans), ("best", "Nc3 is about as good."))
        self.assertEqual(v(lines(50, 0, -30), sans), ("best", None))
        self.assertEqual(v(lines(9170, 1750, 1600), sans), ("best", "Nc3 and h3 also win."))
        self.assertEqual(v(lines(9170, 350, 100), sans), ("best", "Nc3 also wins."))
        self.assertEqual(v(lines(-350, -600, -700), sans), ("best", None))  # every move loses: none is "good"
        self.assertEqual(v(lines(50), sans[:1]), ("best", None))
        mates = [{"cp": None, "mate": 2}, {"cp": 300, "mate": None}]
        self.assertEqual(v(mates, sans[:2]), ("the only move that mates", None))


class PurposeTests(unittest.TestCase):
    """Quiet-move reasons from the rules board, each in a form the claim checker reads."""

    def said(self, fen, uci, after, quiet=True):
        return writer.purposes(fen, {"uci": uci, "fen_after": after, "capture": None}, quiet=quiet)

    def test_h3_keeps_the_bishop_out_of_g4(self):
        fen = "r1bqkbnr/ppp2ppp/2np4/4p3/2B1P3/5N2/PPPP1PPP/RNBQK2R w KQkq - 0 4"
        after = "r1bqkbnr/ppp2ppp/2np4/4p3/2B1P3/5N1P/PPPP1PP1/RNBQK2R b KQkq - 0 4"
        self.assertEqual(self.said(fen, "h2h3", after), ["it keeps the bishop on c8 out of g4"])

    def test_rook_to_an_open_file_and_a_passed_pawn(self):
        fen, after = "4k3/pp4pp/8/8/8/8/PP4PP/R3K3 w - - 0 1", "4k3/pp4pp/8/8/8/8/PP4PP/3RK3 b - - 1 1"
        self.assertEqual(self.said(fen, "a1d1", after), ["it puts the rook on the open d-file"])
        self.assertEqual(self.said(fen, "a1d1", after, quiet=False), [])  # it already takes or attacks
        fen, after = "4k3/8/8/3P4/8/8/8/4K3 w - - 0 1", "4k3/8/3P4/8/8/8/8/4K3 b - - 0 1"
        self.assertEqual(self.said(fen, "d5d6", after), ["it pushes the passed pawn"])

    def test_a_pawn_move_frees_challenges_and_keeps_out(self):
        fen = "rnbqkbnr/pppp1ppp/8/4p3/3PP3/8/PPP2PPP/RNBQKBNR b KQkq - 0 2"
        after = "rnbqkbnr/ppp2ppp/3p4/4p3/3PP3/8/PPP2PPP/RNBQKBNR w KQkq - 0 3"
        self.assertEqual(self.said(fen, "d7d6", after), ["it frees the bishop on c8"])
        fen = "rnbqkbnr/pppp1ppp/4p3/8/3PP3/2N5/PPP2PPP/R1BQKBNR b KQkq - 1 2"
        after = "rnbqkbnr/ppp2ppp/4p3/3p4/3PP3/2N5/PPP2PPP/R1BQKBNR w KQkq - 0 3"
        said = self.said(fen, "d7d5", after)
        self.assertEqual(said[:2], ["it challenges the pawn on e4", "it keeps the bishop on f1 out of c4"])


class SupportTests(unittest.TestCase):
    """Reasons about checks and threatened pieces, from the rules board."""

    def reasons(self, fen, uci, after, capture=None):
        return writer.purposes(fen, {"uci": uci, "fen_after": after, "capture": capture})

    def test_a_rook_defends_a_knight_attacked_twice(self):
        fen = "rnbqk2r/pp3pp1/2p1p2p/3p4/1bPPnB2/2N1PN1P/PP3PP1/R2QKB1R w KQkq - 1 8"
        after = "rnbqk2r/pp3pp1/2p1p2p/3p4/1bPPnB2/2N1PN1P/PP3PP1/2RQKB1R b Kkq - 2 8"
        self.assertEqual(self.reasons(fen, "a1c1", after), ["it defends the knight on c3"])

    def test_a_queen_defends_a_pinned_knight_and_attacks_the_pinner(self):
        fen = "r3k1nr/pp1n1ppp/8/q4p2/1b1P4/2N1P3/PP3PPP/R1BQK1NR w KQkq - 3 10"
        after = "r3k1nr/pp1n1ppp/8/q4p2/1b1P4/1QN1P3/PP3PPP/R1B1K1NR b KQkq - 4 10"
        self.assertEqual(
            self.reasons(fen, "d1b3", after), ["it defends the knight on c3", "it attacks the bishop on b4"]
        )

    def test_a_pawn_defends_an_advanced_knight(self):
        fen = "rnbq1rk1/1p2bppp/p4n2/3pN1B1/2pP4/2N5/PPP1BPPP/R2QK2R w KQ - 4 10"
        after = "rnbq1rk1/1p2bppp/p4n2/3pN1B1/2pP1P2/2N5/PPP1B1PP/R2QK2R b KQ - 0 10"
        self.assertEqual(self.reasons(fen, "f2f4", after), ["it defends the knight on e5"])

    def test_check_escapes(self):
        fen = "3rk2r/p3ppb1/1pq3b1/2p5/5B2/P2P2P1/1PP1Q2P/4RR1K w k - 0 30"
        step = {"uci": "h1g1", "capture": None}
        self.assertEqual(writer.escape(fen, step), ["it steps out of the check from the queen on c6"])
        block = {"uci": "e2f3", "capture": None}
        self.assertEqual(writer.escape(fen, block), ["it blocks the check from the queen on c6"])
        self.assertEqual(writer.escape(fen, {"uci": "e2f3", "capture": "queen"}), [])  # "it takes ..." says it


class BrevityTests(unittest.TestCase):
    """Material and mates are said once."""

    def test_a_line_ending_in_mate_is_a_mate_score(self):
        self.assertEqual(writer.line_mate([{"checkmate": False}, {"checkmate": True}]), -1)  # mated in 1
        self.assertEqual(writer.line_mate([{"checkmate": False}] * 2 + [{"checkmate": True}]), 2)
        self.assertIsNone(writer.line_mate([{"checkmate": False}] * 3))
        best = {"cp": 180, "mate": None}
        lost = writer.cost([best], 1, {"cpl": 835, "played_cp": -1000}, mate=-1)
        self.assertEqual(lost, "it allows mate in 1")  # not "it costs 8.2": the capped score hides the mate

    def test_a_trade_is_said_once(self):
        for case in CASES:
            written = writer.write(case["facts"], case["engine"], case["fen"])
            for paragraph in writer.prose(written).split("\n\n"):
                self.assertLessEqual(paragraph.count(" has won "), 1, paragraph)


class WordingTests(unittest.TestCase):
    def ply(self, color, capture=None, promotion=None):
        return {"color": color, "capture": capture, "promotion": promotion}

    def test_gains_are_said_as_pieces(self):
        w, b = "white", "black"
        bxf7 = [self.ply(w, "pawn"), self.ply(b, "bishop")]
        self.assertEqual(writer.gained(bxf7, -2), "Black has won a bishop for a pawn")
        more = bxf7 + [self.ply(w, "pawn"), self.ply(b, "knight")]
        self.assertEqual(writer.gained(more, -4), "Black has won a bishop and a knight for two pawns")
        self.assertEqual(writer.gained([self.ply(w, "rook")], 5), "White has won a rook")
        even = [self.ply(w, "knight"), self.ply(b, "knight")]
        self.assertEqual(writer.gained(even, 0), "material is equal")  # nothing net: the count instead
        promoted = [self.ply(w, None, "queen"), self.ply(b, "queen")]
        self.assertEqual(writer.gained(promoted, -1), "Black is up a pawn")

    def test_targets_group_by_kind_without_colour(self):
        self.assertEqual(writer.listing([("pawn", "c7"), ("pawn", "e7")]), "the pawns on c7 and e7")
        self.assertEqual(
            writer.listing([("rook", "a8"), ("king", "e8"), ("rook", "h8")]),
            "the rooks on a8 and h8 and the king on e8",
        )
        self.assertEqual(writer.listing([("pawn", "b3")], "white"), "the white pawn on b3")

    def test_clauses_share_a_subject(self):
        self.assertEqual(
            writer.joined(["it takes the pawn on e5", "it attacks the bishop on f4"]),
            "it takes the pawn on e5 and attacks the bishop on f4",
        )
        self.assertEqual(
            writer.joined(["it attacks the rook on e1", "the white bishop on g2 now attacks the pawn on b7"]),
            "it attacks the rook on e1, and the white bishop on g2 now attacks the pawn on b7",
        )


class TemptingTests(unittest.TestCase):
    def test_free_looking_captures_come_first(self):
        # White to move: Bxf7+ takes a defended pawn with check; Nxe5 takes an undefended pawn.
        fen = "r1bqkb1r/pppp1ppp/5n2/4p3/2B1P3/5N2/PPPP1PPP/RNBQK2R w KQkq - 0 4"
        order = build.tempting_candidates(fen, best="e1g1")
        self.assertEqual(order[0], "f3e5")
        self.assertIn("c4f7", order)
        self.assertNotIn("e1g1", order)

    def test_pick_skips_moves_that_are_not_bad_enough(self):
        fen = "r1bqkb1r/pppp1ppp/5n2/4p3/2B1P3/5N2/PPPP1PPP/RNBQK2R w KQkq - 0 4"
        scores = {
            (fen, "f3e5"): {"status": "scored", "cpl": 40, "reply_line": ["d8e7"]},
            (fen, "c4f7"): {"status": "scored", "cpl": 220, "reply_line": ["e8f7"]},
        }
        move, record = build.pick_tempting(fen, "e1g1", scores, 150)
        self.assertEqual(move, "c4f7")
        self.assertEqual(record["reply_line"], ["e8f7"])


class EndToEnd(unittest.TestCase):
    """The whole pipeline with the real CLI and Stockfish, when both are here."""

    def test_build_writes_checked_text(self):
        from model.eval import engine

        try:
            binary, stockfish = engine.find_binary(), engine.find_stockfish()
        except FileNotFoundError as missing:
            self.skipTest(str(missing))
        if b"position-facts" not in Path(binary).read_bytes():
            self.skipTest(f"{binary} predates position-facts")
        tmp = Path(tempfile.mkdtemp(dir=os.environ.get("TMPDIR")))
        self.addCleanup(shutil.rmtree, tmp, True)
        positions = tmp / "in.jsonl"
        positions.write_text("".join(json.dumps({"id": c["id"], "fen": c["fen"]}) + "\n" for c in CASES))
        out = tmp / "out.jsonl"
        code = build.main(
            ["--positions", str(positions), "--out", str(out), "--depth", "8", "--workers", "1"]
            + ["--knightlm-bin", str(binary), "--stockfish", str(stockfish)]
        )
        rows = [json.loads(line) for line in out.read_text().splitlines()]
        self.assertEqual(code, 0)
        self.assertEqual([r["status"] for r in rows], ["ok"] * len(CASES))
        for row in rows:
            self.assertEqual(row["check"]["failed_total"], 0, row["text"])


if __name__ == "__main__":
    unittest.main()
