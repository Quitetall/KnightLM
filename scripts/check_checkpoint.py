#!/usr/bin/env python3
"""The checkpoint contract: does a served KnightLM checkpoint speak the seam the app needs?

It checks the wire, not the strength. A weak model passes; a server that answers in the wrong
shape, plays an illegal move without saying so, or sends no chat text fails.

    python3 scripts/check_checkpoint.py --fake                      # the fake predictor (CI, no model)
    python3 scripts/check_checkpoint.py --url http://127.0.0.1:8000 # a server that is already running
    python3 scripts/check_checkpoint.py --base-dir B --adapter-dir A [--head-dir H]   # start the real one

What is checked (every line is printed; exit 1 if any fails):
  health     /v1/health answers ok and says it has no engine access
  manifest   /v1/manifest carries a manifest_hash and the packet format version
  models     /v1/models lists a model (the OpenAI-compatible route the app can point at)
  play       /v1/play: either a LEGAL move with a code/path, or an explicit refusal record
  move       /v1/move: the same legality rule
  chat       /v1/chat/completions coach turn: a well-formed answer. Empty text is reported as "no chat"
             (a capability the checkpoint lacks, not a broken server: Run 1 was never trained to coach);
             `--require-chat` turns it into a failure. Engine words in the text always fail.
  play-call  /v1/chat/completions play turn: a submit_move tool call whose move is legal, or an explicit refusal
"""

import argparse
import json
import socket
import subprocess
import sys
import time
import urllib.error
import urllib.request
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
START = "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1"
LEGAL = [
    "a2a3",
    "a2a4",
    "b2b3",
    "b2b4",
    "c2c3",
    "c2c4",
    "d2d3",
    "d2d4",
    "e2e3",
    "e2e4",
    "f2f3",
    "f2f4",
    "g2g3",
    "g2g4",
    "h2h3",
    "h2h4",
    "b1a3",
    "b1c3",
    "g1f3",
    "g1h3",
]
PACKET = {
    "schema_version": 1,
    "ruleset": "standard-untimed-v1",
    "fen": START,
    "legal_moves": LEGAL,
    "history_complete": True,
    "facts": {"repetition_count": 1, "in_check": False},
}
ENGINE_WORDS = ("stockfish", "centipawn", "engine says")


def call(base, path, body=None, timeout=300):
    data = None if body is None else json.dumps(body).encode()
    request = urllib.request.Request(base + path, data=data, headers={"content-type": "application/json"})
    try:
        with urllib.request.urlopen(request, timeout=timeout) as response:
            return response.status, json.loads(response.read() or b"null")
    except urllib.error.HTTPError as error:
        try:
            return error.code, json.loads(error.read() or b"null")
        except ValueError:
            return error.code, None


