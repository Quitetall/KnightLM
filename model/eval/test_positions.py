"""The stage 4 scorecard (model/eval/positions.py) with a fake model: no torch, no engine."""

import json
import subprocess
import tempfile
import unittest
from pathlib import Path

from model.eval import positions as card
from model.eval.explain import Board
from model.tokenizer import ctok2

START = "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq -"
ENDGAME = "8/5k2/8/3K4/8/8/5P2/8 w - -"
TWO_MATES = "6k1/5ppp/8/8/8/8/1R6/R5K1 w - -"  # Ra8# and Rb8#
PUZZLE = {  # Lichess puzzle 00008, as the stage 2 converter writes it
    "id": "00008",
    "fen": "r6k/pp2r2p/4Rp1Q/3p4/8/1N1P2b1/PqP3PP/7K w - -",
    "phase": "middlegame",
    "rating": 1866,
    "move": "e6e7",
    "solution": ["e6e7", "b2b1", "b3c1", "b1c1", "h6c1"],
}


class Fake:
    """A model that plays `moves[fen]` and says `wc[fen]`; after a win chance other than `trust`, it plays `doubt`."""

    def __init__(self, moves, wc=None, top=None, trust=None, doubt=None):
        self.moves, self.wc, self.top = moves, wc or {}, top or {}
        self.trust, self.doubt = trust or {}, doubt or {}
        self.calls = []

    def __call__(self, fens, feds):
        self.calls.append(len(fens))
        out = []
        for fen, fed in zip(fens, feds, strict=True):
            scores = [0.0] * ctok2.SIZE
            if not fed:  # the first target
                scores[ctok2.wc_token(self.wc.get(fen, 0.5))] = 1.0
            move = self.moves[fen]
            if fen in self.trust and fed and fed[-1] != ctok2.wc_token(self.trust[fen]):
                move = self.doubt[fen]
            scores[ctok2.move_token(move)] = 2.0
            top = self.top.get(fen, ctok2.move_token(move))
            out.append((top, scores))
        return out


def row(fen, move, wc=0.5, phase="opening"):
    return {"fen": fen, "move": move, "wc": wc, "phase": phase}


class Decode(unittest.TestCase):
    def test_legal_ties_use_ascending_uci_without_changing_raw_top(self):
        moves = ["e2e4", "a2a3", "b1c3"]
        scores = [0.0] * ctok2.SIZE
        for m in moves[::2]:
            scores[ctok2.move_token(m)] = 1.0
        for order in (moves, moves[::-1], set(moves)):
            answer = {}
            card.first_move(ctok2.move_token("e2e4"), scores, order, answer)
            self.assertEqual(answer["move"], "b1c3")
            self.assertEqual(answer["unmasked"], "e2e4")
            self.assertEqual(answer["tied"], ["b1c3", "e2e4"])
            result = card.score_rows([row(START, "e2e4")], [answer])["opening"]
            self.assertEqual(result["move_top1"], 0)
            self.assertEqual(result["tie_rows"], 1)
            self.assertEqual(result["tie_expected_top1"], 0.5)
        scores[ctok2.move_token("e2e4")] += 1e-7
        self.assertEqual(card.best_legal(moves, scores), "e2e4")

    def test_each_target_follows_the_models_own_earlier_answer(self):
        # It plays the best move only when told the true win chance; it says a wrong one, so the move must be wrong.
        fake = Fake({START: "e2e4"}, wc={START: 0.9}, trust={START: 0.5}, doubt={START: "a2a3"})
        [answer] = card.decode([START], ("wc", "move"), fake)
        self.assertAlmostEqual(answer["wc"], ctok2.wc_value(ctok2.wc_token(0.9)))
        self.assertEqual(answer["move"], "a2a3")

    def test_illegal_first_choice_is_masked_but_counted(self):
        fake = Fake({START: "e2e4"}, top={START: ctok2.move_token("e2e5")})
        [answer] = card.decode([START], ("move",), fake)
        self.assertEqual(answer["move"], "e2e4")
        self.assertEqual(answer["unmasked"], "e2e5")
        self.assertFalse(answer["legal_unmasked"])

    def test_a_word_as_first_choice_is_not_a_legal_move(self):
        fake = Fake({START: "e2e4"}, top={START: None})
        [answer] = card.decode([START], ("move",), fake)
        self.assertIsNone(answer["unmasked"])
        self.assertFalse(answer["legal_unmasked"])

    def test_batches(self):
        fake = Fake({START: "e2e4"})
        card.decode([START] * 5, ("wc", "move"), fake, batch_size=2)
        self.assertEqual(fake.calls, [2, 2, 2, 2, 1, 1])


