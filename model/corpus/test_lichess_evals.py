"""Tests for the stage 2 Lichess evaluation and puzzle converter, on a small handwritten fixture."""

import contextlib
import io
import json
import os
import shutil
import subprocess
import tempfile
import unittest
from pathlib import Path

from model.corpus import lichess_evals as le
from model.eval.explain import Board

START = "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq -"
E4 = "rnbqkbnr/pppppppp/8/8/4P3/8/PPPP1PPP/RNBQKBNR b KQkq e3"
MIDDLE = "r1bqkb1r/pppp1ppp/5n2/4p3/2B1P3/8/PPPP1PPP/RNBQK2R w KQkq -"
KRK = "4k3/8/8/8/8/8/8/R3K3 w - -"
KRK_BLACK = "4k3/8/8/8/8/8/R7/4K3 b - -"
KQK_BLACK = "7k/8/8/8/8/8/6q1/K7 b - -"
FORCED = "rnbqkbnr/pppp1ppp/8/4p3/4P3/8/PPPP1PPP/RNBQKBNR w KQkq e6"
EP_POSITION = "4k3/8/8/3Pp3/8/8/8/4K3 w - e6"
LONG_LINE = "e2e4 e7e5 g1f3 b8c6 f1c4 g8f6 d2d3 f8c5 c2c3 d7d6 e1g1 e8g8 a2a3 a7a6"


def ev(depth, cp=None, mate=None, line="e2e4 e7e5", knodes=1000):
    pv = {"line": line}
    if cp is not None:
        pv["cp"] = cp
    if mate is not None:
        pv["mate"] = mate
    return {"depth": depth, "knodes": knodes, "pvs": [pv]}


def eval_lines():
    rows = [
        {"fen": START, "evals": [ev(30, 10, knodes=100), ev(36, 20, knodes=5), ev(36, 25, line=LONG_LINE, knodes=9)]},
        {"fen": E4, "evals": [ev(28, 311, line="e7e5 g1f3")]},
        {"fen": MIDDLE, "evals": [ev(25, -50, line="c4f7 e8f7")]},
        {"fen": KRK, "evals": [ev(40, mate=3, line="a1a8")]},
        {"fen": KRK_BLACK, "evals": [ev(40, mate=3, line="e8d8")]},
        {"fen": KQK_BLACK, "evals": [ev(40, mate=-5, line="g2g1")]},
        {"fen": FORCED, "evals": [ev(30, 40, line="g1f3")]},
        {"fen": EP_POSITION, "evals": [ev(30, 100, line="d5e6")]},
        # Skips, one per reason.
        {"fen": "8/8/8 w - -", "evals": [ev(30, 1)]},
        {"fen": "rnb1k2r/Bppp1ppp/7n/8/4q3/RNBNQNBR/QQQ1Q1QQ/RQQQKQQR w KQkq -", "evals": [ev(30, 1)]},
        {"fen": START, "evals": []},
        {"fen": START, "evals": [ev(12, 1)]},
        {"fen": START, "evals": [{"depth": 30, "knodes": 1, "pvs": []}]},
        {"fen": START, "evals": [ev(30, 1, line="")]},
        {"fen": START, "evals": [ev(30, line="e2e4")]},
    ]
    return [json.dumps(r) for r in rows[:9]] + ["{not json"] + [json.dumps(r) for r in rows[9:]]


PUZZLE_HEADER = "PuzzleId,FEN,Moves,Rating,RatingDeviation,Popularity,NbPlays,Themes,GameUrl,OpeningTags"
PUZZLES = [
    "p0001,rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1,e2e4 e7e5 g1f3,1500,80,90,10,opening short,u,",
    "p0002,4k3/4p3/8/3P4/8/8/8/4K3 b - - 0 1,e7e5 d5e6 e8e7,1700,75,95,20,endgame enPassant,u,",
    "p0003,rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1,e2e4 e1e5,1200,80,90,10,short,u,",
    "p0004,r1bqkb1r/pppp1ppp/5n2/4p3/2B1P3/8/PPPP1PPP/RNBQK2R w KQkq - 0 1,c4f7 e8f7 d1h5,1900,80,90,10,fork,u,",
    "p0005,not a fen,e2e4 e7e5,1500,80,90,10,x,u,",
]


