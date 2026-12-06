# CPU checks and parity

Status: current. The model-path checks that need no GPU. `just check` runs all of them that need no
extra install; this page lists the ones you run by hand.

## Model checks through the `knightlm` binary

```sh
cargo run --locked -p knightlm-cli -- compile fixtures/repetition.json
cargo run --locked -p knightlm-cli -- evaluate-fixtures fixtures/start.json
cargo run --locked -p knightlm-cli -- train-smoke /path/to/new/cpu-smoke.json
cargo run --locked -p knightlm-cli -- verify-model model/configs/models/smolvlm-500m.json
```

Fixture evaluation exercises the experiment arms with scripted moves and
example scores. The CPU smoke fits a two-weight regression and verifies
finite gradients, an update, and checkpoint reload. The Burn admission command
exits nonzero until the reference parity gates pass. See the [model plan](plan.md)
and [contracts](contracts.md) for the experiment and its evidence limits.

## Packet parity: Rust, Python and Mojo

Rust owns the chess state and packet compiler. Python and Mojo include bounded
protocol parity checks.

- Python: strict packet boundary, canonical JSON and piece-placement expansion.
- Mojo 1.0.0: native move-counter/draw-status checks; CPython interoperability
  supplies JSON parsing and shared protocol shape validation. This is not an
  independent Mojo JSON parser or chess engine.

Install Mojo locally, without changing system Python:

```sh
uv venv model/parity/mojo/.venv
uv pip install --python model/parity/mojo/.venv/bin/python -r model/parity/mojo/requirements.txt
```

Run `python3 scripts/check_ports.py --require-mojo` from the repository root.
Without `--require-mojo`, absent Mojo is explicitly reported as unavailable.
The check uses temporary artifact directories and compares byte-exact canonical
packets from Rust and both ports. It also injects unknown fields and versions.

Mojo source targets https://mojolang.org/docs/manual/python/ version 1.0.0.

## SAN against an independent oracle

`python3 -m model.parity.check_san FILE` reads JSON lines `{"fen", "uci", "san"}` written by the
`knightlm` binary and checks that python-chess parses each SAN to the same move. It needs `python-chess`, which
the project environments do not install (`uv pip install chess`); it prints one line per mismatch.
