# model/train

Training entry points and their CPU preflights. A GPU run needs the owner's go ([training gate](../../docs/training-gate.md)).

- `run.py`: `python -m model.train.run` (without `--gpu` it is the preflight and launches nothing).
- `preflight.py`: CPU checks that need the training stack; `resume.py`: crash resume; `segments.py`: loss masks from row segments; `ctok.py`: adds the chess tokens to a base model.
- `positions.py`: the stage 3 trainer: ctok/2 boards from the stage 2 shards, the win chance and Stockfish's move as targets, LoRA or full fine-tune; without `--gpu` it is the CPU preflight, with `--max-minutes` the speed test ([one model](../../docs/one-model.md), stage 3).
- `requirements.txt` goes on top of a CUDA training environment ([training gate](../../docs/training-gate.md), The recipe).
