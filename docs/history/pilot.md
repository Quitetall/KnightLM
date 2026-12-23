# The Lichess LoRA pilot (history)

Status: history. This was the first trainer and corpus path. The current commands are in the
[training gate](../training-gate.md); `model/train/harness.py` survives as the reference trainer the
BLUT recipe is checked against, token for token. Paths below are relative to the repository root.

From the repository root, use Python 3.11+, `zstd`, and a PyTorch installation
with CUDA and bfloat16 support. The pilot uses the pinned snapshot in
`model/configs/models/smolvlm-500m.json`. Put the model and output directories on SSD.
Use a new directory for each output.

```sh
uv sync   # the knightlm binaries come from the knightlm-tools wheel
timeout 300 uv pip install --python "$PYTHON" -r model/train/requirements.txt
timeout 300 hf download HuggingFaceTB/SmolVLM-500M-Instruct \
  config.json generation_config.json processor_config.json preprocessor_config.json \
  chat_template.json tokenizer.json tokenizer_config.json special_tokens_map.json model.safetensors \
  --revision a7da5b986cb59b408707209984f360a5f4ad7e47 \
  --local-dir "$MODEL_DIR"
timeout 220 "$PYTHON" -m model.corpus.pipeline build --pgn "$LICHESS_PGN" --output "$CORPUS_DIR"
timeout 600 "$PYTHON" -u -m model.train.harness --corpus "$CORPUS_DIR" \
  --model-dir "$MODEL_DIR" --output "$RUN_DIR"
```

Set `PYTHON` to the interpreter in the CUDA environment and `LICHESS_PGN` to
the existing monthly `.pgn.zst`. The builder uses a bounded prefix of the
stream and compiles one decision at ply 24 for each selected rated standard
blitz or rapid game with both players rated 1600 or above. It writes 1,000
training games and 100 strictly later holdout games by default, in shards of
`--shard-games` games, and records the source file's size and SHA-256, the
compiler's SHA-256, each shard's hash and game count, and each split's months
and time range in `manifest.json`. The reader rechecks shard hashes and counts,
refuses shards the manifest does not list, and refuses game ID, ECO-prefix and
scored-position leakage across the split. Re-check a finished corpus without
rebuilding it:

```sh
"$PYTHON" -m model.corpus.pipeline audit "$CORPUS_DIR"
```

Run 1 is 200,000 training games and 10,000 later holdout games drawn from a
400,000-candidate prefix of the monthly file:

```sh
"$PYTHON" -m model.corpus.pipeline build --pgn "$LICHESS_PGN" --output "$CORPUS_DIR" \
  --train-games 200000 --holdout-games 10000 --candidates 400000
```

Keep the shards in the artifact store, not in git.

## Run 1 with a reasoning field (`knightlm-lichess-v2-reasoning-v1`)

The same builder, split and audit with `--reasoning` adds a `reasoning` string to every
row, written by `model/corpus/reasoning.py` (generator `reasoning-v1`) from rules facts
only (`knightlm corpus-facts`: shakmaty on the notation crate; no engine, no model). Every
sentence is a board fact or what the human move does; none calls a move good or best.
`model.eval.explain` checks it (zero failed claims, `model/corpus/test_reasoning.py`). The
reasoning is derived from the played move, so it explains the move after the fact; it is not
evidence of the model's own analysis. The materializer renders such rows with
`model/corpus/render.py`: prompt `model.prompt.play_text(packet)`, completion
`format_play_completion(reasoning, move)`. Re-derive every reasoning from a built corpus with
`python3 -m model.corpus.pipeline audit CORPUS --knightlm .venv/bin/knightlm`.
The served and evaluated path for an adapter trained on it is play mode with a tool-call
parser (`POST /v1/play`, `model.eval.run --prompt-kind play`), not the move prompt:
see "Play mode" in [serving](../serving.md) and [strength baseline](../strength-baseline.md).

The trainer uses the checkpoint's chat template and masks loss on the prompt
and padding. It runs one epoch, checks for finite gradients and adapter updates,
then reloads the adapter and checks logits on a holdout prompt. The run manifest
binds the adapter and predictions to the base revision and corpus. The pilot
uses played moves as targets and supplies the compiler's legal-move list in the
prompt. Holdout generation is unconstrained. Teacher labels, strength testing and
image inputs are outside the pilot.

Use `--batch-size 4` or lower if GPU memory is limited.
