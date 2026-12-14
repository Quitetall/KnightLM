# RustyBrickChess

RBC is the local chess app. KnightLM is the chess model being trained for it.
The Leptos frontend is served by a local Axum process that opens SQLite directly,
shown in a browser tab (`rusty-brick-chess`) or a native window (the Tauri desktop
app). Stockfish connects over UCI and the Assistant uses a configured model provider.

## Run RBC

Install a release or build from source: see [Running RBC](../../docs/app/running.md), the
canonical page (including environment variables). The [roadmap](ROADMAP.md) tracks what is
next. This file is the developer reference: API, frontend features and desktop internals.

## API

```bash
GET    /api/health
GET    /api/games?limit=50&player=&event=&collection_id=&date_from=&date_to=
                 &result=&elo_min=&elo_max=&variant=&sort=newest|oldest|date|white|black|length
POST   /api/games                  {"pgn": "..."} -> {imported:[ids], skipped, problems}   up to 64 MB
POST   /api/import/lichess         {"username": "...", "max": 30}
POST   /api/import/chesscom        {"username": "...", "months": 1}
GET    /api/games/{id}             includes the full movetext tree (JSON)
PATCH  /api/games/{id}             editable PGN tags
POST   /api/games/{id}/moves/truncate {"ply": 2}
PUT    /api/games/{id}/tree        {"pgn":"1. e4 e5 (1... c5) 2. Nf3"}
POST   /api/games/{id}/tree/add    {"parent":"0","san":"e5","clock":"0:04:58"}
POST   /api/games/{id}/tree/delete {"path":"0~0.0"}
POST   /api/games/{id}/tree/promote {"path":"2~0.0"}
DELETE /api/games/{id}
GET    /api/games/{id}/pgn         PGN with variations/comments/NAGs
GET    /api/games/{id}/report      Stockfish over the whole game + labels
GET    /api/games/{id}/evals       cached per-ply evals (eval graph)
GET    /api/games/{id}/annotations
POST   /api/games/{id}/annotations {"ply":3,"path":"0.1","comment":"...","nag":1,"shapes":"[...]"}
POST   /api/analyze                {"fen":"...","variant":"standard","depth":15,"lines":3,"engines":"default"|"all"|{"named":"/path"}} -> {game_over, engines:[...]}
GET    /api/openings?fen=...&source=local|lichess|masters
GET    /api/positions?fen=...&partial=true            absolute or partial search
GET    /api/tablebase?fen=...                         Syzygy WDL + best move
GET    /api/databases | POST /api/databases
POST   /api/databases/switch       {"name": "..."}   409 while an Assistant reply is being written
GET    /api/collections | POST /api/collections
PATCH  /api/collections/{id}       {"name": "..."}
DELETE /api/collections/{id}
POST   /api/collections/{id}/games/{game_id}
GET    /api/players | GET /api/events                 catalogs
GET    /api/stats                                     database statistics
GET    /api/repertoires | POST /api/repertoires
DELETE /api/repertoires/{id}
POST   /api/repertoires/{id}/import {"pgn": "..."}
POST   /api/repertoires/{id}/import-game/{game_id}
GET    /api/repertoires/{id}/next                     due card
POST   /api/repertoires/review     {"card_id":1,"correct":true}
GET    /api/puzzles/next?rating=1500&theme=fork
GET    /api/puzzles/attempts?limit=10
GET    /api/puzzles/themes
POST   /api/puzzles/attempt        {"puzzle_id":"...","solved":true} (404 for an unknown puzzle)
POST   /api/puzzles/import         {"csv": "PuzzleId,FEN,..."}
GET    /api/settings
PUT    /api/settings               engine/model/depth/theme/pieces/threads/hash/syzygy/engines/variant engine
POST   /api/chat                   {"message": "...", "fen": "..."} -> reply + actions
GET    /api/accounts               linked Lichess / Chess.com accounts
POST   /api/accounts/link          {"provider":"lichess","username":"...","token_ref":"LICHESS_TOKEN"} (a name, never the token)
POST   /api/accounts/unlink        {"provider":"lichess"}
POST   /api/accounts/import        {"provider":"lichess","max":50}
POST   /api/engines/test           {"path": "..."} -> UCI name, author, options
POST   /api/engine/console/start   {"path": "..."} persistent UCI session
POST   /api/engine/console/command {"command": "...", "wait_ms": 500}
POST   /api/engine/console/stop
GET    /api/vision                 model manifest, license, hash, install state
POST   /api/vision/download        download + SHA-256 check the optional model
POST   /api/vision/recognize       {"image":"data:image/png;base64,..."} -> FEN placement
GET    /api/sounds/custom/{name}   uploaded sound file
POST   /api/sounds/custom/{name}   {"data":"data:audio/ogg;base64,..."}
```

