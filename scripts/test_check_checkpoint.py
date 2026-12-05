#!/usr/bin/env python3
"""check_checkpoint.py against stub servers: a good one passes, each wrong shape is named and fails."""

import json
import sys
import threading
import unittest
from http.server import BaseHTTPRequestHandler, HTTPServer
from pathlib import Path

sys.path.insert(0, str(Path(__file__).parent))
import check_checkpoint as cc  # noqa: E402

GOOD_TEXT = "Provisional: e2e4\nE4 claims the centre."


def answers(**broken):
    move = broken.get("move", "e2e4")
    chat_text = broken.get("chat_text", GOOD_TEXT)
    return {
        ("GET", "/v1/health"): (200, broken.get("health", {"status": "ok", "engine_access": False})),
        ("GET", "/v1/manifest"): (200, {"manifest_hash": "a" * 64, "packet_format_version": 1}),
        ("GET", "/v1/models"): (200, {"data": [{"id": "knightlm"}]}),
        ("POST", "/v1/play"): (200, {"move": move, "legal": broken.get("legal", True), "code": "ok", "path": "model"}),
        ("POST", "/v1/move"): (200, {"move": move, "manifest_hash": "a" * 64}),
        ("POST", "/v1/chat/completions"): None,  # decided per request
        "chat": chat_text,
        "move": move,
    }


def serve(table):
    class Handler(BaseHTTPRequestHandler):
        def log_message(self, *a):
            pass

        def reply(self, status, body):
            data = json.dumps(body).encode()
            self.send_response(status)
            self.send_header("content-length", str(len(data)))
            self.end_headers()
            self.wfile.write(data)

        def do_GET(self):
            self.reply(*table[("GET", self.path)])

        def do_POST(self):
            body = json.loads(self.rfile.read(int(self.headers["content-length"])))
            if self.path != "/v1/chat/completions":
                return self.reply(*table[("POST", self.path)])
            if body.get("knightlm", {}).get("turn") == "coach":
                return self.reply(
                    200, {"choices": [{"message": {"content": table["chat"]}}], "knightlm": {"coach": {}}}
                )
            call = {"function": {"name": "submit_move", "arguments": json.dumps({"move": table["move"]})}}
            self.reply(200, {"choices": [{"message": {"tool_calls": [call]}}]})

    server = HTTPServer(("127.0.0.1", 0), Handler)
    threading.Thread(target=server.serve_forever, daemon=True).start()
    return server


class Contract(unittest.TestCase):
    def run_checks(self, require_chat=False, **broken):
        server = serve(answers(**broken))
        self.addCleanup(server.shutdown)
        return {
            name: (ok, detail) for name, ok, detail in cc.checks(f"http://127.0.0.1:{server.server_port}", require_chat)
        }

    def test_a_good_server_passes_every_check(self):
        results = self.run_checks()
        self.assertEqual({n for n, (ok, _) in results.items() if not ok}, set(), results)
        self.assertEqual(set(results), {"health", "manifest", "models", "play", "move", "chat", "play-call"})

    def test_an_illegal_move_claimed_legal_fails_play_move_and_the_call(self):
        results = self.run_checks(move="a1a1")
        self.assertEqual({n for n, (ok, _) in results.items() if not ok}, {"play", "move", "play-call"})

    def test_engine_access_fails_health(self):
        self.assertFalse(self.run_checks(health={"status": "ok", "engine_access": True})["health"][0])

    def test_an_empty_coach_reply_is_no_chat_unless_chat_is_required(self):
        self.assertTrue(self.run_checks(chat_text="")["chat"][0])
        self.assertIn("NO CHAT", self.run_checks(chat_text="")["chat"][1])
        self.assertFalse(self.run_checks(require_chat=True, chat_text="")["chat"][0])

    def test_engine_words_in_chat_always_fail(self):
        self.assertFalse(self.run_checks(chat_text="Stockfish says e4 is best.")["chat"][0])


if __name__ == "__main__":
    unittest.main()
