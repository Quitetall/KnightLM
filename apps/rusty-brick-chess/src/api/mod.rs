//! HTTP API: games, collections, players/events, position search, engine
//! analysis, move classification, AI chat.

use axum::{
    Json,
    extract::{Path, Query, State},
    http::{StatusCode, header},
    response::{IntoResponse, Response},
};
use brick_chess_analysis::{AnalysisConfig, Eval, MoveInput};
use rbc_db::{
    Annotation, AnnotationInput, Collection, Db, EventRow, Game, GameQuery, GameTags, PlayerRow,
    QueryResponse,
};
use serde::{Deserialize, Serialize};
use shakmaty::{
    CastlingMode, Chess, EnPassantMode, Position,
    fen::Fen,
    san::{San, SanPlus},
    uci::UciMove,
};
use shakmaty_syzygy::Tablebase;
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, OnceLock};

mod accounts;
mod analysis;
mod assets;
mod chat;
mod collections;
mod databases;
mod games;
mod import;
mod positions;
mod puzzles;
mod repertoire;
mod settings;
mod vision;
mod you;

pub use accounts::*;
pub use analysis::*;
pub use assets::*;
pub use chat::*;
pub use collections::*;
pub use databases::*;
pub use games::*;
pub use import::*;
pub use positions::*;
pub use puzzles::*;
pub use repertoire::*;
pub use settings::*;
pub use vision::*;
pub use you::*;

#[derive(Clone)]
pub struct AppState {
    pub db: Db,
    /// Directory that holds the selectable `.db` files.
    pub db_dir: std::path::PathBuf,
    pub data_dir: std::path::PathBuf,
    pub engine_path: Option<String>,
    pub model_url: Option<String>,
    pub lamu_child: Arc<tokio::sync::Mutex<Option<tokio::process::Child>>>,
    pub tournament_actions: Arc<tokio::sync::Mutex<()>>,
    pub default_depth: u32,
    /// Persistent UCI session used by the engine console.
    pub console: Arc<Mutex<Option<crate::console::Console>>>,
    /// The cancellation token of every turn currently running, by session id.
    ///
    /// A turn is one blocking request; stopping it means reaching into the
    /// provider's read loop from another request, which is what this holds.
    pub turn_cancels: Arc<Mutex<std::collections::HashMap<String, rbc_ai::provider::Cancellation>>>,
}

impl AppState {
    /// Database work, on the blocking pool: a call can wait on the one
    /// connection behind an import or a migration, and an async worker must not.
    pub(crate) async fn with_db<T: Send + 'static>(
        &self,
        work: impl FnOnce(&Db) -> anyhow::Result<T> + Send + 'static,
    ) -> Result<T, ApiError> {
        let db = self.db.clone();
        Ok(tokio::task::spawn_blocking(move || work(&db)).await??)
    }
}

#[derive(Debug)]
pub enum ApiError {
    BadRequest(String),
    NotFound,
    /// A caller that did not present the right credential.
    Unauthorized,
    /// A connection that has spent its request budget for the window.
    TooManyRequests,
    Unavailable(&'static str),
    /// A remote service refused or failed the request; the message is safe to show.
    Upstream(String),
    /// The thing changed since the caller read it; reload and try again.
    Conflict(String),
    Internal(anyhow::Error),
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let (status, message) = match self {
            ApiError::BadRequest(m) => (StatusCode::BAD_REQUEST, m),
            ApiError::NotFound => (StatusCode::NOT_FOUND, "not found".to_owned()),
            ApiError::Unauthorized => (StatusCode::UNAUTHORIZED, "unauthorized".to_owned()),
            ApiError::TooManyRequests => (
                StatusCode::TOO_MANY_REQUESTS,
                "too many requests".to_owned(),
            ),
            ApiError::Unavailable(m) => (StatusCode::SERVICE_UNAVAILABLE, m.to_owned()),
            ApiError::Upstream(m) => (StatusCode::BAD_GATEWAY, m),
            ApiError::Conflict(m) => (StatusCode::CONFLICT, m),
            ApiError::Internal(e) => {
                let status = internal_status(&e);
                if status == StatusCode::INTERNAL_SERVER_ERROR {
                    // The client sees the outermost message; the log keeps the causes.
                    eprintln!("rbc: internal error: {e:#}");
                }
                (status, e.to_string())
            }
        };
        (status, Json(serde_json::json!({ "error": message }))).into_response()
    }
}

