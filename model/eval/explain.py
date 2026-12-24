"""Explanation scorecard: mechanically check a free-text explanation against the board.

Given a position (FEN plus the compiler's legal move list, as the corpus packet
carries them) and a model's explanation, extract the claims that can be checked
without judgment and check each one. Claim types:

  piece_on_square  "the knight on f3", "white pawns on e4 and d4", "the e5 pawn"
  square_state     "e4 is empty", "d5 is occupied"
  move_legal       a move named in SAN or UCI is legal for the side to move
  move_capture     a named SAN capture (`Nxe5`, `exd5`) really captures
  move_check       a named move marked `+`/`#` or described as giving check really does
  capture_target   "captures the knight on e5": an enemy piece of that kind stands there
  material         "White has two rooks", "Black is up a pawn", "material is equal"
  attack           "the bishop on g5 attacks the knight on f6": that piece reaches an enemy piece there
  defend           "the pawn on e4 defends the knight on d5": that piece reaches a piece of its own side
  pin              "the knight on f6 is pinned (to its king) (by the bishop on g5)": only pins to the king
  loose_piece      "the knight on f6 is hanging / undefended / defended": hanging means attacked and undefended
  line_legal       "Line: Nxe5 dxe5 Qxd8+ Kxd8": every move legal in turn, with its x, + and # right
  trade            "After Kxf7, Black has won a bishop for a pawn": the net captures since the position given
  purpose          what a named move does, said of the board before and after it: "it puts the rook on
                   the open e-file", "it pushes the passed pawn", "it frees the bishop on c8" (2+ more
                   squares), "it keeps the bishop on c8 out of g4", "it steps out of / blocks the check
                   from the queen on c6"

Attacks and defences are geometric, as in `knightlm position-facts`: a pinned piece still attacks.

Line context. After a `Line:` sentence passes, "After <a move of that line>, ..." is checked on
the board after that move, and "At the end of the line, ..." on the board after its last move
(squares, material, attacks, defences, pins, loose pieces, trades). Without a passing line, such a
sentence is handled as before, and a trade claim is not checked.

Nothing here uses an engine or a model, and there is no composite: the result is a
count of checkable claims and failed claims per type, plus a count of claims that
were seen but could not be checked, each with its reason. A mechanical check is
not an understanding check: an explanation can make zero checkable claims, and
the scorecard reports that count too.

Scope caveats (also in docs/strength-baseline.md): moves are checked
against the side to move in the given position, so a sentence about a reply or a
hypothetical line ("then Black plays ...", "if ...", "after ...") is counted as
unchecked, never as true or false. Mate (`#`) is checked as check only.
"""

import re

CLAIM_TYPES = (
    "piece_on_square",
    "square_state",
    "move_legal",
    "move_capture",
    "move_check",
    "capture_target",
    "material",
    "attack",
    "defend",
    "pin",
    "loose_piece",
    "line_legal",
    "trade",
    "purpose",
)
UNCHECKED_REASONS = (
    "later_ply_or_hypothetical",
    "mate_not_verified",
    "move_not_legal",
    "check_without_named_move",
    "trade_without_line",
)
PIECE_NAMES = {"king": "K", "queen": "Q", "rook": "R", "bishop": "B", "knight": "N", "pawn": "P"}
VALUES = {"P": 1, "N": 3, "B": 3, "R": 5, "Q": 9, "K": 0}
NUMBERS = {
    "a": 1,
    "an": 1,
    "one": 1,
    "no": 0,
    "zero": 0,
    "two": 2,
    "three": 3,
    "four": 4,
    "five": 5,
    "six": 6,
    "seven": 7,
    "eight": 8,
    "nine": 9,
    "ten": 10,
}
FILES = "abcdefgh"
KNIGHT = ((1, 2), (2, 1), (-1, 2), (-2, 1), (1, -2), (2, -1), (-1, -2), (-2, -1))
KING = ((1, 0), (-1, 0), (0, 1), (0, -1), (1, 1), (1, -1), (-1, 1), (-1, -1))
ROOK_DIRS, BISHOP_DIRS = KING[:4], KING[4:]
CASTLING_LOST = {"e1": "KQ", "e8": "kq", "h1": "K", "a1": "Q", "h8": "k", "a8": "q"}


def on_board(f, r):
    return FILES[f] + str(r + 1) if 0 <= f < 8 and 0 <= r < 8 else None


def other(color):
    return "b" if color == "w" else "w"


PIECE_WORD = r"(king|queen|rook|bishop|knight|pawn)"
SQUARE = r"[a-h][1-8]"
SQUARE_LIST = rf"({SQUARE}(?:\s*(?:,|and|&)\s*(?:and\s+)?{SQUARE})*)"
COLOR = r"(?:(white|black)(?:'s)?\s+)?"
COUNT = r"(a|an|one|no|zero|two|three|four|five|six|seven|eight|nine|ten|\d+)"

