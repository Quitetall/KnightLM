//! RustyBrickChess desktop shell.
//!
//! Starts the local RustyBrickChess server in-process on a random loopback
//! port, behind a per-launch token, and points a native window at it, so the
//! desktop app and the browser app are the same code. Native menus, drag and
//! drop and `.pgn` file association feed PGN files to the running server.
//!
//! Established Tauri mechanisms only: single-instance, window-state, dialog and
//! opener plugins, the app data directory, `fileAssociations` in
//! `tauri.conf.json`, `RunEvent::Exit` for shutdown.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use tauri::menu::{
    AboutMetadata, MenuBuilder, MenuItemBuilder, PredefinedMenuItem, SubmenuBuilder,
};
use tauri::{
    AppHandle, DragDropEvent, Manager, RunEvent, WebviewUrl, WebviewWindowBuilder, WindowEvent,
};
use tauri_plugin_dialog::DialogExt;
use tauri_plugin_opener::OpenerExt;

use rusty_brick_chess::launch_guard::{TOKEN_HEADER, TOKEN_PARAM};

/// The running in-process server: where it listens, its token, how to stop it.
struct Server {
    port: u16,
    token: String,
    stop: tokio::sync::watch::Sender<bool>,
    finished: Mutex<Option<std::sync::mpsc::Receiver<()>>>,
}

impl Server {
    /// What a window or browser tab opens; the token is traded for a cookie.
    fn entry_url(&self) -> String {
        format!(
            "http://127.0.0.1:{}/?{TOKEN_PARAM}={}",
            self.port, self.token
        )
    }
}

fn main() {
    let app = tauri::Builder::default()
        // A second launch (menu, icon, or `.pgn` double click) focuses the
        // running app and hands it the files; with `--web` it opens a browser
        // tab on the running app instead.
        .plugin(tauri_plugin_single_instance::init(|app, argv, _cwd| {
            if wants_web(argv.iter().skip(1)) {
                open_in_browser(app);
            } else {
                focus_main(app);
            }
            open_paths(app, pgn_args(argv.iter().skip(1)));
        }))
        .plugin(tauri_plugin_window_state::Builder::default().build())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .on_window_event(|window, event| {
            if let WindowEvent::DragDrop(DragDropEvent::Drop { paths, .. }) = event {
                open_paths(window.app_handle(), pgn_args(paths.iter()));
            }
        })
        .setup(|app| {
            configure_environment(app.handle());
            let server = start_server()?;
            let url = server.entry_url();
            println!("rbc-desktop: server on http://127.0.0.1:{}/", server.port);
            if std::env::var_os("RBC_DESKTOP_PRINT_URL").is_some() {
                println!("rbc-desktop: window url {url}");
            }
            app.manage(server);
            build_window(app.handle(), "main", 1400.0, 950.0, &url)?;
            build_menu(app.handle())?;
            quit_on_signal(app.handle().clone());
            open_paths(app.handle(), pgn_args(std::env::args().skip(1)));
            if wants_web(std::env::args().skip(1)) {
                open_in_browser(app.handle());
            }
            Ok(())
        })
        .on_menu_event(|app, event| match event.id().0.as_str() {
            "open_pgn" => off_ui_thread(app, open_pgn),
            "open_db" => off_ui_thread(app, open_database),
            "choose_engine" => off_ui_thread(app, choose_engine),
            "new_window" => open_window(app),
            "open_browser" => open_in_browser(app),
            "reload" => {
                if let Some(window) = app.get_webview_window("main") {
                    let _ = window.eval("window.location.reload()");
                }
            }
            _ => {}
        })
        .build(tauri::generate_context!())
        .expect("error while building RustyBrickChess");

    app.run(|app, event| match event {
        // macOS delivers double-clicked `.pgn` files here, not in argv.
        #[cfg(target_os = "macos")]
        RunEvent::Opened { urls } => {
            let paths = urls
                .iter()
                .filter_map(|url| url.to_file_path().ok())
                .collect::<Vec<_>>();
            open_paths(app, pgn_args(paths.iter()));
        }
        RunEvent::Exit => stop_server(app),
        _ => {}
    });
}

