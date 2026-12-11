"""Deterministically convert a knightlm-lichess-v2 corpus into BLUT SFT rows.

    python3 -m knightlm_blut.materialize --corpus CORPUS --out DIR [--rows completion|segments|head|board]

Writes DIR/dataset.jsonl (every train shard converted, in manifest order, one
{"prompt","completion"} object per line) and DIR/receipt.json (per-shard source
and converted hashes plus the hashes that pin the prompt and this converter).

The prompt is `model.prompt.user_text(packet)` verbatim, the same function the
model is served with; the completion is the played UCI move. A reasoning corpus
(`knightlm-lichess-v2-reasoning-v1`) is rendered by `model.corpus.render` instead:
`model.prompt.play_text(packet)` and one `submit_move` call carrying the row's
reasoning and the played move. Nothing here re-implements prompt text. The corpus is audited first (`python3 -m
model.corpus.pipeline audit CORPUS`) and a failed audit refuses the conversion.

`--rows` picks what a row holds, for the trainer that reads it: `completion` (the default) is the two fields above;
`segments` adds the loss spans of a row that has them (reasoning v2, variant b: a tool's result is read, not trained);
`head` is the corpus row's own fields the move head trains on (HEAD_FIELDS), whose prompts model.policy_head.joint
renders; `board` is what `model.encoder.rows` converts a rules-QA or reasoning row to for a board-encoder arm
(`--prompt-kind play-enc`, T4, or `play-enc-cgt`, T5, which needs `--knightlm`, the compiler binary). `--limit` keeps
the first N train rows.

Re-running on an existing DIR re-hashes dataset.jsonl against the receipt and
the inputs it was built from; a match is reused untouched, anything else is
rebuilt from the audited corpus and replaced atomically.
"""

import argparse
import json
import os
import subprocess
import sys
from pathlib import Path

from knightlm_blut.common import repo_root, sha256_bytes, sha256_file

RECEIPT_FORMAT = "knightlm-blut-materialized-v1"
CORPUS_FORMAT = "knightlm-lichess-v2"
REASONING_FORMAT = "knightlm-lichess-v2-reasoning-v1"
S0_FORMATS = ("knightlm-s0-rules-qa-v1", "knightlm-s0-rules-qa-v2")
REASONING_V2_FORMAT = "knightlm-lichess-v2-reasoning-v2"  # rows carry their own audited prompt and completion
ROWS = ("completion", "segments", "head", "board")
# What model.policy_head.joint.views reads of a corpus row: the first two always, the rest when the row has them.
HEAD_FIELDS = ("packet", "target", "reasoning", "completion", "segments")
DATASET = "dataset.jsonl"
RECEIPT = "receipt.json"
# Receipt entries absent for the defaults: a receipt that has one answers only a request that names it.
OPTIONAL_PINS = ("rows_kind", "limit", "compiler_sha256", "board_rows_sha256")


class MaterializeError(ValueError):
    """The corpus failed the audit or does not match its manifest."""


def _prompt_module(root):
    sys.path.insert(0, str(root))
    try:
        from model import prompt
    finally:
        sys.path.remove(str(root))
    return prompt


def _render_module(root):
    sys.path.insert(0, str(root))
    try:
        from model.corpus import render
    finally:
        sys.path.remove(str(root))
    return render


def _board_rows_module(root):
    sys.path.insert(0, str(root))
    try:
        from model.encoder import rows
    finally:
        sys.path.remove(str(root))
    return rows


def convert_row(row, prompt_module, render_module=None, kind="play"):
    """One corpus row -> one SFT row. The only place the prompt is built.

    `kind` is the play prompt kind of a reasoning row (`play` = T0; `play-cgt*` T2; `play-t1`,
    `play-t3*` T1/T3). An S0 row carries its own prompt, so `kind` does not apply to it."""
    if "qa" in row:  # S0 rules QA: the row carries its prompt and completion, audited against model.prompt
        return {"prompt": row["prompt"], "completion": row["completion"]}
    if row.get("variant") in ("a", "b") and "completion" in row and "prompt" in row:  # reasoning v2
        return {"prompt": row["prompt"], "completion": row["completion"]}
    if "reasoning" in row:
        if render_module is None:
            raise MaterializeError("a reasoning row needs model.corpus.render")
        return render_module.render_play(row["packet"], row["reasoning"], row["target"], kind)
    return {"prompt": prompt_module.user_text(row["packet"]), "completion": row["target"]}