RE_ON = re.compile(rf"\b{COLOR}{PIECE_WORD}s?\s+(?:on|at)\s+{SQUARE_LIST}", re.I)
RE_PREFIX = re.compile(rf"\b{COLOR}({SQUARE})[- ]{PIECE_WORD}\b", re.I)
RE_STATE = re.compile(rf"\b({SQUARE})\s+(?:is|are|stays|remains)\s+(empty|vacant|occupied)\b", re.I)
RE_CAPTURE = re.compile(
    rf"\b(?:captur(?:e|es|ing)|tak(?:e|es|ing)|win(?:s|ning)?)\s+(?:the\s+|a\s+|an\s+)?"
    rf"(?:(?:white|black)(?:'s)?\s+)?{PIECE_WORD}\s+(?:on|at)\s+({SQUARE})\b",
    re.I,
)
RE_HAS = re.compile(rf"\b(white|black)\s+(?:has|have|owns|keeps|retains)\s+{COUNT}\s+{PIECE_WORD}s?\b", re.I)
RE_LEAD = re.compile(
    rf"\b(white|black)\s+(?:is|stands|are)\s+(up|ahead|down|behind)\s+(?:by\s+)?{COUNT}\s+"
    rf"(?:{PIECE_WORD}s?|points?)\b",
    re.I,
)
RE_EQUAL = re.compile(
    r"\b(?:material\s+(?:is|stays|remains)\s+(?:equal|even|level|balanced)"
    r"|(?:equal|even|level)\s+material)\b",
    re.I,
)
RE_CHECK_PHRASE = re.compile(
    r"\b(?:gives?|giving|delivers?|delivering|with)\s+check\b|\bchecks?\s+the\s+(?:black\s+|white\s+)?king\b"
    r"|\bputs?\s+the\s+(?:black\s+|white\s+)?king\s+in\s+check\b",
    re.I,
)
RE_HYPOTHETICAL = re.compile(
    r"\b(then|repl(?:y|ies|ied)|respond(?:s|ed)?|response|answers?|after|if|"
    r"threat\w*|opponent(?:'s)?)\b|\.\.\.|…",
    re.I,
)
PIECE_AT = rf"{COLOR}{PIECE_WORD}\s+(?:on|at)\s+({SQUARE})"
RE_RELATION = re.compile(
    rf"\b{PIECE_AT}\s+(?:also\s+|now\s+|still\s+)?(attacks|hits|forks|challenges|is\s+attacking|"
    rf"defends|protects|guards|is\s+defending|is\s+protecting|is\s+guarding)\s+([^.;:]*)",
    re.I,
)
RE_TARGET = re.compile(rf"(?:the\s+)?{COLOR}{PIECE_WORD}s?\s+(?:on|at)\s+{SQUARE_LIST}", re.I)
COUNT_WORDS = r"a|an|one|two|three|four|five|six|seven|eight|nine|ten|\d+"
PIECE_WORDS = r"queen|rook|bishop|knight|pawn"
PIECES = (
    rf"(?:{COUNT_WORDS})\s+(?:{PIECE_WORDS})s?"
    rf"(?:(?:\s*,\s*(?:and\s+)?|\s+and\s+)(?:{COUNT_WORDS})\s+(?:{PIECE_WORDS})s?)*"
)
RE_TRADE = re.compile(rf"\b(white|black)\s+has\s+won\s+({PIECES})(?:\s+for\s+({PIECES}))?", re.I)
RE_OPEN_FILE = re.compile(r"\bputs?\s+the\s+(rook|queen)\s+on\s+the\s+(open|half-open)\s+([a-h])-file\b", re.I)
RE_PUSH_PASSED = re.compile(r"\bpush(?:es)?\s+the\s+passed\s+pawn\b", re.I)
RE_FREES = re.compile(rf"\bfrees?\s+the\s+{PIECE_WORD}\s+on\s+({SQUARE})\b", re.I)
RE_KEEPS_OUT = re.compile(rf"\bkeeps?\s+the\s+{PIECE_WORD}\s+on\s+({SQUARE})\s+out\s+of\s+({SQUARE})\b", re.I)
RE_ESCAPE = re.compile(
    rf"\b(steps\s+out\s+of|blocks)\s+(?:the\s+)?check(?:\s+from\s+the\s+{PIECE_WORD}\s+on\s+({SQUARE}))?\b", re.I
)
FREES_AT_LEAST = 2  # "frees the bishop": it reaches at least this many more squares
RE_COUNTED = re.compile(rf"\b({COUNT_WORDS})\s+({PIECE_WORDS})s?\b", re.I)
RE_CLAUSE_END = re.compile(
    r",|\bbut\b|\bwhile\b|\bwhich\b|\bso\b|\bbecause\b"
    r"|\band\s+(?=(?:frees|keeps|puts|pushes|develops|takes|gives|moves|opens|clears|steps|blocks)\b)",
    re.I,
)
RE_PIN = re.compile(
    rf"\b{PIECE_AT}\s+is\s+(?:now\s+|still\s+)?pinned\b"
    r"(?!\s+(?:to|against)\s+(?:the\s+|its\s+|his\s+|her\s+)?(?:white\s+|black\s+)?(?:queen|rook|bishop|knight|pawn))"
    r"(?:\s+(?:to|against)\s+(?:the\s+|its\s+)?(?:white\s+|black\s+)?king)?"
    rf"(?:\s+by\s+(?:the\s+)?{PIECE_AT})?",
    re.I,
)
RE_LOOSE = re.compile(
    rf"\b{COLOR}{PIECE_WORD}s?\s+(?:on|at)\s+{SQUARE_LIST}\s+(?:is|are|stands|remains|stays)\s+(?:now\s+|still\s+)?"
    r"(hanging|loose|en\s+prise|undefended|unprotected|unguarded|not\s+defended|not\s+protected|defended|protected)\b"
    rf"(?:\s*\(?\s*attacked\s+by\s+(?:the\s+)?{PIECE_AT}\)?)?",
    re.I,
)
RE_LOOSE_ITEM = re.compile(rf"\b{COLOR}{PIECE_WORD}s?\s+(?:on|at)\s+{SQUARE_LIST}", re.I)
RE_LOOSE_HEAD = re.compile(
    rf"(?:(?:the\s+)?{COLOR}{PIECE_WORD}s?\s+(?:on|at)\s+{SQUARE_LIST}(?:\s*,\s*(?:and\s+)?|\s+and\s+))+"
    r"(?:the\s+)?$",
    re.I,
)  # "the white pawn on e4 and the " before "knight on d4 are hanging"
RE_LINE = re.compile(r"^\s*(?:(?:the|best|main|engine|its|a|one)\s+)*(?:line|continuation)\s*:\s*(.+?)\s*\.?\s*$", re.I)
# Each token is one run of non-space text, so a long line with no comma fails in linear time.
RE_AFTER = re.compile(r"^\s*after\s+([^\s,]+(?:\s+[^\s,]+){0,15}?)\s*,\s*", re.I)
RE_MOVE_NUMBER_ONLY = re.compile(r"^\d+\.*$")
RE_THEN = re.compile(r",?\s+(?:and|but)\s+(?=after\s)", re.I)  # "h3 is best: ..., and after Bh5 Nc3, ..."
RE_LINE_END = re.compile(r"^\s*at\s+the\s+end\s+of\s+(?:the|that|this|its)\s+line\s*,\s*", re.I)
# An engine panel row, as the coach writes it: a score (pawns, + for White, or #N for mate), then a line.
RE_PANEL = re.compile(r"^\s*([+-]\d+(?:\.\d+)?|#-?\d+)\s+(.+?)(?:\s+\(tempting\))?\s*$")
# "Bb5 is best: it attacks ...": the clause after the colon is said of the board after the move.
RE_MOVE_SUBJECT = re.compile(r"^\s*(\S+?)\s+(?:is|looks|also)\b[^:]*?(?::\s*(.+?))?\s*\.?\s*$", re.I)
RE_IT = re.compile(
    r"\b(?:it|(?<=\w\s)and)\s+"
    r"(?=(?:also\s+|now\s+|then\s+)?(?:attacks|hits|forks|challenges|defends|protects|guards)\b)",
    re.I,
)
LINE_MOVE = re.compile(
    r"^(?:(O-O-O|O-O|0-0-0|0-0)|([KQRBN])?([a-h])?([1-8])?(x)?([a-h][1-8])(?:=?([QRBN]))?)([+#])?[!?]*$"
)
MOVE_NUMBER = re.compile(r"^\d+\.+")
RE_SENTENCES = re.compile(r"(?<=[.!?])\s+(?=[A-Z0-9(])|\n+")

