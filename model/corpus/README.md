# model/corpus

Builds and audits training corpora from game sources: replay through the rules binary, split, shard, audit.

- `pipeline.py`: Lichess PGN to an audited train/holdout corpus (`build`, `audit`). Try `just sample-corpus`.
- `s0.py`: rules-question rows for the board-reading probes; `reasoning.py`, `reasoning2.py`: rules-derived reasoning.
- `commentary.py`, `book.py`, `records.py`: corpus v3 adapters and the typed record ([corpus v3](../../docs/model/corpus-v3.md)).
