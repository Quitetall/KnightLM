//! The MCP transports: a bearer-token HTTP endpoint and a stdio server.
//!
//! The protocol lives in `rbc_ai::mcp`; this module owns the two ways a request
//! can arrive, the token that HTTP requires, and the limits a transport has to
//! impose. Both transports use the same tool registry, host and approval queue,
//! which is the design's "one registry, one queue, one audit log".

use axum::{
    Extension, Json,
    extract::{ConnectInfo, State},
    http::{
        HeaderMap, StatusCode,
        header::{AUTHORIZATION, HOST},
    },
};
use serde_json::{Value, json};

use crate::api::{ApiError, AppState, blocking, lock};

/// The scopes MCP may take without asking, the same for both transports.
///
/// None by default: the design's rule is that board writes prompt for MCP and
/// study/destructive always do, so an auto-approve is something a person turns
/// on deliberately, in this install's config (see [`mcp_scopes`]).
fn mcp_profile(data_dir: &std::path::Path) -> rbc_ai::policy::PermissionProfile {
    let mut profile = rbc_ai::policy::PermissionProfile::default();
    for scope in granted(data_dir) {
        profile.grant(rbc_ai::policy::Origin::Mcp, scope);
    }
    profile
}

/// The scopes the config grants. A config that does not read grants none.
fn granted(data_dir: &std::path::Path) -> Vec<rbc_ai::policy::PermissionScope> {
    let stored = crate::app_config::load(data_dir)
        .map(|config| config.mcp_auto_approve)
        .unwrap_or_default();
    stored
        .split(',')
        .filter_map(|name| rbc_ai::policy::PermissionScope::parse(name.trim()))
        .collect()
}

/// The design's per-client budget: generous for a working agent, a wall for
/// one stuck in a loop.
const REQUESTS_PER_MINUTE: u32 = 240;

/// The process-wide limiter, keyed by client address.
fn rate_limit() -> &'static RateLimiter {
    use std::sync::OnceLock;
    static LIMITER: OnceLock<RateLimiter> = OnceLock::new();
    LIMITER
        .get_or_init(|| RateLimiter::new(REQUESTS_PER_MINUTE, std::time::Duration::from_secs(60)))
}

/// The token, generating one the first time it is asked for. It lives in this
/// install's config: a database file cannot bring a token its author knows.
fn ensure_token(data_dir: &std::path::Path) -> anyhow::Result<String> {
    match crate::app_config::load(data_dir)?.mcp_token {
        Some(token) if !token.trim().is_empty() => Ok(token),
        _ => {
            let fresh = new_token()?;
            crate::app_config::update(data_dir, |config| {
                config
                    .mcp_token
                    .clone()
                    .filter(|token| !token.trim().is_empty())
                    .unwrap_or_else(|| {
                        config.mcp_token = Some(fresh.clone());
                        fresh
                    })
            })
        }
    }
}

/// A fresh token: "mcp-" and the launch guard's 256 random bits.
fn new_token() -> std::io::Result<String> {
    Ok(format!("mcp-{}", crate::launch_guard::new_token()?))
}

/// Compare the presented bearer token with the stored one, in constant time
/// over equal lengths.
fn token_matches(presented: Option<&str>, expected: &str) -> bool {
    presented.is_some_and(|value| {
        crate::launch_guard::same(value.strip_prefix("Bearer ").unwrap_or(value), expected)
    })
}

/// A per-client rate limit: a fixed window, because a local agent either
/// bursts briefly or is stuck in a loop, and a window is enough to tell them
/// apart.
pub struct RateLimiter {
    window: std::time::Duration,
    limit: u32,
    seen: std::sync::Mutex<std::collections::HashMap<String, (std::time::Instant, u32)>>,
}

impl RateLimiter {
    /// `limit` requests per `window`, per client.
    pub fn new(limit: u32, window: std::time::Duration) -> Self {
        Self {
            window,
            limit,
            seen: std::sync::Mutex::new(std::collections::HashMap::new()),
        }
    }

