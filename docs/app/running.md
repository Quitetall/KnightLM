# Running RustyBrickChess

This is the canonical page for running RBC. The desktop app (Tauri) and the web server
(`rusty-brick-chess`) are two ways to run the same app: the same server and frontend code, one
in a native window and one in a browser tab. SQLite is opened directly. Stockfish and model
providers are optional.

## Install a release

Download an installer from the newest **RustyBrickChess** entry on the
[Releases page](https://github.com/Quitetall/KnightLM/releases) (the entry marked "Latest" is a model, not the app).
Each has a Linux `.AppImage`, `.deb` and `.rpm`, a Windows `-setup.exe` and `.msi`, and
`rusty-brick-chess-web-linux-x64.tar.gz`, the web server without the desktop window. There is no macOS build (GitHub assigned no macOS runner); build from
source on a Mac. The installers are not code-signed (Windows SmartScreen warns: "More info > Run
anyway"). Only Linux has been run by hand. Linux: `chmod +x` the AppImage and run it, or install
the `.deb`/`.rpm`. How releases are made: [releasing](releasing.md).

## Prerequisites for building

```sh
cargo install cargo-leptos --version 0.3.11 --locked
```

[rustup](https://rustup.rs) installs the pinned Rust, with the wasm target, from
`rust-toolchain.toml` on the first `cargo` command.

## Linux

Install the [prerequisites](#prerequisites-for-building), then run these commands from the
repository root:

```bash
./packaging/install.sh
~/.local/bin/rusty-brick-chess --open
```

The installer builds both parts, copies them to `~/.local`, and adds a
**RustyBrickChess** launcher. Use `--prefix` to choose a different install
location, `--no-desktop` to skip the launcher, or `--skip-build` for a checkout
that already has the server and frontend built.

### Playing an AI after installing

The installer also copies the model server's Python code to
`~/.local/share/rustybrickchess/model-runtime` (the list is
`packaging/model-runtime.files`). Open the app, choose **Play**, then **An AI model**: the test bot
needs nothing. For the KnightLM model press **Get the model** (about 1.4 GB, one time):
the app uses a Python 3.10 to 3.13 it finds, or downloads its own pinned Python, then builds
a private environment for the packages under its data directory (or tells you the one command
to run). No system Python is needed. Details: [Playing an AI](models.md#playing-an-ai-one-click-opponent).

## Desktop app (Tauri)

A native window instead of a browser tab, with menus, drag-and-drop of PGN
files, single-instance behaviour and installers. Install the Tauri system
libraries (Debian/Ubuntu: `libwebkit2gtk-4.1-dev libayatana-appindicator3-dev
librsvg2-dev patchelf`), build the frontend, then from the repository root:

```bash
just rbc-desktop          # run it
just rbc-desktop-bundle   # .deb and .AppImage under src-tauri/target/release/bundle/
```

The window talks to an in-process server on a random loopback port, protected
by a per-launch token, so other local programs cannot call the API.
**View → Open in browser**, or launching the app with `--web` (a second launch hands the
flag to the running app), opens the same running app in the system browser: one server,
one database, window and tab side by side. Details,
data locations and Stockfish discovery are in the
[app README](../../apps/rusty-brick-chess/README.md#desktop-tauri). Only Linux
has been run by hand (the bundle carries the model server code as a `model-runtime`
resource, so the AI opponent works from an installed app). The release workflow also builds the Windows
installers, which only CI has built; its macOS job has never run because GitHub assigned no runner.

**Stockfish is bundled.** The release workflow downloads the official Stockfish 19 build for
each OS, checks a pinned sha256 (`scripts/fetch_bundled_stockfish.sh`) and Tauri ships it as the
resource `engine/stockfish` (`stockfish.exe` on Windows). The engine is chosen in this order:
`STOCKFISH_PATH`, the bundled binary, a `stockfish` on `PATH` (desktop shell only), else none.
The bundled binary is looked up in the resource directory and around the executable, so the
`.deb`/`.rpm` (`/usr/lib/RustyBrickChess/engine/`), the AppImage (`$APPDIR/usr/lib/RustyBrickChess/engine/`),
macOS (`Contents/Resources/engine/`) and Windows (next to the exe) layouts are all handled
(`src/engine_locate.rs`, tested with fixtures of each layout). With no engine the analysis
routes answer 503 "No chess engine found..." and Settings shows the same sentence; nothing
crashes. We build the "universal" asset: one binary (about 100 MB, networks inside) that picks
AVX-512, AVX2 or SSE at start, so it runs on every x86-64 CPU; a fixed `x86-64-avx2` build
would be smaller but fail on CPUs without AVX2. Licence and source: [third-party software](third-party.md).

## Windows from source

Use a Rust MSVC toolchain and the Visual Studio C++ build tools with a Windows
SDK. The [Windows prerequisites](https://v2.tauri.app/start/prerequisites/#windows)
describe the toolchain setup. Install the [same Rust WASM target and cargo-leptos](#prerequisites-for-building),
then run this from PowerShell at the repository root:

```powershell
.\packaging\run-rbc.ps1
```

This builds the frontend and server, opens the default browser, and uses
`%LOCALAPPDATA%\RustyBrickChess\rusty-brick-chess.db` by default. Set `RBC_DB`
before launching to select an existing database. Published Windows
installers exist (see above) but have not been opened by a person.

A 64-bit Windows GNU server build was smoke-tested under Wine. It served the
browser assets, created a SQLite database, and imported a PGN. The native
MSVC build and PowerShell launch still need verification on a Windows host.

## Run from a Unix checkout

```bash
cd apps/rusty-brick-chess
frontend/deploy.sh                 # cargo leptos build --release, then copy into public/
cargo build --release --locked
./target/release/rusty-brick-chess --open
```

`--open` starts the server on `127.0.0.1:8090` and opens it in the default
browser. If something is already listening it just opens the browser and exits,
so a launcher or a second invocation is harmless.

## Where things come from

| piece | where |
|---|---|
| binary | `apps/rusty-brick-chess/target/release/rusty-brick-chess` |
| frontend | `apps/rusty-brick-chess/frontend/public` (`index.html`, `pkg/`, `sounds/`) |
| database | `RBC_DB` when set. Linux defaults to `$XDG_DATA_HOME/rustybrickchess/rusty-brick-chess.db` or `~/.local/share/rustybrickchess/rusty-brick-chess.db`. The Windows quickstart uses the Local AppData path above. |

The frontend is **not** embedded in the binary. `static_dir()` looks, in order,
at `RBC_STATIC`, `<exe>/../share/rustybrickchess/frontend`,
`<exe>/frontend/public`, then the source tree. A binary copied somewhere on its
own will serve the API and no UI.

## Environment variables

All optional.

| variable | effect |
|---|---|
| `RBC_ADDR` | server bind address; default `127.0.0.1:8090` |
| `RBC_DB` | database file; default is the per-user path in the table above |
| `RBC_DATA` | data directory for models, sounds, the managed KnightLM install and `app-config.json` (the engines, the model URL, the MCP token and scopes, and the providers and keys confirmed on this device: these never come from a database file) |
| `RBC_STATIC` | frontend directory to serve |
| `RBC_DEPTH` | default analysis depth, 15 |
| `STOCKFISH_PATH` | engine to use. Unset: the Stockfish bundled with the desktop installers (`engine/stockfish`), then `stockfish` on `PATH` (desktop shell only); with none, analysis answers "No chess engine found" and the rest of the app works. A path saved in Settings or chosen from the File menu overrides all of these. |
| `MODEL_URL` | optional default chat endpoint; a provider configured in Settings can also supply the Assistant model |
| `RBC_KNIGHTLM_PYTHON` | the model's Python: used as is (3.10 or newer), nothing downloaded; see [Playing an AI](models.md#playing-an-ai-one-click-opponent) |
| `RBC_KNIGHTLM_SERVE_URL` | endpoint the KnightLM server preset points at (default `http://127.0.0.1:8000/v1/move`) |
| `RBC_MODEL_CODE` | where the model server's Python code is found |
| `RBC_LAMU_BIN`, `RBC_LAMU_PORT` | optional LAMU integration, below |

More switches (test bot seed, fake model server, desktop token and port) are listed in
[Playing an AI](models.md#playing-an-ai-one-click-opponent) and the
[app README](../../apps/rusty-brick-chess/README.md#desktop-tauri).

## Play a local model through LAMU

RBC serves the chess UI with the AI runtime offline. Open **Play**, choose
**An AI model** and then a model, pick a colour and press **Play**. Drag a piece or
click its source and destination squares. RBC asks the model for a reply and
checks it against the current position before adding it to the game.

KnightLM is in the list immediately. **Find local models** adds the others on this
computer. **Play a game** in Assistant opens this same screen.

For LAMU opponents, **Play** loads the selected model and waits until
it is ready. You can also use **Load model** and **Unload model** directly from
Play on the machine running RBC. An explicit load may evict other models
from the same LAMU service to make room. RBC asks for an 8,192-token context
for new loads to reduce GPU memory use during chess. GPU memory held by other
services, such as Ollama, can still prevent a large model from fitting.

**Longer thinking** gives compatible LAMU opponents more time and up to 2,048
tokens to reason and answer on each turn. KnightLM's pilot uses a separate
sampling mode. Both KnightLM modes keep the trained prompt and constrain
generation to the legal UCI moves for the current position. RBC sends the
constraint to the local llama.cpp backend managed by LAMU. Sampling picks the
most frequent reply from 2–9 samples. The direct reply breaks ties when it is
among the tied moves. Use **Move samples** and **Sampling temperature** to
adjust how many replies it generates and how much they vary. Turn off
**Longer thinking** to compare with the one-move mode at temperature zero.

For Assistant chat, select **KnightLM (LAMU)** in the composer and send a
message. RBC uses the local LAMU service if it is healthy. Otherwise it
starts `lamu serve` on loopback, and LAMU loads the registered model when the
request arrives. A LAMU that RBC started is asked to stop when RBC exits, so
it can stop its model backends and free their GPU memory. Set `RBC_LAMU_BIN` if `lamu` is outside the app's `PATH`, and
`RBC_LAMU_PORT` to override the default LAMU port of `8020`. KnightLM
uses text replies in the Assistant. Other model IDs use the endpoint from
**Settings**. Model discovery in Play reads the runtime's catalog.

To chat with a provider registered under **Settings → Providers**, pick it in
the composer's **Provider** list. The **Model** field then offers the models
fetched for it in Settings. The key its key reference names is sent only to
that provider, and never stored with the conversation. **Model URL
(Settings)** in the same list uses the Model URL.

The verified LAMU build of the KnightLM pilot merges the PEFT adapter into its
pinned SmolVLM base and serves the resulting GGUF under the model ID
`knightlm-smolvlm-500m`. Register that ID in LAMU before using the Assistant
shortcut or selecting KnightLM in Play. [KnightLM model map](../model/README.md)

## The tabs

The sidebar has Home, Play, Train, Workbench and Settings (`frontend/src/model.rs`). Train opens
Puzzles, Openings, Study and Practice; Workbench opens Game review, Analysis, Database (shown as Library),
Engines, Tournaments, Assistant, Compare and Stats. A few things that are easy to miss:

- **Keyboard.** `/` or Ctrl+K opens the command bar: go to a page, change the look, or type a
  move for the Analysis board. `?` lists every shortcut. Ctrl+T, Ctrl+W and Ctrl+1–9 open, close
  and pick tabs; a browser keeps those keys, so Alt+T, Alt+W and Alt+1–9 work there too.
  Ctrl+Tab cycles tabs only in the desktop app. A right-drag on a board draws an arrow: green,
  or red with Shift, blue with Alt, yellow with Ctrl.
- **Text mode.** Turn it on in Settings or from the command bar. Analysis then gains a text
  board, with a skip link to it: type a move, or ask `pieces`, `scan e`, `d5`, `legal` or
  `help`. Answers and every move are read out from a live region.
- **Play.** Against a person on this device, an engine (with an Elo slider), an AI model, or
  **Two models**, which you watch, each side with its own reasoning shown or hidden; a game
  between two models is rated. A game against a model is **Casual** (take backs and chat) or
  **Competitive** (neither; the model's reasoning is shown when the game ends). A game with a
  person or the engine can start from a random **Chess960** position. Details:
  [The Play screen](models.md#the-play-screen).
- **Review.** A game you finish in Play is saved to the Library. **Review** gives accuracy,
  move labels and key moments. With a model URL set in Settings, the coach box can also
  explain a move or answer a question.
- **Assistant.** The composer's **Provider** list picks the Model URL or a provider registered in
  Settings. While an answer is being written, **Add to answer** (or Enter) sends more to the same
  turn: it shows as queued until the assistant reads it. What it never read is sent as the next
  message, or put back in the box if you stop the turn. Under the composer, **Tokens used**
  counts the conversation, and a **Token ceiling** stops it at that many tokens until you raise
  or clear it. **Archived** lists archived conversations, each with **Restore** and **Delete**;
  Delete asks first, then removes the conversation and its stored replies for good (games it
  started stay in Play). The approvals panel's **History** lists what was asked, approved and
  denied.
- **Study.** **New study** opens with a first chapter. Play moves on the board to write the line;
  a move played earlier in the line asks before it replaces the rest (the old line stays in the
  board's history). Each move takes a comment and a mark. Arrows drawn with a right-drag are kept
  with their position. **Start position** (beside Add chapter and Add board) takes a FEN or the
  Analysis board's position. **Practise this line** asks you for the study's moves and keeps your
  score beside the chapter. **Publish** freezes a version; a published study lists its versions,
  each with **New draft from vN**, and **Reopen as draft** lets you publish the next one. **Copy**
  works on any study. **Lock** stops edits to the structure, notes and publishing (comments,
  shapes and moves stay open); a locked study cannot be deleted. **Export .rbcstudy** and
  **Export PGN** save the study; **Import a study** under the list takes a .rbcstudy file, a PGN
  file or pasted PGN.
- **Compare.** Pick one study as A and one as B, then **Compare**. Open a changed chapter (click
  it, or Enter) to read what changed: note lines, the moves after the two sides part, shapes and
  comments only one side has. **Show on the boards** steps both boards together. **Export
  Markdown** and **Export JSON** save the comparison.
- **Colours.** Settings → Highlight and arrow colours changes the last-move, selection, premove
  and check highlights and the four arrow brushes for every look.
- **Tournaments.** Tick at least two models (the list Play offers: the test bot, KnightLM,
  LAMU, the default endpoint, local and registered models), pick a format, and optionally Swiss
  rounds, games at once and a token cap. **Run** plays it on the server, with the window closed
  too; **Pause** stops it at the next move, and **Step** then plays one move per game by hand.
  A model that gives no legal move loses its game; one whose provider fails forfeits it, and that
  game is not rated. The tournament pauses when it reaches its token cap; raise or clear the cap
  beside the token count and Run goes on. After a restart it comes back paused. Each pairing opens its game in Play.
- **Leaderboard.** When a round ends its games are rated (Glicko-2). The leaderboard shows rating,
  RD, the change of the last period, games, legal-move rate, retried moves, errors, latency and
  time, lists models that played without a rating, exports CSV or JSON, and **Recompute ratings**
  works every rating out again from the rated games.

## Other commands

```bash
rusty-brick-chess export-parquet --db DB --out FILE.parquet
rusty-brick-chess import-parquet --file FILE.parquet [--db DB] [--index-positions]
rusty-brick-chess import-dump --file DUMP.zst --db OUT.db [filters]
rusty-brick-chess --version
```
