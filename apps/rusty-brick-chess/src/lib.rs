//! RustyBrickChess — the full app server, reusable by the desktop shell.
//!
//! Leptos/BrickChess frontend (static WASM) + an En-Croissant-shaped backend
//! (games database, engine analysis, classification) + AI chat.

mod accounts;
mod ai_host;
pub mod api;
mod app_config;
pub mod archive;
mod console;
pub mod domain_api;
pub mod engine_locate;
pub mod importer;
mod lamu_runtime;
pub mod launch_guard;
mod mcp;
pub mod model_runtime;
pub mod net;
pub mod no_window;
mod origin_guard;
mod pieces;
mod provider_api;
mod providers;
mod short_command;
mod vision;

use axum::{
    Router,
    extract::DefaultBodyLimit,
    routing::{any, get, post, put},
};
use tower_http::services::{ServeDir, ServeFile};

/// Assets as built in the source tree (fallback for `cargo run`).
pub const COMPILE_STATIC_DIR: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/frontend/public");

/// Where the web assets live.
///
/// Resolution order: `RBC_STATIC`, `<exe>/../share/rustybrickchess/frontend`
/// (installed layout), `<exe>/frontend/public`, then the source tree.
pub fn static_dir() -> std::path::PathBuf {
    if let Ok(dir) = std::env::var("RBC_STATIC") {
        let path = std::path::PathBuf::from(dir);
        if path.join("index.html").exists() {
            return path;
        }
    }
    let exe_dir = std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(|p| p.to_path_buf()));
    if let Some(dir) = exe_dir.as_ref() {
        let candidates = [
            dir.join("../share/rustybrickchess/frontend"),
            dir.join("frontend/public"),
            dir.join("frontend"),
        ];
        for candidate in candidates {
            if candidate.join("index.html").exists() {
                return candidate;
            }
        }
    }
    std::path::PathBuf::from(COMPILE_STATIC_DIR)
}

