"""Stage 1's test: PGN parsing, position choice, the page data and the tally."""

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

    def test_page_item_carries_the_panel_and_prose(self):
        record = {
            "id": "endgame-01",
            "fen": "8/5k2/8/3K4/8/8/5P2/8 b - - 0 50",
            "engine": {"depth": 18},
            "panel": [{"score": "+4.1", "moves": ["Kf6", "Ke4"], "tempting": False}],
            "prose": "White is up a pawn and winning.",
            "check": {"checkable_total": 3, "failed_total": 0},
        }
        out = compare.item(record)
        self.assertEqual(out.pop("version"), compare.version(record))
        self.assertEqual(
            out,
            {
                "id": "endgame-01",
                "fen": record["fen"],
                "side": "Black",
                "depth": 18,
                "panel": record["panel"],
                "prose": record["prose"],
                "lines": compare.links(record["fen"], record["panel"], record["prose"])[0],
                "links": [[]],
            },
        )

    def test_moves_in_the_lines_and_the_text_show_their_boards(self):
        fen = "r1bqk1nr/ppp2ppp/1bnp4/4p3/2BPP3/2P2N2/PP3PPP/RNBQK2R w KQkq - 0 7"
        panel = [
            {"score": "+0.5", "moves": ["h3", "Nf6", "O-O"], "tempting": False},
            {"score": "-3.9", "moves": ["Bxf7+", "Kxf7"], "tempting": True},
        ]
        prose = (
            "Equal material; the pawn on e4 is hanging.\n\n"
            "h3 is best: it keeps the bishop on c8 out of g4, and after Nf6 O-O, White is slightly better.\n\n"
            "Bxf7+ looks tempting: it takes the pawn on f7 with check, but after Kxf7, Black has won a bishop "
            "for a pawn. At the end of the line, Black is better."
        )
        lines, spans = compare.links(fen, panel, prose)
        self.assertEqual([[s["san"] for s in ln] for ln in lines], [["h3", "Nf6", "O-O"], ["Bxf7", "Kxf7"]])
        castle = lines[0][2]
        self.assertEqual((castle["from"], castle["to"]), ("e1", "g1"))
        self.assertTrue(castle["board"].endswith("/PP3PP1/RNBQ1RK1"))  # the rook came across too
        named = [
            [(text[a:b], line, ply) for a, b, line, ply in found]
            for text, found in zip(prose.split("\n\n"), spans, strict=True)
        ]
        self.assertEqual(named[0], [])  # squares are not moves
        self.assertEqual(named[1], [("h3", 0, 0), ("Nf6", 0, 1), ("O-O", 0, 2)])
        self.assertEqual(named[2], [("Bxf7+", 1, 0), ("Kxf7", 1, 1), ("At the end of the line", 1, 1)])

    def test_a_named_move_without_a_row_gets_its_own_line(self):
        lines, spans = compare.links(ENDING, [{"score": "+4.1", "moves": ["Ke5"], "tempting": False}], "Kc5 also wins.")
        self.assertEqual([[s["san"] for s in ln] for ln in lines], [["Ke5"], ["Kc5"]])
        self.assertEqual(spans, [[[0, 3, 1, 0]]])

    def test_tally_counts_verdicts_and_keeps_notes(self):
        votes = [
            {"id": "p1", "verdict": "helps", "note": " clear "},
            {"id": "p2", "verdict": "no", "note": "missed the fork"},
            {"id": "p3", "verdict": None, "note": "half done"},
            {"id": "p4", "verdict": "helps", "note": ""},
        ]
        out = compare.tally(votes, 5)
        self.assertEqual((out["helps"], out["no"], out["missing"]), (2, 1, 2))
        self.assertEqual(out["notes"], {"p1": "clear", "p2": "missed the fork", "p3": "half done"})
        self.assertFalse(out["passed"])
        self.assertTrue(compare.tally([{"id": f"p{i}", "verdict": "helps"} for i in range(30)], 50)["passed"])

    def test_a_verdict_counts_only_for_the_wording_it_was_given_to(self):
        record = {"panel": [{"score": "+0.1", "moves": ["e4"], "tempting": False}], "prose": "Equal material."}
        same = compare.version(record)
        self.assertEqual(same, compare.version(json.loads(json.dumps(record))))
        self.assertNotEqual(same, compare.version({**record, "prose": "Equal material; about even."}))
        votes = [
            {"id": "p1", "verdict": "helps", "version": "new1"},
            {"id": "p2", "verdict": "helps", "version": "old2", "note": "wordy"},
            {"id": "p3", "verdict": "no"},
        ]
        out = compare.tally(votes, 3, {"p1": "new1", "p2": "new2", "p3": "new3"})
        self.assertEqual((out["helps"], out["no"], out["stale"], out["missing"]), (1, 0, 2, 2))
        self.assertEqual(out["notes"], {"p2": "wordy [earlier wording]"})

    def test_template_has_the_data_slot_and_holdout_file(self):
        page = compare.TEMPLATE.read_text()
        self.assertIn("/*ITEMS*/[]", page)
        self.assertNotIn("Stockfish", page)  # the engine is "💻 SF"
        with tempfile.TemporaryDirectory() as tmp:
            src, out = Path(tmp) / "p.jsonl", Path(tmp) / "h.jsonl"
            src.write_text(json.dumps({"id": "x", "fen": ENDING, "phase": "endgame"}) + "\n")
            compare.main(["holdout", "--positions", str(src), "--out", str(out)])
            self.assertEqual(json.loads(out.read_text()), {"fen": ENDING})


if __name__ == "__main__":
    unittest.main()
