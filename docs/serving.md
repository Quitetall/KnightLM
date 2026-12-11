# Serving a checkpoint

Status: current, for the Run 1 family of checkpoints (SmolVLM-500M plus an adapter). How to serve a real checkpoint, talk to it over UCI and connect it to RBC. The
wire contract is [the seam](seam.md); serving with no model at all (the fake predictor) is in the
[contributing guide](../../CONTRIBUTING.md); publishing a checkpoint for the app is in
[models in the app](../app/models.md).

`model/serve` loads the pinned base plus an optional LoRA adapter, so the
untrained base (a freshly initialised, no-op adapter) and trained checkpoints
go through one path. The prompt lives in `model/prompt.py` and is shared with
the trainer. Nothing in `model/serve` reaches an engine.

```sh
# one-off: environment and base weights (keep caches on /mnt/4tb)
uv venv /mnt/4tb/venvs/knightlm-serve
uv pip install --python /mnt/4tb/venvs/knightlm-serve/bin/python -r model/train/requirements.txt   torch torchvision fastapi uvicorn httpx accelerate pillow num2words huggingface_hub
hf download HuggingFaceTB/SmolVLM-500M-Instruct config.json generation_config.json processor_config.json   preprocessor_config.json chat_template.json tokenizer.json tokenizer_config.json special_tokens_map.json   model.safetensors --revision a7da5b986cb59b408707209984f360a5f4ad7e47   --local-dir /mnt/4tb/artifacts/KnightLM/expire/models/smolvlm-500m-a7da5b98

# serve (constrained: always a legal move; --mode raw: free decode, illegal reply is an HTTP 502)
BASE=/mnt/4tb/artifacts/KnightLM/expire/models/smolvlm-500m-a7da5b98
CKPT=/mnt/4tb/artifacts/KnightLM/keep/model-provisional-base-2026-11-13
/mnt/4tb/venvs/knightlm-serve/bin/python -m model.serve.server \
  --base-dir $BASE --adapter-dir $CKPT/adapter --mode constrained --port 8000

# UCI engine for a GUI (point the GUI's engine command at this line)
timeout 600 cargo build --release --locked -p knightlm-cli --bin knightlm-uci --bin knightlm-match
target/release/knightlm-uci --player model --model http://127.0.0.1:8000/v1/move

# or a headless game against the random player
target/release/knightlm-match --white model --black random --model http://127.0.0.1:8000/v1/move \
  --games 1 --max-plies 100 --pgn /path/to/new/game.pgn
```

`GET /v1/manifest` reports the base, adapter, prompt, tokenizer and chat-template
hashes and the manifest hash returned with every move. `model/serve/make_provisional.py`
writes a no-op adapter and proves it equals the base; `model/serve/probe_holdout.py`
records raw and constrained behaviour on holdout positions. Tests:
`python -m unittest model.serve.test_serve` (the real-model test runs only with
`KNIGHTLM_BASE_DIR` set and CUDA present).

## Play mode (adapters trained on the reasoning corpus)

`model/serve/play.py` checks a play completion and `Predictor.predict_play(packet, mode)` produces
one: `raw` is the model's own text, parsed with `parse_play_completion`, never repaired;
`constrained` keeps a valid completion and otherwise chooses only the move field from the legal
list after the model's reasoning. Every refusal has a stable code (`not_one_call`, `extra_text`,
`malformed`, `wrong_tool`, `key_order`, `reasoning_missing`, `reasoning_too_long`, `bad_move`,
`illegal_move`, `stated_move_mismatch`, `constrained_no_reasoning`) and every answer says which
`path` chose the move (`model`, `constrained_move`, `constrained_forced_reasoning`, `none`).

```sh
/mnt/4tb/venvs/knightlm-serve/bin/python -m model.serve.server \
  --base-dir $BASE --adapter-dir $CKPT/adapter --mode constrained --prompt play --port 8000
# POST /v1/play  -> {move, reasoning, code, path, raw_code, legal, raw_reply, manifest_hash}
# --prompt play also makes /v1/move answer through the play prompt, so knightlm-uci works:
target/release/knightlm-uci --player model --model http://127.0.0.1:8000/v1/move
```

Without `--prompt play`, `/v1/move` and its manifest are unchanged (pinned by
`model/serve/test_play.py`). The UCI path in play mode drops the reasoning (the protocol has no
place for it) and fails the move on a refusal, as it does for the move prompt.

## Serving a checkpoint into RustyBrickChess

RBC reaches the served checkpoint through a match seat `{"provider":"local:knightlm-serve","model":"knightlm-serve"}`.
Its move endpoint is a URL, not a secret: `RBC_KNIGHTLM_SERVE_URL` (default `http://127.0.0.1:8000/v1/move`).
`POST /api/ai/matches/{id}/model-move` (and watch steps) send the canonical packet with `mode: constrained`
and still validate the answer against the real position; chat with this seat is refused (it only plays moves).
`GET` of the local scan lists it as `knightlm-serve` when `/v1/health` answers. Test:
`cd apps/rusty-brick-chess && cargo test --test knightlm_serve`.