/// Build the axum application with the given state.
pub fn router(state: api::AppState) -> Router {
    let static_dir = static_dir();
    let index = static_dir.join("index.html").display().to_string();
    Router::new()
        .route("/api/health", get(api::health))
        .route("/api/stats", get(api::stats))
        .route(
            "/api/repertoires",
            get(api::repertoires).post(api::create_repertoire),
        )
        .route(
            "/api/repertoires/{id}",
            axum::routing::delete(api::delete_repertoire),
        )
        .route("/api/repertoires/{id}/import", post(api::import_repertoire))
        .route(
            "/api/repertoires/{id}/import-game/{game_id}",
            post(api::import_repertoire_game),
        )
        .route("/api/repertoires/{id}/next", get(api::next_repertoire_card))
        .route("/api/repertoires/review", post(api::review_repertoire_card))
        .route(
            "/api/databases",
            get(api::databases).post(api::create_database),
        )
        .route("/api/databases/switch", post(api::switch_database))
        .route(
            "/api/sounds/custom/{name}",
            get(api::custom_sound)
                .post(api::upload_sound)
                .layer(DefaultBodyLimit::max(api::SOUND_BODY_LIMIT)),
        )
        .route("/api/accounts", get(api::accounts))
        .route(
            "/api/session",
            get(api::get_session)
                .put(api::put_session)
                .layer(DefaultBodyLimit::max(api::SESSION_BODY_LIMIT)),
        )
        .route("/api/session/notice", get(api::session_notice))
        .route(
            "/api/workspaces",
            get(domain_api::list_workspaces).post(domain_api::create_workspace),
        )
        .route("/api/workspaces/{id}", get(domain_api::get_workspace))
        .route(
            "/api/workspaces/{id}/rename",
            post(domain_api::rename_workspace),
        )
        .route(
            "/api/workspaces/{id}/archive",
            post(domain_api::archive_workspace),
        )
        .route(
            "/api/workspaces/{id}/restore",
            post(domain_api::restore_workspace),
        )
        .route("/api/workspaces/{id}/boards", get(domain_api::list_boards))
        .route("/api/boards", post(domain_api::create_board))
        .route(
            "/api/boards/{id}",
            get(domain_api::get_board).put(domain_api::update_board),
        )
        .route("/api/boards/{id}/copy", post(domain_api::copy_board))
        .route(
            "/api/boards/{id}/reparent",
            post(domain_api::reparent_board),
        )
        .route(
            "/api/boards/{id}/revisions",
            get(domain_api::board_revisions),
        )
        .route(
            "/api/boards/{id}/revisions/{revision}/copy",
            post(domain_api::copy_board_revision),
        )
        .route("/api/boards/{id}/lock", post(domain_api::lock_board))
        .route("/api/boards/{id}/unlock", post(domain_api::unlock_board))
        .route(
            "/api/studies",
            get(domain_api::list_studies).post(domain_api::create_study),
        )
        .route(
            "/api/studies/{id}/chapters",
            get(domain_api::list_chapters).post(domain_api::create_chapter),
        )
        .route("/api/studies/{id}/publish", post(domain_api::publish_study))
        .route("/api/studies/{id}/copy", post(domain_api::copy_study))
        .route(
            "/api/studies/{id}/progress",
            get(domain_api::get_progress).put(domain_api::put_progress),
        )
        .route(
            "/api/studies/{id}/practice",
            post(domain_api::record_practice),
        )
        .route("/api/studies/{id}/lock", post(domain_api::lock_study))
        .route("/api/studies/{id}/branch", post(domain_api::branch_study))
        .route("/api/studies/{id}/reopen", post(domain_api::reopen_study))
        .route(
            "/api/studies/{id}/versions",
            get(domain_api::list_study_versions),
        )
        .route(
            "/api/studies/{id}/bundle",
            get(domain_api::export_study_bundle),
        )
        .route("/api/studies/{id}/pgn", get(domain_api::export_study_pgn))
        .route("/api/compare", get(domain_api::compare_studies))
        .route(
            "/api/compare/scope",
            get(domain_api::get_compare_scope)
                .put(domain_api::set_compare_scope)
                .delete(domain_api::clear_compare_scope),
        )
        .route("/api/studies/import", post(domain_api::import_study_bundle))
        .route(
            "/api/studies/import-pgn",
            post(domain_api::import_study_pgn),
        )
        .route(
            "/api/studies/{id}",
            axum::routing::put(domain_api::update_study).delete(domain_api::delete_study),
        )
        .route(
            "/api/studies/{id}/chapters/{chapter_id}",
            axum::routing::put(domain_api::update_chapter).delete(domain_api::delete_chapter),
        )
        .route(
            "/api/studies/{id}/chapters/{chapter_id}/duplicate",
            post(domain_api::duplicate_chapter),
        )
        .route(
            "/api/studies/{id}/chapters/{chapter_id}/boards",
            post(domain_api::add_chapter_board),
        )
        .route(
            "/api/studies/{id}/chapters/{chapter_id}/primary",
            post(domain_api::set_chapter_primary),
        )
        .route(
            "/api/studies/{id}/chapters/reorder",
            post(domain_api::reorder_chapters),
        )
        .route(
            "/api/ai/sessions",
            get(domain_api::list_ai_sessions).post(domain_api::create_ai_session),
        )
        .route(
            "/api/ai/sessions/{id}",
            get(domain_api::get_ai_session).delete(domain_api::archive_ai_session),
        )
        .route(
            "/api/ai/sessions/{id}/rename",
            post(domain_api::rename_ai_session),
        )
        .route(
            "/api/ai/sessions/{id}/restore",
            post(domain_api::restore_ai_session),
        )
        .route(
            "/api/ai/sessions/{id}/delete",
            post(domain_api::delete_ai_session),
        )
        .route(
            "/api/ai/sessions/{id}/budget",
            axum::routing::put(domain_api::set_ai_budget),
        )
        .route(
            "/api/ai/sessions/{id}/target",
            post(domain_api::set_ai_target),
        )
        // Read only: a stored turn is replayed to the model as history, so only
        // turns the server ran are written.
        .route(
            "/api/ai/sessions/{id}/turns",
            get(domain_api::list_ai_turns),
        )
        .route("/api/ai/sessions/{id}/send", post(domain_api::send_ai_turn))
        .route(
            "/api/ai/sessions/{id}/replay/{seq}",
            get(domain_api::replay_ai_turn),
        )
        .route(
            "/api/ai/sessions/{id}/context",
            get(domain_api::live_ai_context),
        )
        .route(
            "/api/ai/sessions/{id}/stream",
            get(domain_api::stream_ai_session),
        )
        .route(
            "/api/ai/sessions/{id}/cancel",
            post(domain_api::cancel_ai_turn),
        )
        .route(
            "/api/ai/sessions/{id}/steer",
            post(domain_api::steer_ai_turn),
        )
        .route("/mcp", axum::routing::post(mcp::mcp_http))
        .route("/api/mcp/config", axum::routing::get(mcp::mcp_config))
        .route("/api/mcp/rotate", axum::routing::post(mcp::mcp_rotate))
        .route("/api/mcp/scopes", axum::routing::put(mcp::mcp_scopes))
        .route("/api/ai/approvals", get(domain_api::list_approvals))
        .route("/api/ai/audit", get(domain_api::list_ai_audit))
        .route(
            "/api/ai/sessions/{id}/permissions",
            axum::routing::put(domain_api::set_ai_permissions),
        )
        .route("/api/ai/approvals/{id}", get(domain_api::get_approval))
        .route(
            "/api/ai/approvals/{id}/approve",
            post(domain_api::approve_approval),
        )
        .route(
            "/api/ai/approvals/{id}/deny",
            post(domain_api::deny_approval),
        )
        .route(
            "/api/ai/matches",
            get(domain_api::list_matches).post(domain_api::create_match),
        )
        .route("/api/ai/ratings", get(domain_api::list_ratings))
        .route("/api/ai/ratings/rebuild", post(domain_api::rebuild_ratings))
        .route("/api/ai/metrics", get(domain_api::list_metrics))
        .route(
            "/api/ai/tournaments",
            get(domain_api::list_tournaments).post(domain_api::create_tournament),
        )
        .route("/api/ai/tournaments/{id}", get(domain_api::get_tournament))
        .route(
            "/api/ai/tournaments/{id}/pgn",
            get(domain_api::tournament_pgn),
        )
        .route(
            "/api/ai/tournaments/{id}/budget",
            put(domain_api::set_token_cap),
        )
        .route(
            "/api/ai/tournaments/{id}/{action}",
            post(domain_api::tournament_action),
        )
        .route("/api/ai/matches/{id}", get(domain_api::get_match))
        .route(
            "/api/ai/matches/{id}/move",
            post(domain_api::play_match_move),
        )
        .route("/api/ai/matches/{id}/draw", post(domain_api::draw_match))
        .route("/api/ai/matches/{id}/tick", post(domain_api::tick_match))
        .route(
            "/api/ai/matches/{id}/engine-move",
            post(domain_api::engine_match_move),
        )
        .route(
            "/api/ai/matches/{id}/model-move",
            post(domain_api::model_match_move),
        )
        .route(
            "/api/ai/matches/{id}/takeback",
            post(domain_api::takeback_match_move),
        )
        .route("/api/ai/matches/{id}/chat", post(domain_api::chat_match))
        .route("/api/ai/matches/{id}/stop", post(domain_api::stop_match))
        .route(
            "/api/ai/matches/{id}/watch/step",
            post(domain_api::watch_step),
        )
        .route(
            "/api/ai/matches/{id}/watch/pause",
            post(domain_api::watch_pause),
        )
        .route(
            "/api/ai/matches/{id}/watch/resume",
            post(domain_api::watch_resume),
        )
        .route(
            "/api/ai/matches/{id}/watch/reset",
            post(domain_api::watch_reset),
        )
        .route(
            "/api/ai/matches/{id}/resign",
            post(domain_api::resign_match),
        )
        .route("/api/ai/context/compile", post(domain_api::compile_context))
        .route(
            "/api/pieces",
            get(api::piece_sets)
                .post(api::upload_piece_set)
                .layer(DefaultBodyLimit::max(pieces::UPLOAD_BODY_LIMIT)),
        )
        .route(
            "/api/pieces/{name}",
            axum::routing::delete(api::delete_piece_set),
        )
        .route("/api/pieces/{name}/{code}", get(api::piece_file))
        .route("/api/accounts/link", post(api::link_account))
        .route("/api/accounts/unlink", post(api::unlink_account))
        .route("/api/accounts/import", post(api::import_account_games))
        .route("/api/cloud-eval", get(api::cloud_eval))
        .route("/api/engines/test", post(api::test_engine))
        .route("/api/engine/console/start", post(api::console_start))
        .route("/api/engine/console/command", post(api::console_command))
        .route("/api/engine/console/stop", post(api::console_stop))
        .route("/api/knightlm/runtime", get(model_runtime::get_status))
        .route(
            "/api/knightlm/runtime/install",
            post(model_runtime::post_install),
        )
        .route(
            "/api/knightlm/runtime/start",
            post(model_runtime::post_start),
        )
        .route("/api/knightlm/runtime/stop", post(model_runtime::post_stop))
        .route("/api/vision", get(api::get_vision))
        .route(
            "/api/providers",
            get(provider_api::list_providers).post(provider_api::add_provider),
        )
        .route(
            "/api/model-seats",
            get(provider_api::get_seats).put(provider_api::put_seats),
        )
        .route(
            "/api/providers/{id}",
            axum::routing::put(provider_api::edit_provider).delete(provider_api::delete_provider),
        )
        .route(
            "/api/providers/{id}/test",
            post(provider_api::test_provider),
        )
        .route(
            "/api/providers/{id}/models",
            post(provider_api::refresh_models),
        )
        .route("/api/providers/scan", get(provider_api::scan_local))
        .route(
            "/api/providers/lamu/{action}",
            post(lamu_runtime::manage_model),
        )
        .route("/api/vision/download", post(api::download_vision))
        .route(
            "/api/vision/recognize",
            post(api::recognize_image).layer(DefaultBodyLimit::max(api::VISION_BODY_LIMIT)),
        )
        .route(
            "/api/settings",
            get(api::get_settings).put(api::put_settings),
        )
        .route(
            "/api/games",
            get(api::list_games)
                .post(api::import_game)
                .layer(DefaultBodyLimit::max(api::PGN_IMPORT_LIMIT)),
        )
        .route("/api/profile", get(api::profile))
        .route("/api/you", get(api::you))
        .route("/api/import/lichess", post(api::import_lichess))
        .route("/api/import/chesscom", post(api::import_chesscom))
        .route(
            "/api/games/{id}",
            get(api::get_game)
                .patch(api::update_game)
                .delete(api::delete_game),
        )
        .route("/api/games/{id}/moves/truncate", post(api::truncate_moves))
        .route("/api/games/{id}/tree", axum::routing::put(api::update_tree))
        .route("/api/games/{id}/tree/delete", post(api::delete_tree_node))
        .route("/api/games/{id}/tree/promote", post(api::promote_variation))
        .route("/api/games/{id}/tree/add", post(api::add_tree_move))
        .route("/api/games/{id}/pgn", get(api::game_pgn))
        .route("/api/games/{id}/evals", get(api::game_evals))
        .route(
            "/api/games/{id}/annotations",
            get(api::annotations).post(api::add_annotation),
        )
        .route(
            "/api/collections",
            get(api::collections).post(api::create_collection),
        )
        .route(
            "/api/collections/{id}",
            axum::routing::patch(api::rename_collection).delete(api::delete_collection),
        )
        .route(
            "/api/collections/{id}/games/{game_id}",
            post(api::add_to_collection),
        )
        .route("/api/players", get(api::players))
        .route("/api/events", get(api::events))
        .route("/api/positions", get(api::positions))
        .route("/api/openings", get(api::openings))
        .route("/api/tablebase", get(api::tablebase))
        .route("/api/puzzles/next", get(api::next_puzzle))
        .route("/api/puzzles/themes", get(api::puzzle_themes))
        .route("/api/puzzles/attempts", get(api::puzzle_attempts))
        .route("/api/puzzles/attempt", post(api::puzzle_attempt))
        .route("/api/puzzles/import", post(api::import_puzzles))
        .route("/api/games/{id}/report", get(api::game_report))
        .route("/api/analyze", post(api::analyze))
        .route("/api/chat", post(api::chat))
        // An API path no route matches is a JSON 404 for any method, not the
        // app page with 200 (GET) or an empty 405 (anything else).
        .route("/api/{*rest}", any(|| async { api::ApiError::NotFound }))
        .fallback_service(ServeDir::new(static_dir).fallback(ServeFile::new(index)))
        .layer(axum::middleware::map_response(api::json_payload_too_large))
        .layer(tower_http::catch_panic::CatchPanicLayer::custom(
            api::panic_response,
        ))
        .layer(axum::middleware::from_fn(origin_guard::guard))
        .with_state(state)
}