    /// Whether this client may make another call now.
    pub fn allow(&self, client: &str) -> bool {
        let now = std::time::Instant::now();
        let mut seen = lock(&self.seen);
        // Forget clients that have been quiet for a window, so the map does
        // not grow with every client that ever connected.
        seen.retain(|_, (started, _)| now.duration_since(*started) < self.window);
        let entry = seen.entry(client.to_string()).or_insert((now, 0));
        if now.duration_since(entry.0) >= self.window {
            *entry = (now, 0);
        }
        if entry.1 >= self.limit {
            return false;
        }
        entry.1 += 1;
        true
    }

    /// How many clients are inside the current window.
    pub fn connections(&self) -> usize {
        lock(&self.seen).len()
    }
}

/// `POST /mcp` — one JSON-RPC message in, one response out.
///
/// Streamable HTTP without the optional SSE stream: every call answers on the
/// same response, which is what an agent needs and what a `tools/call` produces.
pub async fn mcp_http(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
    body: axum::body::Bytes,
) -> Result<(StatusCode, Json<Value>), ApiError> {
    let presented = headers
        .get(AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        .map(str::to_owned);
    // The client is the peer's address, not a header it chooses, and not its
    // port, so reconnecting buys no fresh budget. Every loopback client shares
    // one; a router driven without connection info (tests) shares one too.
    let client = peer.map_or_else(
        || "loopback".to_owned(),
        |Extension(ConnectInfo(addr))| addr.ip().to_string(),
    );
    // A tool call reads and writes the database, so the whole message is
    // answered off the async workers.
    blocking(move || {
        let expected = ensure_token(&state.data_dir)?;
        if !token_matches(presented.as_deref(), &expected) {
            // Not 401 with a body: a caller without the token learns nothing else.
            return Err(ApiError::Unauthorized);
        }
        if body.len() > rbc_ai::mcp::MAX_MESSAGE_BYTES {
            return Err(ApiError::BadRequest("message too large".into()));
        }
        if !rate_limit().allow(&client) {
            return Err(ApiError::TooManyRequests);
        }
        let request: Value = serde_json::from_slice(&body)
            .map_err(|error| ApiError::BadRequest(format!("invalid JSON: {error}")))?;
        Ok(match answer(&state, &request) {
            Some(reply) => (StatusCode::OK, Json(reply)),
            // A notification: accepted, nothing to say.
            None => (StatusCode::ACCEPTED, Json(json!(null))),
        })
    })
    .await?
}

/// One JSON-RPC message answered, the same way for both transports: the
/// builtin tools over this database, with the configured engine and the app's
/// sources. Blocking: a tool call reads and writes the database and may run
/// an engine.
fn answer(state: &AppState, request: &Value) -> Option<Value> {
    let registry = rbc_ai::tools::ToolRegistry::builtin();
    let info = rbc_ai::mcp::ServerInfo::default();
    let settings = state
        .db
        .settings()
        .map(|stored| crate::api::settings_from(&stored, state))
        .map_err(|error| format!("the settings could not be read: {error}"));
    let engine = crate::ai_host::SlotEngine::new(settings);
    let mut host = crate::ai_host::SessionHost::new(
        &state.db,
        "mcp",
        Some(&engine),
        "mcp",
        rbc_ai::policy::Origin::Mcp,
    );
    let id = request.get("id").cloned();
    let resources = BoardResources { db: &state.db };
    let profile = mcp_profile(&state.data_dir);
    let dispatched =
        rbc_ai::mcp::dispatch(request, &registry, &mut host, &resources, &profile, &info);
    rbc_ai::mcp::response(id.as_ref(), dispatched)
}

/// `GET /api/mcp/config` — what a client needs to connect, never more.
pub async fn mcp_config(
    State(state): State<AppState>,
    guarded: Option<Extension<crate::launch_guard::Guarded>>,
    headers: HeaderMap,
) -> Result<Json<rbc_wire::McpConfig>, ApiError> {
    let data_dir = state.data_dir.clone();
    let (token, auto_approve) =
        blocking(move || Ok::<_, anyhow::Error>((ensure_token(&data_dir)?, granted(&data_dir))))
            .await??;
    // Where this request arrived is where a client can connect: in the desktop
    // app that is its own port, not RBC_ADDR.
    let addr = headers
        .get(HOST)
        .and_then(|host| host.to_str().ok())
        .filter(|host| !host.is_empty())
        .map_or_else(crate::addr_from_env, str::to_owned);
    // The desktop app serves behind its launch guard and ships no server
    // binary, so there is no stdio command to give.
    let stdio = guarded
        .is_none()
        .then(crate::db_path_from_env)
        .and_then(Result::ok)
        .map(|db| stdio_command(&db));
    Ok(Json(rbc_wire::McpConfig {
        http: format!("http://{addr}/mcp"),
        stdio,
        token,
        protocol: rbc_ai::mcp::PROTOCOL_VERSION.to_owned(),
        max_message_bytes: rbc_ai::mcp::MAX_MESSAGE_BYTES,
        requests_per_minute: REQUESTS_PER_MINUTE,
        connections: rate_limit().connections(),
        auto_approve,
    }))
}

/// The command an agent runs to reach this database over stdio. The path is
/// made absolute: the agent starts it from its own working directory, where a
/// relative RBC_DB would open another, empty database.
fn stdio_command(db: &std::path::Path) -> String {
    let db = std::path::absolute(db).unwrap_or_else(|_| db.to_path_buf());
    format!(
        "RBC_DB='{}' rusty-brick-chess mcp",
        db.display().to_string().replace('\'', r"'\''")
    )
}

/// `PUT /api/mcp/scopes` — every scope MCP may take without asking. An
/// unknown name refuses the whole write, so a typo cannot quietly grant
/// nothing.
pub async fn mcp_scopes(
    State(state): State<AppState>,
    Json(body): Json<rbc_wire::McpScopes>,
) -> Result<Json<rbc_wire::McpScopes>, ApiError> {
    let mut scopes = Vec::new();
    for name in &body.scopes {
        let scope = rbc_ai::policy::PermissionScope::parse(name.trim())
            .ok_or_else(|| ApiError::BadRequest(format!("unknown scope: {name}")))?;
        if !scopes.contains(&scope) {
            scopes.push(scope);
        }
    }
    scopes.sort();
    let names: Vec<String> = scopes.iter().map(|scope| scope.to_string()).collect();
    let stored = names.join(",");
    let data_dir = state.data_dir.clone();
    let saved = stored.clone();
    blocking(move || {
        crate::app_config::update(&data_dir, |config| config.mcp_auto_approve = saved)
    })
    .await??;
    state
        .with_db(move |db| {
            let _ = db.append_audit(
                "person",
                "mcp.scopes",
                "setting",
                "mcp_auto_approve",
                &json!({ "scopes": stored }).to_string(),
            );
            Ok(())
        })
        .await?;
    Ok(Json(rbc_wire::McpScopes { scopes: names }))
}

/// `POST /api/mcp/rotate` — a new token, invalidating the old one.
pub async fn mcp_rotate(
    State(state): State<AppState>,
) -> Result<Json<rbc_wire::McpToken>, ApiError> {
    let token = new_token()?;
    let stored = token.clone();
    let data_dir = state.data_dir.clone();
    blocking(move || {
        crate::app_config::update(&data_dir, |config| config.mcp_token = Some(stored))
    })
    .await??;
    Ok(Json(rbc_wire::McpToken { token }))
}

/// The stdio server: one JSON-RPC message per line, answered on stdout.
/// Blocking: run it off the async workers.
///
/// stdio inherits process trust, so there is no token here; the parent process
/// already runs as this user with this database. It may take the scopes a
/// person granted for MCP without asking again.
pub fn serve_stdio(state: &AppState) -> anyhow::Result<()> {
    use rbc_ai::mcp::{RpcError, error_response};
    use std::io::{BufRead, Write};
    let stdin = std::io::stdin();
    let mut stdout = std::io::stdout();
    for line in stdin.lock().lines() {
        let line = line?;
        if line.trim().is_empty() {
            continue;
        }
        let reply = if line.len() > rbc_ai::mcp::MAX_MESSAGE_BYTES {
            Some(error_response(RpcError::invalid_request(
                "message too large",
            )))
        } else {
            match serde_json::from_str::<Value>(&line) {
                Ok(request) => answer(state, &request),
                Err(error) => Some(error_response(RpcError::parse(format!(
                    "invalid JSON: {error}"
                )))),
            }
        };
        if let Some(reply) = reply {
            writeln!(stdout, "{reply}")?;
            stdout.flush()?;
        }
    }
    Ok(())
}

// --- the resources the server publishes ------------------------------------

/// Read-only snapshots of this database, addressed by `rbc://` uri.
///
/// Every read is a snapshot: the revision travels in the payload, so a client
/// can tell one picture of a board from the next. Nothing here writes, and
/// nothing here can reach an AI session, a provider key or a setting beyond the
/// MCP token that the config route already owns.
pub struct BoardResources<'a> {
    pub db: &'a rbc_db::Db,
}

