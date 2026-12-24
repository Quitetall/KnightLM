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
    text = writer.text(writer.write(facts or case["facts"], case["engine"]))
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
        self.assertTrue(prose.startswith("Equal material; White is winning."), prose)
        self.assertIn("f4 is best. At the end of its line, White is up a pawn.", prose)
        self.assertIn("Nxf6 looks tempting: it takes the black knight on f6, but it costs 3.9. After Bxf6,", prose)
        for word in ("Stockfish", "in pawns", "The best move for"):
            self.assertNotIn(word, prose)

    def test_says_what_the_best_move_does_and_states_the_pin(self):
        case = next(c for c in CASES if c["id"] == "pin")
        text, result = checked(case)
        self.assertIn("a3 is best: it attacks the black bishop on b4.", text)
        self.assertIn("The white knight on c3 is pinned by the black bishop on b4.", text)
        self.assertEqual(result["claim_types"]["pin"], {"checkable": 1, "failed": 0})
        self.assertEqual(result["claim_types"]["attack"], {"checkable": 1, "failed": 0})

    def test_a_wrong_fact_is_written_and_then_caught(self):
        """The checker does not trust the writer: a planted false fact fails a claim."""
        case = next(c for c in CASES if c["id"] == "pin")
        facts = copy.deepcopy(case["facts"])
        e5 = next(p for p in facts["pieces"] if p["square"] == "e5")
        e5["hanging"], e5["attackers"] = True, ["c3"]  # e5 is not attacked at all
        text, result = checked(case, facts)
        self.assertIn("The black pawn on e5 is hanging (attacked by the white knight on c3).", text)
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

    def test_standing_from_the_side_to_move(self):
        line = lambda cp, mate=None: [{"cp": cp, "mate": mate}]  # noqa: E731
        self.assertEqual(writer.standing(line(20), "white"), "the position is about even")
        self.assertEqual(writer.standing(line(80), "black"), "Black is slightly better")
        self.assertEqual(writer.standing(line(-200), "white"), "even the best line leaves White clearly worse")
        self.assertEqual(writer.standing(line(-450), "white"), "even the best line loses for White")
        self.assertEqual(writer.standing(line(None, -3), "white"), "Black mates in 3, whatever White plays")

    def test_trap_cost_uses_the_panel_numbers(self):
        ranked = [{"cp": 120, "mate": None}, {"cp": -210, "mate": None}]
        self.assertEqual(writer.cost(ranked, 1, {"cpl": 400}), "it costs 3.3")  # not the separate 4.0
        self.assertEqual(writer.cost(ranked, 2, {"cpl": 400, "played_cp": -280}), "it costs 4.0")
        self.assertEqual(
            writer.cost([{"cp": None, "mate": 1}], 1, {"cpl": 410, "played_cp": 820}), "it misses the mate"
        )
        self.assertEqual(writer.cost(ranked + [{"cp": None, "mate": -2}], 2, {"cpl": 900}), "it allows mate in 2")

    def test_how_many_moves_are_good(self):
        sans = ["Bf4", "Nc3", "h3"]
        lines = lambda *cps: [{"cp": cp, "mate": None} for cp in cps]  # noqa: E731
        self.assertEqual(
            writer.breadth(lines(120, -60, -80), sans), "It is the only good move: Nc3, the next best, is 1.8 worse."
        )
        self.assertEqual(writer.breadth(lines(50, 40, 30), sans), "Nc3 and h3 are about as good.")
        self.assertEqual(writer.breadth(lines(50, 40, -30), sans), "Nc3 is about as good.")
        self.assertIsNone(writer.breadth(lines(50, 0, -30), sans))
        self.assertEqual(writer.breadth(lines(9170, 1750, 1600), sans), "Nc3 and h3 also win.")
        self.assertEqual(writer.breadth(lines(9170, 350, 100), sans), "Nc3 also wins.")
        self.assertIsNone(writer.breadth(lines(-350, -600, -700), sans))  # every move loses: none is "good"
        self.assertIsNone(writer.breadth(lines(50), sans[:1]))
        self.assertEqual(
            writer.breadth([{"cp": None, "mate": 2}, {"cp": 300, "mate": None}], sans[:2]),
            "It is the only move that mates.",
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