/// Default per-user data root: `$XDG_DATA_HOME/rustybrickchess`, else
/// `~/.local/share/rustybrickchess`, else `%APPDATA%\rustybrickchess`.
pub fn default_data_root() -> anyhow::Result<std::path::PathBuf> {
    data_root_from(|name| std::env::var(name).ok())
}

/// Never a relative path: that would be read against whatever folder the app
/// was started from, and could adopt a stray database there.
fn data_root_from(var: impl Fn(&str) -> Option<String>) -> anyhow::Result<std::path::PathBuf> {
    let absolute = |name: &str| {
        var(name)
            .map(std::path::PathBuf::from)
            .filter(|path| path.is_absolute())
    };
    if let Some(dir) = absolute("XDG_DATA_HOME") {
        return Ok(dir.join("rustybrickchess"));
    }
    if let Some(home) = absolute("HOME") {
        return Ok(home.join(".local/share/rustybrickchess"));
    }
    if let Some(dir) = absolute("APPDATA") {
        return Ok(dir.join("rustybrickchess"));
    }
    anyhow::bail!(
        "no per-user data folder: XDG_DATA_HOME, HOME and APPDATA are unset; set RBC_DB to the database file"
    )
}

/// Path of the default database file.
pub fn default_db_path() -> anyhow::Result<std::path::PathBuf> {
    Ok(default_data_root()?.join("rusty-brick-chess.db"))
}