class Scores(unittest.TestCase):
    def test_legality_gate_uses_counts_before_rounding(self):
        # 989/999 rounds to 0.9900 but is below the required 99%.
        rows = [row(START, "e2e4", phase=p) for p in card.PHASES for _ in range(999)]
        answers = [{"move": "e2e4", "legal_unmasked": i >= 10} for i in range(len(rows))]
        holdout = card.score_rows(rows, answers)
        self.assertEqual(holdout["opening"]["legal_unmasked"], 0.99)
        self.assertFalse(card.gates({"holdout": holdout})["legal_unmasked_99_every_stage"])
        rows.append(row(START, "e2e4"))
        answers.append({"move": "e2e4", "legal_unmasked": True})
        self.assertTrue(card.gates({"holdout": card.score_rows(rows, answers)})["legal_unmasked_99_every_stage"])

    def test_sample_identity_includes_order_and_labels(self):
        rows = [row(START, "e2e4"), row(START, "d2d4")]
        predict = Fake({START: "e2e4"})

        def identity(sample):
            return card.scorecard(sample, ("move",), predict)["inputs"]

        self.assertEqual(identity(rows), identity([dict(reversed(list(r.items()))) for r in rows]))
        self.assertNotEqual(identity(rows), identity(rows[::-1]))
        self.assertNotEqual(identity(rows), identity([rows[0], rows[0]]))

    def test_per_stage_card(self):
        rows = [row(START, "e2e4", 0.5), row(START, "d2d4", 0.5), row(ENDGAME, "d5e5", 0.9, "endgame")]
        fake = Fake({START: "e2e4", ENDGAME: "d5e5"}, wc={START: 0.5, ENDGAME: 0.5})
        scored = card.scorecard(rows, ("wc", "move"), fake)
        self.assertEqual(set(scored["holdout"]), {"opening", "endgame"})
        self.assertEqual(scored["holdout"]["opening"]["move_top1"], 0.5)
        self.assertEqual(scored["holdout"]["opening"]["legal_unmasked"], 1.0)
        self.assertEqual(scored["holdout"]["endgame"]["move_top1"], 1.0)
        self.assertGreater(scored["holdout"]["endgame"]["wc_mean_abs_error"], 0.3)
        self.assertFalse(scored["gates"]["legal_unmasked_99_every_stage"], "the middlegame is missing")
        self.assertIsNone(scored["gates"]["board_read_99_every_stage"])

    def test_move_only_has_no_win_chance(self):
        scored = card.scorecard([row(START, "e2e4")], ("move",), Fake({START: "e2e4"}))
        self.assertIsNone(scored["holdout"]["opening"]["wc_mean_abs_error"])

    def test_legal_gate_needs_every_stage(self):
        middle = "r1bq1rk1/pp2bppp/2n1pn2/3p4/2PP4/2N1PN2/PP3PPP/R2QKB1R w KQ -"
        rows = [row(START, "e2e4"), row(middle, "f1d3", phase="middlegame"), row(ENDGAME, "d5e5", phase="endgame")]
        fake = Fake({START: "e2e4", middle: "f1d3", ENDGAME: "d5e5"})
        self.assertTrue(card.scorecard(rows, ("move",), fake)["gates"]["legal_unmasked_99_every_stage"])
        fake.top[ENDGAME] = None
        self.assertFalse(card.scorecard(rows, ("move",), fake)["gates"]["legal_unmasked_99_every_stage"])

    def test_centipawn_loss_of_the_played_move(self):
        class Scorer:
            def score_moves(self, pairs):
                return {pair: {"status": "scored", "cpl": 0 if pair[1] == "e2e4" else 40} for pair in pairs}

        rows = [row(START, "e2e4"), row(START, "e2e4")]
        fake = Fake({START: "e2e4"})
        scored = card.scorecard(rows, ("move",), fake, cpl_depth=8, scorer=Scorer())
        self.assertEqual(scored["holdout"]["opening"]["cpl_mean"], 0)
        self.assertEqual(scored["cpl_depth"], 8)
        fake.moves[START] = "a2a3"
        scored = card.scorecard(rows, ("move",), fake, cpl_depth=8, scorer=Scorer())
        self.assertEqual(scored["holdout"]["opening"]["cpl_mean"], 40)
        self.assertEqual(scored["holdout"]["opening"]["cpl_scored"], 2)

    def test_needs_the_move_target(self):
        with self.assertRaises(ValueError):
            card.scorecard([row(START, "e2e4")], ("wc",), Fake({START: "e2e4"}))