Studies, the Assistant and tournaments (a selection; `src/lib.rs` has the router):

```bash
GET    /api/studies | POST /api/studies
PUT    /api/studies/{id} | DELETE /api/studies/{id}   delete refuses a locked study
POST   /api/studies/{id}/publish   {"expected_version":N}   the study's current_version; freezes v1, v2, ...
POST   /api/studies/{id}/reopen    a published, unlocked study becomes a draft again
POST   /api/studies/{id}/lock      {"locked":true|false}
POST   /api/studies/{id}/copy
POST   /api/studies/{id}/branch    {"version":1}   a new draft from a version (latest when absent)
GET    /api/studies/{id}/versions
GET    /api/studies/{id}/bundle    .rbcstudy JSON | POST /api/studies/import
GET    /api/studies/{id}/pgn       every chapter board as one game
POST   /api/studies/import-pgn     {"pgn":"...","title":"..."}
POST   /api/studies/{id}/practice  a finished practice run, kept with the chapter's progress
GET    /api/ai/sessions?archived=true | POST /api/ai/sessions/{id}/restore
POST   /api/ai/sessions/{id}/delete  an archived conversation, its turns and event log, for good
PUT    /api/ai/sessions/{id}/budget {"tokens":50000|null}   the conversation's token ceiling
POST   /api/ai/sessions/{id}/steer  {"message":"..."}   more for the running turn (409 when none runs)
GET    /api/ai/audit?limit=50       approval history, newest first
POST   /api/ai/tournaments | GET /api/ai/tournaments/{id} | GET /api/ai/tournaments/{id}/pgn
POST   /api/ai/matches/{id}/stop    stops the game's running model call (204)
POST   /api/ai/tournaments/{id}/resume|pause|step   Run, Pause, Step
PUT    /api/ai/tournaments/{id}/budget {"max_tokens":200000|null}
GET    /api/ai/ratings | POST /api/ai/ratings/rebuild | GET /api/ai/metrics
```

Settings are stored in SQLite and override the environment. Analyze, MultiPV,
the game report and the eval graph all use the saved depth; engine Threads,
Hash and SyzygyPath are applied when the engine is spawned. The online Lichess
explorer is opt-in (`source=lichess`) and cached in SQLite; on network failure
it falls back to the local database.

The game report (`GET /api/games/{id}/report`) returns, per move, both a
**Lichess-style** label and a **clean-room Expected Points V2** label, plus win%
and accuracy.

## Frontend (Leptos, no TS/React)

`frontend/` is a Leptos CSR app (`rbc-frontend`) with the En Croissant shell:

- five destinations: Home, Play, Train (Puzzles, Openings, Study, Practice), Workbench
  (Game review, Analysis, Database, Engines, Tournaments, Assistant, Compare, Stats) and Settings.
  Engines is the engine manager: the analysis engine and its limits, the engine list (add,
  configure, test, choose, remove) and the vision model; Settings shows the same card.
- **Database**: PGN import, search, game table; click a game to analyze it
- **Analysis**: BrickChess board + move list + engine panel (eval, best move,
  PV, nodes) via `POST /api/analyze`; **Lines** shows 3 MultiPV lines;
  **All engines** runs every configured engine and groups their lines;
  **Classify game** runs Stockfish over the whole game and reports Lichess
  labels + clean-room Expected Points V2, accuracy per side, a win%-sparkline
  and per-move labels