/// The database file: `RBC_DB`, else [`default_db_path`].
pub fn db_path_from_env() -> anyhow::Result<std::path::PathBuf> {
    match std::env::var("RBC_DB") {
        Ok(path) => Ok(std::path::PathBuf::from(path)),
        Err(_) => default_db_path(),
    }
}

/// Bind address used when `RBC_ADDR` is unset.
pub const DEFAULT_ADDR: &str = "127.0.0.1:8090";

/// The bind address: `RBC_ADDR`, else [`DEFAULT_ADDR`].
pub fn addr_from_env() -> String {
    std::env::var("RBC_ADDR").unwrap_or_else(|_| DEFAULT_ADDR.to_owned())
}

/// Directory that holds the selectable `.db` files: the database file's own.
pub fn db_dir_from_env() -> anyhow::Result<std::path::PathBuf> {
    Ok(db_path_from_env()?
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .map(|p| p.to_path_buf())
        .unwrap_or_else(|| std::path::PathBuf::from(".")))
}

/// Directory for downloaded models and uploaded sounds.
pub fn data_dir_from_env() -> anyhow::Result<std::path::PathBuf> {
    match std::env::var("RBC_DATA") {
        Ok(dir) => Ok(std::path::PathBuf::from(dir)),
        Err(_) => Ok(db_dir_from_env()?.join("data")),
    }
}