SAN_CASTLE = re.compile(r"(?<![\w-])(O-O-O|O-O|0-0-0|0-0)(?![\w-])([+#])?")
SAN_PIECE = re.compile(r"(?<![\w])([KQRBN])([a-h])?([1-8])?(x)?([a-h][1-8])(?:=([QRBN]))?([+#])?(?!\w)")
SAN_PAWN_CAPTURE = re.compile(r"(?<![\w])([a-h])x([a-h][1-8])(?:=([QRBN]))?([+#])?(?!\w)")
SAN_PROMOTION = re.compile(r"(?<![\w])([a-h][18])=([QRBN])([+#])?(?!\w)")
SAN_PUSH = re.compile(rf"\b(?:play|plays|played|playing|push|pushes|pushed|pushing)\s+({SQUARE})(?:\+)?(?!\w)", re.I)
UCI_TOKEN = re.compile(r"(?<![\w])([a-h][1-8][a-h][1-8][qrbn]?)(?!\w)")


def number(word):
    word = word.lower()
    return int(word) if word.isdigit() else NUMBERS[word]


class Board:
    """Piece placement, side to move and en passant square from a FEN. No move generator."""

    def __init__(self, fen):
        fields = fen.split()
        if len(fields) < 4:
            raise ValueError(f"not a FEN: {fen!r}")
        self.pieces = {}
        ranks = fields[0].split("/")
        if len(ranks) != 8:
            raise ValueError(f"bad FEN placement: {fen!r}")
        for row, text in zip(range(7, -1, -1), ranks, strict=True):
            col = 0
            for ch in text:
                if ch.isdigit():
                    col += int(ch)
                else:
                    self.pieces[FILES[col] + str(row + 1)] = ("w" if ch.isupper() else "b", ch.upper())
                    col += 1
        self.turn = fields[1]
        self.castling = "" if fields[2] == "-" else fields[2]
        self.ep = None if fields[3] == "-" else fields[3]

    def copy(self):
        other = Board.__new__(Board)
        other.pieces, other.turn, other.ep, other.castling = dict(self.pieces), self.turn, self.ep, self.castling
        return other

    def attacks_from(self, src):
        """Squares the piece on `src` attacks: geometric, so a pinned piece still attacks."""
        color, kind = self.pieces[src]
        f0, r0 = FILES.index(src[0]), int(src[1]) - 1
        out = set()
        if kind == "P":
            ahead = 1 if color == "w" else -1
            out.update(s for s in (on_board(f0 - 1, r0 + ahead), on_board(f0 + 1, r0 + ahead)) if s)
        elif kind in "NK":
            out.update(s for df, dr in (KNIGHT if kind == "N" else KING) if (s := on_board(f0 + df, r0 + dr)))
        else:
            dirs = {"R": ROOK_DIRS, "B": BISHOP_DIRS, "Q": KING}[kind]
            for df, dr in dirs:
                step = 1
                while s := on_board(f0 + df * step, r0 + dr * step):
                    out.add(s)
                    if s in self.pieces:
                        break
                    step += 1
        return out

    def king(self, color):
        return next((sq for sq, p in self.pieces.items() if p == (color, "K")), None)

    def in_check(self, color=None):
        color = color or self.turn
        king = self.king(color)
        return king is not None and self.attacked(king, other(color))

    def legal_moves(self):
        """Every legal move for the side to move, in UCI (castling as the king's two-square move)."""
        us, them = self.turn, other(self.turn)
        moves = []
        for src, (color, kind) in list(self.pieces.items()):
            if color != us:
                continue
            if kind != "P":
                moves += [src + t for t in self.attacks_from(src) if self.pieces.get(t, (them,))[0] == them]
                continue
            f0, r0 = FILES.index(src[0]), int(src[1]) - 1
            ahead, start, last = (1, 1, 7) if us == "w" else (-1, 6, 0)
            targets = []
            one = on_board(f0, r0 + ahead)
            if one and one not in self.pieces:
                targets.append(one)
                two = on_board(f0, r0 + 2 * ahead)
                if r0 == start and two not in self.pieces:
                    targets.append(two)
            for t in self.attacks_from(src):
                if self.pieces.get(t, (None,))[0] == them or t == self.ep:
                    targets.append(t)
            for t in targets:
                moves += [src + t + p for p in "qrbn"] if int(t[1]) - 1 == last else [src + t]
        home = "1" if us == "w" else "8"
        if self.pieces.get("e" + home) == (us, "K") and not self.attacked("e" + home, them):
            for right, rook, empty, path, dest in (("K", "h", "fg", "fg", "g"), ("Q", "a", "bcd", "dc", "c")):
                if (
                    (right if us == "w" else right.lower()) in self.castling
                    and self.pieces.get(rook + home) == (us, "R")
                    and all(f + home not in self.pieces for f in empty)
                    and not any(self.attacked(f + home, them) for f in path)
                ):
                    moves.append("e" + home + dest + home)
        return [m for m in moves if not self.after(m).in_check(us)]

    def is_mate(self):
        return self.in_check() and not self.legal_moves()

    def pinners(self, square):
        """Enemy pieces that pin the piece on `square` to its own king."""
        color = self.pieces[square][0]
        king = self.king(color)
        if king is None or king == square:
            return set()
        without = self.copy()
        del without.pieces[square]
        return {
            src
            for src, (c, kind) in self.pieces.items()
            if c != color and kind in "RBQ" and king in without.attacks_from(src) and king not in self.attacks_from(src)
        }

    def defended(self, square):
        return self.attacked(square, self.pieces[square][0])

    def hanging(self, square):
        color, kind = self.pieces[square]
        return kind != "K" and self.attacked(square, other(color)) and not self.defended(square)

    def attacked(self, square, by):
        file, rank = FILES.index(square[0]), int(square[1]) - 1

        def at(df, dr):
            f, r = file + df, rank + dr
            return self.pieces.get(FILES[f] + str(r + 1)) if 0 <= f < 8 and 0 <= r < 8 else None

        for df, dr in KNIGHT:
            if at(df, dr) == (by, "N"):
                return True
        for df, dr in KING:
            if at(df, dr) == (by, "K"):
                return True
        back = -1 if by == "w" else 1  # a white pawn attacks upward, so it sits one rank below
        for df in (-1, 1):
            if at(df, back) == (by, "P"):
                return True
        for dirs, kinds in ((ROOK_DIRS, "RQ"), (BISHOP_DIRS, "BQ")):
            for df, dr in dirs:
                step = 1
                while True:
                    f, r = file + df * step, rank + dr * step
                    if not (0 <= f < 8 and 0 <= r < 8):
                        break
                    piece = self.pieces.get(FILES[f] + str(r + 1))
                    if piece:
                        if piece[0] == by and piece[1] in kinds:
                            return True
                        break
                    step += 1
        return False

    def after(self, uci):
        """The board after a legal UCI move (castling, en passant and promotion handled)."""
        nxt = self.copy()
        src, dst = uci[:2], uci[2:4]
        piece = nxt.pieces.pop(src)
        if piece[1] == "K" and abs(FILES.index(src[0]) - FILES.index(dst[0])) == 2:
            rank = src[1]
            rook_from, rook_to = ("h" + rank, "f" + rank) if dst[0] == "g" else ("a" + rank, "d" + rank)
            if rook_from in nxt.pieces:
                nxt.pieces[rook_to] = nxt.pieces.pop(rook_from)
        if piece[1] == "P" and src[0] != dst[0] and dst not in nxt.pieces:
            nxt.pieces.pop(dst[0] + src[1], None)  # en passant
        if len(uci) == 5:
            piece = (piece[0], uci[4].upper())
        nxt.pieces[dst] = piece
        nxt.turn = "b" if self.turn == "w" else "w"
        lost = CASTLING_LOST.get(src, "") + CASTLING_LOST.get(dst, "")
        nxt.castling = "".join(c for c in self.castling if c not in lost)
        double = piece[1] == "P" and abs(int(src[1]) - int(dst[1])) == 2
        nxt.ep = src[0] + str((int(src[1]) + int(dst[1])) // 2) if double else None
        return nxt

    def gives_check(self, uci):
        after = self.after(uci)
        king = next((sq for sq, p in after.pieces.items() if p == (after.turn, "K")), None)
        return king is not None and after.attacked(king, self.turn)

    def is_capture(self, uci):
        src, dst = uci[:2], uci[2:4]
        piece = self.pieces.get(src)
        if dst in self.pieces and self.pieces[dst][0] != self.turn:
            return True
        return bool(piece and piece[1] == "P" and src[0] != dst[0])  # en passant

    def material(self):
        totals = {"w": 0, "b": 0}
        for color, kind in self.pieces.values():
            totals[color] += VALUES[kind]
        return totals

    def count(self, color, kind):
        return sum(1 for p in self.pieces.values() if p == (color, kind))


class Result:
    def __init__(self):
        self.types = {t: {"checkable": 0, "failed": 0} for t in CLAIM_TYPES}
        self.unchecked = dict.fromkeys(UNCHECKED_REASONS, 0)
        self.failures = []

    def claim(self, kind, ok, text, reason=""):
        self.types[kind]["checkable"] += 1
        if not ok:
            self.types[kind]["failed"] += 1
            self.failures.append({"type": kind, "claim": text, "reason": reason})

    def skip(self, reason):
        self.unchecked[reason] += 1

    def as_dict(self):
        return {
            "claim_types": self.types,
            "unchecked": self.unchecked,
            "failures": self.failures,
            "checkable_total": sum(v["checkable"] for v in self.types.values()),
            "failed_total": sum(v["failed"] for v in self.types.values()),
        }


def resolve(board, legal_moves, token):
    """Legal UCI moves a SAN/UCI token can mean. Empty means the token names no legal move."""
    kind = token["kind"]
    if kind == "uci":
        return [token["uci"]] if token["uci"] in legal_moves else []
    out = []
    for uci in legal_moves:
        piece = board.pieces.get(uci[:2])
        if piece is None or piece[0] != board.turn:
            continue
        if kind == "castle":
            home = "1" if board.turn == "w" else "8"
            want = "g" if token["short"] else "c"
            if piece[1] == "K" and uci[:2] == "e" + home and uci[2:4] == want + home:
                out.append(uci)
            continue
        if piece[1] != token["piece"] or uci[2:4] != token["dest"]:
            continue
        if token.get("file") and uci[0] != token["file"]:
            continue
        if token.get("rank") and uci[1] != token["rank"]:
            continue
        promo = uci[4].upper() if len(uci) == 5 else None
        if promo != token.get("promo"):
            continue
        if piece[1] == "P" and not token.get("file") and uci[0] != token["dest"][0]:
            continue  # a pawn push stays on its file; `exd5` carries its file
        out.append(uci)
    return out


def move_tokens(sentence):
    """Moves named in a sentence, in text order: (position, token dict)."""
    found = []
    for m in SAN_CASTLE.finditer(sentence):
        found.append(
            (m.start(), m.group(0), {"kind": "castle", "short": m.group(1).count("-") == 1, "suffix": m.group(2)})
        )
    taken = [(s, s + len(t)) for s, t, _ in found]

    def free(m):
        return not any(a <= m.start() < b for a, b in taken)

    for m in SAN_PIECE.finditer(sentence):
        if free(m):
            found.append(
                (
                    m.start(),
                    m.group(0),
                    {
                        "kind": "san",
                        "piece": m.group(1),
                        "file": m.group(2),
                        "rank": m.group(3),
                        "capture": bool(m.group(4)),
                        "dest": m.group(5),
                        "promo": m.group(6),
                        "suffix": m.group(7),
                    },
                )
            )
            taken.append((m.start(), m.end()))
    for m in SAN_PAWN_CAPTURE.finditer(sentence):
        if free(m):
            found.append(
                (
                    m.start(),
                    m.group(0),
                    {
                        "kind": "san",
                        "piece": "P",
                        "file": m.group(1),
                        "rank": None,
                        "capture": True,
                        "dest": m.group(2),
                        "promo": m.group(3),
                        "suffix": m.group(4),
                    },
                )
            )
            taken.append((m.start(), m.end()))
    for m in SAN_PROMOTION.finditer(sentence):
        if free(m):
            found.append(
                (
                    m.start(),
                    m.group(0),
                    {
                        "kind": "san",
                        "piece": "P",
                        "file": m.group(1)[0],
                        "rank": None,
                        "capture": False,
                        "dest": m.group(1),
                        "promo": m.group(2),
                        "suffix": m.group(3),
                    },
                )
            )
            taken.append((m.start(), m.end()))
    for m in UCI_TOKEN.finditer(sentence):
        if free(m):
            found.append((m.start(), m.group(0), {"kind": "uci", "uci": m.group(1), "suffix": None}))
            taken.append((m.start(), m.end()))
    for m in SAN_PUSH.finditer(sentence):
        square = m.group(1).lower()
        if not any(a <= m.start(1) < b for a, b in taken):
            found.append(
                (
                    m.start(1),
                    square,
                    {
                        "kind": "san",
                        "piece": "P",
                        "file": None,
                        "rank": None,
                        "capture": False,
                        "dest": square,
                        "promo": None,
                        "suffix": None,
                    },
                )
            )
    return sorted(found, key=lambda item: item[0])


def split_sentences(text):
    return [s for s in RE_SENTENCES.split(text) if s and s.strip()]


def check_squares(board, sentence, result):
    spans = [m.span() for m in RE_CAPTURE.finditer(sentence)]  # a capture claim is counted once, as such
    for m in RE_ON.finditer(sentence):
        if any(a <= m.start() < b or m.start() <= a < m.end() for a, b in spans):
            continue
        color, piece_word, squares = m.group(1), m.group(2).lower(), m.group(3)
        for square in re.findall(SQUARE, squares):
            want = PIECE_NAMES[piece_word]
            have = board.pieces.get(square)
            ok = have is not None and have[1] == want and (color is None or have[0] == color.lower()[0])
            result.claim(
                "piece_on_square",
                ok,
                f"{color + ' ' if color else ''}{piece_word} on {square}",
                "" if ok else f"{square} holds {describe(have)}",
            )
    for m in RE_PREFIX.finditer(sentence):
        color, square, piece_word = m.group(1), m.group(2).lower(), m.group(3).lower()
        have = board.pieces.get(square)
        ok = have is not None and have[1] == PIECE_NAMES[piece_word] and (color is None or have[0] == color.lower()[0])
        result.claim("piece_on_square", ok, f"{square} {piece_word}", "" if ok else f"{square} holds {describe(have)}")
    for m in RE_STATE.finditer(sentence):
        square, state = m.group(1).lower(), m.group(2).lower()
        empty = square not in board.pieces
        ok = empty if state in ("empty", "vacant") else not empty
        result.claim(
            "square_state",
            ok,
            f"{square} is {state}",
            "" if ok else f"{square} holds {describe(board.pieces.get(square))}",
        )


def describe(piece):
    if piece is None:
        return "nothing"
    return f"a {'white' if piece[0] == 'w' else 'black'} {next(k for k, v in PIECE_NAMES.items() if v == piece[1])}"


def check_material(board, sentence, result):
    totals = board.material()
    for m in RE_HAS.finditer(sentence):
        color, count, piece_word = m.group(1).lower()[0], number(m.group(2)), m.group(3).lower()
        actual = board.count(color, PIECE_NAMES[piece_word])
        result.claim("material", actual == count, f"{m.group(0)}", "" if actual == count else f"actual count {actual}")
    for m in RE_LEAD.finditer(sentence):
        color, direction, count = m.group(1).lower()[0], m.group(2).lower(), number(m.group(3))
        unit = VALUES[PIECE_NAMES[m.group(4).lower()]] if m.group(4) else 1
        claimed = count * unit
        diff = totals[color] - totals["b" if color == "w" else "w"]
        ok = diff == (claimed if direction in ("up", "ahead") else -claimed)
        result.claim("material", ok, m.group(0), "" if ok else f"actual lead for {m.group(1).lower()} is {diff} points")
    if RE_EQUAL.search(sentence):
        ok = totals["w"] == totals["b"]
        result.claim(
            "material", ok, "material is equal", "" if ok else f"white {totals['w']} vs black {totals['b']} points"
        )


def squares(text):
    return [s.lower() for s in re.findall(SQUARE, text, re.I)]


def counted(text):
    """ "a bishop and two pawns" as {"B": 1, "P": 2}."""
    out = {}
    for m in RE_COUNTED.finditer(text or ""):
        kind = PIECE_NAMES[m.group(2).lower()]
        out[kind] = out.get(kind, 0) + number(m.group(1))
    return out


def check_trades(root, board, sentence, result):
    """ "Black has won a bishop for a pawn", said of `board` reached by a line from `root`: the net
    captures, piece by piece, once equal losses on both sides cancel. Without a line, not checked."""
    for m in RE_TRADE.finditer(sentence):
        if root is None:
            result.skip("trade_without_line")
            continue
        winner, loser = m.group(1).lower()[0], other(m.group(1).lower()[0])
        won, gave = counted(m.group(2)), counted(m.group(3))
        claimed = {k: won.get(k, 0) - gave.get(k, 0) for k in "QRBNP"}
        actual = {
            k: (root.count(loser, k) - board.count(loser, k)) - (root.count(winner, k) - board.count(winner, k))
            for k in "QRBNP"
        }
        ok = claimed == actual
        diff = ", ".join(f"{k} {v:+d}" for k, v in actual.items() if v) or "nothing"
        result.claim("trade", ok, m.group(0), "" if ok else f"net for {m.group(1).lower()}: {diff}")


# --- what a quiet move does (shared with model/coach/writer.py, which says these) ------------------


def file_state(board, file, color):
    """ "open" (no pawns on the file), "half-open" (none of `color`'s, some of the other's), or None."""
    pawns = [p[0] for sq, p in board.pieces.items() if p[1] == "P" and sq[0] == file]
    if not pawns:
        return "open"
    return "half-open" if color not in pawns else None


def passed_pawn(board, square):
    """No enemy pawn ahead of this pawn on its own file or the next ones."""
    color = board.pieces[square][0]
    f, r = FILES.index(square[0]), int(square[1])
    ahead = range(r + 1, 9) if color == "w" else range(1, r)
    enemy = (other(color), "P")
    return not any(
        p == enemy and abs(FILES.index(sq[0]) - f) <= 1 and int(sq[1]) in ahead for sq, p in board.pieces.items()
    )


def attackers(board, square, by):
    """The squares of `by`'s pieces that attack `square`, sorted."""
    return sorted(sq for sq, p in board.pieces.items() if p[0] == by and square in board.attacks_from(sq))


def freed(before, after, square):
    """How many more squares the piece on `square` reaches after the move than before."""
    return len(after.attacks_from(square)) - len(before.attacks_from(square))


def kept_out(before, after, mover_square, piece_square, target):
    """The moved piece now covers `target`, an empty square the enemy piece on `piece_square` reached."""
    return (
        target not in before.pieces
        and target in before.attacks_from(piece_square)
        and target in after.attacks_from(mover_square)
    )


def check_purposes(before, after, mv, clause, result):
    """Purpose claims about the move `mv` (UCI) in a "<move> is best: ..." clause."""
    src, dst = mv[:2], mv[2:4]
    us = before.turn
    moved = after.pieces.get(dst)
    for m in RE_ESCAPE.finditer(clause):
        verb, square = m.group(1).lower(), (m.group(3) or "").lower()
        by_king = moved is not None and moved[1] == "K"
        named = not square or (
            before.pieces.get(square) == (other(us), PIECE_NAMES[m.group(2).lower()])
            and before.king(us) in before.attacks_from(square)
        )
        ok = (
            before.in_check()
            and named
            and not after.in_check(us)
            and (by_king if verb.startswith("steps") else not by_king and not before.is_capture(mv))
        )
        how = "an escape from" if verb.startswith("steps") else "a block of"
        result.claim("purpose", ok, m.group(0), "" if ok else f"not {how} a check {square}".rstrip())
    for m in RE_OPEN_FILE.finditer(clause):
        kind, state, file = PIECE_NAMES[m.group(1).lower()], m.group(2).lower(), m.group(3).lower()
        ok = moved == (us, kind) and dst[0] == file and src[0] != file and file_state(after, file, us) == state
        result.claim("purpose", ok, m.group(0), "" if ok else f"{file}-file is {file_state(after, file, us)}")
    for m in RE_PUSH_PASSED.finditer(clause):
        ok = moved == (us, "P") and passed_pawn(after, dst)
        result.claim("purpose", ok, m.group(0), "" if ok else "the moved pawn is not passed")
    for m in RE_FREES.finditer(clause):
        kind, square = PIECE_NAMES[m.group(1).lower()], m.group(2).lower()
        stays = square != dst and before.pieces.get(square) == (us, kind) and after.pieces.get(square) == (us, kind)
        gain = freed(before, after, square) if stays else None
        ok = stays and gain >= FREES_AT_LEAST
        result.claim("purpose", ok, m.group(0), "" if ok else f"{square} gains {gain} squares")
    for m in RE_KEEPS_OUT.finditer(clause):
        kind, square, target = PIECE_NAMES[m.group(1).lower()], m.group(2).lower(), m.group(3).lower()
        ok = before.pieces.get(square) == (other(us), kind) and kept_out(before, after, dst, square, target)
        result.claim("purpose", ok, m.group(0), "" if ok else f"the move does not cover {target} against {square}")


def piece_is(board, color, piece_word, square):
    have = board.pieces.get(square)
    return have is not None and have[1] == PIECE_NAMES[piece_word] and (color is None or have[0] == color.lower()[0])


def named(color, piece_word, square):
    return f"{color.lower() + ' ' if color else ''}{piece_word.lower()} on {square.lower()}"


def relation(board, kind, verb, by, target, result):
    """One attack or defence claim: the piece `by` (colour, kind word, square) reaches `target`."""
    (color, piece_word, src), (t_color, t_word, dst) = by, target
    text = f"{named(color, piece_word, src)} {verb} {named(t_color, t_word, dst)}"
    if not piece_is(board, color, piece_word, src):
        result.claim(kind, False, text, f"{src} holds {describe(board.pieces.get(src))}")
        return
    if not piece_is(board, t_color, t_word, dst):
        result.claim(kind, False, text, f"{dst} holds {describe(board.pieces.get(dst))}")
        return
    same = board.pieces[src][0] == board.pieces[dst][0]
    reaches = dst in board.attacks_from(src)
    ok = reaches and same == (kind == "defend")
    reason = "" if ok else ("it does not reach that square" if not reaches else "wrong side for that verb")
    result.claim(kind, ok, text, reason)


def check_relations(board, sentence, result):
    """Attack, defence, pin and loose-piece claims about `board`."""
    for m in RE_RELATION.finditer(sentence):
        color, piece_word, src, verb = m.group(1), m.group(2), m.group(3).lower(), m.group(4).lower()
        kind = "attack" if verb.split()[-1] in ("attacks", "hits", "forks", "challenges", "attacking") else "defend"
        clause = RE_CLAUSE_END.split(m.group(5))[0]
        targets = [(t.group(1), t.group(2), dst) for t in RE_TARGET.finditer(clause) for dst in squares(t.group(3))]
        for t_color, t_word, dst in targets:
            relation(board, kind, verb, (color, piece_word, src), (t_color, t_word, dst), result)
    for m in RE_PIN.finditer(sentence):
        color, piece_word, square = m.group(1), m.group(2), m.group(3).lower()
        text = m.group(0)
        if not piece_is(board, color, piece_word, square):
            result.claim("pin", False, text, f"{square} holds {describe(board.pieces.get(square))}")
            continue
        pinners = board.pinners(square)
        if m.group(6):
            by = m.group(6).lower()
            ok = by in pinners and piece_is(board, m.group(4), m.group(5), by)
        else:
            ok = bool(pinners)
        result.claim("pin", ok, text, "" if ok else f"pinned to its king by {sorted(pinners) or 'nothing'}")
    loose = []
    for m in RE_LOOSE.finditer(sentence):
        head = RE_LOOSE_HEAD.search(sentence[: m.start()])
        items = list(RE_LOOSE_ITEM.finditer(head.group(0))) if head else []
        for item in items:
            loose += [(item.group(1), item.group(2), sq, m, False) for sq in squares(item.group(3))]
        loose += [(m.group(1), m.group(2), sq, m, True) for sq in squares(m.group(3))]
    for color, piece_word, square, m, last in loose:
        state = " ".join(m.group(4).lower().split())
        text = f"{named(color, piece_word, square)} is {state}"
        if not piece_is(board, color, piece_word, square):
            result.claim("loose_piece", False, text, f"{square} holds {describe(board.pieces.get(square))}")
            continue
        if state in ("defended", "protected"):
            ok = board.defended(square)
        elif state in ("undefended", "unprotected", "unguarded", "not defended", "not protected"):
            ok = not board.defended(square)
        else:
            ok = board.hanging(square)
        attacked = board.attacked(square, other(board.pieces[square][0]))
        reason = "" if ok else f"defended: {board.defended(square)}, attacked: {attacked}"
        result.claim("loose_piece", ok, text, reason)
        if last and m.group(7):  # "(attacked by the black queen on a2)"
            by = (m.group(5), m.group(6), m.group(7).lower())
            relation(board, "attack", "attacks", by, (color, piece_word, square), result)


def line_token(text):
    """A move token in a stated line, as `resolve` reads it; None if it is not one."""
    text = MOVE_NUMBER.sub("", text.strip().rstrip(".,;"))
    if not text:
        return None
    if UCI_TOKEN.fullmatch(text):
        return {"kind": "uci", "uci": text, "suffix": None}
    m = LINE_MOVE.fullmatch(text)
    if not m:
        return None
    if m.group(1):
        return {"kind": "castle", "short": m.group(1).count("-") == 1, "suffix": m.group(8)}
    return {
        "kind": "san",
        "piece": m.group(2) or "P",
        "file": m.group(3),
        "rank": m.group(4),
        "capture": bool(m.group(5)),
        "dest": m.group(6),
        "promo": m.group(7),
        "suffix": m.group(8),
    }


def bare(text):
    return MOVE_NUMBER.sub("", text.strip().rstrip(".,;")).rstrip("+#!?")


def check_line(board, text, result):
    """One `line_legal` claim. Returns [(move text, board after it)] when the line holds, else None."""
    plies, current, reason = [], board, ""
    for word in text.split():
        if not MOVE_NUMBER.sub("", word.strip(".")):
            continue  # a bare move number such as "12." or "12..."
        token = line_token(word)
        if token is None:
            reason = f"{word!r} is not a move"
            break
        if token["kind"] == "uci":
            candidates = [token["uci"]] if token["uci"] in current.legal_moves() else []
        else:
            candidates = resolve(current, current.legal_moves(), token)
        if len(candidates) != 1:
            reason = f"{word} is {'ambiguous' if candidates else 'not legal'} at move {len(plies) + 1}"
            break
        mv = candidates[0]
        if token.get("capture") and not current.is_capture(mv):
            reason = f"{word} captures nothing"
            break
        nxt = current.after(mv)
        if token.get("suffix") and not nxt.in_check():
            reason = f"{word} does not give check"
            break
        if token.get("suffix") == "#" and not nxt.is_mate():
            reason = f"{word} is not mate"
            break
        plies.append((bare(word), nxt))
        current = nxt
    ok = not reason and bool(plies)
    result.claim("line_legal", ok, text, reason or ("" if plies else "no moves"))
    return plies if ok else None


def check_on(board, text, result, label, root=None):
    """Position claims about a line's board; failures are labelled with where they were checked.
    `root` is the position the line starts from, for trade claims."""
    before = len(result.failures)
    check_squares(board, text, result)
    check_material(board, text, result)
    check_relations(board, text, result)
    check_trades(root, board, text, result)
    for failure in result.failures[before:]:
        failure["claim"] = f"{label}: {failure['claim']}"


def check_sentence(board, legal_moves, sentence, move, result):
    check_squares(board, sentence, result)
    check_material(board, sentence, result)
    check_trades(None, board, sentence, result)
    hypothetical = bool(RE_HYPOTHETICAL.search(sentence))
    if hypothetical:
        if RE_RELATION.search(sentence) or RE_PIN.search(sentence) or RE_LOOSE.search(sentence):
            result.skip("later_ply_or_hypothetical")
    else:
        check_relations(board, sentence, result)
    for m in RE_CAPTURE.finditer(sentence):
        if hypothetical:
            result.skip("later_ply_or_hypothetical")
            continue
        check_capture(board, m, result)
    tokens = move_tokens(sentence)
    check_phrase = RE_CHECK_PHRASE.search(sentence)
    named_moves = []
    for _, text, token in tokens:
        if hypothetical:
            result.skip("later_ply_or_hypothetical")
            continue
        candidates = resolve(board, legal_moves, token)
        result.claim("move_legal", bool(candidates), text, "" if candidates else "no legal move matches")
        if not candidates:
            if token.get("capture") or token.get("suffix"):
                result.skip("move_not_legal")
            continue
        named_moves.append(candidates[0])
        if token.get("capture"):
            ok = all(board.is_capture(c) for c in candidates)
            result.claim("move_capture", ok, text, "" if ok else "the move captures nothing")
        if token.get("suffix"):
            ok = all(board.gives_check(c) for c in candidates)
            result.claim("move_check", ok, text, "" if ok else "the move does not give check")
            if token["suffix"] == "#":
                result.skip("mate_not_verified")
    if check_phrase and not hypothetical and not any(t.get("suffix") for _, _, t in tokens):
        subject = named_moves[0] if named_moves else move
        if subject and subject in legal_moves:
            ok = board.gives_check(subject)
            result.claim(
                "move_check", ok, f"{subject}: {check_phrase.group(0)}", "" if ok else "the move does not give check"
            )
        else:
            result.skip("check_without_named_move")


def check_capture(board, m, result):
    """An RE_CAPTURE match, said of `board` before the capture: the target is there and is the opponent's."""
    piece_word, square = m.group(1).lower(), m.group(2).lower()
    have = board.pieces.get(square)
    ok = have is not None and have[1] == PIECE_NAMES[piece_word] and have[0] != board.turn
    result.claim("capture_target", ok, m.group(0), "" if ok else f"{square} holds {describe(have)}")


def check_move_subject(board, legal, sentence, m, move, result):
    """ "<move> is best: <clause>." Returns the move's UCI when the sentence was checked this way.

    The move itself is checked on the current board (legal, captures, check). In the clause,
    "takes the ... on <square>" and "with check" are said of the board before the move; the rest
    ("it attacks ...", "the ... on <square> is hanging") of the board after it, with "it" read as
    the moved piece."""
    token = line_token(m.group(1))
    candidates = resolve(board, legal, token) if token else []
    if len(candidates) != 1:
        return None
    mv = candidates[0]
    if m.group(2) is None:  # "h3 is best." names the move's line but says nothing after the move
        check_sentence(board, legal, sentence, move, result)
        return mv
    check_sentence(board, legal, m.group(1), move, result)
    clause = m.group(2)
    for c in RE_CAPTURE.finditer(clause):
        check_capture(board, c, result)
    if (phrase := RE_CHECK_PHRASE.search(clause)) and not token.get("suffix"):
        ok = board.gives_check(mv)
        result.claim("move_check", ok, f"{mv}: {phrase.group(0)}", "" if ok else "the move does not give check")
    after = board.after(mv)
    check_purposes(board, after, mv, clause, result)
    mover = after.pieces[mv[2:4]]
    name = f"the {'white' if mover[0] == 'w' else 'black'} {describe(mover).split()[-1]} on {mv[2:4]} "
    # Each "it ..." or "and attacks ..." starts a clause about the moved piece; the comma ends the last one's targets.
    rest = RE_IT.sub(lambda _: ", " + name, RE_CHECK_PHRASE.sub(" ", RE_CAPTURE.sub(" ", clause)))
    check_on(after, rest, result, f"after {m.group(1)}", root=board)
    return mv


def after_moves(lines, current, sans):
    """(line, board) after the moves `sans`, played in a row in a stated line: the line the text
    is about first, then the latest stated line that has them; None if none does."""
    for ln in ([current] if current else []) + list(reversed(lines)):
        names = [san for san, _ in ln]
        for i in range(len(names) - len(sans) + 1):
            if names[i : i + len(sans)] == sans:
                return ln, ln[i + len(sans) - 1][1]
    return None


def check_explanation(fen, legal_moves, text, move=None):
    """Check one explanation. `move` is the model's committed move, used only to
    attribute a "gives check" sentence that names no move. Returns a plain dict.

    Stated lines ("Line: ..." sentences and engine panel rows such as "+0.5 Bb5 Bd7 ...") are
    checked for legality and kept; "After X, ..." (or "After X Y Z, ...", the moves in a row) is
    checked on the board after them in the line the text is about, else the latest stated line
    that has them; "..., and after X, ..." inside a sentence is read the same way; "At the end of
    the line, ..." on the end of the line last used."""
    board = Board(fen)
    legal = set(legal_moves)
    result = Result()
    lines = []  # each [(move text, board after it)], for the stated lines that held
    current = None  # the line the last anchored sentence used
    for sentence in (part for whole in split_sentences(text or "") for part in RE_THEN.split(whole)):
        if (m := RE_LINE.match(sentence)) or (m := RE_PANEL.match(sentence)):
            stated = check_line(board, m.group(m.lastindex), result)
            if stated:
                lines.append(stated)
            current = stated
            continue
        if m := RE_AFTER.match(sentence):
            sans = [bare(t) for t in m.group(1).split() if not RE_MOVE_NUMBER_ONLY.match(t)]
            found = after_moves(lines, current, [s for s in sans if s])
            if found is not None:
                current = found[0]
                check_on(found[1], sentence[m.end() :], result, f"after {m.group(1)}", root=board)
                continue
        if current and (m := RE_LINE_END.match(sentence)):
            check_on(current[-1][1], sentence[m.end() :], result, "end of line", root=board)
            continue
        if (m := RE_MOVE_SUBJECT.match(sentence)) and check_move_subject(board, legal, sentence, m, move, result):
            san = bare(m.group(1))
            current = next((ln for ln in reversed(lines) if ln and ln[0][0] == san), current)
            continue
        check_sentence(board, legal, sentence, move, result)
    return result.as_dict()


def aggregate(per_row):
    """Sum per-explanation results into the scorecard axis. Counts only; no composite.

    `per_row` holds one result dict per requested row, or None where the model gave no
    explanation (counted as `missing`, never dropped from the denominator)."""
    n = len(per_row)
    types = {t: {"checkable": 0, "failed": 0} for t in CLAIM_TYPES}
    unchecked = dict.fromkeys(UNCHECKED_REASONS, 0)
    with_failure = without_claims = missing = 0
    for result in per_row:
        if result is None:
            missing += 1
            continue
        for kind in CLAIM_TYPES:
            for field in ("checkable", "failed"):
                types[kind][field] += result["claim_types"][kind][field]
        for reason in UNCHECKED_REASONS:
            unchecked[reason] += result["unchecked"][reason]
        with_failure += result["failed_total"] > 0
        without_claims += result["checkable_total"] == 0
    return {
        "status": "scored",
        "n": n,
        "explanations_missing": missing,
        "explanations_with_a_failed_claim": with_failure,
        "explanations_without_checkable_claims": without_claims,
        "claim_types": types,
        "unchecked_claims": unchecked,
        "checkable_total": sum(v["checkable"] for v in types.values()),
        "failed_total": sum(v["failed"] for v in types.values()),
        "note": "counts only; no composite. An explanation with no checkable claim is not a true one.",
    }