def key_of(fen):
    return le.key_of_fen(fen)


class Fixture(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        base = os.environ.get("TMPDIR", "/tmp/knightlm-stage2-test")
        Path(base).mkdir(parents=True, exist_ok=True)
        cls.tmp = Path(tempfile.mkdtemp(dir=base))
        cls.evals = cls.tmp / "evals.jsonl.zst"
        cls.puzzles = cls.tmp / "puzzles.csv.zst"
        cls.forced = cls.tmp / "forced.jsonl"
        cls.write_zst(cls.evals, "\n".join(eval_lines()) + "\n")
        cls.write_zst(cls.puzzles, "\n".join([PUZZLE_HEADER, *PUZZLES]) + "\n")
        cls.forced.write_text(json.dumps({"fen": FORCED + " 0 1"}) + "\n")
        cls.count = 0

    @classmethod
    def tearDownClass(cls):
        shutil.rmtree(cls.tmp, ignore_errors=True)

    @staticmethod
    def write_zst(path, text):
        with path.open("wb") as handle:
            subprocess.run(["zstd", "-q", "-c"], input=text.encode(), stdout=handle, check=True, timeout=60)

    @classmethod
    def build(cls, *extra, permille="0", forced=True):
        cls.count += 1
        out = cls.tmp / f"out{cls.count}"
        argv = ["build", "--evals", str(cls.evals), "--puzzles", str(cls.puzzles), "--out", str(out)]
        argv += ["--holdout-permille", permille, "--workers", "2"]
        if forced:
            argv += ["--holdout-fens", str(cls.forced)]
        with contextlib.redirect_stdout(io.StringIO()):
            code = le.main(argv + list(extra))
        assert code == 0
        return out

    @staticmethod
    def rows(out, pattern):
        result = []
        for path in sorted(out.glob(pattern)):
            result += [json.loads(line) for line in le.shard_rows(path)]
        return result

    def audit(self, out):
        lines = []
        failures = le.audit(out, sample=50, out=lines.append)
        return failures, lines


class Units(unittest.TestCase):
    def test_wc_both_sides_and_mate(self):
        white = 0.5 + 0.5 * (2 / (1 + 2.718281828459045 ** (-0.00368208 * 311)) - 1)
        self.assertAlmostEqual(le.side_chance("w", 311), round(white, 4), places=4)
        self.assertEqual(le.side_chance("b", 311), round(1 - white, 4))
        self.assertEqual(le.side_chance("w", 0), 0.5)
        self.assertEqual(le.side_chance("w", None, 3), 1.0)
        self.assertEqual(le.side_chance("b", None, 3), 0.0)
        self.assertEqual(le.side_chance("w", None, -3), 0.0)
        self.assertEqual(le.side_chance("b", None, -3), 1.0)
        self.assertEqual(le.side_chance("w", 10**9), le.side_chance("w", 10000))

    def test_phase_rule(self):
        self.assertEqual(le.phase_of(START.split()[0]), "opening")
        self.assertEqual(le.phase_of(MIDDLE.split()[0]), "middlegame")
        self.assertEqual(le.phase_of(KRK.split()[0]), "endgame")
        # p == 24 but fewer than 14 pawns is a middlegame; p == 8 is an endgame, p == 9 is not.
        self.assertEqual(le.phase_of("rnbqkbnr/ppp5/8/8/8/8/PPP5/RNBQKBNR"), "middlegame")
        self.assertEqual(le.phase_of("4k3/8/8/8/8/8/8/RRK5"), "endgame")  # p = 4
        self.assertEqual(le.phase_of("2r1k3/8/8/8/8/8/8/RRK1Q3"), "middlegame")  # p = 2+2+2+4 = 10

    def test_key_ignores_en_passant_and_clocks(self):
        self.assertEqual(key_of(E4), key_of(E4.replace("e3", "-") + " 0 1"))
        self.assertNotEqual(key_of(E4), key_of(E4.replace(" b ", " w ")))
        self.assertEqual(len(key_of(E4)), 16)

    def test_fen_writer_round_trip(self):
        for fen in (START, E4, MIDDLE, KRK, EP_POSITION):
            board = Board(fen)
            self.assertEqual(le.board_fen(board), fen if fen != E4 else E4.replace("e3", "-"))
        after = Board("4k3/4p3/8/3P4/8/8/8/4K3 b - -").after("e7e5")
        self.assertEqual(le.board_fen(after), EP_POSITION)

    def test_castling_is_written_as_the_kings_two_square_move(self):
        castle = "r3k2r/pppppppp/8/8/8/8/PPPPPPPP/R3K2R"
        self.assertEqual(le.standard_castling(castle, ["e1h1", "e8a8"]), ["e1g1", "e8c8"])
        self.assertEqual(le.standard_castling(castle, ["e1a1", "e8h8"]), ["e1c1", "e8g8"])
        # Already standard: kept, and the rook is moved so a later move from f1 is known.
        self.assertEqual(le.standard_castling(castle, ["e1g1", "a7a6", "f1f2"]), ["e1g1", "a7a6", "f1f2"])
        # A king move along the rank that is not castling, and a rook move onto h1, are left alone.
        self.assertEqual(
            le.standard_castling("4k3/8/8/8/8/8/8/4K2R", ["e1f1", "e8e7", "h1h2"]), ["e1f1", "e8e7", "h1h2"]
        )
        self.assertEqual(
            le.standard_castling("4k3/8/8/8/8/8/8/R3K3", ["a1d1", "e8d8", "e1f1"]), ["a1d1", "e8d8", "e1f1"]
        )
        # Castling later in the line, after the pieces in between have moved.
        line = ["g1f3", "g8f6", "e1h1", "e8h8"]
        self.assertEqual(le.standard_castling("rnbqk1nr/8/8/8/8/8/8/RNBQK1NR", line), ["g1f3", "g8f6", "e1g1", "e8g8"])
        # Promotion to a rook, then the king next to it on the rank is not mistaken for castling unless it lands on it.
        self.assertEqual(le.standard_castling("7k/P7/8/8/8/8/8/4K3", ["a7a8r", "h8g7"]), ["a7a8r", "h8g7"])
        # A move from an empty square leaves the rest unchanged.
        self.assertEqual(le.standard_castling(castle, ["d4d5", "e1h1"]), ["d4d5", "e1h1"])

    def test_eval_row_rewrites_castling_in_move_and_line(self):
        fen = "r3k2r/pppppppp/8/8/8/8/PPPPPPPP/R3K2R w KQkq -"
        line = json.dumps(
            {"fen": fen, "evals": [{"pvs": [{"cp": 20, "line": "e1h1 e8a8 a2a3"}], "knodes": 1, "depth": 30}]}
        )
        row = json.loads(le.eval_row(line, 20)[2])
        self.assertEqual((row["move"], row["line"]), ("e1g1", "e1g1 e8c8 a2a3"))
        self.assertIn(row["move"], Board(fen).legal_moves())

    def test_impossible_material(self):
        self.assertFalse(le.impossible(START.split()[0]))
        self.assertFalse(le.impossible("4k3/8/8/8/8/8/1Q6/QQQ1K3"))  # 4 queens, 0 pawns: 3 promoted
        self.assertFalse(le.impossible("4k3/8/8/8/8/8/PPPPPPP1/2B1KB2"))  # c1 dark, f1 light: no promotion
        self.assertFalse(le.impossible("4k3/8/8/8/8/2B5/PPPPPPP1/2B1K3"))  # c1, c3 dark, 7 pawns: one promoted
        for placement in (
            "8/1p2pppp/p7/4PPP1/3k3P/8/P3PPPP/4K3",  # nine white pawns
            "rnb1k2r/Bppp1ppp/7n/8/4q3/RNBNQNBR/QQQ1Q1QQ/RQQQKQQR",  # more than 16 white pieces
            "P3k3/8/8/8/8/8/8/4K3",  # a pawn on the last rank
            "4k3/pppppppp/8/8/8/8/8/qq2K3",  # a second black queen with all 8 pawns
            # two bishops on the same square colour with all 8 pawns (from the full build's audit)
            "rnbq1rk1/ppp2ppp/3b1n2/3pp3/8/1PBPP3/P1P1NPPP/RNBQK2R",  # c1 and c3, both dark
            "nnbqbrkr/pppppppp/8/8/8/8/PPPPPPPP/NNBQBRKR",  # c1 and e1, both dark
            "r1bqkb1r/ppppnppp/2n5/4pN2/2B1P3/8/PPPP1PPP/RN1QKB1R",  # c4 and f1, both light
            "krb1bnrq/ppp1pppp/2np4/8/3P4/1N4P1/PPP1PP1P/1BKQNBRR",  # black c8 and e8, both light
        ):
            self.assertTrue(le.impossible(placement), placement)

    def test_malformed_fens(self):
        for fen in ("8/8/8 w - -", START.replace("w", "x"), "rnbqkbnr/pppppppp/9/8/8/8/PPPPPPPP/RNBQKBNR w KQkq -"):
            self.assertIsNone(le.parse_fen(fen))
        self.assertEqual(le.parse_fen(START + " 0 1")[0], START)


class Build(Fixture):
    def test_picked_eval_and_record(self):
        out = self.build()
        rows = {r["fen"]: r for r in self.rows(out, "*-*-*.jsonl.zst")}
        start = rows[START]
        self.assertEqual((start["depth"], start["knodes"], start["cp"], start["mate"]), (36, 9, 25, None))
        self.assertEqual(start["move"], "e2e4")
        self.assertEqual(start["line"], " ".join(LONG_LINE.split()[:12]))
        self.assertEqual(start["wc"], le.side_chance("w", 25))
        self.assertEqual(list(start), ["fen", "key", "phase", "depth", "knodes", "cp", "mate", "wc", "move", "line"])
        black = rows[E4.replace("e3", "e3")]
        self.assertEqual(black["wc"], le.side_chance("b", 311))
        self.assertLess(black["wc"], 0.5)
        self.assertEqual(rows[KRK]["wc"], 1.0)
        self.assertEqual((rows[KRK]["mate"], rows[KRK]["cp"]), (3, None))
        self.assertEqual(rows[KRK_BLACK]["wc"], 0.0)
        self.assertEqual(rows[KQK_BLACK]["wc"], 1.0)

    def test_phases_and_keys(self):
        out = self.build()
        for row in self.rows(out, "*-*-*.jsonl.zst"):
            self.assertEqual(row["key"], key_of(row["fen"]))
            self.assertEqual(row["phase"], le.phase_of(row["fen"].split()[0]))
        self.assertEqual({r["phase"] for r in self.rows(out, "train-*")}, {"opening", "middlegame", "endgame"})

    def test_forced_and_puzzle_holdout(self):
        out = self.build()
        holdout = {r["fen"] for r in self.rows(out, "holdout-*")}
        train = {r["fen"] for r in self.rows(out, "train-*")}
        self.assertEqual(holdout, {E4, FORCED, EP_POSITION})
        self.assertEqual(train, {START, MIDDLE, KRK, KRK_BLACK, KQK_BLACK})
        keys = json.loads((out / "manifest.json").read_text())["holdout"]["forced_files"]
        self.assertEqual((keys[0]["rows"], keys[0]["keys"]), (1, 1))
        # Without the forced file the opening e4 position (a puzzle key) stays out and FORCED goes to train.
        out2 = self.build(forced=False)
        self.assertIn(FORCED, {r["fen"] for r in self.rows(out2, "train-*")})
        self.assertNotIn(E4, {r["fen"] for r in self.rows(out2, "train-*")})

    def test_permille_extremes(self):
        out = self.build(permille="1000")
        self.assertEqual(self.rows(out, "train-*"), [])
        self.assertEqual(len(self.rows(out, "holdout-*")), 8)

    def test_puzzles(self):
        out = self.build()
        puzzles = self.rows(out, le.PUZZLE_FILE)
        self.assertEqual([p["id"] for p in puzzles], ["p0001", "p0002", "p0004"])
        first = puzzles[0]
        self.assertEqual(first["fen"], E4.replace("e3", "-"))
        self.assertEqual(
            (first["rating"], first["themes"], first["move"], first["solution"]),
            (1500, ["opening", "short"], "e7e5", ["e7e5", "g1f3"]),
        )
        self.assertEqual(first["phase"], "opening")
        self.assertEqual(puzzles[1]["fen"], EP_POSITION)
        self.assertEqual(puzzles[1]["solution"], ["d5e6", "e8e7"])
        manifest = json.loads((out / "manifest.json").read_text())
        self.assertEqual(manifest["puzzles"]["rows"], 3)
        self.assertEqual(manifest["puzzles"]["skipped"], {"illegal_solution": 1, "malformed_fen": 1})
        train_keys = {r["key"] for r in self.rows(out, "train-*")}
        self.assertFalse(train_keys & {p["key"] for p in puzzles})

    def test_shards_and_manifest(self):
        out = self.build("--shard-rows", "2")
        files = sorted(p.name for p in out.glob("*.jsonl.zst"))
        self.assertIn("train-endgame-00000.jsonl.zst", files)
        self.assertIn("train-endgame-00001.jsonl.zst", files)
        self.assertNotIn("train-endgame-00002.jsonl.zst", files)
        manifest = json.loads((out / "manifest.json").read_text())
        self.assertEqual(manifest["format"], "knightlm-evals/1")
        self.assertEqual(manifest["counts"]["train"], {"opening": 1, "middlegame": 1, "endgame": 3})
        self.assertEqual(manifest["counts"]["holdout"], {"opening": 2, "middlegame": 0, "endgame": 1})
        self.assertEqual(
            manifest["skipped"],
            {
                "malformed_json": 1,
                "malformed_fen": 1,
                "impossible_position": 1,
                "no_evals": 1,
                "low_depth": 1,
                "empty_pvs": 1,
                "empty_line": 1,
                "no_score": 1,
            },
        )
        self.assertEqual(manifest["min_depth"], 20)
        self.assertIn("p <= 8", manifest["phase_rule"])
        self.assertEqual(manifest["holdout"]["permille"], 0)
        source = manifest["sources"][0]
        self.assertEqual(source["sha256"], le.sha256_file(self.evals))
        self.assertEqual(
            (source["licence"], source["url"]), ("CC0-1.0", "https://database.lichess.org/evals.jsonl.zst")
        )
        self.assertIn("git_head", manifest["converter"])
        self.assertEqual(sum(s["rows"] for s in manifest["shards"]), manifest["rows"])
        for shard in manifest["shards"]:
            path = out / shard["file"]
            self.assertEqual(shard["sha256"], le.sha256_file(path))
            self.assertEqual(shard["rows"], len(list(le.shard_rows(path))))
            self.assertTrue(shard["file"].startswith(f"{shard['split']}-{shard['phase']}-"))

    def test_input_order_kept(self):
        out = self.build()
        fens = [r["fen"] for r in self.rows(out, "train-endgame-*")]
        self.assertEqual(fens, [KRK, KRK_BLACK, KQK_BLACK])

    def test_limit(self):
        out = self.build("--limit", "2")
        manifest = json.loads((out / "manifest.json").read_text())
        self.assertEqual(manifest["rows"], 2)
        self.assertEqual(manifest["limit"], 2)
        self.assertEqual({r["fen"] for r in self.rows(out, "*-*-*.jsonl.zst")}, {START, E4})

    def test_refuses_non_empty_dir(self):
        out = self.tmp / "occupied"
        out.mkdir()
        (out / "x").write_text("x")
        argv = ["build", "--evals", str(self.evals), "--puzzles", str(self.puzzles), "--out", str(out)]
        with self.assertRaises(SystemExit):
            le.main(argv)


class AuditAndSample(Fixture):
    def rewrite_shard(self, out, name, change):
        path = out / name
        text = "".join(line.decode() for line in le.shard_rows(path))
        self.write_zst(path, change(text))
        manifest = json.loads((out / "manifest.json").read_text())
        for shard in manifest["shards"]:
            if shard["file"] == name:
                shard["sha256"] = le.sha256_file(path)
        (out / "manifest.json").write_text(json.dumps(manifest))

    def test_good_build_passes(self):
        failures, lines = self.audit(self.build())
        self.assertEqual(failures, [])
        self.assertIn("audit passed", lines[-1])
        self.assertTrue(any("sha256 checked" in line for line in lines))

    def test_changed_byte_fails(self):
        out = self.build()
        path = out / "train-endgame-00000.jsonl.zst"
        data = bytearray(path.read_bytes())
        data[-1] ^= 1
        path.write_bytes(bytes(data))
        failures, _ = self.audit(out)
        self.assertTrue(any("sha256 differs" in f for f in failures), failures)

    def test_key_in_both_splits_fails(self):
        out = self.build()
        holdout_key = self.rows(out, "holdout-opening-*")[0]["key"]
        train_key = self.rows(out, "train-opening-*")[0]["key"]
        self.rewrite_shard(out, "train-opening-00000.jsonl.zst", lambda t: t.replace(train_key, holdout_key))
        failures, _ = self.audit(out)
        self.assertTrue(any("also in holdout" in f for f in failures), failures)

    def test_puzzle_key_in_train_fails(self):
        out = self.build()
        puzzle_key = self.rows(out, le.PUZZLE_FILE)[1]["key"]
        train_key = self.rows(out, "train-opening-*")[0]["key"]
        self.rewrite_shard(out, "train-opening-00000.jsonl.zst", lambda t: t.replace(train_key, puzzle_key))
        failures, _ = self.audit(out)
        self.assertTrue(any("puzzle or forced-holdout key" in f for f in failures), failures)

    def test_wrong_wc_in_sample_fails(self):
        out = self.build()
        self.rewrite_shard(out, "train-opening-00000.jsonl.zst", lambda t: t.replace('"wc":', '"wc":0.9999,"x":'))
        failures, _ = self.audit(out)
        self.assertTrue(failures)

    def test_sample_is_seeded_per_phase(self):
        out = self.build()
        picked = []
        for _ in range(2):
            target = self.tmp / "sample.jsonl"
            with contextlib.redirect_stdout(io.StringIO()):
                le.main(
                    ["sample", str(out), "--per-phase", "1", "--split", "train", "--seed", "3", "--out", str(target)]
                )
            picked.append(target.read_text())
        self.assertEqual(picked[0], picked[1])
        rows = [json.loads(line) for line in picked[0].splitlines()]
        self.assertEqual(sorted(r["phase"] for r in rows), ["endgame", "middlegame", "opening"])


if __name__ == "__main__":
    unittest.main()
