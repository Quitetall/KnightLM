# Working in this repository

Work as you would in any repository. [README.md](README.md) has the setup, the loop and how a change
lands; [docs/README.md](docs/README.md) maps every package and entry point.

- Run `just check` (and `just check-torch` when you touch torch or serving code); report failures as they are.
- A GPU training run needs the owner's explicit go on the exact command.
- The chess rules, facts and contract schemas come from the pinned `knightlm-tools` wheel, built in
  RustyBrickChess. Change them there, release a new wheel, then bump the pin in `pyproject.toml`.
- When a check and a document disagree, find out which one is wrong before changing either.