- **Play vs engine**: toggle in the engine panel, choose White or Black; the
  engine answers with its best move at the saved depth
- **Board editor**: place/erase pieces, set turn/castling/en passant and load
  the position into the analysis board
- **Tablebase**: probe the configured Syzygy directory for WDL and the
  recommended move
- **Clocks**: `[%clk]` comments from PGN are shown next to each move. Live
  clocks have Start/Pause/Reset, editable base+increment presets, increments
  applied on every move (human and engine), active-side highlight, low-time
  colour and flag detection. They start on the first move (or Start), pause on
  tree navigation, and **write `[%clk …]` comments back into the game PGN** when
  "Record moves" is enabled, so timed play is exportable and reviewable.
- **Variants**: rules-playable boards for every shakmaty variant, crazyhouse
  pockets/drops, variant-aware position indexing and engine analysis. Configure
  a **variant engine (Fairy-Stockfish)** in Settings; Chess960 also works with
  a standard engine (`UCI_Chess960` + king-to-rook UCI). **Chess960 start** in
  the Analysis Tools pane opens any of the 960 starts, by Scharnagl number
  (0-959) or at random, as a new line; castle by moving the king onto its rook.
- **Analysis tree**: the full movetext tree — mainline plus **variations**,
  indented and numbered correctly (Black replies as `1…`), each node clickable,
  colored by classification and marked when annotated; the game's own PGN
  NAGs (`!`, `?!`, `±`, …) follow each move and its PGN comments show under it;
  clicking a variation loads that line on the board. Pasting a PGN with
  variations, comments or NAGs on the Analysis board adds it to the Library and
  opens it, so nothing is cut to the main line.
- **Eval graph**: per-ply graph from the cached evals written by the game
  report (and updated live as you Analyze), White's POV, hover readout and
  click-to-jump
- **Annotations and shapes**: per-node comment + NAG (`!`, `?`, `!!`, `??`,
  `!?`, `?!`) and drawn arrows/circles (right-drag = arrow, right-click =
  circle; Shift/Alt/Ctrl pick red/blue/yellow), stored and reloaded with the
  game; the editor follows the tree
- **Game tags**: edit Event/Site/Date/Round/players/result/Elo/TimeControl
- **Workspaces**: tabs of any kind — Analysis (one per game, with its board,
  ply and annotations), Database, Openings and Puzzles — that work like En
  Croissant's. `+` (Ctrl+T) opens a blank New tab whose page offers what it can
  become and your recent games; choosing converts that tab in place. Rename by
  double-click, F2 or the right-click menu (which also has Duplicate, Close and
  Close others); middle-click closes; drag reorders (‹ › on hover do the same).
  Closing the last tab leaves a New tab, and an analysis tab with moves that
  are not in the Library asks before it closes (save, discard or cancel).
  Ctrl+T opens, Ctrl+W closes and Ctrl+1–9 picks by position (9 is the last);
  in a browser, which keeps those for itself, Alt+T, Alt+W and Alt+1–9 do the
  same. Ctrl+Tab / Ctrl+Shift+Tab cycle tabs only in the desktop app: a browser
  keeps Ctrl+Tab and has no Alt stand-in for it. The whole session (kinds,
  names, order, active tab) is restored after a reload.
