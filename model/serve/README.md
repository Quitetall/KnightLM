# model/serve

Serves a checkpoint over HTTP: the OpenAI-compatible `/v1/chat/completions` plus `/v1/move` and `/v1/play`.

- `server.py`: the real server; `fake_server.py`: the same app over a first-legal-move predictor (no torch).
- `play.py`, `coach.py`, `head.py`: play turns, coach turns, and the dropped move head.
- `requirements.txt` ships with the app; the contract is in [the seam](../../docs/model/seam.md).