class LineFake:
    """Plays `line` one move a step, then says `wc`; `wrong[k]` is its unmasked first choice at step k instead."""

    def __init__(self, line, wc=0.5, wrong=None):
        self.line, self.wc, self.wrong = line, wc, wrong or {}

    def __call__(self, fens, feds):
        out = []
        for fed in feds:
            k = len(fed)
            scores = [0.0] * ctok2.SIZE
            scores[ctok2.wc_token(self.wc)] = 1.0
            if k < len(self.line):
                scores[ctok2.move_token(self.line[k % len(self.line)])] = 2.0
            top = self.wrong.get(k, max(range(ctok2.SIZE), key=scores.__getitem__))
            out.append((top, scores))
        return out


class Lines(unittest.TestCase):
    def test_a_line_then_its_win_chance(self):
        [answer] = card.decode([START], ("line",), LineFake(["e2e4", "e7e5", "g1f3"], wc=0.7))
        self.assertEqual(answer["move"], "e2e4")
        self.assertEqual(answer["line"], ["e2e4", "e7e5", "g1f3"])
        self.assertTrue(answer["line_clean"])
        self.assertAlmostEqual(answer["wc"], ctok2.wc_value(ctok2.wc_token(0.7)))

    def test_an_illegal_first_choice_inside_the_line_is_masked_and_counted(self):
        fake = LineFake(["e2e4", "e7e5", "g1f3"], wrong={1: ctok2.move_token("e7e4")})
        [answer] = card.decode([START], ("line",), fake)
        self.assertEqual(answer["line"], ["e2e4", "e7e5", "g1f3"])
        self.assertFalse(answer["line_clean"])
        self.assertTrue(answer["legal_unmasked"], "the first move itself was legal")

    def test_a_line_stops_at_the_cap(self):
        knights = ["g1f3", "g8f6", "f3g1", "f6g8"] * 4
        [answer] = card.decode([START], ("line",), LineFake(knights))
        self.assertEqual(len(answer["line"]), ctok2.MAX_LINE)
        self.assertFalse(answer["line_clean"], "it still wanted a move where a line must end")

    def test_a_line_ends_at_mate(self):
        [answer] = card.decode([TWO_MATES], ("line",), LineFake(["a1a8"], wc=0.99))
        self.assertEqual(answer["line"], ["a1a8"])
        self.assertTrue(answer["line_clean"])

    def test_line_scores(self):
        rows = [{**row(START, "e2e4"), "line": "e2e4 e7e5 b1c3"}]
        scored = card.scorecard(rows, ("line",), LineFake(["e2e4", "e7e5", "g1f3"]), puzzles=[])
        opening = scored["holdout"]["opening"]
        self.assertEqual((opening["move_top1"], opening["line_agrees"], opening["line_plies"]), (1.0, 2, 3))
        self.assertEqual(opening["line_clean"], 1.0)

    def test_board_views(self):
        class Tokenizer:
            def encode(self, text, add_special_tokens):
                return [len(text), int(add_special_tokens)]

        self.assertEqual(card.board_view("ctok2", 10)(START), [10 + i for i in ctok2.encode_position(START)])
        self.assertEqual(card.board_view("fen", 10, Tokenizer())(START), [len(START) + 1, 0])
        with self.assertRaises(ValueError):
            card.board_view("png", 10)


