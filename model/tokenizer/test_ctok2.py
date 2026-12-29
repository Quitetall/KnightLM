"""ctok/2: ctok/1 ids kept, new sections, position rows, round trips and refusals."""

import unittest

from model.tokenizer import ctok2, vocab

START = "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq -"


class Vocabulary(unittest.TestCase):
    def test_every_ctok1_token_keeps_its_id(self):
        for i, token in enumerate(vocab.TOKENS[: vocab.RANGES["reserved"][0]]):
            self.assertEqual(ctok2.ID[token], i)

    def test_new_sections_follow_the_move_range(self):
        self.assertEqual(ctok2.RANGES["clock"], (vocab.RANGES["reserved"][0], vocab.RANGES["reserved"][0] + 2))
        self.assertEqual(ctok2.RANGES["winchance"][1] - ctok2.RANGES["winchance"][0], 64)
        self.assertEqual(ctok2.TOKENS[ctok2.WC_FIRST], "<wc:00>")

    def test_size_and_reserved(self):
        self.assertEqual(ctok2.SIZE % 64, 0)
        a, b = ctok2.RANGES["reserved"]
        self.assertGreaterEqual(b - a, vocab.RESERVED_MIN)
        self.assertEqual(b, ctok2.SIZE)
        self.assertEqual(ctok2.SIZE, 2560)

    def test_identity_differs_from_ctok1(self):
        self.assertNotEqual(ctok2.vocab_sha256(), vocab.vocab_sha256())
        self.assertEqual(ctok2.manifest()["spec_version"], "ctok/2")


class Rows(unittest.TestCase):
    def test_four_field_fen_uses_unknown_clocks(self):
        ids = ctok2.encode_position(START)
        tokens = [ctok2.TOKENS[i] for i in ids]
        self.assertEqual(
            tokens[:9], ["<pos>", "<side:w>", "<cr:K>", "<cr:Q>", "<cr:k>", "<cr:q>", "<dash>", "<hm:?>", "<fm:?>"]
        )
        self.assertEqual(tokens[9:11], ["<rep:?>", "<board>"])
        self.assertEqual(tokens[11], "<pc:r>")  # a8
        self.assertEqual(tokens[-2], "<pc:R>")  # h1
        self.assertEqual(len(ids), 11 + 64 + 1)

    def test_known_clocks_match_ctok1_tokens(self):
        ids = ctok2.encode_position(START + " 3 12")
        tokens = [ctok2.TOKENS[i] for i in ids]
        self.assertIn("<hm:3>", tokens)
        self.assertEqual(tokens[tokens.index("<hm:3>") + 1 : tokens.index("<hm:3>") + 3], ["<d:1>", "<d:2>"])
        self.assertTrue(all(i < vocab.RANGES["reserved"][0] for i in ids))

    def test_round_trip(self):
        for fen in (
            START,
            START + " 0 1",
            "r3k2r/8/8/3pP3/8/8/8/R3K2R w Kq d6",
            "8/8/4k3/8/2p5/8/1P6/4K3 b - b3 17 63",
            "4k3/8/8/8/8/8/8/4K3 b - -",
        ):
            self.assertEqual(ctok2.decode_position(ctok2.encode_position(fen)), fen)

    def test_refusals(self):
        for fen in (
            "8/8/8/8/8/8/8/8 w - - 0",
            "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNX w KQkq -",
            "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP w KQkq -",
            START.replace(" w ", " x "),
            START.replace("KQkq", "QK"),
            START.replace("KQkq", "KK"),
            START.replace("8/8", "7/81"),
            START.replace("8/8", "80/8"),
            START[:-1] + "e3",  # white to move needs a rank-6 en passant square
            START + " 200 1",
            START + " 0 01",
        ):
            with self.assertRaises(ctok2.EncodeError, msg=fen):
                ctok2.encode_position(fen)

    def test_win_chance_steps(self):
        self.assertEqual(ctok2.wc_bucket(0.0), 0)
        self.assertEqual(ctok2.wc_bucket(1.0), 63)
        self.assertEqual(ctok2.wc_bucket(0.5), 32)
        self.assertEqual(ctok2.TOKENS[ctok2.wc_token(0.999)], "<wc:63>")
        self.assertAlmostEqual(ctok2.wc_value(ctok2.wc_token(0.5)), 32.5 / 64)
        with self.assertRaises(ctok2.EncodeError):
            ctok2.wc_bucket(1.01)

    def test_line_target(self):
        record = {"fen": "8/5k2/8/3K4/8/8/5P2/8 w - -", "wc": 0.9, "move": "d5e5", "line": "d5e5 f7e7 f2f4"}
        _, line = ctok2.encode_row(record, targets=("line",))
        self.assertEqual(line, [ctok2.move_token(m) for m in ("d5e5", "f7e7", "f2f4")] + [ctok2.wc_token(0.9)])
        long = " ".join(["d5e5"] + ["f7e7", "e7f7"] * 10)
        _, capped = ctok2.encode_row({**record, "line": long}, targets=("line",))
        self.assertEqual(len(capped), ctok2.MAX_LINE + 1)
        for bad in ("", "f2f4 d5e5"):
            with self.assertRaises(ctok2.EncodeError):
                ctok2.encode_row({**record, "line": bad}, targets=("line",))

    def test_encode_row_targets(self):
        record = {"fen": START, "wc": 0.52, "move": "e2e4"}
        board, targets = ctok2.encode_row(record)
        self.assertEqual([ctok2.TOKENS[t] for t in targets], ["<wc:33>", "<m:e2e4>"])
        _, only_move = ctok2.encode_row(record, targets=("move",))
        self.assertEqual(len(only_move), 1)
        self.assertTrue(ctok2.is_move(only_move[0]))
        self.assertEqual(ctok2.move_of(only_move[0]), "e2e4")
        with self.assertRaises(ctok2.EncodeError):
            ctok2.encode_row({**record, "move": "e2e9"})


if __name__ == "__main__":
    unittest.main()