- **Stored boards**: the strip above the Analysis board (also on the
  Assistant page) lists the tab's boards. New board stores the position on
  screen and opens it; choosing a board opens its line. While a board is
  open, every move is saved to it as a new revision (the chip's `rN`), and a
  board's arrows, circles, move comments and notes are drawn with it. A
  locked board, or one the assistant changed meanwhile, refuses the move
  without losing it: the line stays in the tab with **Save line as board**.
  Opening a board first keeps a line no board stores as a board of its own,
  titled by its first moves. **History** lists a board's revisions with who
  made them (you, the assistant or an MCP client) and when; **Open as copy**
  turns an old revision into a new board, leaving the original as it is.
  Boards keep their variant (standard or Chess960, from the start position).
  Renaming a tab renames its workspace for the assistant and MCP too; closing
  a tab archives its workspace with its boards, and **Closed workspaces** in
  the sidebar's board tree reopens it. When the assistant writes to a board
  in another workspace, the strip's `AI →` badge names it and goes there.
- **Command bar**: `/` or Ctrl+K opens it. Type to go to any page, open or
  close a tab, switch the look, or play a move on the Analysis board as text
  (`Nf3`, `e2e4`, `0-0`). `?` lists every shortcut, with the board keys as you
  bound them.
- **Board feel**: a piece follows the cursor at its own size while dragging,
  with pointer samples coalesced into one compositor transform per animation
  frame (no per-event layout or shadow work),
  its source square is hidden, and legal targets stay highlighted for both
  drag and click-to-move; illegal drops snap back. Movement is **instant by
  default**; **Settings → Move animation** sets its speed (Off, Fast, Normal or Slow), used
  for played moves, engine moves and forward history navigation. The
  Chess.com-style last-move squares follow the **currently viewed ply**, not
  just the final move, and disappear on Start.
- **Board size**: drag the grip in the corner of the Analysis or Play board
  (or focus it and use the arrow keys); double-click resets it to fit the
  window. Each place remembers its own size on this device.
- **Eval bar**: beside the Analysis board, White's share of the position on
  the Lichess win% curve, from the engine score of the position shown; a mate
  fills or empties it. It follows a flipped board and clears when the position
  changes, so it never shows a stale score.
- **Game Review**: from a finished Play game, a Library game open in Analysis,
  or the Workbench. Stockfish checks every move; the coach panel names the
  turning point and the key moments, and you step through with each move's
  badge, what was better (as an arrow), a winning-chances graph, the scoresheet
  and both sides' accuracy. Labels, win% and accuracy follow Lichess's
  formulas. Move a piece to try your own line, Esc to return. Each game gets
  its own tab.
- **Premoves and arrows in Play**: while the machine thinks you can queue
  several moves, as on Chess.com. The board shows them as played; they go out
  one per turn, and the first that is no longer legal drops the rest. A
  right-click, Esc or **Cancel premoves** drops the whole queue. Right-drag
  draws arrows and right-click marks squares, also while the other side
  thinks; your next move clears them. ← → step through the game, Home and End
  jump to its ends.
- **Sounds**: Lichess AGPL theme packs (`sfx`, `piano`, `nes`, `futuristic`)
  for move/capture/check/checkmate/error/draw/select on every board; in Play,
  victory or defeat at the end of a game you played (from your side), a
  low-time warning once per clock when your clock drops under 20 seconds, and
  a confirmation when a move is taken back. Settings has enable, theme and
  volume, and a **custom sound upload** (files named
  `Move.ogg`, `Capture.ogg`, … served from the data directory). Chess.com
  sounds are not bundled.
- **Image import (optional vision)**: Settings shows the NAKST YOLOv8m chess
  model card (AGPL-3.0, license + SHA-256) and downloads it on request into
  `data_dir/models`; the board editor's **Scan image** runs detection,
  picks the board among several, sanitises impossible placements, infers the
  side to move and opens the editable review board (with flip/rotate) before
  you apply the FEN. Manual editing remains the fallback.
- **Viewport**: the app shell fits the window; the board never requires page
  scrolling.
  Panels scroll internally where needed.
- **Move editing (tree)**: play a different move with **Record moves** on and
  it becomes a variation automatically; **delete from the selected node**
  promotes that move's first variation (standard GUI behaviour); **promote a
  variation to the mainline**; or edit the full PGN movetext including
  variations. Every line is validated move by move and
  positions/evals/annotations are rebuilt atomically
- **Database**: PGN import, **Lichess and Chess.com account import**.
  **All PGN variants are imported, playable and indexed**: standard, Chess960,
  atomic, antichess, crazyhouse (with pocket drops), horde, king of the hill,
  racing kings and three-check; unknown variants (e.g. bughouse) are still
  stored with their SAN/movetext/FEN and shown read-only. Variant positions are
  indexed under variant-qualified keys and searchable from the position box.
  Collection **rename/delete**, player search,
  **absolute and partial position search**, event filter, **collections**
  (create, filter, add game), player/event catalogs, **PGN export**, **delete**
  and **multiple database files** (create/switch from the Database header). A
  game id belongs to one file: the page sends the file its games are in as
  `X-RBC-Database` with every edit of a game (annotations and adding it to a
  collection included), and an edit from a window that has not seen a switch
  made in another is refused (409) instead of changing the game with that id
  in the other file. A switch waits for edits under way, and is refused while
  an Assistant reply is being written
- **Openings**: CC0 Lichess ECO table (3,870 entries) + game explorer with
  W/D/L continuations from your database, the Lichess database or the Masters
  database; can explore the position currently on the analysis board
- **Puzzles**: Lichess puzzle CSV (CC0), seeded with a 200-puzzle sample,
  theme filter, nearest-rated selection, **play-out validation** (correct
  moves advance the line, the opponent replies, wrong moves reveal the
  solution), local Elo rating with one recorded attempt per try, solution
  reveal, retry, CSV import
- **AI commentary**: an ask box in Analysis sends the current FEN to
  `POST /api/chat` (the operator's model URL) and shows the reply
- **Repertoires**: create a White/Black repertoire, import a PGN with
  variations, **add the current analysis line or the whole game tree** to it,
  and train it with
  **SM-2 spaced repetition** (due counts, ease, lapses, correct/wrong feedback
  and scheduled reviews)
- **Practice**: **Guess the move** scores your move against the game, **Sparring**
  plays from any FEN against the configured engine, and **Engine match** plays
  two configured engines against each other (per-engine options, depth, start
  FEN, pause/reset, live move list, result and checkmate detection).
- **Statistics**: games, results, players, events, collections and puzzles for
  the current database
- **Advanced database filters**: date range, result, Elo range, variant and
  sort (newest, oldest, game date, player names, longest) alongside the player,
  event, collection and position filters; every filter is a SQL predicate on
  the local store.
- **Keybinds**: previous/next move, start, end and flip are rebindable in
  Settings (browser key names such as `ArrowLeft`, `Home`, `End`, or a single
  letter), persist with the rest of the settings and work on every board.
- **Engine management**: a multi-engine list where each engine opens a
  **Configure** dialog with its own UCI options (Hash, Threads, MultiPV,
  Skill Level, UCI_Elo, Syzygy path) and a **Test engine** handshake that
  shows the engine's name, author and option count before you rely on it.
  Per-engine options override the global Threads/Hash for that engine.
- **Engine console**: a dock on the right of the analysis board with a
  persistent UCI session — start/stop the selected engine, send commands
  (`isready`, `position …`, `go depth 12`) and read the raw output.
- **Files**: import a `.pgn` by picking a file or dropping it anywhere on the
  window (up to 64 MB; a game that cannot be replayed is skipped, and the
  status names the first few skipped and why), recent-file history, and **Save PGN** on the analysis board (the
  download is named after the game; a line that is not a Library game saves as
  the board holds it, with its variant and start position).
- **Notations**: a board's paste box reads PGN, SAN or UCI move lists (either
  castling spelling), a UCI `position` command, FEN, X-FEN, Shredder-FEN and
  EPD, and names the ply that does not play. **Copy as** (board tools) copies
  the position or line as FEN, Shredder-FEN, EPD, PGN, SAN, UCI (standard or
  Chess960 castling) or a UCI `position` command; other variants copy FEN and
  PGN.
- **Library paging**: the Library lists 100 games at a time; **Show more
  games** adds the next 100 with the same filters.
- **Accounts**: link a **Lichess** username (plus, for private games, the name of an
  environment variable or keyring entry that holds a personal API token) or a **Chess.com** username; the Home screen shows
  the profile and rating and imports your games (Lichess: newest N; Chess.com:
  newest monthly archive). Links stay in the local database; the token
  itself is never stored there.
- **Game review extras**: **Cloud eval** fetches Lichess's cloud evaluation for
  the current position (depth, score, line), **Export report** downloads the
  classification as Markdown, and **Annotate game** writes NAGs (`!`, `?`,
  `??`, `!?`) and accuracy comments onto the mainline.
- **AI assistant with tools**: the Assistant chats with the Model URL, a
  provider registered in Settings, or KnightLM on LAMU, over an
  OpenAI-compatible `tools` API. The model can call
  `get_position`, `legal_moves`, `analyze`, `draw_arrow`, `draw_circle`,
  `clear_shapes` and `play_move`; server-side tools run in the app, board tools
  come back as actions that draw real arrows/circles or play the move. Plain
  `{"reply": …}` model servers still work.
- **Board customization**: pick custom light/dark square colours (saved with
  the theme as "Custom"), turn coordinates on or off, choose from the eight
  piece sets, and **upload a custom SVG set** (twelve files named `K.svg` …
  `p.svg`, or `wK.svg`/`bK.svg`). Custom sets are stored under
  `data_dir/pieces` and served read-only, with scripts in them switched off.
- **Language**: English and Spanish for the navigation, Home, Play, Database,
  Analysis, Game review, Practice, Openings, Puzzles, Tournaments, Assistant and
  Settings controls, dialogs, placeholders and the board's own labels, plus transient status messages (including counts and
  names), switchable in Settings and persisted. Server error text is shown
  verbatim. The board exposes an accessible group
  with a label per square ("e4, white pawn"), a skip link, aria labels on
  icon-only controls and live status announcements.