def checks(base, require_chat=False):
    """Yield (name, ok, detail)."""
    status, health = call(base, "/v1/health")
    yield (
        "health",
        status == 200 and health.get("status") == "ok" and health.get("engine_access") is False,
        f"{status} {health}",
    )

    status, manifest = call(base, "/v1/manifest")
    ok = status == 200 and bool(manifest.get("manifest_hash")) and manifest.get("packet_format_version") == 1
    yield "manifest", ok, f"{status} hash={str(manifest and manifest.get('manifest_hash'))[:12]}"

    status, models = call(base, "/v1/models")
    yield "models", status == 200 and bool(models.get("data")), f"{status}"

    body = {"packet": PACKET, "packet_format_version": 1}
    status, play = call(base, "/v1/play", body)
    if status == 200:
        ok = play.get("move") in LEGAL and play.get("legal") is True and bool(play.get("code"))
        yield "play", ok, f"200 move={play.get('move')} code={play.get('code')} path={play.get('path')}"
    else:  # a refusal is an honest answer, a hang or a 500 is not
        yield "play", status == 502, f"{status} (an explicit refusal)" if status == 502 else f"{status} {play}"
    status, move = call(base, "/v1/move", body)
    if status == 200:
        yield "move", move.get("move") in LEGAL and bool(move.get("manifest_hash")), f"200 move={move.get('move')}"
    else:
        yield "move", status == 502, f"{status}"

    coach_body = {
        "model": "knightlm",
        "temperature": 0.0,
        "stream": False,
        "messages": [
            {"role": "user", "content": "Why is e4 a good first move?"},
            {"role": "user", "content": json.dumps(PACKET)},
        ],
        "knightlm": {"turn": "coach", "mode": "raw"},
    }
    status, chat = call(base, "/v1/chat/completions", coach_body)
    if status == 200:
        message = chat["choices"][0]["message"]
        text = (message.get("content") or "").strip()
        clean = not any(w in text.lower() for w in ENGINE_WORDS)
        shaped = clean and "coach" in chat.get("knightlm", {})
        yield (
            "chat",
            shaped and (bool(text) or not require_chat),
            f"200 {len(text)} chars" + ("" if text else " (NO CHAT: empty reply)"),
        )
    else:
        yield "chat", False, f"{status} {chat}"

    play_body = {
        "model": "knightlm",
        "temperature": 0.0,
        "stream": False,
        "messages": [{"role": "user", "content": json.dumps(PACKET)}],
    }
    status, chat = call(base, "/v1/chat/completions", play_body)
    if status == 200:
        calls = chat["choices"][0]["message"].get("tool_calls") or []
        move = json.loads(calls[0]["function"]["arguments"]).get("move") if calls else None
        yield "play-call", move in LEGAL, f"200 move={move}"
    else:
        yield "play-call", status == 502, f"{status}"


def free_port():
    with socket.socket() as s:
        s.bind(("127.0.0.1", 0))
        return s.getsockname()[1]


def main(argv=None):
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    group = ap.add_mutually_exclusive_group()
    group.add_argument("--url")
    group.add_argument("--fake", action="store_true", help="start model.serve.fake_server (no model needed)")
    ap.add_argument("--base-dir", type=Path)
    ap.add_argument("--adapter-dir", type=Path)
    ap.add_argument("--head-dir", type=Path)
    ap.add_argument("--require-chat", action="store_true", help="an empty coach reply is a failure")
    ap.add_argument("--python", default=sys.executable, help="interpreter for the server it starts")
    ap.add_argument("--wait", type=int, default=600, help="seconds to wait for a started server")
    args = ap.parse_args(argv)

    proc = None
    if args.url:
        base = args.url.rstrip("/")
    elif args.fake or args.base_dir:
        port = free_port()
        if args.fake:
            cmd = [args.python, "-m", "model.serve.fake_server", "--port", str(port)]
        else:
            cmd = [
                args.python,
                "-m",
                "model.serve.server",
                "--base-dir",
                str(args.base_dir),
                "--port",
                str(port),
                "--prompt",
                "play",
            ]
            if args.adapter_dir:
                cmd += ["--adapter-dir", str(args.adapter_dir)]
            if args.head_dir:
                cmd += ["--head-dir", str(args.head_dir)]
        proc = subprocess.Popen(cmd, cwd=ROOT, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        base = f"http://127.0.0.1:{port}"
        deadline = time.time() + args.wait
        while time.time() < deadline:
            if proc.poll() is not None:
                raise SystemExit(f"the server exited with {proc.returncode} before it answered")
            try:
                if call(base, "/v1/health", timeout=2)[0] == 200:
                    break
            except OSError:
                time.sleep(1)
        else:
            proc.kill()
            raise SystemExit("the server did not answer in time")
    else:
        ap.error("give --url, --fake or --base-dir")

    failed = 0
    try:
        for name, ok, detail in checks(base, args.require_chat):
            print(f"{'ok  ' if ok else 'FAIL'} {name:<10} {detail}")
            failed += not ok
    finally:
        if proc:
            proc.terminate()
            proc.wait(timeout=30)
    print("contract: PASS" if not failed else f"contract: FAIL ({failed})")
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main())
