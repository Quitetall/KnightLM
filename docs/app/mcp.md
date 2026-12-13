# Using RustyBrickChess over MCP

RustyBrickChess is an **MCP server**: an agent (Claude Desktop, opencode, an IDE
agent, a script) calls its chess and study tools, reads its boards as resources,
and asks for its prompts. This page is how to connect and what the surface is.

The web-server build (`rusty-brick-chess`) serves the app and MCP from one
binary, over stdio or HTTP. The desktop app serves MCP over HTTP only. Either
way an MCP client shares the database the app uses, so an agent and a person
working at the same desk see the same boards.

**Settings → MCP (agents)** shows everything below for the app you are running:
the HTTP address, the stdio command with the database it opens, the token (with
Show and Rotate), and which writes an agent may make without asking.

## Connecting

### stdio (Claude Desktop, opencode)

The server speaks JSON-RPC on stdin and stdout, one message per line. stdio
**inherits process trust** — the parent process already runs as you with your
database — so it needs no token.

Claude Desktop, in `claude_desktop_config.json`:

```json
{
  "mcpServers": {
    "rusty-brick-chess": {
      "command": "/path/to/rusty-brick-chess",
      "args": ["mcp"],
      "env": { "RBC_DB": "/home/you/.local/share/rustybrickchess/rusty-brick-chess.db" }
    }
  }
}
```

`RBC_DB` must name the database the app uses, or the agent sees an empty one.
Settings shows the exact command for the app you are running. The defaults:

- web-server build: `$XDG_DATA_HOME/rustybrickchess/rusty-brick-chess.db`,
  else `~/.local/share/rustybrickchess/rusty-brick-chess.db`, else (Windows)
  `%APPDATA%\rustybrickchess\rusty-brick-chess.db`; with none of these set it
  asks for `RBC_DB` rather than use the current folder;
- desktop app: `rusty-brick-chess.db` in its data directory,
  `~/.local/share/org.knightlm.rustybrickchess/` on Linux,
  `~/Library/Application Support/org.knightlm.rustybrickchess/` on macOS and
  `%APPDATA%\org.knightlm.rustybrickchess\` on Windows (unless a database already
  existed at the web-server default, which it then keeps using).

opencode, in `opencode.json`:

```json
{
  "mcp": {
    "rusty-brick-chess": {
      "type": "local",
      "command": ["/path/to/rusty-brick-chess", "mcp"],
      "environment": { "RBC_DB": "/home/you/.local/share/rustybrickchess/rusty-brick-chess.db" },
      "enabled": true
    }
  }
}
```

Without `RBC_DB` the server opens the web-server default. An MCP process and
the app on the same file are two writers to one SQLite database — fine for
reads, and writes are revision-checked.

stdio needs the web-server build: the desktop app ships no binary that can run
it. A desktop user connects over HTTP, below, or runs the web-server build with
`RBC_DB` set to the desktop database.

### Streamable HTTP (local agents, several clients)

```bash
rusty-brick-chess            # serve; the app and POST /mcp share one process
curl -s http://127.0.0.1:8090/api/mcp/config
```

```json
{
  "http": "http://127.0.0.1:8090/mcp",
  "stdio": "RBC_DB='/home/you/.local/share/rustybrickchess/rusty-brick-chess.db' rusty-brick-chess mcp",
  "token": "mcp-…",
  "protocol": "2025-06-18",
  "max_message_bytes": 1048576,
  "requests_per_minute": 240,
  "connections": 0,
  "auto_approve": []
}
```

### From the desktop app

The desktop app listens on a loopback port of its own, behind a per-launch
token. `POST /mcp` with an `authorization: Bearer <MCP token>` header is let
through to the MCP route, which checks that token; a bearer opens no other
route. Settings shows the address, port included. The port changes at each
launch unless `RBC_PORT` pins it (set it in the environment the app starts in),
so pin it before you write it into an agent's configuration. `stdio` is `null`
here.

Every HTTP request carries the token:

```bash
curl -s -X POST http://127.0.0.1:8090/mcp \
  -H "authorization: Bearer $TOKEN" \
  -H 'content-type: application/json' \
  -d '{"jsonrpc":"2.0","id":1,"method":"tools/list"}'