- **Settings**: engine binary, model URL, analysis depth, the look (Deep
  water, Hall light or dark, Informator), board theme, piece
  set, board colours, coordinates, engine Threads/Hash, Syzygy path and a
  **multi-engine list**
  (add/remove/select), sound options, move-animation speed, keybinds, the
  optional vision model and custom sound upload, all persisted in SQLite

Build and deploy:

```bash
cd frontend && ./deploy.sh                       # size-optimized release build, as shipped
cd frontend && RBC_FRONTEND_DEV=1 ./deploy.sh    # faster unoptimized build while iterating
```

The server serves `frontend/public` at `/`.

Styles live in `frontend/styles/`: `tokens.css` defines each look as one set of
colour and type tokens, `app.css` uses only those tokens, and `fonts.css` loads
the bundled OFL typefaces from `frontend/fonts/` (licences beside them), so the
app needs no network for fonts. `deploy.sh` copies both folders into `public/`;
`public_copies_match_their_sources` in `frontend/src/source_rules.rs` fails if
the copies (index.html, styles, fonts and sounds) drift.

## Desktop (Tauri)

`src-tauri/` is a native shell (own window, menus, installers) around the same
server and frontend. It uses Tauri's own mechanisms:

- **Server.** Starts the axum server in-process on a free loopback port
  (`RBC_PORT` pins one), waits for `/api/health`, then opens a native window
  on it. The browser build and the desktop build run identical code. The
  server serves the web assets from the bundled `frontend/` resource, so they
  are not compiled into the binary (`build.frontendDist` is `src-tauri/stub/`).
