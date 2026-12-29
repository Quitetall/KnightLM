"""A position model as a chess player: the move contract, playing on instinct or looking ahead with its own scores.

`Player(predict, targets)` has `predict(packet, mode) -> Prediction`, the contract `model.eval.games` plays through
`knightlm-match`, so a `model.train.positions` model can play games against Stockfish (docs/one-model.md, stage 5).

- `raw` plays the model's first choice over its whole vocabulary, even an illegal move or a word, which loses the game.
- `constrained` plays its best legal move.
- `lookahead=1` or `2` searches that many plies: the rules code lists the legal moves and applies them, the model scores
  every position at the end with its own win chance, and the move with the best score for the player wins. A
  checkmate or stalemate on the way ends that branch with its result, as the rules decide. It needs a model whose
  first target is the win chance (`--targets wc,move`); it never consults an engine. Instinct and look-ahead strength
  are reported apart.
"""

import threading
import time

from model.corpus.lichess_evals import board_fen
from model.eval.explain import Board
from model.eval.positions import decode
from model.eval.predictors import Prediction

MAX_LOOKAHEAD = 2


def four_fields(fen):
    """The model never saw clocks (the stage 2 data has none), so a packet's FEN loses them."""
    return " ".join(fen.split()[:4])


def tree(board, plies):
    """The search tree: ("end", value) for a finished game, ("leaf", fen) to score, or ("node", [(move, child)])."""
    moves = board.legal_moves()
    if not moves:
        return ("end", 0.0 if board.in_check() else 0.5)  # the side to move is mated, or it is stalemate
    if plies == 0:
        return ("leaf", board_fen(board))
    return ("node", [(move, tree(board.after(move), plies - 1)) for move in moves])


def leaves(node, out):
    if node[0] == "leaf":
        out.append(node[1])
    elif node[0] == "node":
        for _, child in node[1]:
            leaves(child, out)
    return out


def value(node, scores):
    """The side to move's win chance at `node`, backed up from the leaves (negamax on win chances)."""
    kind, body = node
    if kind == "end":
        return body
    if kind == "leaf":
        return scores[body]
    return max(1.0 - value(child, scores) for _, child in body)


class Player:
    """`predict(packet, mode)` for a position model (see the module docstring)."""

    def __init__(self, predict, targets, lookahead=0, batch_size=64):
        if not 0 <= lookahead <= MAX_LOOKAHEAD:
            raise ValueError(f"lookahead is 0 to {MAX_LOOKAHEAD} plies")
        if lookahead and targets[0] != "wc":
            raise ValueError("looking ahead needs a model whose first target is the win chance")
        self.predict_ids, self.targets, self.lookahead, self.batch_size = predict, tuple(targets), lookahead, batch_size
        self.lock = threading.Lock()  # the match shim serves requests on threads; the model takes one at a time

    def predict(self, packet, mode):
        start = time.perf_counter()
        fen = four_fields(packet["fen"])
        with self.lock:
            if self.lookahead:
                move, reply = self.search(fen)
            else:
                [answer] = decode([fen], self.targets, self.predict_ids, self.batch_size)
                move = answer["move"] if mode == "constrained" else (answer["unmasked"] or "")
                reply = answer["unmasked"] or "<not a move>"
        elapsed = (time.perf_counter() - start) * 1000
        legal = move in packet["legal_moves"]
        return Prediction(move=move, raw_reply=reply, legal=legal, input_tokens=0, output_tokens=0, latency_ms=elapsed)

    def search(self, fen):
        """(move, reply text) after looking `lookahead` plies ahead; the text says how many positions it scored."""
        root = tree(Board(fen), self.lookahead)
        fens = sorted(set(leaves(root, [])))
        answers = decode(fens, ("wc",), self.predict_ids, self.batch_size) if fens else []
        scores = {f: a["wc"] for f, a in zip(fens, answers, strict=True)}
        best, move = min(
            ((1.0 - value(child, scores), move) for move, child in root[1]), key=lambda pair: (-pair[0], pair[1])
        )
        return move, f"{move} (win chance {best:.2f} after {self.lookahead} plies, {len(fens)} positions scored)"
