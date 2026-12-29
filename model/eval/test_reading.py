"""Test the probe with an oracle independent of its board parser and with broken predictors."""

import random
import unittest

from model.corpus.lichess_evals import standard_rights
from model.eval import positions, reading
from model.eval.explain import Board
from model.tokenizer import ctok2
from model.train import positions as train

START = "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq -"
EP = "4k3/8/8/3pP3/8/8/8/4K3 w - d6"
ID = ctok2.ID


def oracle(fens, suffixes):
    for fen, suffix in zip(fens, suffixes, strict=True):
        if len(suffix) == 1 and suffix[0] in range(*ctok2.RANGES["square"]):
            i = suffix[0] - ctok2.RANGES["square"][0]
            target = ctok2.encode_position(fen)[-65:-1][i ^ 56]
        else:
            target = next((q.answer for q in reading.state_questions(Board(fen)) if list(q.suffix) == suffix), None)
        yield target, {target: 1} if target not in reading.PIECES else {t: int(t == target) for t in reading.PIECES}


class Reading(unittest.TestCase):
    def test_independent_queries_both_colors_and_state(self):
        seen = []

        def predict(fens, suffixes):
            seen.extend(suffixes)
            return oracle(fens, suffixes)

        report = reading.measure([{"fen": START}, {"fen": EP}], predict, 13)
        self.assertEqual(report["exact"], 2)
        self.assertEqual(report["occupied_accuracy"], 1)
        self.assertEqual(report["empty_accuracy"], 1)
        self.assertEqual(report["state"]["castle"]["correct"], 8)
        self.assertEqual(report["state"]["ep"]["correct"], 2)
        self.assertEqual(len(seen), 142)
        self.assertEqual(len(set(map(tuple, seen[:64]))), 64)
        self.assertTrue(all(len(s) == 1 for s in seen[:64]))

    def test_wrong_color_and_invalid_output_cannot_be_repaired(self):
        def corrupt(fens, suffixes):
            for suffix, (top, scores) in zip(suffixes, oracle(fens, suffixes), strict=True):
                if suffix == [ID["<sq:a8>"]]:
                    top = ID["<pc:R>"]
                if suffix == [ID["<sq:d4>"]]:
                    top = None
                yield top, scores

        report = reading.measure([{"fen": START}], corrupt, 8)
        self.assertEqual(report["exact"], 0)
        self.assertEqual(report["square_accuracy"], 62 / 64)
        self.assertEqual(report["invalid_outputs"], 1)
        self.assertEqual(report["piece_only_accuracy"], 1)
        self.assertEqual(report["square_errors"], {"a8": 1, "d4": 1})
        with self.assertRaises(ValueError):
            reading.measure([{"fen": START}], lambda *_: [], 1)

    def test_empty_predictor_is_a_baseline_only(self):
        def empty(fens, suffixes):
            return [(reading.EMPTY, {t: int(t == reading.EMPTY) for t in reading.PIECES}) for _ in fens]

        report = reading.measure([{"fen": EP}], empty, 13)
        self.assertEqual(report["occupied_squares"], 4)
        self.assertEqual(report["piece_only_accuracy"], report["always_empty_accuracy"])
        self.assertEqual(report["square_accuracy"], 60 / 64)
        self.assertEqual(report["piece_only_occupied_accuracy"], 0)
        self.assertEqual(report["exact"], 0)

    def test_full_gate_and_partial_coverage(self):
        rows = [{"fen": START, "move": "e2e4", "phase": phase} for phase in positions.PHASES]

        def predict(fens, suffixes):
            if suffixes[0]:
                return oracle(fens, suffixes)
            return [(ID["<m:e2e4>"], [0] * ctok2.SIZE) for _ in fens]

        key = "board_read_99_every_stage"
        self.assertTrue(positions.scorecard(rows, ("move",), predict, read_boards=1)["gates"][key])
        self.assertIsNone(positions.scorecard(rows * 2, ("move",), predict, read_boards=1)["gates"][key])
        with self.assertRaises(ValueError):
            positions.scorecard(rows, ("move",), predict, read_boards=2)
        hold = {p: {"rows": 100, "legal_count": 100} for p in positions.PHASES}
        read = {p: {"boards": 100, "exact": 99} for p in positions.PHASES}
        self.assertTrue(positions.gates({"holdout": hold, "reading": read})[key])
        read["endgame"]["exact"] = 98
        self.assertFalse(positions.gates({"holdout": hold, "reading": read})[key])

    def test_diagnostic_denominators(self):
        rows = [{"fen": START}] * 50

        def always_no(fens, suffixes):
            return [(ID["<d:0>"], {}) for _ in fens]

        report = reading.diagnostics(rows, always_no, 17)
        self.assertEqual(report, reading.diagnostics(rows, always_no, 8))
        self.assertEqual(sum(group["questions"] for group in report.values()), 400)
        self.assertEqual(report["exchange"]["sign_accuracy"], 0)
        self.assertEqual(report["exchange"]["valid_scores"], 0)
        self.assertIsNone(report["exchange"]["mean_abs_error_valid"])
        self.assertEqual(report["legal"]["positive_accuracy"], 0)
        self.assertEqual(report["legal"]["negative_accuracy"], 1)
        self.assertIsNone(report["pin"]["positive_accuracy"])

    def test_labels_and_special_moves(self):
        for fen, move, sq, expected in [
            (EP, "e5d6", "d5", "."),
            (EP, "e5d6", "d6", "P"),
            ("4k3/8/8/8/8/8/8/4K2R w K -", "e1g1", "f1", "R"),
            ("4k3/P7/8/8/8/8/8/4K3 w - -", "a7a8n", "a8", "N"),
            ("4k3/8/8/8/8/8/p7/4K3 b - -", "a2a1q", "a1", "q"),
        ]:
            self.assertEqual(reading.after_question(Board(fen), move, sq).answer, ID[f"<pc:{expected}>"])
        self.assertEqual(reading.rule_question(Board(EP), "capture", "e5d6").answer, ID["<d:1>"])
        pinned = Board("4r1k1/8/8/8/8/8/4R3/4K3 w - -")
        yes = ID["<d:1>"]
        self.assertEqual(reading.geometry_question(pinned, "pin", "e2").answer, yes)
        self.assertEqual(reading.geometry_question(pinned, "atk", "e2", "a2").answer, yes)
        self.assertEqual(reading.rule_question(pinned, "legal", "e2a2").answer, ID["<d:0>"])
        with self.assertRaises(ValueError):
            reading.after_question(pinned, "e2a2", "a2")
        self.assertEqual(reading.material_question(Board(START), "p").answer, ID["<hm:8>"])

    def test_castling_rights_distinguish_blocked_from_impossible(self):
        other = "rbbnkqr1/pppp1ppp/4p1n1/8/3P1P2/2P5/PP2P1PP/RBBNKQRN b KQkq -"
        self.assertTrue(standard_rights(START))
        self.assertFalse(standard_rights(other))
        self.assertTrue(standard_rights(other.replace("KQkq", "Qq")))
        self.assertFalse(standard_rights(START.replace("RNBQKBNR", "RNBQ1KNR")))
        self.assertFalse(standard_rights(START.replace("rnbqkbnr", "Rnbqkbnr")))
        skipped = {"encode": 0}
        rows = [{"fen": other, "move": "a7a6"}, {"fen": START, "move": "e2e4"}]
        batch, _ = next(train.batches(iter(rows), 1, ("move",), 0, 0, skipped))
        self.assertEqual(batch, [rows[1]])
        self.assertEqual(skipped["nonstandard_castling"], 1)

    def test_multiple_plies_do_not_supply_the_successor_board(self):
        board = Board(START)
        moves = ["e2e4", "d7d5", "e4d5"]
        question = reading.line_question(board, moves, "d5")
        self.assertEqual(question.answer, ID["<pc:P>"])
        self.assertEqual(
            question.suffix, (ID["<moves>"], *(ctok2.move_token(m) for m in moves), ID["</moves>"], ID["<sq:d5>"])
        )
        self.assertEqual(reading.piece_at(board, "d5"), reading.EMPTY)
        with self.assertRaises(ValueError):
            reading.line_question(board, ["e2e4", "e4e5"], "e5")

    def test_terminal_and_tactical_facts(self):
        mate = Board("7k/6Q1/6K1/8/8/8/8/8 b - -")
        stale = Board("7k/5Q2/6K1/8/8/8/8/8 b - -")
        for board, expected in [(mate, "checkmate"), (stale, "stalemate")]:
            for kind in ("checkmate", "stalemate"):
                self.assertEqual(
                    reading.terminal_question(board, kind).answer, ID["<d:1>" if kind == expected else "<d:0>"]
                )
        loose = Board("4k3/8/8/8/8/8/1r6/1N2K3 b - -")
        self.assertEqual(reading.geometry_question(loose, "hang", "b1").answer, ID["<d:1>"])
        self.assertEqual(reading.geometry_question(Board(START), "def", "e2").answer, ID["<d:1>"])
        self.assertEqual(reading.rule_question(loose, "gives_check", "b2b1").answer, ID["<d:1>"])

    def test_same_placement_different_rights_and_turn(self):
        a = Board("4k3/8/8/8/8/8/8/4K2R w K -")
        b = Board("4k3/8/8/8/8/8/8/4K2R b - -")
        self.assertEqual(a.pieces, b.pieces)
        qa, qb = [{q.suffix: q.answer for q in reading.state_questions(board)} for board in (a, b)]
        self.assertNotEqual(qa[(ID["<k:turn>"],)], qb[(ID["<k:turn>"],)])
        k = (ID["<k:castle>"], ID["<cr:K>"])
        self.assertNotEqual(qa[k], qb[k])
        pinned = Board("k3r3/8/8/3pP3/8/8/8/4K3 w - d6")
        self.assertEqual(reading.rule_question(pinned, "legal", "e5d6").answer, ID["<d:0>"])
        self.assertEqual(next(q.answer for q in reading.state_questions(pinned) if q.kind == "ep"), ID["<sq:d6>"])

    def test_shuffle_control_preserves_prompts_and_answer_distribution(self):
        rows = [{"fen": START}] * 64

        def batch(shuffle):
            return train.question_batch(rows, ["square"], random.Random(9), 0, 0, ctok2.encode_position, shuffle)

        real, control = batch(None), batch(random.Random(5))
        self.assertEqual(real[:3], control[:3])
        self.assertEqual(sorted(real[3]), sorted(control[3]))
        self.assertNotEqual(real[3], control[3])

    def test_independent_training_batch(self):
        rows = [{"fen": START}, {"fen": EP}]
        for task in reading.TASKS:
            args = ([task], random.Random(4), 5000, 0, lambda fen: [12] if fen == START else [11, 12])
            ids, masks, positions_, labels = train.question_batch(rows, *args)
            rng = random.Random(4)
            for i, record in enumerate(rows):
                q = reading.sample(record["fen"], rng.choice([task]), rng, enrich=True)
                self.assertEqual(labels[i], [5000 + q.answer])
                self.assertEqual(positions_[i], [sum(masks[i]) - 1])
                self.assertEqual(ids[i][: sum(masks[i])], args[-1](record["fen"]) + [5000 + t for t in q.suffix])