/// SIGTERM/SIGINT (logout, `kill`, Ctrl+C in a terminal) quit through the
/// normal exit path so the server and its engines are shut down.
#[cfg(unix)]
fn quit_on_signal(app: AppHandle) {
    use tokio::signal::unix::{SignalKind, signal};
    std::thread::spawn(move || {
        let Ok(runtime) = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
        else {
            return;
        };
        runtime.block_on(async {
            let (Ok(mut term), Ok(mut int)) = (
                signal(SignalKind::terminate()),
                signal(SignalKind::interrupt()),
            ) else {
                return;
            };
            tokio::select! { _ = term.recv() => {}, _ = int.recv() => {} }
        });
        app.exit(0);
    });
}

#[cfg(not(unix))]
fn quit_on_signal(_app: AppHandle) {}

/// Point the server at per-user data, assets and an engine before it starts.
fn configure_environment(app: &AppHandle) {
    // SAFETY: called from setup before the server thread exists.
    unsafe {
        // Installed bundles carry the web assets as a resource.
        if let Ok(resource) = app.path().resource_dir() {
            let candidate = resource.join("frontend");
            if candidate.join("index.html").exists() {
                std::env::set_var("RBC_STATIC", candidate);
            }
            // ...and the model server's Python code, for Play AI.
            let code = resource.join("model-runtime");
            if code.join("model/serve/server.py").exists()
                && std::env::var_os("RBC_MODEL_CODE").is_none()
            {
                std::env::set_var("RBC_MODEL_CODE", code);
            }
        }
        // The database lives in the app data directory, never the cwd. An
        // existing database at the browser-mode default stays in use.
        if std::env::var_os("RBC_DB").is_none() {
            let legacy = rusty_brick_chess::default_db_path().ok();
            let chosen = match (app.path().app_data_dir(), legacy) {
                (_, Some(legacy)) if legacy.exists() => Some(legacy),
                (Ok(dir), _) => Some(dir.join("rusty-brick-chess.db")),
                (Err(_), legacy) => legacy,
            };
            // With neither folder known the server refuses to start and says why.
            if let Some(chosen) = chosen {
                std::env::set_var("RBC_DB", chosen);
            }
        }
        // Engine order: STOCKFISH_PATH, the Stockfish this installer ships (resource dir),
        // then a `stockfish` on PATH as a last resort, else none (the app says so).
        // A path chosen in Settings or the File menu still wins at request time.
        if std::env::var_os("STOCKFISH_PATH").is_none() {
            let resource = app.path().resource_dir().ok();
            let bundled = rusty_brick_chess::engine_locate::resolve_here(resource.as_deref());
            if let Some(engine) = bundled.map(|e| e.path).or_else(find_engine) {
                std::env::set_var("STOCKFISH_PATH", engine);
            }
        }
    }
}

/// `stockfish` on PATH, then the usual install locations.
fn find_engine() -> Option<PathBuf> {
    let name = rusty_brick_chess::engine_locate::binary_name(cfg!(windows));
    let on_path = std::env::var_os("PATH")
        .map(|paths| std::env::split_paths(&paths).collect::<Vec<_>>())
        .unwrap_or_default();
    let usual = [
        "/usr/games",
        "/usr/local/bin",
        "/opt/homebrew/bin",
        "/snap/bin",
    ]
    .map(PathBuf::from);
    on_path
        .into_iter()
        .chain(usual)
        .map(|dir| dir.join(name))
        .find(|candidate| candidate.is_file())
}

fn start_server() -> Result<Server, Box<dyn std::error::Error>> {
    let token = match std::env::var("RBC_DESKTOP_TOKEN") {
        Ok(token) if token.len() >= 16 => token,
        _ => rusty_brick_chess::launch_guard::new_token()?,
    };
    // Loopback only; port 0 lets the OS pick a free one. RBC_PORT pins it.
    let requested = std::env::var("RBC_PORT")
        .ok()
        .and_then(|value| value.parse::<u16>().ok())
        .unwrap_or(0);
    let listener = std::net::TcpListener::bind(("127.0.0.1", requested))?;
    listener.set_nonblocking(true)?;
    let port = listener.local_addr()?.port();
    let (stop, mut stopped) = tokio::sync::watch::channel(false);
    let (done_tx, done_rx) = std::sync::mpsc::channel();
    let server_token = token.clone();
    std::thread::Builder::new()
        .name("rbc-server".into())
        .spawn(move || {
            let runtime = tokio::runtime::Builder::new_multi_thread()
                .enable_all()
                .build()
                .expect("tokio runtime");
            let mut graceful = stopped.clone();
            let result = runtime.block_on(async move {
                let listener = tokio::net::TcpListener::from_std(listener)?;
                let serve =
                    rusty_brick_chess::serve_listener(listener, Some(server_token), async move {
                        let _ = graceful.changed().await;
                    });
                tokio::select! {
                    result = serve => result,
                    // Open event streams can hold graceful shutdown; bound it.
                    _ = async {
                        let _ = stopped.changed().await;
                        tokio::time::sleep(GRACEFUL_STOP).await;
                    } => Ok(()),
                }
            });
            if let Err(error) = result {
                eprintln!("RustyBrickChess: server stopped: {error}");
            }
            // Dropping the runtime drops server state and its engine children.
            drop(runtime);
            let _ = done_tx.send(());
        })?;
    wait_for_server(port, &token, &done_rx, LOCAL_API)?;
    Ok(Server {
        port,
        token,
        stop,
        finished: Mutex::new(Some(done_rx)),
    })
}