```

Without it the answer is `401` and nothing else. **Rotate** in Settings (or
`POST /api/mcp/rotate`) issues a new token and invalidates the old one
immediately. The token and the scopes MCP may take without asking belong to this
install, not to a database file: they are kept in `app-config.json` in the data
directory (`RBC_DATA`), so opening a database someone else made cannot bring a
token they know or grant a scope. The desktop listener binds loopback only.
The web-server build binds `RBC_ADDR` (`127.0.0.1:8090` by default) and warns
when that address is reachable from other computers.

The app's own routes are for its own pages. A request whose `Host` is not
`localhost` or an IP address, or whose `Origin` is another site's, is refused
with `403`. A script that calls `POST /api/mcp/rotate`, `PUT /api/mcp/scopes`
or approves a request sends the header the app's pages send:

```bash
curl -s -X POST http://127.0.0.1:8090/api/mcp/rotate -H 'x-rbc: 1'
```

`POST /mcp` needs only the bearer token, so a client may reach it under any
name that leads to this computer, such as `host.docker.internal` from a
container.

A client address gets 240 requests a minute (all local clients share one
budget); past that it gets `429`. A message over 1 MiB is refused.

## The surface

### Tools

The same registry the in-app assistant uses, with the same schemas: read tools
(`get_position`, `get_history`, `legal_moves`, `analyze`, `evaluate`,
`list_boards`, …), board
writes (`play_move`, `draw_arrow`, `annotate`, `write_note`, `create_board`,
`copy_board`), study writes (`create_study`, `add_chapter`,
`add_board_to_chapter`, `reorder_chapters`, `publish_study`, `write_study_text`)
and `approval_status` for polling. `tools/list` is the authority; ask it rather
than hardcoding names.

The read tools answer from the app's own sources:

- `analyze` and `evaluate` run the engine chosen in Settings, one analysis at a
  time in one of the server's engine slots; without an engine they say so.
- `opening_explorer` reads the stored games (`source` `local`, the default), or
  the Lichess explorer (`lichess`, `masters`) through the app's cache, with the
  Lichess token from Settings when there is one.
- `search_database` takes a FEN (the games that reached that position) or a
  player's name; each sample carries its `game_id`.
- `get_game` reads one of those games by its `game_id`: its tags, SAN main line
  and PGN, the same game `rbc://game/{id}` serves.
- `tablebase` is listed only when Settings names a Syzygy path; it covers
  standard chess positions of up to 7 pieces that the tables on that path hold.

There is deliberately **no** chat, no Lua, no settings, no provider keys and no
access to AI sessions over MCP.

### Writes and approvals

A write that changes stored content is not performed on the spot. The call
returns:

```json
{
  "status": "approval_required",
  "approval_id": "…",
  "changeset_summary": "play_move changes stored content and needs approval before it runs",
  "poll": "approval_status"
}
```

A person sees it in the app's approval queue: the Assistant's **Approvals**
button counts the waiting requests, and the app reads the queue every 15
seconds while it is open. Your client polls:

```json
{"name": "approval_status", "arguments": {"approval_id": "…"}}
```

which answers `pending`, `approved`, `denied` or `expired` (a request past its
15-minute deadline is `expired` when you poll it). Approving runs the write the
person reviewed, and the answer says what became of it:

```json
{"status": "approved", "applied": true, "revision": 7, "summary": "played e4"}
{"status": "approved", "applied": false, "revision": null,
 "refusal": {"code": "conflict", "summary": "the board moved to revision 8; re-read it and retry"}}
```

A refusal means nothing was written: re-read the board and ask again. Nothing
runs while a request is pending.

The approval card says what the write would change ("adds arrow e2-e4",
"annotates Nf3 (ply 3): ?! …", "rewrites the notes"), worked out by the same code
the write runs.

A person may let MCP make some writes without asking, in Settings → MCP
(agents) → **Allow without asking**: board changes (`board-write`), study
content (`study-content`) or deletions (`destructive`). Each is separate, and
all are off by default. `PUT /api/mcp/scopes` with `{"scopes": [...]}` and the
`x-rbc: 1` header does the same and refuses a name that is not a scope.

### Resources

Read-only snapshots, revision-stamped in the payload:

```text
rbc://workspaces
rbc://workspace/{id}             the workspace and its boards
rbc://board/{id}
rbc://board/{id}/history
rbc://study/{id}
rbc://study/{id}/chapter/{chapter_id}
rbc://match/{id}
rbc://match/{id}/pgn
rbc://game/{id}                  a Library game and its PGN
```

`rbc://game/{id}` is not in `resources/list` (a library can hold millions of
games); find ids with `search_database`.

Any other uri resolves to nothing. Subscriptions are not offered in this
release; poll or re-read.

### Prompts

`analyze_position` (`board_id`) and `review_game` (`game_id`): fixed templates,
identical output for identical arguments. Each names the resource to read its
subject from (`rbc://board/{id}`, `rbc://game/{id}`).

## Checking a connection

```bash
./scripts/check_mcp.sh
```

Builds the binary, seeds a scratch database and runs both clients (stdio and
HTTP) through initialization, listing, a read, a write that must ask for
approval, polling and a rotation. It prints `MCP_STDIO_PASS` and `MCP_HTTP_PASS`
or the reason it stopped.

## Limits worth knowing

- MCP cannot see or change app settings, AI sessions or provider keys.
- Writes are revision-checked; a board that is locked or published refuses and
  offers a copy, over MCP as in the app.
- The approval queue is shared between the app and MCP: one queue, one audit log.
  Every approval transition, expiry included, is written to `ai_audit`, and the **Approvals**
  panel's **History** lists the newest rows: when, who asked (the Assistant or
  an MCP agent), which tool, and what happened.
- Errors are results, not exceptions: an unknown tool or bad arguments come back
  as JSON-RPC errors, and a tool that refuses says so in its result.
