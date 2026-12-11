# RustyBrickChess (RBC) and KnightLM

This repository holds two products that meet at one wire contract.

| | RBC (RustyBrickChess) | KnightLM |
| --- | --- | --- |
| What it is | A local chess workstation: import and search PGNs, analyze with Stockfish, build studies, play against a built-in test bot or a model. | One small language model that learns to play chess and to talk about it, and everything that builds it: data, training, evaluation and serving. |
| Status | Pre-alpha. Desktop installers for Linux and Windows are published as pre-releases (unsigned; only Linux hand-tested). No macOS build. | Research code. The model you can download today plays at about random strength and does not chat. A new design started on 2026-12-10 and has not trained yet. |
| Needs | Rust to build from source; nothing to run an installer | Python 3.11+, optional GPU for training only |

They share no code beyond [`crates/contract`](crates/contract) and the OpenAI-compatible
`/v1/chat/completions` endpoint ([the seam](docs/model/seam.md)). RBC works with no
KnightLM present and with any provider.

## Where to go

| You want to | Go to |
| --- | --- |
| Use the chess app | [Get RBC](#get-rbc), just below |
| Understand what KnightLM is and where it is going | [One model](docs/model/one-model.md), a five-minute read |
| Work on either, with nothing but a checkout | [Contributing](CONTRIBUTING.md#your-first-fifteen-minutes) |
| Try your own training experiment | [Add an experiment](CONTRIBUTING.md#add-an-experiment) |
| See what comes next | [Roadmap](apps/rusty-brick-chess/ROADMAP.md) |
| Find any other page | [Documentation index](docs/README.md) |

## Get RBC

- **Installers:** take the newest **RustyBrickChess** entry on the
  [Releases page](https://github.com/Quitetall/KnightLM/releases). GitHub's "Latest" badge is on the model
  adapter, which is not the app.
  There is one file per system (Linux `.AppImage`, `.deb`, `.rpm`; Windows `-setup.exe`, `.msi`; Stockfish 19 is bundled).
  They are unsigned, so Windows SmartScreen will warn. Release process:
  [releasing](docs/app/releasing.md).
- **From source:** `./packaging/install.sh` on Linux, `.\packaging\run-rbc.ps1` on Windows. The
  prerequisites and every other way to run it (desktop shell, server from a checkout, environment
  variables) are in [Running RBC](docs/app/running.md).

The desktop app and the web server (`rusty-brick-chess`) are two ways to run the same app.
The interface on `main` has five destinations: Home, Play, Train (puzzles, openings, studies,
practice), Workbench (analysis, database, engines, tournaments, assistant, compare, stats) and
Settings. The published pre-releases still carry the older multi-tab interface.

**Play an AI:** open **Play**, choose **An AI model**, pick a colour and press **Start**. The built-in test
bot (random moves, canned chat, labelled as a test bot) works at once. The real KnightLM model
is opt-in: **Get the model** downloads a private Python, CPU packages and pinned weights (about
1.4 GB, about 2.4 GB on disk). It is weak and does not chat. See
[Playing an AI](docs/app/models.md#playing-an-ai-one-click-opponent).

## KnightLM in brief

KnightLM is one plain language model that learns chess itself and talks about it. A chess engine may label its
training data, but no engine runs while it plays, and no chess network is connected to it. The rules code in this
repository supplies the legal moves and checks what the model claims about a board.

**Where it stands.** The first recipe, Run 1 short (625 steps, 20,000 positions), learned the answer format and not
chess. Its adapter is published as
[`model-run1-short-adapter-v1`](https://github.com/Quitetall/KnightLM/releases/tag/model-run1-short-adapter-v1)
(Apache-2.0). Probes of other ways to show the model a board followed, and the [training gate](docs/model/training-gate.md)
has their results. The current design, its experiments and the test each step must pass are in
[One model](docs/model/one-model.md). Every GPU run needs the owner's go.

The [model map](docs/model/README.md) lists every package and command, and the page that documents it.

## Build and check

`just check` runs the Rust workspace, the Python model tests and the contract and layering
checks; `just check-apps` and `just check-desktop` cover the server, the wasm frontend and the
Tauri shell. See [CONTRIBUTING](CONTRIBUTING.md#send-a-change) for what CI runs.

## Documentation and contributing

- [Contributing](CONTRIBUTING.md): the one guide for setup, experiments, work and pull requests.
- [Documentation index](docs/README.md).
- [Roadmap](apps/rusty-brick-chess/ROADMAP.md): vision, current state and what comes next.

## License

RBC is released under the [GNU Affero General Public License, version 3](LICENSE).
See the [sound asset notices](apps/rusty-brick-chess/frontend/assets/sounds/COPYING.txt)
for the bundled Lichess sound themes.

## Credits

- [Project contributors](https://github.com/Quitetall/KnightLM/graphs/contributors)
- [Lichess](https://lichess.org/) for game data and sound themes, including the
  sound work credited to Enigmahack in the bundled notices.
- [Stockfish](https://stockfishchess.org/) for the optional analysis engine.
- [Hugging Face TB](https://huggingface.co/HuggingFaceTB/SmolVLM-500M-Instruct)
  for the SmolVLM checkpoint used in the KnightLM pilot.
