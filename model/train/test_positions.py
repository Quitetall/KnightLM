"""The stage 3 trainer's data path: shards, phase mixing, row encoding and refusals (no torch)."""

import contextlib
import io
import json
import os
import subprocess
import tempfile
import unittest
from collections import Counter
from pathlib import Path

from model.tokenizer import ctok2
from model.train import positions

ROWS = {
    "opening": {"fen": "rnbqkbnr/pppppppp/8/8/4P3/8/PPPP1PPP/RNBQKBNR b KQkq e3", "wc": 0.47, "move": "e7e5"},
    "middlegame": {"fen": "r1bq1rk1/pp2bppp/2n1pn2/3p4/2PP4/2N1PN2/PP3PPP/R2QKB1R w KQ -", "wc": 0.55, "move": "f1d3"},
    "endgame": {"fen": "8/5k2/8/3K4/8/8/5P2/8 w - -", "wc": 0.9, "move": "d5e5"},
}


def write_shard(path, records):
    text = "".join(json.dumps(r) + "\n" for r in records)
    subprocess.run(["zstd", "-q", "-o", str(path)], input=text.encode(), check=True, timeout=30)


class Data(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.dir = Path(self.tmp.name)
        (self.dir / "manifest.json").write_text(json.dumps({"format": "knightlm-evals/1", "counts": {}}))
        for phase, row in ROWS.items():
            write_shard(self.dir / f"train-{phase}-00000.jsonl.zst", [{**row, "phase": phase}] * 30)
            write_shard(self.dir / f"holdout-{phase}-00000.jsonl.zst", [{**row, "phase": phase}] * 5)

    def tearDown(self):
        self.tmp.cleanup()

    def test_phase_weights(self):
        stream = positions.mixed_stream(self.dir, "train", (1, 1, 0), seed=1, buffer_rows=4)
        seen = Counter(next(stream)["phase"] for _ in range(300))
        self.assertEqual(seen["endgame"], 0)
        self.assertGreater(seen["opening"], 100)
        self.assertGreater(seen["middlegame"], 100)

    def test_same_seed_same_order(self):
        a = positions.mixed_stream(self.dir, "train", (1, 1, 1), seed=3, buffer_rows=4)
        b = positions.mixed_stream(self.dir, "train", (1, 1, 1), seed=3, buffer_rows=4)
        self.assertEqual([next(a)["phase"] for _ in range(50)], [next(b)["phase"] for _ in range(50)])

    def test_batch_rows_and_target_positions(self):
        base, pad = 1000, 7
        records = [ROWS["opening"], ROWS["endgame"]]
        rows, mask, pos, labels = positions.encode_batch(records, ("wc", "move"), base, pad)
        self.assertEqual(len(rows[0]), len(rows[1]))
        for row, m, p, lab, record in zip(rows, mask, pos, labels, records, strict=True):
            board, wanted = ctok2.encode_row(record)
            # the hidden state at </pos> predicts the win chance, the one at <wc> the move
            self.assertEqual(row[p[0]], base + ctok2.END)
            self.assertEqual(row[p[1]], base + wanted[0])
            self.assertEqual(lab, [base + t for t in wanted])
            self.assertEqual(sum(m), len(board) + 1)
            self.assertTrue(all(x == pad for x in row[sum(m) :]))

    def test_line_targets_are_padded(self):
        base, pad = 1000, 7
        short = {**ROWS["endgame"], "line": "d5e5"}
        long = {**ROWS["opening"], "line": "e7e5 g1f3 b8c6"}
        rows, mask, pos, labels = positions.encode_batch([short, long], ("line",), base, pad)
        self.assertEqual([len(p) for p in pos], [4, 4])
        self.assertEqual(labels[0][2:], [positions.IGNORE, positions.IGNORE])
        self.assertEqual(pos[0][2:], [pos[0][1]] * 2, "padded targets repeat the last real position")
        self.assertEqual(labels[1][-1], base + ctok2.wc_token(long["wc"]))
        self.assertEqual(sum(mask[1]), len(ctok2.encode_position(long["fen"])) + 3)

    def test_board_view_sets_the_first_target_position(self):
        board = lambda fen: [1, 2, 3]  # noqa: E731
        rows, _, pos, _ = positions.encode_batch([ROWS["opening"]], ("move",), 1000, 7, board)
        self.assertEqual((rows[0], pos[0]), ([1, 2, 3], [2]))

    def test_target_choices(self):
        data = ["--data", str(self.dir), "--out", "x", "--gpu"]
        self.assertEqual(positions.parse([*data, "--targets", "line"]).targets, ("line",))
        self.assertEqual(positions.parse([*data, "--board", "fen"]).board, "fen")
        for bad in ("line,wc", "move,move", "pieces"):
            with self.assertRaises(SystemExit), contextlib.redirect_stderr(io.StringIO()):
                positions.parse([*data, "--targets", bad])

    def test_move_only_target(self):
        rows, _, pos, labels = positions.encode_batch([ROWS["middlegame"]], ("move",), 0, 0)
        self.assertEqual(rows[0][pos[0][0]], ctok2.END)
        self.assertEqual(ctok2.move_of(labels[0][0]), "f1d3")

    def test_bad_rows_are_skipped_and_counted(self):
        bad = {**ROWS["opening"], "move": "e7e9"}
        skipped = Counter()
        it = positions.batches(iter([bad, ROWS["opening"], ROWS["endgame"]]), 2, ("wc", "move"), 0, 0, skipped)
        records, _ = next(it)
        self.assertEqual(len(records), 2)
        self.assertEqual(skipped["encode"], 1)

    def test_refusals(self):
        with self.assertRaises(positions.Refused):
            positions.check_data(self.dir / "missing")
        (self.dir / "manifest.json").write_text(json.dumps({"format": "other"}))
        with self.assertRaises(positions.Refused):
            positions.check_data(self.dir)

    def test_preflight_arguments_cap_the_run(self):
        saved = os.environ.get("CUDA_VISIBLE_DEVICES")
        try:
            args = positions.parse(["--data", str(self.dir), "--out", str(self.dir / "o"), "--batch-size", "512"])
            self.assertEqual(os.environ["CUDA_VISIBLE_DEVICES"], "")  # the preflight never sees the GPU
        finally:
            if saved is None:
                os.environ.pop("CUDA_VISIBLE_DEVICES", None)
            else:
                os.environ["CUDA_VISIBLE_DEVICES"] = saved
        self.assertEqual((args.batch_size, args.max_steps), (2, 2))
        self.assertEqual(args.targets, ("wc", "move"))
        gpu = positions.parse(["--data", str(self.dir), "--out", "x", "--gpu", "--mode", "full", "--targets", "move"])
        self.assertEqual((gpu.lr, gpu.targets, gpu.batch_size), (2e-5, ("move",), 128))

    def test_smoke_caps_steps(self):
        os.environ["BLUT_SMOKE"] = "1"
        try:
            args = positions.parse(["--data", str(self.dir), "--out", "x", "--gpu", "--max-steps", "500"])
        finally:
            del os.environ["BLUT_SMOKE"]
        self.assertEqual(args.max_steps, 20)

    def test_curve_rising(self):
        def point(top):
            return {phase: {"move_top1": top, "legal_unmasked": 1.0} for phase in positions.PHASES}

        self.assertIsNone(positions.rising([point(0.1), point(0.2)]))
        self.assertTrue(positions.rising([point(0.1), point(0.2), point(0.3)]))
        self.assertFalse(positions.rising([point(0.1), point(0.3), point(0.3)]))

    def test_lr_schedule(self):
        self.assertAlmostEqual(positions.lr_at(0, 100, 1.0, 10), 0.1)
        self.assertAlmostEqual(positions.lr_at(10, 100, 1.0, 10), 1.0)
        self.assertLess(positions.lr_at(99, 100, 1.0, 10), 0.01)
        self.assertEqual(positions.lr_at(500, 0, 1.0, 10), 1.0)


if __name__ == "__main__":
    unittest.main()
