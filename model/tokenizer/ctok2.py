"""The ctok/2 vocabulary and its position rows: ctok/1 plus win-chance and unknown-clock tokens.

ctok/2 keeps every ctok/1 token at its ctok/1 id. It takes three new sections from the front of
the ctok/1 reserved range, then pads the reserved range back to at least `vocab.RESERVED_MIN`
tokens so the total stays a multiple of 64:

    clock       <hm:?> <fm:?>                 the halfmove clock and fullmove number are unknown
                                              (Lichess evaluations carry no clocks)
    winchance   <wc:00> .. <wc:63>            the side to move's chance of winning, in 64 equal steps

A position row is the T1 board sequence without the move list, then the targets:

    <pos> <side:w|b> <cr:..>+ ep (<hm:N> | <hm:?>) (digit+ | <fm:?>) <rep:?> <board> p0..p63 </pos>  <wc:NN> <m:uci>

The `line` target is Stockfish's best line instead, ending in its verdict: `<m:uci> <m:uci>* <wc:NN>`.

Only ctok/1 tokens appear in the board part when the clocks are known, so a ctok/1 board and a
ctok/2 board with known clocks are the same ids. docs/tokenizer.md has the full spec.
"""

import hashlib
import json

from model.tokenizer import vocab

SPEC_VERSION = "ctok/2"
MANIFEST_FORMAT = "ctok-manifest/1"
WC_STEPS = 64
CLOCK_TOKENS = ["<hm:?>", "<fm:?>"]
WC_TOKENS = [f"<wc:{i:02d}>" for i in range(WC_STEPS)]
MAX_LINE = 12  # moves of a `line` target, as many as the stage 2 shards keep
TARGETS = ("wc", "move", "line")


def _build():
    reserved_start = vocab.RANGES["reserved"][0]
    tokens = list(vocab.TOKENS[:reserved_start])
    ranges = {name: span for name, span in vocab.RANGES.items() if name != "reserved"}

    def section(name, items):
        start = len(tokens)
        tokens.extend(items)
        ranges[name] = (start, len(tokens))

    section("clock", CLOCK_TOKENS)
    section("winchance", WC_TOKENS)
    pad = -(len(tokens) + vocab.RESERVED_MIN) % 64
    section("reserved", [f"<reserved:{i:03d}>" for i in range(vocab.RESERVED_MIN + pad)])
    return tokens, ranges


TOKENS, RANGES = _build()
SIZE = len(TOKENS)
ID = {t: i for i, t in enumerate(TOKENS)}
assert len(ID) == SIZE and SIZE % 64 == 0
assert TOKENS[: RANGES["move"][1]] == vocab.TOKENS[: vocab.RANGES["move"][1]]

POS, END, BOARD, DASH = ID["<pos>"], ID["</pos>"], ID["<board>"], ID["<dash>"]
HM_UNKNOWN, FM_UNKNOWN, REP_UNKNOWN = ID["<hm:?>"], ID["<fm:?>"], ID["<rep:?>"]
WC_FIRST = RANGES["winchance"][0]
MOVE_FIRST, MOVE_END = RANGES["move"]


def vocab_sha256():
    return hashlib.sha256("\n".join(TOKENS).encode("utf-8")).hexdigest()


def manifest():
    return {
        "format": MANIFEST_FORMAT,
        "spec_version": SPEC_VERSION,
        "cgt_version": vocab.CGT_VERSION,
        "rules_revision": vocab.RULES_REVISION,
        "vocab_size": SIZE,
        "vocab_sha256": vocab_sha256(),
        "ranges": {name: {"start": a, "end": b} for name, (a, b) in RANGES.items()},
    }


def manifest_json():
    return json.dumps(manifest(), indent=2, sort_keys=True) + "\n"


class EncodeError(ValueError):
    pass


def _board_tokens(placement):
    out = []
    for rank in placement.split("/"):
        start = len(out)
        for ch in rank:
            if ch in "12345678":
                out.extend([ID["<pc:.>"]] * int(ch))
            elif ch in vocab.PIECES:
                out.append(ID[f"<pc:{ch}>"])
            else:
                raise EncodeError(f"bad piece {ch!r}")
        if len(out) - start != 8:
            raise EncodeError(f"rank {rank!r} must have eight squares")
    if len(out) != 64 or placement.count("/") != 7:
        raise EncodeError(f"board has {len(out)} squares")
    return out