def rows_record(row, prompt_module, render_module=None, kind="play", rows="completion"):
    """One corpus row -> one record of the `rows` kind (see the module docstring)."""
    if rows == "head":
        return {"packet": row["packet"], "target": row["target"], **{k: row[k] for k in HEAD_FIELDS[2:] if k in row}}
    record = convert_row(row, prompt_module, render_module, kind)
    if rows == "segments" and row.get("segments"):  # the audit checked that they spell the completion
        record["segments"] = row["segments"]
    return record


def encode_row(record):
    return (json.dumps(record, ensure_ascii=False, separators=(",", ":")) + "\n").encode("utf-8")


def run_audit(corpus, root):
    result = subprocess.run(
        [sys.executable, "-m", "model.corpus.pipeline", "audit", str(corpus)],
        cwd=root,
        capture_output=True,
        text=True,
    )
    if result.returncode != 0:
        raise MaterializeError(f"corpus audit failed for {corpus}: {(result.stderr or result.stdout).strip()}")
    return result.stdout.strip()


def pins(corpus, root, kind="play", rows="completion", limit=None, binary=None):
    """Hashes that decide whether an existing materialization is still valid."""
    found = {
        "corpus_manifest_sha256": sha256_file(Path(corpus) / "manifest.json"),
        "prompt_py_sha256": sha256_file(root / "model" / "prompt.py"),
        "materializer_sha256": sha256_file(Path(__file__)),
    }
    if kind != "play":
        found["prompt_kind"] = kind
    if rows != "completion":
        found["rows_kind"] = rows
    if limit is not None:
        found["limit"] = limit
    if rows == "board":
        encoder = root / "model" / "encoder"
        found["board_rows_sha256"] = sha256_bytes(
            b"".join((encoder / n).read_bytes() for n in ("rows.py", "planes.py"))
        )
    if binary:
        found["compiler_sha256"] = sha256_file(binary)
    if json.loads((Path(corpus) / "manifest.json").read_text()).get("format") == REASONING_FORMAT:
        found["render_py_sha256"] = sha256_file(root / "model" / "corpus" / "render.py")
    if json.loads((Path(corpus) / "manifest.json").read_text()).get("format") in S0_FORMATS:
        found["s0_py_sha256"] = sha256_file(root / "model" / "corpus" / "s0.py")
    if json.loads((Path(corpus) / "manifest.json").read_text()).get("format") == REASONING_V2_FORMAT:
        found["reasoning2_py_sha256"] = sha256_file(root / "model" / "corpus" / "reasoning2.py")
    return found


def existing_receipt(out, expected):
    """The receipt in `out` if dataset.jsonl still matches it and the pins, else None."""
    receipt_path, data_path = out / RECEIPT, out / DATASET
    if not (receipt_path.is_file() and data_path.is_file()):
        return None
    try:
        receipt = json.loads(receipt_path.read_text())
    except ValueError:
        return None
    if receipt.get("format") != RECEIPT_FORMAT:
        return None
    if any(receipt.get(key) != value for key, value in expected.items()):
        return None
    if any(receipt.get(key) != expected.get(key) for key in OPTIONAL_PINS):
        return None
    if receipt.get("dataset_sha256") != sha256_file(data_path):
        return None
    return receipt