class Puzzles(unittest.TestCase):
    def solver(self, puzzle, last=None):
        """A fake that plays the puzzle's own moves (or `last` as its final move)."""
        board, moves = Board(puzzle["fen"]), {}
        for i, move in enumerate(puzzle["solution"]):
            if i % 2 == 0:
                fen = card.board_fen(board) if i else puzzle["fen"]
                moves[fen] = last if (last and i == len(puzzle["solution"]) - 1) else move
            board = board.after(move)
        return Fake(moves)

    def test_a_long_puzzle_played_out(self):
        [result] = card.solve_puzzles([PUZZLE], ("move",), self.solver(PUZZLE))
        self.assertEqual(result, {"first": True, "solved": True})

    def test_a_wrong_middle_move_fails(self):
        fake = self.solver(PUZZLE)
        after = card.board_fen(Board(PUZZLE["fen"]).after("e6e7").after("b2b1"))
        fake.moves[after] = next(m for m in Board(after).legal_moves() if m != "b3c1")
        [result] = card.solve_puzzles([PUZZLE], ("move",), fake)
        self.assertEqual(result, {"first": True, "solved": False})

    def test_any_mate_counts_on_the_last_move(self):
        puzzle = {"fen": TWO_MATES, "phase": "endgame", "rating": 900, "solution": ["a1a8"]}
        [result] = card.solve_puzzles([puzzle], ("move",), self.solver(puzzle, last="b2b8"))
        self.assertEqual(result, {"first": True, "solved": True})
        [result] = card.solve_puzzles([puzzle], ("move",), self.solver(puzzle, last="b2b7"))
        self.assertEqual(result, {"first": False, "solved": False})

    def test_card_by_stage_and_rating(self):
        easy = {"fen": TWO_MATES, "phase": "endgame", "rating": 900, "solution": ["a1a8"]}
        fake = self.solver(PUZZLE)
        fake.moves[TWO_MATES] = "a1a8"
        scored = card.scorecard([row(START, "e2e4")], ("move",), _merge(fake, {START: "e2e4"}), puzzles=[PUZZLE, easy])
        self.assertEqual(scored["puzzles"]["middlegame"]["solved"], 1.0)
        self.assertEqual(scored["puzzles"]["endgame"]["by_rating"], {"0-1500": {"puzzles": 1, "solved": 1.0}})


def _merge(fake, moves):
    fake.moves.update(moves)
    return fake


def write_zst(path, records):
    text = "".join(json.dumps(r) + "\n" for r in records)
    subprocess.run(["zstd", "-q", "-o", str(path)], input=text.encode(), check=True, timeout=30)


