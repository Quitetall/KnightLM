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
                self.assertGreaterEqual(result["checkable_total"], 8, text)
                self.assertEqual(result["claim_types"]["line_legal"]["failed"], 0)
                lines = 1 + bool(case["engine"]["tempting"])
                self.assertEqual(result["claim_types"]["line_legal"]["checkable"], lines, text)

    def test_names_the_best_move_and_explains_the_tempting_one(self):
        case = next(c for c in CASES if c["id"] == 1)
        text, _ = checked(case)
        self.assertIn("The best move for White is f4.", text)
        self.assertIn("Nxf6 is tempting, because it takes the black knight on f6.", text)
        self.assertIn("Stockfish rates it 3.9 pawns worse than f4.", text)

    def test_states_the_pin_it_was_given(self):
        case = next(c for c in CASES if c["id"] == "pin")
        text, result = checked(case)
        self.assertIn("The white knight on c3 is pinned to its king by the black bishop on b4.", text)
        self.assertEqual(result["claim_types"]["pin"], {"checkable": 1, "failed": 0})

    def test_a_wrong_fact_is_written_and_then_caught(self):
        """The checker does not trust the writer: a planted false fact fails a claim."""
        case = next(c for c in CASES if c["id"] == "pin")
        facts = copy.deepcopy(case["facts"])
        e5 = next(p for p in facts["pieces"] if p["square"] == "e5")
        e5["hanging"], e5["attackers"] = True, ["c3"]  # e5 is not attacked at all
        text, result = checked(case, facts)
        self.assertIn("The black pawn on e5 is hanging.", text)
        self.assertEqual(result["claim_types"]["loose_piece"]["failed"], 1)
        self.assertEqual(result["claim_types"]["attack"]["failed"], 1)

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
        self.assertEqual(writer.material(0), "material is level")
        self.assertEqual(writer.material(1), "White is up a pawn")
        self.assertEqual(writer.material(-3), "Black is up 3 points")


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