def build(corpus, out, root, prompt_module, kind="play", rows_kind="completion", limit=None, binary=None):
    manifest = json.loads((corpus / "manifest.json").read_text())
    if manifest.get("format") not in (CORPUS_FORMAT, REASONING_FORMAT, REASONING_V2_FORMAT, *S0_FORMATS):
        raise MaterializeError(f"unsupported corpus format {manifest.get('format')!r}")
    render_module = _render_module(root) if manifest["format"] == REASONING_FORMAT else None
    if rows_kind == "board":
        board_rows = _board_rows_module(root)

        def convert(row):
            return board_rows.convert_row(row, kind, binary)
    else:

        def convert(row):
            return rows_record(row, prompt_module, render_module, kind, rows_kind)

    wanted = manifest["shards"]["train"]["games"]
    if limit is not None:
        wanted = min(wanted, limit)
    out.mkdir(parents=True, exist_ok=True)
    tmp = out / (DATASET + ".tmp")
    shards, total = [], 0
    with tmp.open("wb") as sink:
        for entry in manifest["shards"]["train"]["files"]:
            if total == wanted:
                break
            source = (corpus / entry["file"]).read_bytes()
            if sha256_bytes(source) != entry["sha256"]:
                raise MaterializeError(f"{entry['file']} changed since the audit")
            lines = source.splitlines()
            if len(lines) != entry["games"]:
                raise MaterializeError(f"{entry['file']} row count differs from the manifest")
            converted = [encode_row(convert(json.loads(line))) for line in lines[: wanted - total]]
            rows = len(converted)
            blob = b"".join(converted)
            sink.write(blob)
            total += rows
            shards.append(
                {
                    "source_file": entry["file"],
                    "source_sha256": entry["sha256"],
                    "rows": rows,
                    "converted_sha256": sha256_bytes(blob),
                }
            )
        sink.flush()
        os.fsync(sink.fileno())
    if total != wanted:
        raise MaterializeError("train row total differs from the manifest")
    os.replace(tmp, out / DATASET)
    return shards, total


def materialize(corpus, out, root=None, kind="play", rows="completion", limit=None, binary=None):
    """Audit, convert and write the receipt; returns the receipt. Reuses a valid result."""
    if (rows == "board") != kind.startswith("play-enc"):
        raise MaterializeError(f"--rows {rows} and --prompt-kind {kind} do not go together: board rows are play-enc*")
    if limit is not None and limit < 1:
        raise MaterializeError("--limit must be at least 1")
    if kind == "play-enc-cgt" and binary is None:
        raise MaterializeError("--prompt-kind play-enc-cgt needs --knightlm, the compiler binary")
    root = Path(root) if root else repo_root()
    corpus, out = Path(corpus).resolve(), Path(out)
    audit_note = run_audit(corpus, root)
    expected = pins(corpus, root, kind, rows, limit, binary)
    reused = existing_receipt(out, expected)
    if reused is not None:
        return {**reused, "reused": True}
    prompt_module = _prompt_module(root)
    shards, total = build(corpus, out, root, prompt_module, kind, rows, limit, binary)
    receipt = {
        "format": RECEIPT_FORMAT,
        "corpus_dir": str(corpus),
        "corpus_audit": audit_note,
        **expected,
        "instruction": prompt_module.PLAY_INSTRUCTION
        if ("render_py_sha256" in expected or "s0_py_sha256" in expected)
        else prompt_module.INSTRUCTION,
        "dataset_sha256": sha256_file(out / DATASET),
        "rows": total,
        "shards": shards,
    }
    (out / RECEIPT).write_text(json.dumps(receipt, indent=2) + "\n")
    return {**receipt, "reused": False}


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    parser.add_argument("--corpus", type=Path, required=True)
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument(
        "--prompt-kind",
        default="play",
        help="play prompt kind of a reasoning corpus (play, play-cgt, play-cgt-full, play-t1, play-t3, play-t3-full), "
        "or of board rows (play-enc, play-enc-cgt)",
    )
    parser.add_argument("--rows", choices=ROWS, default="completion", help="what a converted row holds")
    parser.add_argument("--limit", type=int, help="convert only the first N train rows")
    parser.add_argument("--knightlm", type=Path, help="the compiler binary (play-enc-cgt)")
    parser.add_argument("--expect-manifest-sha256", help="refuse unless the corpus manifest has this sha256")
    args = parser.parse_args(argv)
    try:
        if args.expect_manifest_sha256:
            actual = sha256_file(args.corpus / "manifest.json")
            if actual != args.expect_manifest_sha256:
                raise MaterializeError(f"corpus manifest sha256 {actual} != expected {args.expect_manifest_sha256}")
        receipt = materialize(
            args.corpus, args.out, kind=args.prompt_kind, rows=args.rows, limit=args.limit, binary=args.knightlm
        )
    except (MaterializeError, OSError, KeyError, ValueError) as error:
        print(f"materialize refused: {error}", file=sys.stderr)
        return 1
    print(
        json.dumps(
            {
                "rows": receipt["rows"],
                "dataset_sha256": receipt["dataset_sha256"],
                "reused": receipt["reused"],
                "receipt": str(args.out / RECEIPT),
            }
        )
    )
    return 0


if __name__ == "__main__":
    sys.exit(main())