impl rbc_ai::mcp::Resources for BoardResources<'_> {
    fn list(&self) -> Vec<rbc_ai::mcp::ResourceEntry> {
        let mut out = vec![rbc_ai::mcp::ResourceEntry {
            uri: "rbc://workspaces".into(),
            name: "Workspaces".into(),
            description: "Every workspace with its kind and board count.".into(),
            revision: None,
        }];
        for workspace in self.db.workspaces(false).unwrap_or_default() {
            out.push(rbc_ai::mcp::ResourceEntry {
                uri: format!("rbc://workspace/{}", workspace.id),
                name: workspace.title.clone(),
                description: "A workspace.".into(),
                revision: None,
            });
            for board in self
                .db
                .boards("workspace", &workspace.id)
                .unwrap_or_default()
            {
                out.push(rbc_ai::mcp::ResourceEntry {
                    uri: format!("rbc://board/{}", board.id),
                    name: board.title.clone(),
                    description: format!("A board at revision {}.", board.revision),
                    revision: Some(board.revision),
                });
                out.push(rbc_ai::mcp::ResourceEntry {
                    uri: format!("rbc://board/{}/history", board.id),
                    name: format!("{} history", board.title),
                    description: "The move history of a board.".into(),
                    revision: Some(board.revision),
                });
            }
        }
        for study in self.db.studies().unwrap_or_default() {
            out.push(rbc_ai::mcp::ResourceEntry {
                uri: format!("rbc://study/{}", study.id),
                name: study.title.clone(),
                description: "A study.".into(),
                revision: Some(study.current_version),
            });
        }
        out
    }

    fn read(&self, uri: &str) -> Option<rbc_ai::mcp::ResourceContent> {
        let rest = uri.strip_prefix("rbc://")?;
        let parts: Vec<&str> = rest.split('/').collect();
        match parts.as_slice() {
            ["workspaces"] => Some(json_resource(
                uri,
                serde_json::to_value(self.db.workspaces(false).ok()?).ok()?,
                None,
            )),
            ["workspace", id] => {
                let workspace = self.db.workspace(id).ok()??;
                let boards = self.db.boards("workspace", id).unwrap_or_default();
                Some(json_resource(
                    uri,
                    serde_json::json!({
                        "workspace": workspace,
                        "boards": boards.iter().map(|b| serde_json::json!({
                            "id": b.id, "title": b.title, "revision": b.revision,
                        })).collect::<Vec<_>>(),
                    }),
                    None,
                ))
            }
            ["board", id] => {
                let board = self.db.board(id).ok()??;
                let revision = board.revision;
                Some(json_resource(
                    uri,
                    serde_json::to_value(&board).ok()?,
                    Some(revision),
                ))
            }
            ["board", id, "history"] => {
                let board = self.db.board(id).ok()??;
                let content: rbc_ai::board::BoardContent =
                    rbc_ai::board::BoardContent::parse(&board.content_json).ok()?;
                Some(json_resource(
                    uri,
                    serde_json::json!({
                        "board_id": board.id,
                        "start_fen": board.start_fen,
                        "moves": content.moves,
                        "revision": board.revision,
                    }),
                    Some(board.revision),
                ))
            }
            ["study", id] => {
                let study = self.db.study(id).ok()??;
                let revision = study.current_version;
                let chapters = self.db.chapters(id).unwrap_or_default();
                Some(json_resource(
                    uri,
                    serde_json::json!({"study": study, "chapters": chapters}),
                    Some(revision),
                ))
            }
            ["study", id, "chapter", chapter_id] => {
                let study = self.db.study(id).ok()??;
                let chapters = self.db.chapters(id).unwrap_or_default();
                let chapter = chapters.into_iter().find(|c| &c.id == chapter_id)?;
                Some(json_resource(
                    uri,
                    serde_json::to_value(&chapter).ok()?,
                    Some(study.current_version),
                ))
            }
            ["game", id] => {
                let id: i64 = id.parse().ok()?;
                let game = self.db.get(id).ok()??;
                let pgn = self.db.export_pgn(id).ok().flatten();
                Some(json_resource(
                    uri,
                    serde_json::json!({"game": game, "pgn": pgn}),
                    None,
                ))
            }
            ["match", id] => {
                let row = crate::domain_api::sealed_row(self.db.ai_match(id).ok()??);
                Some(json_resource(
                    uri,
                    serde_json::json!({"id": row.id, "pgn": row.pgn, "state": row.state_json}),
                    None,
                ))
            }
            ["match", id, "pgn"] => {
                let row = crate::domain_api::sealed_row(self.db.ai_match(id).ok()??);
                Some(rbc_ai::mcp::ResourceContent {
                    uri: uri.to_string(),
                    mime_type: "application/x-chess-pgn".into(),
                    text: row.pgn,
                    revision: None,
                })
            }
            _ => None,
        }
    }
}

