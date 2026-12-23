# CPU checks

Status: current. The model-path checks that need no GPU. `just check` runs all of them that need no
extra install; this page lists the ones you run by hand.

## Model checks through the `knightlm` binary

```sh
cargo run --locked -p knightlm-cli -- compile fixtures/repetition.json
cargo run --locked -p knightlm-cli -- evaluate-fixtures fixtures/start.json
```

Fixture evaluation exercises the experiment arms with scripted moves and
example scores. See the [model plan](plan.md) and [contracts](contracts.md).

The Rust/Python/Mojo packet parity check and the SAN oracle check were removed in the repository
split (tag `archive/pre-split`).