/// State and paths assembled from the environment (`RBC_DB`, `RBC_DATA`, ...).
pub fn state_from_env() -> anyhow::Result<(api::AppState, String)> {
    let db_path = db_path_from_env()?.display().to_string();
    if let Some(parent) = std::path::Path::new(&db_path).parent() {
        std::fs::create_dir_all(parent)?;
    }
    let db = rbc_db::Db::open(&db_path)?;
    accounts::migrate_plaintext_token_at_startup(&db);
    let db_dir = db_dir_from_env()?;
    let data_dir = data_dir_from_env()?;
    std::fs::create_dir_all(&data_dir)?;
    Ok((
        with_env_defaults(api::AppState::new(db, db_dir, data_dir)),
        db_path,
    ))
}

/// `state` with the engine, model and depth the environment names.
fn with_env_defaults(mut state: api::AppState) -> api::AppState {
    if let Err(error) = app_config::adopt(&state.data_dir, &state.db) {
        eprintln!("RustyBrickChess: the app's config was not created: {error:#}");
    }
    // STOCKFISH_PATH, else the Stockfish the installer ships, else none.
    state.engine_path = engine_locate::resolve_here(None).map(|e| e.path.display().to_string());
    state.model_url = std::env::var("MODEL_URL").ok();
    if let Some(depth) = std::env::var("RBC_DEPTH").ok().and_then(|d| d.parse().ok()) {
        state.default_depth = depth;
    }
    state
}