/// The answer to a request whose handler panicked: the API's error shape with
/// a fixed message. The panic hook has already printed the payload to stderr;
/// it is not the client's to read.
pub fn panic_response(_panic: Box<dyn std::any::Any + Send + 'static>) -> Response {
    (
        StatusCode::INTERNAL_SERVER_ERROR,
        Json(serde_json::json!({ "error": "internal error" })),
    )
        .into_response()
}

/// A body over a route's limit is refused by axum before any handler runs,
/// as plain text; this gives it the API's error shape.
pub async fn json_payload_too_large(response: Response) -> Response {
    let is_json = response
        .headers()
        .get(header::CONTENT_TYPE)
        .is_some_and(|value| value.as_bytes().starts_with(b"application/json"));
    if response.status() != StatusCode::PAYLOAD_TOO_LARGE || is_json {
        return response;
    }
    (
        StatusCode::PAYLOAD_TOO_LARGE,
        Json(serde_json::json!({
            "error": "That is too large to send in one request; try a smaller file."
        })),
    )
        .into_response()
}

/// The database says which of its errors are the caller's: those get a 4xx, and
/// everything else is ours.
fn internal_status(e: &anyhow::Error) -> StatusCode {
    match e.downcast_ref::<rbc_db::Refusal>() {
        Some(rbc_db::Refusal::Invalid(_)) => StatusCode::BAD_REQUEST,
        Some(rbc_db::Refusal::NotFound(_)) => StatusCode::NOT_FOUND,
        Some(rbc_db::Refusal::Conflict(_)) => StatusCode::CONFLICT,
        None => StatusCode::INTERNAL_SERVER_ERROR,
    }
}

impl From<anyhow::Error> for ApiError {
    fn from(e: anyhow::Error) -> Self {
        ApiError::Internal(e)
    }
}

impl From<serde_json::Error> for ApiError {
    fn from(e: serde_json::Error) -> Self {
        ApiError::Internal(e.into())
    }
}

impl From<std::io::Error> for ApiError {
    fn from(e: std::io::Error) -> Self {
        ApiError::Internal(e.into())
    }
}

/// Work on the blocking pool that panicked, as [`panic_response`] answers a
/// handler that did: the client reads a fixed message, the log the payload.
impl From<tokio::task::JoinError> for ApiError {
    fn from(e: tokio::task::JoinError) -> Self {
        ApiError::Internal(anyhow::Error::new(e).context("internal error"))
    }
}

pub async fn health(State(state): State<AppState>) -> Json<serde_json::Value> {
    let (games, schema) = state
        .with_db(|db| Ok((db.count().unwrap_or(0), db.schema_version().unwrap_or(0))))
        .await
        .unwrap_or((0, 0));
    Json(serde_json::json!({
        "ok": true,
        "app": "rusty-brick-chess",
        "games": games,
        "engine": state.engine_path.is_some(),
        "engine_note": if state.engine_path.is_some() { "" } else { crate::engine_locate::NO_ENGINE },
        "model": state.model_url.is_some(),
        "schema": schema,
    }))
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EngineEntry {
    pub name: String,
    pub path: String,
    /// UCI options applied when this engine is spawned (Hash, Threads,
    /// MultiPV, SyzygyPath, Skill Level, UCI_Elo, ...).
    #[serde(default)]
    pub options: BTreeMap<String, String>,
}

fn variant_uci(name: &str) -> Option<&'static str> {
    match name {
        "atomic" => Some("atomic"),
        "antichess" => Some("antichess"),
        "kingofthehill" => Some("kingofthehill"),
        "3check" => Some("3check"),
        "crazyhouse" => Some("crazyhouse"),
        "racingkings" => Some("racingkings"),
        "horde" => Some("horde"),
        _ => None,
    }
}

fn apply_entry_options(options: &mut knightlm_engine::EngineOptions, entry: Option<&EngineEntry>) {
    if let Some(entry) = entry {
        for (name, value) in &entry.options {
            if value.trim().is_empty() {
                continue;
            }
            options.extra.push((name.clone(), value.clone()));
        }
    }
}

fn engine_options(
    settings: &SettingsResponse,
    fen: &str,
    variant: &str,
) -> knightlm_engine::EngineOptions {
    let canonical = rbc_db::normalize_variant(Some(variant));
    let chess960 = canonical == "chess960"
        || knightlm_core::state::parse_chess(fen)
            .map(|(_, mode)| mode.is_chess960())
            .unwrap_or(false);
    knightlm_engine::EngineOptions {
        threads: (settings.threads > 0).then_some(settings.threads),
        hash_mb: (settings.hash_mb > 0).then_some(settings.hash_mb),
        syzygy_path: settings.syzygy_path.clone(),
        chess960,
        variant: variant_uci(&canonical).map(str::to_owned),
        extra: Vec::new(),
    }
}