- **Open in browser.** View → Open in browser, or `--web` on the command line
  (also on a second launch, through single-instance), opens
  `/?rbc_token=...` in the system browser. The tab trades the token for its own
  cookie, so window and tab share the one server and database. The token
  appears in that tab's URL and history until it redirects, and in the
  browser's command line; it dies with the app.
- **Per-launch token.** Every launch mints a random token. The server refuses
  any request without it (`401`), so other local processes cannot use the
  API. The window opens `/?rbc_token=...` once and gets an `HttpOnly;
  SameSite=Strict` cookie; the shell itself sends `x-rbc-token`. The token is
  never logged. `RBC_DESKTOP_TOKEN` fixes it and `RBC_DESKTOP_PRINT_URL=1`
  prints the window URL, for tests. Browser mode (`rusty-brick-chess --open`)
  has no token and is unchanged.
- **Data.** The database lives in the app data directory
  (`~/.local/share/org.knightlm.rustybrickchess/` on Linux), never the cwd. An
  existing browser-mode database at `~/.local/share/rustybrickchess/` is kept
  in use; `RBC_DB` overrides both.
- **Stockfish** is bundled in the release installers (official Stockfish 19, GPL-3.0; see
  `docs/app/third-party.md`) as the `engine/` resource. Order: `STOCKFISH_PATH`, the bundled
  binary, then `stockfish` from `PATH` (or `/usr/games`, `/usr/local/bin`,
  `/opt/homebrew/bin`), else none ("No chess engine found" in Settings and on the engine
  routes). **File -> Choose engine...** or Settings overrides it. A local `just rbc-desktop-bundle`
  has no engine in it unless you run `scripts/fetch_bundled_stockfish.sh` first.