/// Serve on `addr` (e.g. `127.0.0.1:8090`).
pub async fn serve_on(addr: &str) -> anyhow::Result<()> {
    let listener = tokio::net::TcpListener::bind(addr).await?;
    serve_listener(listener, None, std::future::pending()).await
}

/// Serve on an already-bound listener, optionally behind a per-launch token
/// (see [`launch_guard`]), until `shutdown` completes. Dropping the returned
/// future after shutdown drops the state, which stops engine children.
pub async fn serve_listener(
    listener: tokio::net::TcpListener,
    token: Option<String>,
    shutdown: impl std::future::Future<Output = ()> + Send + 'static,
) -> anyhow::Result<()> {
    let (state, db_path) = state_from_env()?;
    let mut app = router(state);
    if let Some(warning) = listener
        .local_addr()
        .ok()
        .and_then(|bound| origin_guard::exposure_warning(bound, token.is_some()))
    {
        eprintln!("{warning}");
    }
    if let Some(token) = token {
        app = app.layer(axum::middleware::from_fn_with_state(
            std::sync::Arc::new(token),
            launch_guard::require_token,
        ));
    }
    // Report where we actually bound. A test passes port 0 and reads this line,
    // and a person who lost the port to another process sees which one it got.
    let bound = listener
        .local_addr()
        .map(|local| local.to_string())
        .unwrap_or_else(|_| "unknown".to_string());
    println!("RustyBrickChess on http://{bound}  (db: {db_path})");
    println!("  engine: {:?}", engine_locate::resolve_here(None));
    println!("  MODEL_URL: {:?}", std::env::var("MODEL_URL").ok());
    axum::serve(
        listener,
        app.into_make_service_with_connect_info::<std::net::SocketAddr>(),
    )
    .with_graceful_shutdown(shutdown)
    .await?;
    Ok(())
}

/// Serve on [`addr_from_env`].
pub async fn serve_from_env() -> anyhow::Result<()> {
    let addr = addr_from_env();
    let served = serve_on(&addr).await;
    // A managed model server must not outlive the app.
    model_runtime::shutdown_all();
    served
}

/// Run the MCP stdio server against this database, with the engine and
/// defaults the server would use.
pub async fn serve_mcp_stdio(db: &rbc_db::Db) -> anyhow::Result<()> {
    let state = with_env_defaults(api::AppState::new(
        db.clone(),
        db_dir_from_env()?,
        data_dir_from_env()?,
    ));
    tokio::task::spawn_blocking(move || mcp::serve_stdio(&state)).await?
}

#[cfg(test)]
mod tests {
    use super::data_root_from;
    use std::path::Path;

    /// An absolute path on this platform: Windows wants a drive prefix.
    fn abs(name: &str) -> String {
        if cfg!(windows) {
            format!("C:\\{name}")
        } else {
            format!("/{name}")
        }
    }

    fn root(vars: &[(&str, &str)]) -> anyhow::Result<std::path::PathBuf> {
        data_root_from(|name| {
            vars.iter()
                .find(|(key, _)| *key == name)
                .map(|(_, value)| (*value).to_owned())
        })
    }

    #[test]
    fn the_data_root_is_a_per_user_folder_or_an_error_never_the_current_one() {
        let (xdg, home, appdata) = (abs("xdg"), abs("home"), abs("appdata"));
        assert_eq!(
            root(&[("XDG_DATA_HOME", &xdg), ("HOME", &home)]).unwrap(),
            Path::new(&xdg).join("rustybrickchess")
        );
        assert_eq!(
            root(&[("HOME", &home), ("APPDATA", &appdata)]).unwrap(),
            Path::new(&home).join(".local/share/rustybrickchess")
        );
        // Windows, where HOME is usually unset.
        assert_eq!(
            root(&[("APPDATA", &appdata)]).unwrap(),
            Path::new(&appdata).join("rustybrickchess")
        );
        // Empty or relative values are passed over.
        assert_eq!(
            root(&[("XDG_DATA_HOME", ""), ("HOME", "."), ("APPDATA", &appdata)]).unwrap(),
            Path::new(&appdata).join("rustybrickchess")
        );
        let error = root(&[("HOME", "  ")]).unwrap_err().to_string();
        assert!(error.contains("RBC_DB"), "{error}");
    }
}