/// Every position headed for an engine passes here first. A FEN is one short
/// line (the engine wrapper also refuses line breaks); a standard or Chess960
/// FEN must parse, and a finished game is said plainly instead of failing
/// inside the engine with "no best move".
fn check_position(fen: &str, variant: &str) -> Result<(), ApiError> {
    if fen.trim().is_empty() || fen.len() > 256 || fen.chars().any(|c| c.is_control()) {
        return Err(ApiError::BadRequest("That is not a valid FEN.".into()));
    }
    if matches!(variant, "standard" | "chess960") {
        let Ok((pos, _)) = knightlm_core::state::parse_chess(fen) else {
            return Err(ApiError::BadRequest("That is not a valid FEN.".into()));
        };
        // Checkmate or stalemate: the engine has no move to give.
        if pos.legal_moves().is_empty() {
            let reason = if pos.is_checkmate() {
                "checkmate"
            } else {
                "stalemate"
            };
            return Err(ApiError::BadRequest(format!(
                "The game is over ({reason}): there is nothing to analyse."
            )));
        }
    }
    Ok(())
}

/// Why no move can be played in this position, if none can.
pub(super) fn game_over_for(fen: &str) -> Option<String> {
    let (pos, _) = knightlm_core::state::parse_chess(fen).ok()?;
    if pos.is_checkmate() {
        Some("checkmate".into())
    } else if pos.is_stalemate() {
        Some("stalemate".into())
    } else if pos.is_insufficient_material() {
        Some("insufficient material".into())
    } else if pos.legal_moves().is_empty() {
        Some("no legal moves".into())
    } else {
        None
    }
}

/// What a variant position gets when no variant engine is set.
const NO_VARIANT_ENGINE: &str = "configure a variant-capable engine (e.g. Fairy-Stockfish)";

/// The engine and its options for a position: `entry` when the caller named
/// one, else the variant engine for a variant and the default engine for chess.
/// The position passes [`check_position`] first.
fn engine_for(
    settings: &SettingsResponse,
    fen: &str,
    variant: &str,
    entry: Option<&EngineEntry>,
) -> Result<(String, knightlm_engine::EngineOptions), ApiError> {
    let variant = rbc_db::normalize_variant(Some(variant));
    check_position(fen, &variant)?;
    let path = match entry {
        Some(entry) => entry.path.clone(),
        None if variant_uci(&variant).is_some() => settings
            .variant_engine_path
            .clone()
            .ok_or(ApiError::Unavailable(NO_VARIANT_ENGINE))?,
        None => settings
            .engine_path
            .clone()
            .ok_or(ApiError::Unavailable(crate::engine_locate::NO_ENGINE))?,
    };
    let mut options = engine_options(settings, fen, &variant);
    let entry = entry.or_else(|| settings.engines.iter().find(|e| e.path == path));
    apply_entry_options(&mut options, entry);
    Ok((path, options))
}

/// Engines that may run at once. Each takes the configured threads and hash,
/// and repeated clicks or several matches would otherwise start one apiece.
const ENGINE_SLOTS: usize = 4;
static ENGINES: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(ENGINE_SLOTS);

/// Engine work on the blocking pool, holding `slots` of the engine permits
/// until the work ends, which is not when the client leaves.
async fn engine_task<T: Send + 'static>(
    slots: usize,
    work: impl FnOnce() -> anyhow::Result<T> + Send + 'static,
) -> Result<T, ApiError> {
    let slots = slots.clamp(1, ENGINE_SLOTS) as u32;
    let permit = ENGINES
        .acquire_many(slots)
        .await
        .map_err(|e| ApiError::Internal(e.into()))?;
    Ok(tokio::task::spawn_blocking(move || {
        let _permit = permit;
        work()
    })
    .await??)
}

/// Start the engine at `path` and hand it to `work`, in an engine slot.
async fn run_engine<T: Send + 'static>(
    path: String,
    timeout_s: u64,
    options: knightlm_engine::EngineOptions,
    work: impl FnOnce(&mut knightlm_engine::Engine) -> anyhow::Result<T> + Send + 'static,
) -> Result<T, ApiError> {
    engine_task(1, move || {
        work(&mut knightlm_engine::Engine::spawn_with(
            &path, timeout_s, options,
        )?)
    })
    .await
}

