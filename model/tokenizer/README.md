# model/tokenizer

Board-native tokens (`ctok/1`): squares, pieces, state and moves as vocabulary, with an exact round trip.

- `vocab.py`, `position.py`, `moves.py`: the vocabulary and encoders; `hf.py`: extending a Hugging Face tokenizer.
- `python -m model.tokenizer manifest` prints the vocabulary manifest. Spec: [tokenizer](../../docs/model/tokenizer.md).