- **Single instance.** A second launch focuses the running window and hands it
  any `.pgn` files from its arguments (`tauri-plugin-single-instance`).
- **Window state.** Size, position and maximised state persist
  (`tauri-plugin-window-state`).
- **Open PGN.** File -> Open PGN..., dragging `.pgn` files onto the window, and
  opening a `.pgn` from the file manager (`fileAssociations`; macOS uses
  `RunEvent::Opened`) all import into the open database. File -> Open
  database... copies a `.db`/`.sqlite` file next to the app's own databases and
  switches to the copy. Imports refresh the UI via the `rbc-imported` DOM event.
- **Menus.** File, Edit (so copy/paste work on macOS), View, Window, Help, plus
  the macOS app menu, with native About and Quit.
- **Links** to other sites open in the system browser (`tauri-plugin-opener`).
- **Shutdown.** Quit (menu, window close, SIGTERM/SIGINT) stops the server and
  its engine processes before the app exits.

```bash
# needs webkit2gtk-4.1 + gtk3 development packages (see docs/app/running.md)
apps/rusty-brick-chess/frontend/deploy.sh   # build the web assets once
just rbc-desktop                            # run the desktop app (release build)
just rbc-desktop-bundle                     # .deb + .AppImage (+ .rpm) on Linux
just check-desktop                          # fmt, clippy, virtual-display smoke test
```

Icons live in `src-tauri/icons/`. The Linux bundles install a launcher entry
in the Games menu with the `.pgn` MIME association.

## Importing Lichess monthly dumps

Lichess publishes a monthly PGN dump of every rated standard game
(`lichess_db_standard_rated_YYYY-MM.pgn.zst`, tens of GB). The importer streams
it — decompress, split, filter on the tags, import — without unpacking it:

```bash
rusty-brick-chess import-dump \
  --file data/lichess_db_standard_rated_2026-09.pgn.zst \
  --db ~/.local/share/rustybrickchess/lichess-2026-09-slice.db \
  --max 1000000 \
  --index-positions
```

Options:

| flag | meaning |
|---|---|
| `--file` | the `.pgn.zst` dump |
| `--db` | output database (created if missing) |
| `--max N` | stop after importing N games |
| `--player NAME` | only games with that White/Black |
| `--date-from`, `--date-to` | `YYYY-MM-DD` range |
| `--min-elo`, `--max-elo` | either side's rating |
| `--result` | `1-0`, `0-1`, `1/2-1/2` or `*` |
| `--time-control` | exact value, e.g. `120+1` |
| `--index-positions` | keep the per-ply position index (position search) |
| `--batch N` | commit every N games (default 2000) |

The index costs roughly 2× the time and size: without it a game is ~8 KB,
with it ~19 KB (about 19 GB for a million games). Drop the flag for a
browse/search-only archive. A player filter is nearly free once the file has
been read, so `--player` plus `--max 0` imports one account's month in a single
pass. Progress is printed every few seconds; the output database appears in
the app's database switcher. After loading, the importer creates the indexes
and aggregations that keep a million-game database responsive: player/event
catalogs, the first-12-ply opening explorer table, and covering indexes for
position search. A million games with the position index is about 22 GB.

Position search returns up to 500 games per position; partial (piece-only)
search is refused above 5M indexed positions, where it cannot be answered
without scanning the whole table.

## Desktop bundles

`tauri.conf.json` points the shell at the bundled frontend. Build installers locally, or let
the release workflow do it on a pushed `v*` tag (see [releasing](../../docs/app/releasing.md)):

```bash
cd src-tauri
cargo tauri build                    # .deb/.rpm/.AppImage on Linux (cargo install tauri-cli --version "^2")
```