/// Lock a std mutex even after a panic poisoned it. What these mutexes guard
/// (an optional slot, a map) stays valid through a panic, and a poisoned lock
/// must not turn every later request into one.
pub(crate) fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// The bytes of a base64 data URL (`data:<type>;base64,<payload>`) or of bare
/// base64. A payload that does not decode is the caller's mistake: 400 with
/// `unreadable`, not the decoder's text.
fn data_url_bytes(value: &str, unreadable: &str) -> Result<Vec<u8>, ApiError> {
    use base64::Engine;
    let payload = value.split_once(',').map_or(value, |(_, data)| data);
    base64::engine::general_purpose::STANDARD
        .decode(payload)
        .map_err(|_| ApiError::BadRequest(unreadable.into()))
}

fn fen_of<P: Position>(pos: &P) -> String {
    Fen::from_position(pos, EnPassantMode::Legal).to_string()
}

fn to_eval(a: &knightlm_engine::Analysis) -> Eval {
    if let Some(m) = a.mate {
        Eval::Mate(m)
    } else {
        Eval::Cp(a.score_cp.unwrap_or(0))
    }
}

fn negate(e: Eval) -> Eval {
    match e {
        Eval::Cp(c) => Eval::Cp(-c),
        Eval::Mate(m) => Eval::Mate(-m),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rbc_db::Refusal;

    /// A refusal keeps its kind through added context, and only a refusal does.
    #[test]
    fn database_refusals_answer_4xx_and_failures_answer_500() {
        let status = |e: anyhow::Error| ApiError::from(e).into_response().status();
        let refused = |r: Refusal| anyhow::Error::new(r);
        assert_eq!(status(refused(Refusal::Invalid("x".into()))), 400);
        assert_eq!(status(refused(Refusal::NotFound("x".into()))), 404);
        assert_eq!(
            status(refused(Refusal::Conflict("x".into())).context("while saving")),
            409
        );
        assert_eq!(status(anyhow::anyhow!("disk I/O error")), 500);
    }

    /// A handler reaches the database through `AppState::with_db`, so a
    /// lock held by an import never stalls an async worker.
    #[test]
    fn api_handlers_use_the_database_off_the_async_workers() {
        let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/src/api");
        // Built here so this file does not match itself.
        let call = format!("{}.db.", "state");
        let mut direct = Vec::new();
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            // Without whitespace, so a call split over lines is seen too.
            let text: String = std::fs::read_to_string(&path)
                .unwrap()
                .split_whitespace()
                .collect();
            let calls = text.matches(&call).count();
            if calls > text.matches(&format!("{call}clone()")).count() {
                direct.push(path.display().to_string());
            }
        }
        assert!(direct.is_empty(), "use with_db in {direct:?}");
    }

    fn test_state() -> AppState {
        AppState {
            db: Db::open_memory().unwrap(),
            db_dir: std::env::temp_dir(),
            data_dir: std::env::temp_dir(),
            engine_path: None,
            model_url: None,
            lamu_child: Default::default(),
            tournament_actions: Default::default(),
            default_depth: 1,
            console: Default::default(),
            turn_cancels: Default::default(),
        }
    }

    /// A panicking handler, or database work it started, answers 500 in the
    /// API's shape without its message, and the layer leaves every other
    /// answer alone.
    #[tokio::test]
    async fn a_panic_answers_500_without_its_message() {
        use http_body_util::BodyExt;
        use tower::ServiceExt;
        async fn boom() -> &'static str {
            panic!("secret /home/x/db.sqlite")
        }
        let state = test_state();
        let in_the_database = move || async move {
            state
                .with_db(|_| -> anyhow::Result<()> { panic!("secret /home/x/db.sqlite") })
                .await
        };
        let app = axum::Router::new()
            .route("/boom", axum::routing::get(boom))
            .route("/boom-in-the-database", axum::routing::get(in_the_database))
            .route("/ok", axum::routing::get(|| async { "ok" }))
            .layer(tower_http::catch_panic::CatchPanicLayer::custom(
                panic_response,
            ));
        let answer = |path: &'static str| {
            let app = app.clone();
            async move {
                let request = axum::http::Request::get(path)
                    .body(axum::body::Body::empty())
                    .unwrap();
                let response = app.oneshot(request).await.unwrap();
                let status = response.status();
                let body = response.into_body().collect().await.unwrap().to_bytes();
                (status, String::from_utf8_lossy(&body).to_string())
            }
        };
        for path in ["/boom", "/boom-in-the-database"] {
            assert_eq!(
                answer(path).await,
                (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    r#"{"error":"internal error"}"#.to_owned()
                )
            );
        }
        assert_eq!(answer("/ok").await, (StatusCode::OK, "ok".to_owned()));
    }
}
