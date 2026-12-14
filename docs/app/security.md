# Security review

What follows is the review behind `t-69c9`, with the findings and the tests that
hold them. It is deliberately specific: a claim without a test is listed as
unverified rather than as done.

## Credentials

**No credential is persisted.** An API key lives in `ProviderConfig.api_key` in
memory, is used only to build the `Authorization` header, and is never written
through `set_setting`, never stored in a table, and never placed in a stored
turn. Audited by reading every `set_setting` call site and every table that
could hold one; every other `token` in `rbc-db` is a model token count or
budget, or a move token of a puzzle line.

**A key does not leak through errors.** The provider's error type carries a
code, a message, a retryable flag and the provider's own code — never the key.
Asserted in `the_key_never_appears_in_an_error`, including the `Debug` of the
error, because that is what a log actually writes.

**The header is the only place a key appears.** `the_key_travels_in_the_authorization_header_and_not_in_the_body`
drives a real HTTP request at the in-process mock server and asserts the header
is `Bearer <key>` and the JSON body does not contain it.

Human accounts (Lichess, chess.com) take a token *reference*, as providers do: the name of an
environment variable or a `keyring:<service>/<account>` entry. A raw token is refused, only the
reference is stored, and the API reports only `has_token` back.

## SQL

Every statement that interpolates does so with a **fixed** fragment: table names
come from literal lists (`["positions", "annotations", ...]`), and the WHERE
clauses in the game query are built from constant strings with values bound as
`?` parameters. No user text reaches a statement by concatenation. Verified by
reading every `format!("SELECT|INSERT|UPDATE|DELETE ...")` site in `rbc-db`.

## Policy and approvals

- **A denied tool is not called.** The decision is available before the call, so
  a refusal is a refusal and not a call whose result was discarded.
  `agent_loop_refuses_a_denied_tool_without_calling_the_host` in
  `crates/ai/tests/agent_loop.rs` keeps a host that records calls and asserts
  that none arrive.
- **Mode gating is what keeps structural writes out of a game.** `write_note` is
  a *board* write and is legitimately allowed during Play; the tools the policy
  refuses there are the structural study writes (`create_study`,
  `add_chapter`). This corrected a wrong assumption on my part and is worth
  stating plainly, because "study writes are blocked" reads as if all writing is.
- **A board write in Chat needs approval**, and only a granted `board-write`
  scope changes that.
- **An approval is answered once.** Covered by `crates/ai/tests/approvals.rs`:
  a second answer, an expired request and an unknown id are all refused.
- **A refused write leaves the board alone**, which
  `crates/ai/tests/write_tools.rs` asserts on a stale revision.

## Model output

A model's reply is validated before it is recorded: an illegal move is retried
with the reason and then fails the turn with the board untouched, so a model
cannot talk its way onto the board. `a_model_reply_that_is_not_a_legal_move_is_never_recorded`.

## MCP

The server landed after this review began, so these two items are now
demonstrated rather than deferred.

**Authentication.** `POST /mcp` compares the bearer token before it dispatches
anything, and answers 401 without a body so a caller without the token learns
nothing else. The comparison accumulates differences across the whole string:
a near miss is not a timing signal about how much matched. A missing header, an
empty value, a scheme with no token, a short token and a long token are each
refused (`a_token_must_match_exactly`). stdio needs no token because it inherits
process trust — the parent process already runs as this user with this database.

**The desktop launch guard.** The desktop app refuses every request without its
per-launch token, with one exception: `POST /mcp` carrying an `Authorization:
Bearer` header passes the guard, because an MCP client cannot hold the launch
token. That route then compares the bearer with the MCP token as above, and
answers nothing else. The exception is the exact path and method: a bearer on
any other route, on `/mcp/`, or on a `GET` is refused by the guard
(`a_bearer_opens_post_mcp_and_nothing_else`, and end to end in
`tests/launch_token.rs`).

**The browser boundary.** Browser mode has no launch token, and any page in
any browser on the computer can address a loopback port. Every build therefore
refuses, before any route runs (`src/origin_guard.rs`, `tests/origin_boundary.rs`):

- a `Host` that is neither `localhost` nor an IP address, so a page reached
  through DNS rebinding (`evil.example` resolving to `127.0.0.1`) reads nothing,
  the MCP token included;
- an `Origin` other than the server's own (or `null`), so a cross-site page
  cannot post to the API;
- a write with a form `Content-Type` (`text/plain`, urlencoded, multipart)
  unless it carries the app's `x-rbc: 1` header, for browsers that leave
  `Origin` off a form post;
- `PUT /api/mcp/scopes`, `POST /api/mcp/rotate` and
  `POST /api/ai/approvals/{id}/approve|deny` without `x-rbc: 1` or a same-origin
  `Origin`, so a client that was handed only a URL or an approval id cannot
  grant itself scopes or approve its own request. A local process that sets the
  header on purpose is not stopped; that is the limit of an app without
  accounts.

Every response carries `X-Frame-Options: DENY` and
`Content-Security-Policy: frame-ancestors 'none'`, so no site can frame the app
and steer a click onto Approve. The server prints a warning when `RBC_ADDR`
binds an address other computers can reach (`0.0.0.0`, a LAN address) without
a launch token: anyone who can reach it can use the whole app.

**Auto-approve scopes.** `PUT /api/mcp/scopes` stores the scopes MCP may take
without asking and refuses the whole write if one name is not a scope, so a
typo cannot quietly grant nothing or something else. Each change is audited
(`mcp.scopes`).

**Resource traversal.** `rbc://` uris are matched against a fixed list of shapes
(`workspace/{id}`, `board/{id}`, `board/{id}/history`, `study/{id}`,
`study/{id}/chapter/{c}`, `match/{id}`, `match/{id}/pgn`, `game/{id}` with a
numeric id). Anything else resolves
to nothing, so `rbc://../../etc/passwd`, `rbc://board/../workspaces`,
`file:///etc/passwd` and a bare `/etc/passwd` are all refused
(`a_resource_path_cannot_escape_into_another_resource`), while a known uri still
reads (`a_known_resource_still_reads`) — a wall that also blocked real uris would
be its own bug.

**The policy applies to MCP calls.** This was a real hole: `tools/call` called
the host directly, so an MCP client bypassed the policy entirely. It now goes
through `decide()` with `Origin::Mcp`; a write without a grant returns
`approval_required` with a changeset summary and runs nothing.

**Rate limit.** 240 requests a minute per client address (all local clients
share one budget), measured: 240 answered, then 429s.

## Destructive actions

Reviewed every path that changes stored content, since the design says
destructive actions always prompt:

| Path | Guard |
|---|---|
| board write (in-app) | policy → approval, then revision check in the repository |
| board write (MCP) | policy → `approval_required`, nothing runs until a person approves |
| study content | `StudyContent` scope, never granted to MCP by default |
| board delete/overwrite | immutability: a locked or published board refuses and offers a copy |
| approval answer | one answer per request; a second is refused, expiry closes the rest |

No tool in the registry is classified `Destructive` yet.
`destructive_denied_without_destructive_scope` in `crates/ai/src/policy.rs`
checks the rule on a made-up one: it needs approval until the `destructive`
scope is granted, and no other scope counts.

- **Transport security** is out of scope: the server binds loopback by default
  and has no TLS story. That belongs to a deployment decision, not to this code.

## Reproducing

```bash
cargo test -p rbc-ai --test security --test agent_loop --test approvals --test write_tools
cargo test -p rbc-ai --lib policy
```
