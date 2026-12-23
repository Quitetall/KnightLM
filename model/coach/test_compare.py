"""Stage 1's blind test: PGN parsing, position choice, the readout, the page key and the tally."""

import json
import tempfile
import unittest
from pathlib import Path

from model.coach import compare

OPENING = "rnbqkb1r/pppp1ppp/5n2/4p3/4P3/5N2/PPPP1PPP/RNBQKB1R w KQkq - 2 3"
MIDDLE = "r1bq1rk1/pp2bppp/2n1pn2/3p4/2PP4/2N1PN2/PP3PPP/R2QKB1R w KQ - 0 9"
ENDING = "8/5k2/8/3K4/8/8/5P2/8 w - - 0 50"


class Parsing(unittest.TestCase):
    def test_sans_drop_numbers_results_comments_and_variations(self):
        tokens = "1. e4 {book} e5 2. Nf3 (2. f4 exf4) Nc6 3. Bb5!? a6 $1 4. Ba4 1-0".split()
        self.assertEqual(compare.sans_of(tokens), ["e4", "e5", "Nf3", "Nc6", "Bb5", "a6", "Ba4"])


class Picking(unittest.TestCase):
    def games(self):
        def game(gid, fens):
            return {"id": gid, "ok": True, "fens": fens}

        # a game's last position is never picked; the 10-ply minimum is lowered for the fixture
        return [
            game("g1", [OPENING, OPENING, MIDDLE, ENDING]),
            game("g2", [OPENING, MIDDLE, MIDDLE, ENDING]),
            game("g3", [MIDDLE, ENDING, ENDING, ENDING]),
            {"id": "bad", "ok": False, "fens": [OPENING]},
        ]

    def test_one_position_per_game_and_phase_counts(self):
        out = compare.pick(self.games(), (1, 1, 1), seed=1, min_ply=1)
        games = [row["game"] for rows in out.values() for row in rows]
        self.assertEqual(len(games), len(set(games)))
        self.assertEqual({p: len(r) for p, r in out.items()}, {"opening": 1, "middlegame": 1, "endgame": 1})
        for phase, rows in out.items():
            self.assertTrue(all(r["phase"] == phase and r["id"].startswith(phase) for r in rows))

    def test_seeded(self):
        a = compare.pick(self.games(), (1, 1, 1), seed=5, min_ply=1)
        self.assertEqual(a, compare.pick(self.games(), (1, 1, 1), seed=5, min_ply=1))

    def test_short_of_positions_returns_fewer(self):
        out = compare.pick(self.games(), (5, 5, 5), seed=1, min_ply=1)
        self.assertLess(sum(len(r) for r in out.values()), 15)


def ply(san, capture=False, check=False):
    return {"san": san, "capture": capture, "check": check}


class Readout(unittest.TestCase):
    record = {
        "engine": {
            "depth": 18,
            "best": {"move": "f1d3", "cp": 35, "mate": None, "line": ["f1d3"]},
            "tempting": {"move": "c4d5", "cpl": 390, "line": ["c4d5"]},
        }
    }
    facts = {
        "turn": "white",
        "lines": [
            {"plies": [ply("Bd3"), ply("dxc4"), ply("Bxc4", capture=True)]},
            {"plies": [ply("cxd5", True), ply("Nxd5", True)]},
        ],
    }

    def test_score_lines_and_tempting_move(self):
        text = compare.readout(self.record, self.facts)
        self.assertEqual(
            text.splitlines(),
            [
                "Stockfish (depth 18): +0.3 for White.",
                "Best line: Bd3 dxc4 Bxc4.",
                "cxd5 scores 3.9 pawns worse: cxd5 Nxd5.",
            ],
        )

    def test_mate_for_the_side_to_move_and_against_it(self):
        mate = {
            "engine": {**self.record["engine"], "best": {**self.record["engine"]["best"], "mate": -2}, "tempting": None}
        }
        self.assertTrue(compare.readout(mate, self.facts).startswith("Stockfish (depth 18): mate in 2 for Black."))


class PageAndTally(unittest.TestCase):
    def test_choose_takes_written_rows_per_phase(self):
        built = [
            {"id": "opening-01", "status": "ok"},
            {"id": "opening-02", "status": "not_written"},
            {"id": "opening-03", "status": "ok"},
            {"id": "middlegame-01", "status": "ok"},
            {"id": "endgame-01", "status": "ok"},
        ]
        self.assertEqual(
            [r["id"] for r in compare.choose(built, (2, 1, 1))],
            ["opening-01", "opening-03", "middlegame-01", "endgame-01"],
        )
        with self.assertRaises(SystemExit):
            compare.choose(built, (3, 1, 1))

    def test_tally_unblinds(self):
        key = {"ours": {"p1": "A", "p2": "B", "p3": "A", "p4": "B"}, "positions": 4}
        votes = [{"id": "p1", "choice": "A"}, {"id": "p2", "choice": "A"}, {"id": "p3", "choice": "same"}]
        out = compare.tally(key, votes)
        self.assertEqual((out["ours"], out["readout"], out["same"], out["missing"]), (1, 1, 1, 1))
        self.assertFalse(out["passed"])
        thirty = {"ours": {f"p{i}": "A" for i in range(50)}, "positions": 50}
        self.assertTrue(compare.tally(thirty, [{"id": f"p{i}", "choice": "A"} for i in range(30)])["passed"])

    def test_template_has_the_data_slot_and_holdout_file(self):
        self.assertIn("/*ITEMS*/[]", compare.TEMPLATE.read_text())
        with tempfile.TemporaryDirectory() as tmp:
            src, out = Path(tmp) / "p.jsonl", Path(tmp) / "h.jsonl"
            src.write_text(json.dumps({"id": "x", "fen": ENDING, "phase": "endgame"}) + "\n")
            compare.main(["holdout", "--positions", str(src), "--out", str(out)])
            self.assertEqual(json.loads(out.read_text()), {"fen": ENDING})


if __name__ == "__main__":
    unittest.main()