/// How long open requests get to finish once the server is told to stop.
const GRACEFUL_STOP: Duration = Duration::from_secs(3);

/// How long quitting waits for the server thread. After [`GRACEFUL_STOP`] it drops the server
/// state, and a LAMU the app started gets up to 10 s (lamu_runtime's LAMU_STOP_WAIT) to stop
/// before it is killed; the process must not exit before that kill.
const SERVER_STOP_WAIT: Duration = Duration::from_secs(GRACEFUL_STOP.as_secs() + 10 + 2);

/// How long a request to the app's own server may take. Generous: a long import
/// or the first start after an update (which upgrades the database) is real work.
const LOCAL_API: Duration = Duration::from_secs(600);

fn local_agent() -> ureq::Agent {
    rusty_brick_chess::net::config(LOCAL_API)
        .http_status_as_error(false)
        .build()
        .into()
}

/// Wait until the server answers, for at most `limit` in all. `finished` hears from the server
/// thread when it has ended, which before this answers means it could not start.
fn wait_for_server(
    port: u16,
    token: &str,
    finished: &std::sync::mpsc::Receiver<()>,
    limit: Duration,
) -> Result<(), String> {
    // Short tries: one that hangs must not use up the whole wait.
    let agent: ureq::Agent = rusty_brick_chess::net::config(Duration::from_secs(5))
        .http_status_as_error(false)
        .build()
        .into();
    let health = format!("http://127.0.0.1:{port}/api/health");
    let deadline = std::time::Instant::now() + limit;
    while std::time::Instant::now() < deadline {
        // Disconnected too: a thread that panicked drops its sender without sending.
        if !matches!(
            finished.try_recv(),
            Err(std::sync::mpsc::TryRecvError::Empty)
        ) {
            return Err("the server stopped while starting".into());
        }
        if agent
            .get(&health)
            .header(TOKEN_HEADER, token)
            .call()
            .is_ok_and(|response| response.status().is_success())
        {
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    Err(format!("the server did not answer on port {port}"))
}

/// Stop the server and wait (bounded) for it and its engines to go away.
fn stop_server(app: &AppHandle) {
    // A managed model server must not outlive the app.
    rusty_brick_chess::model_runtime::shutdown_all();
    if let Some(server) = app.try_state::<Server>() {
        let _ = server.stop.send(true);
        let finished = server.finished.lock().ok().and_then(|mut slot| slot.take());
        if let Some(finished) = finished {
            let _ = finished.recv_timeout(SERVER_STOP_WAIT);
        }
    }
}

fn build_window(
    app: &AppHandle,
    label: &str,
    width: f64,
    height: f64,
    url: &str,
) -> tauri::Result<()> {
    let nav_handle = app.clone();
    let window = WebviewWindowBuilder::new(
        app,
        label,
        WebviewUrl::External(
            url.parse::<tauri::Url>()
                .map_err(|error| tauri::Error::Anyhow(error.into()))?,
        ),
    )
    .title("RustyBrickChess")
    .inner_size(width, height)
    .min_inner_size(900.0, 600.0)
    // Links to other sites open in the system browser, not in this window.
    .on_navigation(move |target| {
        let local = (matches!(target.scheme(), "http" | "https")
            && target.host_str() == Some("127.0.0.1"))
            || matches!(target.scheme(), "about" | "data" | "blob" | "tauri");
        if !local && matches!(target.scheme(), "http" | "https" | "mailto") {
            let _ = nav_handle.opener().open_url(target.as_str(), None::<&str>);
        }
        local
    })
    .build()?;
    if let Some(icon) = app.default_window_icon() {
        let _ = window.set_icon(icon.clone());
    }
    Ok(())
}

/// Another window onto the same running server.
fn open_window(app: &AppHandle) {
    let Some(server) = app.try_state::<Server>() else {
        return;
    };
    let url = server.entry_url();
    let label = format!(
        "main-{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis())
            .unwrap_or(0)
    );
    let _ = build_window(app, &label, 1200.0, 850.0, &url);
}

/// The launch flag that opens the running app in the system browser.
const WEB_FLAG: &str = "--web";

fn wants_web<I, S>(args: I) -> bool
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    args.into_iter().any(|arg| arg.as_ref() == WEB_FLAG)
}

/// A browser tab onto the same running server (same database and engine).
/// The tab trades the launch token for its own cookie, like a window does.
fn open_in_browser(app: &AppHandle) {
    let Some(server) = app.try_state::<Server>() else {
        return;
    };
    let url = server.entry_url();
    if let Err(error) = app.opener().open_url(&url, None::<&str>) {
        notify(app, &format!("could not open a browser: {error}"));
    }
}

fn focus_main(app: &AppHandle) {
    let window = app
        .get_webview_window("main")
        .or_else(|| app.webview_windows().into_values().next());
    if let Some(window) = window {
        let _ = window.unminimize();
        let _ = window.show();
        let _ = window.set_focus();
    }
}

fn build_menu(app: &AppHandle) -> tauri::Result<()> {
    let about = AboutMetadata {
        name: Some("RustyBrickChess".into()),
        version: Some(env!("CARGO_PKG_VERSION").into()),
        license: Some("AGPL-3.0-only".into()),
        comments: Some("Chess database, analysis and training.".into()),
        ..Default::default()
    };
    let open_pgn = MenuItemBuilder::with_id("open_pgn", "Open PGN…")
        .accelerator("CmdOrCtrl+O")
        .build(app)?;
    let open_db = MenuItemBuilder::with_id("open_db", "Open database…")
        .accelerator("CmdOrCtrl+Shift+O")
        .build(app)?;
    let engine = MenuItemBuilder::with_id("choose_engine", "Choose engine…").build(app)?;
    let new_window = MenuItemBuilder::with_id("new_window", "New window")
        .accelerator("CmdOrCtrl+N")
        .build(app)?;
    let browser = MenuItemBuilder::with_id("open_browser", "Open in browser").build(app)?;
    let reload = MenuItemBuilder::with_id("reload", "Reload")
        .accelerator("CmdOrCtrl+R")
        .build(app)?;

    #[cfg_attr(not(target_os = "macos"), allow(unused_mut))]
    let mut menu = MenuBuilder::new(app);
    #[cfg(target_os = "macos")]
    {
        let app_menu = SubmenuBuilder::new(app, "RustyBrickChess")
            .item(&PredefinedMenuItem::about(app, None, Some(about.clone()))?)
            .separator()
            .item(&PredefinedMenuItem::hide(app, None)?)
            .item(&PredefinedMenuItem::hide_others(app, None)?)
            .item(&PredefinedMenuItem::show_all(app, None)?)
            .separator()
            .item(&PredefinedMenuItem::quit(app, None)?)
            .build()?;
        menu = menu.item(&app_menu);
    }
    let mut file = SubmenuBuilder::new(app, "File")
        .item(&open_pgn)
        .item(&open_db)
        .separator()
        .item(&engine)
        .separator()
        .item(&PredefinedMenuItem::close_window(app, None)?);
    if !cfg!(target_os = "macos") {
        file = file.item(&PredefinedMenuItem::quit(app, None)?);
    }
    let edit = SubmenuBuilder::new(app, "Edit")
        .item(&PredefinedMenuItem::undo(app, None)?)
        .item(&PredefinedMenuItem::redo(app, None)?)
        .separator()
        .item(&PredefinedMenuItem::cut(app, None)?)
        .item(&PredefinedMenuItem::copy(app, None)?)
        .item(&PredefinedMenuItem::paste(app, None)?)
        .item(&PredefinedMenuItem::select_all(app, None)?)
        .build()?;
    let view = SubmenuBuilder::new(app, "View")
        .item(&new_window)
        .item(&browser)
        .separator()
        .item(&reload)
        .item(&PredefinedMenuItem::fullscreen(app, None)?)
        .build()?;
    let window = SubmenuBuilder::new(app, "Window")
        .item(&PredefinedMenuItem::minimize(app, None)?)
        .item(&PredefinedMenuItem::maximize(app, None)?)
        .build()?;
    let mut help = SubmenuBuilder::new(app, "Help");
    if !cfg!(target_os = "macos") {
        help = help.item(&PredefinedMenuItem::about(app, None, Some(about))?);
    }
    let menu = menu
        .item(&file.build()?)
        .item(&edit)
        .item(&view)
        .item(&window)
        .item(&help.build()?)
        .build()?;
    app.set_menu(menu)?;
    Ok(())
}

/// Keep `.pgn` paths out of a launcher's arguments (flags and other files drop out).
fn pgn_args<I, P>(args: I) -> Vec<PathBuf>
where
    I: IntoIterator<Item = P>,
    P: AsRef<Path>,
{
    args.into_iter()
        .map(|arg| arg.as_ref().to_path_buf())
        .filter(|path| {
            path.extension()
                .and_then(|ext| ext.to_str())
                .is_some_and(|ext| ext.eq_ignore_ascii_case("pgn"))
                && path.is_file()
        })
        .collect()
}

fn notify(app: &AppHandle, message: &str) {
    tell_page(app, "rbc-imported", message);
}

/// Dispatch a DOM event the web page listens for.
fn tell_page(app: &AppHandle, event: &str, detail: &str) {
    if let Some(window) = app.get_webview_window("main") {
        let detail = serde_json::json!(detail);
        let _ = window.eval(format!(
            "window.dispatchEvent(new CustomEvent('{event}', {{ detail: {detail} }}))"
        ));
    }
}

/// Send `body` to the app's own server. A refusal comes back in the server's own
/// words, as the web page shows it.
fn api_send(
    app: &AppHandle,
    method: &str,
    path: &str,
    body: serde_json::Value,
) -> Result<serde_json::Value, String> {
    let server = app.try_state::<Server>().ok_or("server not running")?;
    let url = format!("http://127.0.0.1:{}{path}", server.port);
    let agent = local_agent();
    let request = match method {
        "PUT" => agent.put(&url),
        _ => agent.post(&url),
    };
    let mut response = request
        .header(TOKEN_HEADER, &server.token)
        .send_json(body)
        .map_err(|error| error.to_string())?;
    let status = response.status();
    if !status.is_success() {
        let text = response.body_mut().read_to_string().unwrap_or_default();
        return Err(refusal_text(status.as_u16(), &text));
    }
    response
        .body_mut()
        .read_json::<serde_json::Value>()
        .map_err(|error| error.to_string())
}

/// The server's `error` message, else the body as it came, else the status.
fn refusal_text(status: u16, body: &str) -> String {
    let message = serde_json::from_str::<serde_json::Value>(body)
        .ok()
        .and_then(|value| value.get("error")?.as_str().map(str::to_owned))
        .unwrap_or_else(|| body.trim().to_owned());
    if message.is_empty() {
        format!("HTTP {status}")
    } else {
        message
    }
}

/// Run a menu action off the event-loop thread. A blocking file dialog there
/// waits for the very loop it is blocking, and a copy or a request to the
/// server would freeze the window.
fn off_ui_thread(app: &AppHandle, action: fn(&AppHandle)) {
    let app = app.clone();
    std::thread::spawn(move || action(&app));
}

fn open_pgn(app: &AppHandle) {
    if let Some(path) = pick_file(app, "PGN", &["pgn", "PGN"]) {
        open_paths(app, vec![path]);
    }
}

/// The largest request the import route reads. The server refuses a longer
/// one, so the file is refused here, where it can be explained.
const PGN_IMPORT_LIMIT: u64 = rusty_brick_chess::api::PGN_IMPORT_LIMIT as u64;

/// The import request for a PGN file. What counts against the limit is the
/// request, where each quote and line break of the file takes two bytes.
fn import_request(path: &Path) -> Result<serde_json::Value, String> {
    let unreadable = |error| format!("could not read {}: {error}", path.display());
    let within_limit = |bytes: u64| {
        if bytes <= PGN_IMPORT_LIMIT {
            return Ok(());
        }
        Err(format!(
            "{} is too large to import here ({:.1} MB to send; the limit is {} MB)",
            path.display(),
            bytes as f64 / (1024.0 * 1024.0),
            PGN_IMPORT_LIMIT / (1024 * 1024)
        ))
    };
    // A file over the limit by itself is not read into memory.
    within_limit(std::fs::metadata(path).map_err(unreadable)?.len())?;
    let pgn = std::fs::read_to_string(path).map_err(unreadable)?;
    let request = serde_json::json!({ "pgn": pgn });
    within_limit(request.to_string().len() as u64)?;
    Ok(request)
}

/// Import PGN files into the open database, off the UI thread.
fn open_paths(app: &AppHandle, paths: Vec<PathBuf>) {
    if paths.is_empty() {
        return;
    }
    let app = app.clone();
    std::thread::spawn(move || {
        for path in paths {
            let request = match import_request(&path) {
                Ok(request) => request,
                Err(reason) => {
                    notify(&app, &reason);
                    continue;
                }
            };
            match api_send(&app, "POST", "/api/games", request) {
                Ok(value) => {
                    let imported = value
                        .get("imported")
                        .and_then(|ids| ids.as_array())
                        .map_or(0, Vec::len);
                    notify(
                        &app,
                        &format!("imported {imported} game(s) from {}", path.display()),
                    );
                }
                Err(error) => notify(&app, &format!("import failed: {error}")),
            }
        }
    });
}

/// The name a picked database gets in the app, and the file it is copied to.
/// The server lists `.db` files and opens them by name, within these characters.
fn database_target(db_dir: &Path, picked: &Path) -> Result<(String, PathBuf), String> {
    let name = picked
        .file_stem()
        .and_then(|stem| stem.to_str())
        .map(str::trim)
        .unwrap_or_default();
    if !rusty_brick_chess::api::database_name_ok(name) {
        return Err("database names may use letters, digits, spaces, '-' and '_'".into());
    }
    Ok((name.to_owned(), db_dir.join(format!("{name}.db"))))
}

/// Copy a picked database to `target`, never over a file that is already there:
/// it could be another database of the same name, even the open one. The copy is
/// made under a name the server does not list, and gets its own only once it is
/// whole and the app can open it.
fn copy_database(picked: &Path, target: &Path) -> std::io::Result<()> {
    // One copy at a time: two of the same name would share the partial file.
    static COPYING: Mutex<()> = Mutex::new(());
    let _one = COPYING.lock().unwrap_or_else(PoisonError::into_inner);
    if target.try_exists()? {
        return Err(std::io::ErrorKind::AlreadyExists.into());
    }
    let part = format!("{}.rbc-part", target.display());
    let discard = || {
        // SQLite would replay a journal left by an earlier copy into the next one.
        for suffix in ["", "-wal", "-shm", "-journal"] {
            let _ = std::fs::remove_file(format!("{part}{suffix}"));
        }
    };
    let copy = || {
        // Recent commits of a database another process has open, or that was
        // not closed cleanly, are still only in its log; SQLite reads both.
        if Path::new(&format!("{}-wal", picked.display())).exists() {
            rbc_db::copy_database(picked, Path::new(&part))
                .map_err(|error| std::io::Error::other(format!("{error:#}")))?;
            std::fs::File::open(&part)?.sync_all()?;
        } else {
            let mut to = std::fs::File::create_new(&part)?;
            std::io::copy(&mut std::fs::File::open(picked)?, &mut to)?;
            to.sync_all()?;
        }
        rbc_db::Db::open(&part).map_err(|error| std::io::Error::other(format!("{error:#}")))?;
        if Path::new(&format!("{part}-wal")).exists() {
            return Err(std::io::Error::other("its update could not be saved"));
        }
        std::fs::hard_link(&part, target)
    };
    discard();
    let copied = copy();
    discard();
    copied
}

fn open_database(app: &AppHandle) {
    let Some(path) = pick_file(app, "SQLite database", &["db", "sqlite", "sqlite3"]) else {
        return;
    };
    let db_dir = match rusty_brick_chess::db_dir_from_env() {
        Ok(dir) => dir,
        Err(error) => return notify(app, &error.to_string()),
    };
    let (name, target) = match database_target(&db_dir, &path) {
        Ok(found) => found,
        Err(reason) => return notify(app, &reason),
    };
    let already_ours = std::fs::canonicalize(&path)
        .is_ok_and(|picked| std::fs::canonicalize(&target).is_ok_and(|own| own == picked));
    if !already_ours {
        notify(app, &format!("copying {name}..."));
        if let Err(error) = copy_database(&path, &target) {
            let reason = if error.kind() == std::io::ErrorKind::AlreadyExists {
                format!(
                    "a database named {name} already exists; open it from the Library, \
                     or rename the file you picked"
                )
            } else {
                format!("could not open {}: {error}", path.display())
            };
            return notify(app, &reason);
        }
    }
    match api_send(
        app,
        "POST",
        "/api/databases/switch",
        serde_json::json!({ "name": name }),
    ) {
        Ok(_) => notify(app, &format!("database: {name}")),
        Err(error) => notify(app, &format!("could not open database: {error}")),
    }
}

/// Let the user point at a UCI engine; saved in the app's own settings.
fn choose_engine(app: &AppHandle) {
    let Some(path) = pick_file(app, "UCI engine", &["*"]) else {
        return;
    };
    let path = path.display().to_string();
    match api_send(
        app,
        "PUT",
        "/api/settings",
        serde_json::json!({ "engine_path": path }),
    ) {
        Ok(_) => {
            // The settings form holds its own copy, and would save that back.
            tell_page(app, "rbc-engine-chosen", &path);
            notify(app, &format!("engine: {path}"));
        }
        Err(error) => notify(app, &format!("could not set engine: {error}")),
    }
}

/// Blocks until the dialog closes, so call it only off the event-loop thread.
fn pick_file(app: &AppHandle, label: &str, extensions: &[&str]) -> Option<PathBuf> {
    let mut dialog = app.dialog().file();
    if extensions != ["*"] {
        dialog = dialog.add_filter(label, extensions);
    }
    dialog
        .blocking_pick_file()
        .and_then(|file| file.as_path().map(Path::to_path_buf))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_server_thread_that_ended_is_reported_at_once() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let (done, finished) = std::sync::mpsc::channel();
        done.send(()).unwrap();
        let started = std::time::Instant::now();
        let error = wait_for_server(port, "t", &finished, LOCAL_API).expect_err("ended");
        assert!(error.contains("stopped"), "{error}");
        assert!(started.elapsed() < Duration::from_secs(10));
    }

    #[test]
    fn a_server_thread_that_panicked_is_reported_at_once() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        drop(listener);
        let (done, finished) = std::sync::mpsc::channel::<()>();
        drop(done);
        let started = std::time::Instant::now();
        let error = wait_for_server(port, "t", &finished, LOCAL_API).expect_err("ended");
        assert!(error.contains("stopped"), "{error}");
        assert!(started.elapsed() < Duration::from_secs(10));
    }

    #[test]
    fn quitting_waits_for_a_started_lamu_to_be_stopped_or_killed() {
        assert!(SERVER_STOP_WAIT > GRACEFUL_STOP + Duration::from_secs(10));
    }

    #[test]
    fn a_server_that_never_answers_is_reported_after_the_limit() {
        // Accepts connections (the backlog does) and never reads them.
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let (_done, finished) = std::sync::mpsc::channel();
        let started = std::time::Instant::now();
        let error =
            wait_for_server(port, "t", &finished, Duration::from_secs(1)).expect_err("silent");
        assert!(error.contains("did not answer"), "{error}");
        assert!(started.elapsed() < Duration::from_secs(15));
    }

    #[test]
    fn only_the_exact_web_flag_opens_a_browser() {
        assert!(wants_web(["--web"]));
        assert!(wants_web(["game.pgn", "--web"]));
        assert!(!wants_web(Vec::<String>::new()));
        assert!(!wants_web(["--website", "web", "-web"]));
    }

    #[test]
    fn the_web_flag_is_not_a_pgn_path() {
        assert!(pgn_args(["--web"]).is_empty());
    }

    #[test]
    fn a_picked_database_is_opened_by_its_name_without_the_extension() {
        let target = |picked: &str| database_target(Path::new("/data"), Path::new(picked));
        assert_eq!(
            target("/home/me/My games.sqlite3").unwrap(),
            ("My games".into(), PathBuf::from("/data/My games.db"))
        );
        for refused in ["/home/me/games.backup.db", "/home/me/partidas-ñ.db", "/"] {
            assert!(target(refused).is_err(), "{refused}");
        }
    }

    #[test]
    fn opening_a_database_never_overwrites_one_of_the_same_name() {
        let dir = tempfile::tempdir().unwrap();
        let (picked, own) = (dir.path().join("picked.sqlite"), dir.path().join("own.db"));
        std::fs::write(&picked, b"picked").unwrap();
        std::fs::write(&own, b"own").unwrap();
        let error = copy_database(&picked, &own).unwrap_err();
        assert_eq!(error.kind(), std::io::ErrorKind::AlreadyExists);
        assert_eq!(std::fs::read(&own).unwrap(), b"own");
    }

    #[test]
    fn a_file_that_is_no_database_leaves_nothing_behind_and_can_be_picked_again() {
        let dir = tempfile::tempdir().unwrap();
        let picked = dir.path().join("picked.sqlite");
        let own = dir.path().join("own");
        std::fs::create_dir(&own).unwrap();
        let target = own.join("notes.db");
        std::fs::write(&picked, b"not a database, but long enough to have a header").unwrap();
        let error = copy_database(&picked, &target).unwrap_err();
        assert!(error.to_string().contains("not a database"), "{error}");
        assert_eq!(std::fs::read_dir(&own).unwrap().count(), 0);

        std::fs::remove_file(&picked).unwrap();
        rbc_db::Db::open(picked.to_str().unwrap()).unwrap();
        copy_database(&picked, &target).unwrap();
        assert_eq!(std::fs::read_dir(&own).unwrap().count(), 1);
        rbc_db::Db::open(target.to_str().unwrap()).unwrap();
    }

    #[test]
    fn a_database_open_elsewhere_is_copied_with_what_is_only_in_its_log() {
        let dir = tempfile::tempdir().unwrap();
        let (picked, target) = (dir.path().join("club.db"), dir.path().join("own.db"));
        let elsewhere = rbc_db::Db::open(picked.to_str().unwrap()).unwrap();
        elsewhere
            .import_pgn("[White \"A\"]\n[Black \"B\"]\n\n1. e4 e5 1-0\n", None)
            .unwrap();
        copy_database(&picked, &target).unwrap();
        let copy = rbc_db::Db::open(target.to_str().unwrap()).unwrap();
        assert_eq!(copy.count().unwrap(), 1);
        drop(elsewhere);
    }

    #[cfg(unix)]
    #[test]
    fn a_database_is_listed_only_once_its_copy_is_whole() {
        use std::io::Write;
        let dir = tempfile::tempdir().unwrap();
        let (source, picked) = (dir.path().join("source.db"), dir.path().join("slow"));
        let target = dir.path().join("games.db");
        let part = dir.path().join("games.db.rbc-part");
        rbc_db::Db::open(source.to_str().unwrap()).unwrap();
        let bytes = std::fs::read(&source).unwrap();
        let made = std::process::Command::new("mkfifo").arg(&picked).status();
        assert!(made.unwrap().success());
        // What an app that was closed halfway through a copy leaves.
        std::fs::write(&part, b"half").unwrap();

        let copying = std::thread::spawn({
            let (picked, target) = (picked.clone(), target.clone());
            move || copy_database(&picked, &target)
        });
        let mut slow = std::fs::File::create(&picked).unwrap();
        let (first, rest) = bytes.split_at(bytes.len() / 2);
        slow.write_all(first).unwrap();
        assert!(part.exists() && !target.exists());
        slow.write_all(rest).unwrap();
        drop(slow);
        copying.join().unwrap().unwrap();
        assert!(target.exists() && !part.exists());
    }

    #[test]
    fn a_pgn_that_outgrows_the_request_limit_is_refused_by_name() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("games.pgn");
        std::fs::write(&path, "1. e4 e5 *").unwrap();
        assert_eq!(import_request(&path).unwrap()["pgn"], "1. e4 e5 *");
        // Under the limit as a file, over it once every line break is escaped.
        std::fs::write(&path, "\n".repeat(PGN_IMPORT_LIMIT as usize - 100)).unwrap();
        let refused = import_request(&path).unwrap_err();
        assert!(refused.contains("games.pgn is too large"), "{refused}");
    }

    #[test]
    fn a_refusal_is_shown_in_the_servers_words() {
        assert_eq!(
            refusal_text(400, r#"{"error":"game 2: illegal move"}"#),
            "game 2: illegal move"
        );
        assert_eq!(
            refusal_text(413, "length limit exceeded"),
            "length limit exceeded"
        );
        assert_eq!(refusal_text(502, ""), "HTTP 502");
    }
}