class Data(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.dir = Path(self.tmp.name)
        for phase, fen in (("opening", START), ("middlegame", START), ("endgame", ENDGAME)):
            for shard in range(2):
                write_zst(
                    self.dir / f"holdout-{phase}-{shard:05d}.jsonl.zst",
                    [{**row(fen, "e2e4", phase=phase), "n": shard * 100 + i} for i in range(50)],
                )
        puzzles = [{**PUZZLE, "id": f"{i:05d}", "phase": card.PHASES[i % 3]} for i in range(3000)]
        write_zst(self.dir / "puzzles-holdout.jsonl.zst", puzzles)

    def tearDown(self):
        self.tmp.cleanup()

    def test_holdout_rows_per_stage_from_every_shard(self):
        rows = card.holdout_rows(self.dir, 20, seed=1)
        self.assertEqual([r["phase"] for r in rows], ["opening"] * 20 + ["middlegame"] * 20 + ["endgame"] * 20)
        self.assertTrue(any(r["n"] >= 100 for r in rows[:20]), "the second shard is sampled too")
        self.assertEqual(rows, card.holdout_rows(self.dir, 20, seed=1))
        self.assertNotEqual(rows, card.holdout_rows(self.dir, 20, seed=2))

    def test_standard_pool_keeps_quota_when_legacy_shard_contains_variant(self):
        variant = "rbbnkqr1/pppp1ppp/4p1n1/8/3P1P2/2P5/PP2P1PP/RBBNKQRN b KQkq -"
        write_zst(self.dir / "holdout-opening-00002.jsonl.zst", [row(variant, "a7a6")])
        rows = card.holdout_rows(self.dir, 100, seed=43)
        self.assertEqual(len(rows), 300)
        self.assertNotIn(variant, [r["fen"] for r in rows])
        with self.assertRaises(ValueError):
            card.holdout_rows(self.dir, 101, seed=43)

    def test_reject_short_or_corrupt_samples(self):
        with self.assertRaisesRegex(ValueError, "opening"):
            card.holdout_rows(self.dir, 101, seed=1)
        with self.assertRaisesRegex(ValueError, "opening"):
            card.puzzle_rows(self.dir, 1001, seed=1, every=1)
        (self.dir / "holdout-opening-00000.jsonl.zst").write_bytes(b"broken")
        with self.assertRaises(subprocess.CalledProcessError):
            card.holdout_rows(self.dir, 2, seed=1)

    def test_puzzle_rows_per_stage(self):
        puzzles = card.puzzle_rows(self.dir, 5, seed=1, every=4)
        self.assertEqual([p["phase"] for p in puzzles], ["opening"] * 5 + ["middlegame"] * 5 + ["endgame"] * 5)
        self.assertEqual(puzzles, card.puzzle_rows(self.dir, 5, seed=1, every=4))
        self.assertEqual(card.puzzle_rows(self.dir, 0, seed=1), [])


if __name__ == "__main__":
    unittest.main()


try:
    import torch
except ImportError:
    torch = None


@unittest.skipIf(torch is None, "torch is not installed")
class TorchPredictTests(unittest.TestCase):
    """The wrapper reads the last real token of each right-padded row and maps ids back to ctok/2."""

    def core(self, base):
        class Inner(torch.nn.Module):
            def __init__(self, embed):
                super().__init__()
                self.embed = embed

            def forward(self, input_ids, attention_mask):
                # A running sum, so a padded position differs from the last real one.
                hidden = (self.embed(input_ids) * attention_mask.unsqueeze(-1)).cumsum(1)
                return type("Out", (), {"last_hidden_state": hidden})()

        class Core(torch.nn.Module):
            def __init__(self):
                super().__init__()
                torch.manual_seed(0)
                self.embed = torch.nn.Embedding(base + ctok2.SIZE + 64, 16)
                self.model = Inner(self.embed)
                self.lm_head = torch.nn.Linear(16, base + ctok2.SIZE + 64, bias=False)

        return Core()

    def test_question_backward_and_unmasked_readout(self):
        import random

        from model.eval import reading
        from model.train import positions as train

        base, pad = 100, 3
        core = self.core(base)
        records = [row(START, "e2e4"), row(ENDGAME, "d5e5")]
        batch = train.question_batch(records, ["square"], random.Random(4), base, pad, card.board_view("ctok2", base))
        ids, mask, pos, labels = train.to_tensors(batch, "cpu")
        loss = torch.nn.functional.cross_entropy(train.forward_targets(core, ids, mask, pos), labels)
        loss.backward()
        self.assertTrue(torch.isfinite(loss))
        self.assertGreater(core.lm_head.weight.grad.abs().sum().item(), 0)
        result = reading.measure(records, card.TorchPredict(core, base, pad, "cpu"), 16)
        self.assertEqual(result["squares"], 128)
        self.assertTrue(core.training)

    def test_auxiliary_training_step_and_final_card(self):
        self.training_step(["--questions", "square", "state"], "question_loss")
        self.training_step(["--reconstruct-depth", "2", "--successor-depths", "1", "2"], "reconstruction_loss")

    def test_paired_training(self):
        a = self.training_step(["--questions", "balanced"], "question_loss")
        b = self.training_step(["--questions", "transition"], "question_loss")
        c = self.training_step(["--questions", "transition", "--shuffle-transitions"], "question_loss")
        self.assertEqual(a["supervision"]["square_empty"], 1)
        self.assertEqual(b["supervision"]["transition_rows"], 8)
        self.assertEqual(b["question_input_sha256"], c["question_input_sha256"])
        self.assertTrue(c["question_input_sha256"])
        self.assertGreater(c["supervision"]["labels_changed"], 0)

    def training_step(self, options, metric):
        from unittest.mock import patch

        from model.train import positions as train

        with tempfile.TemporaryDirectory() as folder:
            data = Path(folder)
            out = data / "run"
            out.mkdir()
            (data / "manifest.json").write_text(json.dumps({"format": "knightlm-evals/1", "counts": {}}))
            records = [row(START, "e2e4", phase=phase) for phase in card.PHASES]
            for rec in records:
                for split in ("train", "holdout"):
                    write_zst(data / f"{split}-{rec['phase']}-00000.jsonl.zst", [rec] * 3)
            args = train.parse(
                [
                    "--data",
                    folder,
                    "--out",
                    str(out),
                    "--targets",
                    "move",
                    *options,
                    "--read-boards",
                    "2",
                ]
            )
            args.puzzles = 0
            args.max_steps = 1
            args.score_every = 0
            core = self.core(100)
            initial = core.lm_head.weight.detach().clone()
            tokenizer = type("Tokenizer", (), {"pad_token_id": 0})()
            with (
                patch.object(train, "load", return_value=(core, core, tokenizer, 100, False)),
                patch.object(train, "mixed_stream", return_value=iter(records * 6)),
                patch.object(train, "prefetch", side_effect=lambda iterator: iterator),
                patch("builtins.print"),
            ):
                result = train.train(args)
            self.assertFalse(torch.equal(initial, core.lm_head.weight))
            self.assertGreater(json.loads((out / "metrics.jsonl").read_text())[metric], 0)
            if metric == "reconstruction_loss":
                scores = result["holdout"]["successors"]
                self.assertEqual(set(scores), {"1", "2"})
                self.assertEqual(scores["2"]["opening"]["squares"], 128)
            self.assertEqual(result["holdout"]["reading"]["opening"]["boards"], 2)
            self.assertFalse(result["holdout"]["gates"]["board_read_99_every_stage"])
            return result

    def test_padding_and_offsets(self):
        base, pad = 100, 3
        core = self.core(base)
        predict = card.TorchPredict(core, base, pad, "cpu")
        together = predict([ENDGAME, START], [[], [ctok2.wc_token(0.5)]])
        alone = predict([ENDGAME], [[]])[0]
        self.assertEqual(together[0][0], alone[0])
        for a, b in zip(together[0][1], alone[1], strict=True):
            self.assertAlmostEqual(a, b, places=4)
        self.assertEqual(len(alone[1]), ctok2.SIZE)
        self.assertTrue(core.training, "the wrapper puts the model back in training mode")
        with torch.no_grad():
            core.lm_head.weight.zero_()
            core.lm_head.weight[5, 0] = 1e6  # a base-model token wins: not a ctok/2 token
        self.assertIsNone(predict([ENDGAME], [[]])[0][0])
