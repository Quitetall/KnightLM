"""A position model as a player (model/eval/player.py), with a fake model: no torch, no engine."""

import json
import math
import unittest
import urllib.request

from model.eval import games
from model.eval.explain import VALUES, Board
from model.eval.player import Player, four_fields, tree, value
from model.tokenizer import ctok2

QUEEN_GRAB = "4k3/8/4p3/3p4/8/8/8/3QK3 w - -"  # Qxd5 wins a pawn, and exd5 wins the queen back
TWO_MATES = "6k1/5ppp/8/8/8/8/1R6/R5K1 w - -"  # Ra8# and Rb8#
WORD = "a word"  # the fake's first choice is not a ctok/2 token


class Material:
    """A fake model: its win chance follows the material of the side to move; it would play `move` on instinct.

    `top` is its first choice over the whole vocabulary when that is not simply its best-scored token.
    """

    def __init__(self, move=None, top=None):
        self.move, self.top, self.scored = move, top, []

    def __call__(self, fens, feds):
        out = []
        for fen in fens:
            board = Board(fen)
            mine = sum(VALUES[k] for (c, k) in board.pieces.values() if c == board.turn and k != "K")
            theirs = sum(VALUES[k] for (c, k) in board.pieces.values() if c != board.turn and k != "K")
            scores = [0.0] * ctok2.SIZE
            scores[ctok2.wc_token(1 / (1 + math.exp(-(mine - theirs) / 3)))] = 1.0
            if self.move:
                scores[ctok2.move_token(self.move)] = 2.0
            self.scored.append(fen)
            top = max(range(ctok2.SIZE), key=scores.__getitem__) if self.top is None else self.top
            out.append((None if top == WORD else top, scores))
        return out


def packet(fen):
    return {"fen": fen + " 0 1", "legal_moves": Board(fen).legal_moves(), "schema_version": 1}


class LookAhead(unittest.TestCase):
    def test_one_ply_grabs_the_pawn_two_plies_see_the_recapture(self):
        one = Player(Material(), ("wc", "move"), lookahead=1).predict(packet(QUEEN_GRAB), "constrained")
        two = Player(Material(), ("wc", "move"), lookahead=2).predict(packet(QUEEN_GRAB), "constrained")
        self.assertEqual(one.move, "d1d5")
        self.assertNotEqual(two.move, "d1d5")
        self.assertTrue(two.legal)
        self.assertIn("2 plies", two.raw_reply)

    def test_mate_ends_the_search(self):
        move = Player(Material(), ("wc", "move"), lookahead=1).predict(packet(TWO_MATES), "constrained").move
        self.assertEqual(move, "a1a8")

    def test_mate_and_stalemate_values(self):
        mated = tree(Board("7k/6Q1/6K1/8/8/8/8/8 b - -"), 1)
        stalemate = tree(Board("7k/5Q2/6K1/8/8/8/8/8 b - -"), 1)
        self.assertEqual((value(mated, {}), value(stalemate, {})), (0.0, 0.5))

    def test_every_leaf_is_scored_once(self):
        model = Material()
        Player(model, ("wc", "move"), lookahead=2).predict(packet(QUEEN_GRAB), "constrained")
        self.assertEqual(len(model.scored), len(set(model.scored)))

    def test_refusals(self):
        with self.assertRaises(ValueError):
            Player(Material(), ("move",), lookahead=1)
        with self.assertRaises(ValueError):
            Player(Material(), ("wc", "move"), lookahead=3)


class Instinct(unittest.TestCase):
    def test_constrained_masks_raw_does_not(self):
        illegal = ctok2.move_token("e1e3")
        model = Material(move="d1d2", top=illegal)
        raw = Player(model, ("move",)).predict(packet(QUEEN_GRAB), "raw")
        constrained = Player(model, ("move",)).predict(packet(QUEEN_GRAB), "constrained")
        self.assertEqual((raw.move, raw.legal), ("e1e3", False))
        self.assertEqual((constrained.move, constrained.legal), ("d1d2", True))

    def test_a_word_is_not_a_move(self):
        raw = Player(Material(move="d1d2", top=WORD), ("move",)).predict(packet(QUEEN_GRAB), "raw")
        self.assertEqual((raw.move, raw.legal, raw.raw_reply), ("", False, "<not a move>"))

    def test_the_model_never_sees_clocks(self):
        self.assertEqual(four_fields("8/8/8/8/8/8/8/K6k w - - 12 40"), "8/8/8/8/8/8/8/K6k w - -")


class Shim(unittest.TestCase):
    def test_the_match_shim_serves_the_player(self):
        server, url = games.serve_predictor(Player(Material(move="d1d2"), ("move",)))
        try:
            body = json.dumps({"packet": packet(QUEEN_GRAB), "mode": "constrained"}).encode()
            request = urllib.request.Request(url + "?mode=constrained", data=body, method="POST")
            with urllib.request.urlopen(request, timeout=10) as response:
                self.assertEqual(json.loads(response.read())["move"], "d1d2")
        finally:
            server.shutdown()
            server.server_close()


if __name__ == "__main__":
    unittest.main()