The release workflow builds on Linux, Windows and macOS runners. The macOS job has never run
because GitHub assigned no macOS runner, so no macOS installer exists. Installers are
**unsigned**, and there is **no auto-updater**: `tauri.conf.json` has no updater configuration,
no updater plugin is a dependency, and no signing key is set up. Adding one would be new work.

## Archives (Parquet)

For collections that outgrow the SQLite store (roughly beyond 2–5M games), move
them to Parquet instead of growing the per-ply position index:

```bash
rusty-brick-chess export-parquet --db games.db --out games.parquet
rusty-brick-chess import-parquet --file games.parquet --db archive.db
```

Exports carry id, tags, Elo, result, FEN, SAN moves, time control and variant.
Imports rebuild the catalogs and skip the position index by default (add
`--index-positions` when you need position search on the archive). They commit
every 2000 rows, so an app open on the same file keeps working, and an import
cut short keeps the rows committed before it stopped. A round-trip is covered
by a unit test.

## Schema and sessions

The database has a versioned schema (`schema_meta`); `GET /api/health` reports
`schema`. Migrations run on open, so older files upgrade in place.

Workspaces (open boards, their game, side to move, history ply and the active tab) are
stored twice: `localStorage` (`rbc.session.v1`) for instant restore and the server
(`/api/session`, keyed by a per-browser client id) so a cleared cache or another
window restores the same tabs.

## Backend status & En Croissant

The database layer is the ported module: **`crates/rbc-db`** — a Tauri-free,
SQLite-backed version of En Croissant's DB shape (games, collections,
annotations, position search, player/event catalogs) with no `AppState`,
`specta`, DuckDB or AIX dependency. PGN import uses `pgn-reader` + `shakmaty`;
positions are indexed per ply so position search is a SQL lookup. Opening names
come from the CC0 `lichess-org/chess-openings` tables (vendored); puzzles from
the CC0 Lichess puzzle CSV (a sample is seeded, full CSV import supported).

Engine analysis is `knightlm-engine` (`vampirc-uci`); classification is
`brick-chess-analysis`. The frontend speaks all of it over `/api`.

En Croissant's own backend (GPL-3.0) is Tauri-coupled and DuckDB-backed and is not used here;
`crates/rbc-db` is a separate SQLite implementation of the same domain shape.

## License

AGPL-3.0-only. Backend design inspired by En Croissant (GPL-3.0) and Lichess
(AGPL-3.0); move-classification thresholds and accuracy follow Lichess's
published model; Expected Points is an independent implementation of the
public model shape, not chess.com's proprietary code.

## Redesign parity verification

[The plan](../../docs/app/ui-redesign/plan.md) maps all 60 current-function checks. [The checkpoint](../../docs/app/ui-redesign/status.md) records coverage and the remaining cutover blockers.

From the repository root, use a matching built server and deployed frontend:

```bash
priority-build just check-apps
python3 -B scripts/check_rbc_browser.py \
  --server apps/rusty-brick-chess/target/debug/rusty-brick-chess \
  --static apps/rusty-brick-chess/frontend/public \
  --evidence /mnt/4tb/artifacts/KnightLM/keep/NEW-RUN
```

The harness copies the binary/assets/scripts, verifies served hashes, and owns its databases, ports and process groups. Do not start it while `frontend/deploy.sh` is rebuilding `public/`. Optional suite stems select a smaller slice. Stockfish must be installed for engine checks; provider discovery checks need a responsive local endpoint.

`live_model_controls` and `live_online_accounts` are explicit opt-ins, omitted from the default suite. The first needs installed LAMU, the registered KnightLM model and enough free VRAM; it starts a private gateway and unloads only a verified test-owned runtime. The second imports public games from Lichess/Chess.com into a disposable database. Neither supplies an authenticated Lichess token or qualifies inaccessible live explorer/audio/platform paths.

Validate the evidence ledger with `python3 scripts/check_rbc_ui_parity.py LEDGER --build FINGERPRINT`; repeat `--id RBCUI-…` to check a verified slice. A full cutover requires all 60 rows to pass for the candidate fingerprint. Deterministic fixtures establish only their named UI contracts.