def encode_position(fen):
    """Local ctok/2 ids of a FEN's board row. Four fields (clocks unknown) or six (clocks exact)."""
    fields = fen.split()
    if len(fields) not in (4, 6):
        raise EncodeError(f"a FEN has 4 or 6 fields, got {len(fields)}")
    placement, side, castling, ep = fields[:4]
    if side not in ("w", "b"):
        raise EncodeError(f"bad side {side!r}")
    ids = [POS, ID[f"<side:{side}>"]]
    if castling == "-":
        ids.append(ID["<cr:none>"])
    else:
        if (
            len(set(castling)) != len(castling)
            or any(c not in vocab.CASTLE_RIGHTS for c in castling)
            or list(castling) != sorted(castling, key=vocab.CASTLE_RIGHTS.index)
        ):
            raise EncodeError(f"bad castling {castling!r}")
        ids.extend(ID[f"<cr:{c}>"] for c in castling)
    if ep == "-":
        ids.append(DASH)
    elif ep in vocab.SQUARES and ep[1] == ("6" if side == "w" else "3"):
        ids.append(ID[f"<sq:{ep}>"])
    else:
        raise EncodeError(f"bad en passant {ep!r}")
    if len(fields) == 6:
        halfmove, fullmove = fields[4], fields[5]
        if not halfmove.isdigit() or int(halfmove) > vocab.MAX_HALFMOVE:
            raise EncodeError(f"bad halfmove clock {halfmove!r}")
        if not fullmove.isdigit() or fullmove.startswith("0") or len(fullmove) > 5:
            raise EncodeError(f"bad fullmove number {fullmove!r}")
        ids.append(ID[f"<hm:{int(halfmove)}>"])
        ids.extend(ID[f"<d:{d}>"] for d in fullmove)
    else:
        ids += [HM_UNKNOWN, FM_UNKNOWN]
    ids += [REP_UNKNOWN, BOARD, *_board_tokens(placement), END]
    return ids


def decode_position(ids):
    """The FEN (4 fields when the clocks are unknown, else 6) of `encode_position`'s output."""
    tokens = [TOKENS[i] for i in ids]
    if tokens[0] != "<pos>" or tokens[-1] != "</pos>":
        raise EncodeError("not a position row")
    i = 1
    side = tokens[i][6]
    i += 1
    rights = []
    while tokens[i].startswith("<cr:"):
        rights.append(tokens[i][4:-1])
        i += 1
    castling = "-" if rights == ["none"] else "".join(rights)
    ep = "-" if tokens[i] == "<dash>" else tokens[i][4:-1]
    i += 1
    clocks = None
    if tokens[i] == "<hm:?>":
        i += 2
    else:
        halfmove = tokens[i][4:-1]
        i += 1
        digits = []
        while tokens[i].startswith("<d:"):
            digits.append(tokens[i][3:-1])
            i += 1
        clocks = f"{halfmove} {''.join(digits)}"
    if tokens[i] != "<rep:?>" or tokens[i + 1] != "<board>":
        raise EncodeError("expected <rep:?> <board>")
    squares = [t[4:-1] for t in tokens[i + 2 : i + 66]]
    rows = []
    for r in range(8):
        row, empty = "", 0
        for p in squares[r * 8 : r * 8 + 8]:
            if p == ".":
                empty += 1
            else:
                row += (str(empty) if empty else "") + p
                empty = 0
        rows.append(row + (str(empty) if empty else ""))
    fen = f"{'/'.join(rows)} {side} {castling} {ep}"
    return f"{fen} {clocks}" if clocks else fen


def wc_bucket(win_chance):
    """The `<wc:NN>` step of a win chance in [0, 1]."""
    if not 0.0 <= win_chance <= 1.0:
        raise EncodeError(f"win chance {win_chance} outside [0, 1]")
    return min(WC_STEPS - 1, int(win_chance * WC_STEPS))


def wc_token(win_chance):
    return WC_FIRST + wc_bucket(win_chance)


def wc_value(token_id):
    """The midpoint win chance a `<wc:NN>` id stands for."""
    return (token_id - WC_FIRST + 0.5) / WC_STEPS


def move_token(uci):
    token = ID.get(f"<m:{uci}>")
    if token is None:
        raise EncodeError(f"no move token for {uci!r}")
    return token


def is_move(token_id):
    return MOVE_FIRST <= token_id < MOVE_END


def move_of(token_id):
    return TOKENS[token_id][3:-1]


def line_tokens(record):
    """Stockfish's best line (at most `MAX_LINE` moves), then the win chance it leads to."""
    moves = record.get("line", "").split()[:MAX_LINE]
    if not moves or moves[0] != record["move"]:
        raise EncodeError("the line must start with the best move")
    return [move_token(m) for m in moves] + [wc_token(record["wc"])]


def encode_row(record, targets=("wc", "move")):
    """(input ids, target ids) for one stage 2 record (`fen`, `wc`, `move`, and `line` for the line target)."""
    out = []
    for target in targets:
        if target == "wc":
            out.append(wc_token(record["wc"]))
        elif target == "move":
            out.append(move_token(record["move"]))
        elif target == "line":
            out.extend(line_tokens(record))
        else:
            raise EncodeError(f"unknown target {target!r}")
    return encode_position(record["fen"]), out
