# model/train

Training entry points and their CPU preflights. A GPU run needs the owner's go ([training gate](../../docs/model/training-gate.md)).

- `run.py`: `python -m model.train.run` (without `--gpu` it is the preflight and launches nothing).
- `preflight.py`: CPU checks that need the training stack; `resume.py`: crash resume; `segments.py`: loss masks from row segments; `ctok.py`: adds the chess tokens to a base model.
- `requirements.txt` goes on top of a CUDA training environment ([training gate](../../docs/model/training-gate.md), The recipe).