fn json_resource(
    uri: &str,
    value: serde_json::Value,
    revision: Option<i64>,
) -> rbc_ai::mcp::ResourceContent {
    rbc_ai::mcp::ResourceContent {
        uri: uri.to_string(),
        mime_type: "application/json".into(),
        text: serde_json::to_string_pretty(&value).unwrap_or_default(),
        revision,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rbc_ai::mcp::Resources;

    fn db() -> rbc_db::Db {
        let db = rbc_db::Db::open_memory().expect("db");
        let workspace = db.create_workspace("W", "analysis").expect("workspace");
        db.create_board(
            "workspace",
            &workspace.id,
            "analysis",
            "B",
            rbc_core_fen(),
            "",
        )
        .expect("board");
        db
    }

    fn rbc_core_fen() -> &'static str {
        knightlm_core::state::START_FEN
    }

    #[test]
    fn the_stdio_command_names_the_database_from_anywhere() {
        let here = std::env::current_dir().expect("cwd");
        let command = stdio_command(std::path::Path::new("games.db"));
        assert_eq!(
            command,
            format!(
                "RBC_DB='{}' rusty-brick-chess mcp",
                here.join("games.db").display()
            )
        );
        assert_eq!(
            stdio_command(std::path::Path::new("/data/it's.db")),
            r"RBC_DB='/data/it'\''s.db' rusty-brick-chess mcp"
        );
    }

    #[test]
    fn a_token_must_match_exactly() {
        let token = "mcp-abc";
        assert!(token_matches(Some("Bearer mcp-abc"), token));
        assert!(
            token_matches(Some("mcp-abc"), token),
            "the scheme is optional"
        );
        assert!(!token_matches(Some("Bearer mcp-abd"), token));
        assert!(!token_matches(Some("Bearer mcp-ab"), token), "short");
        assert!(!token_matches(Some("Bearer mcp-abcd"), token), "long");
        assert!(!token_matches(None, token), "absent");
        assert!(!token_matches(Some(""), token), "empty");
        assert!(!token_matches(Some("Bearer "), token), "scheme only");
    }

    #[test]
    fn a_resource_path_cannot_escape_into_another_resource() {
        // Traversal attempts must resolve to nothing, not to a neighbouring
        // resource: the matcher is a fixed list of shapes, and anything that is
        // not one of them is refused by name.
        let db = db();
        let resources = BoardResources { db: &db };
        for uri in [
            "rbc://../board/x",
            "rbc://board/../../etc/passwd",
            "rbc://board/../workspaces",
            "rbc:///etc/passwd",
            "rbc://workspaces/../../etc/passwd",
            "file:///etc/passwd",
            "/etc/passwd",
            "rbc://board/x/y/z",
            "rbc://BOARD/x",
        ] {
            assert!(
                resources.read(uri).is_none(),
                "{uri} must not resolve to a resource"
            );
        }
    }

    #[test]
    fn a_known_resource_still_reads() {
        // The refusals above must not be a wall that also blocks real uris.
        let db = db();
        let resources = BoardResources { db: &db };
        let listed = resources.list();
        assert!(listed.iter().any(|entry| entry.uri == "rbc://workspaces"));
        let board_uri = listed
            .iter()
            .find(|entry| entry.uri.starts_with("rbc://board/") && !entry.uri.ends_with("history"))
            .expect("a board resource")
            .uri
            .clone();
        assert!(resources.read(&board_uri).is_some(), "{board_uri} reads");
        assert!(resources.read("rbc://workspaces").is_some());
    }

    #[test]
    fn an_unknown_but_well_formed_uri_is_none_rather_than_a_panic() {
        let db = db();
        let resources = BoardResources { db: &db };
        assert!(resources.read("rbc://board/no-such-board").is_none());
        assert!(resources.read("rbc://study/no-such-study").is_none());
        assert!(resources.read("rbc://match/no-such-match").is_none());
        assert!(
            resources
                .read("rbc://workspace/no-such-workspace")
                .is_none()
        );
    }

    #[test]
    fn the_rate_limiter_refuses_the_request_after_the_cap() {
        let limiter = RateLimiter::new(3, std::time::Duration::from_secs(60));
        assert!(limiter.allow("a"));
        assert!(limiter.allow("a"));
        assert!(limiter.allow("a"));
        assert!(!limiter.allow("a"), "the fourth is refused");
        assert_eq!(limiter.connections(), 1);
        // Another connection has its own budget.
        assert!(limiter.allow("b"));
    }

    #[test]
    fn a_new_token_is_the_launch_guards_random_one() {
        let (first, second) = (new_token().expect("token"), new_token().expect("token"));
        assert_ne!(first, second);
        let hex = first.strip_prefix("mcp-").expect("prefix");
        assert_eq!(hex.len(), 64);
        assert!(hex.bytes().all(|b| b.is_ascii_hexdigit()));
    }

    /// The token is made once, kept in the install's config and not in the
    /// database, so a command line import holding the database's write lock
    /// never delays a request's check.
    #[test]
    fn the_token_is_made_once_and_kept_beside_the_data() {
        let dir = tempfile::tempdir().expect("dir");
        let token = ensure_token(dir.path()).expect("token");
        assert_eq!(ensure_token(dir.path()).expect("again"), token);
        assert_eq!(
            crate::app_config::load(dir.path()).unwrap().mcp_token,
            Some(token)
        );
    }

    #[tokio::test]
    async fn a_forwarded_for_header_or_a_new_port_buys_no_fresh_budget() {
        let dir = tempfile::tempdir().expect("dir");
        let state = AppState::new(db(), std::env::temp_dir(), dir.path().to_path_buf());
        let token = ensure_token(dir.path()).expect("token");
        let mut answers = Vec::new();
        for i in 0..=REQUESTS_PER_MINUTE {
            let mut headers = HeaderMap::new();
            headers.insert(AUTHORIZATION, format!("Bearer {token}").parse().unwrap());
            headers.insert(
                "x-forwarded-for",
                format!("10.0.{}.1", i % 200).parse().unwrap(),
            );
            let port = 40_000 + i as u16;
            let peer = Extension(ConnectInfo(std::net::SocketAddr::from((
                [127, 0, 0, 1],
                port,
            ))));
            let body = axum::body::Bytes::from_static(br#"{"jsonrpc":"2.0","method":"ping"}"#);
            answers.push(mcp_http(State(state.clone()), Some(peer), headers, body).await);
        }
        assert!(
            answers[..REQUESTS_PER_MINUTE as usize]
                .iter()
                .all(Result::is_ok)
        );
        assert!(matches!(
            answers.last(),
            Some(Err(ApiError::TooManyRequests))
        ));
    }
}
