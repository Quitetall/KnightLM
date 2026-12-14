//! On-demand loopback LAMU and explicit model residency controls.

use std::time::Duration;

use anyhow::{Context, Result, anyhow, ensure};
use axum::Json;
use axum::extract::{ConnectInfo, Path, State};
use axum::http::{HeaderMap, header::HOST, uri::Authority};
use rbc_wire::LamuAction;
use serde_json::{Value, json};

use crate::api::{ApiError, AppState};
use tokio::process::{Child, Command};
use tokio::sync::Mutex;

async fn healthy(base: &str) -> bool {
    let url = format!("{base}/health");
    tokio::task::spawn_blocking(move || {
        crate::net::agent(Duration::from_millis(600))
            .get(&url)
            .call()
            .ok()
            .and_then(|mut response| response.body_mut().read_json::<serde_json::Value>().ok())
            .is_some_and(|body| body["service"] == "lamu" && body["status"] == "ok")
    })
    .await
    .unwrap_or(false)
}

fn lamu_port() -> Result<u16> {
    let port = std::env::var("RBC_LAMU_PORT")
        .unwrap_or_else(|_| "8020".into())
        .parse::<u16>()
        .context("RBC_LAMU_PORT must be a port number")?;
    ensure!(port != 0, "RBC_LAMU_PORT must be nonzero");
    Ok(port)
}

pub(crate) fn base_url() -> Result<String> {
    Ok(format!("http://127.0.0.1:{}/v1", lamu_port()?))
}

/// How long a LAMU this app started gets to stop its backends before it is killed.
/// The desktop's SERVER_STOP_WAIT (src-tauri main.rs) is sized to outlast it; change both.
const LAMU_STOP_WAIT: Duration = Duration::from_secs(10);

/// A LAMU this app started. Dropping it asks LAMU to stop: on SIGTERM it stops the backends it
/// started in their own process groups (and the GPU memory they hold) and removes its pidfile,
/// which SIGKILL would skip. One that has not exited after [`LAMU_STOP_WAIT`] is killed.
pub struct Lamu(Child);

impl Lamu {
    fn spawn(command: &mut Command) -> std::io::Result<Lamu> {
        crate::no_window::NoWindow::no_window(command)
            .kill_on_drop(true)
            .spawn()
            .map(Lamu)
    }
}

impl Drop for Lamu {
    fn drop(&mut self) {
        #[cfg(unix)]
        if let Some(pid) = self.0.id().and_then(|pid| i32::try_from(pid).ok()) {
            // SAFETY: kill(2) on our own child's pid, which `id` returns only until it is reaped.
            unsafe { libc::kill(pid, libc::SIGTERM) };
            let deadline = std::time::Instant::now() + LAMU_STOP_WAIT;
            while matches!(self.0.try_wait(), Ok(None)) && std::time::Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(50));
            }
        }
        // kill_on_drop kills one that is still running.
    }
}

/// Empty the slot without blocking an async worker: dropping a running LAMU waits for it to stop.
async fn discard(slot: &mut Option<Lamu>) {
    if let Some(lamu) = slot.take() {
        let _ = tokio::task::spawn_blocking(move || drop(lamu)).await;
    }
}

pub(crate) async fn ensure_runtime(child: &Mutex<Option<Lamu>>) -> Result<String> {
    let port = lamu_port()?;
    let origin = format!("http://127.0.0.1:{port}");
    let mut child = child.lock().await;
    if !healthy(&origin).await {
        if let Some(process) = child.as_mut()
            && process.0.try_wait()?.is_some()
        {
            *child = None;
        }
        if child.is_none() {
            // Do not try to launch over a live listener that failed the LAMU probe.
            if tokio::time::timeout(
                Duration::from_millis(300),
                tokio::net::TcpStream::connect(format!("127.0.0.1:{port}")),
            )
            .await
            .is_ok_and(|result| result.is_ok())
            {
                return Err(anyhow!(
                    "port {port} is occupied by a service that did not report healthy LAMU"
                ));
            }
            let program = std::env::var_os("RBC_LAMU_BIN").unwrap_or_else(|| "lamu".into());
            *child = Some(
                Lamu::spawn(
                    Command::new(program)
                        .args(["serve", "--port", &port.to_string()])
                        .env("LAMU_BIND_HOST", "127.0.0.1")
                        .env("LAMU_NO_PRELOAD", "1"),
                )
                .context("could not start LAMU; install lamu or set RBC_LAMU_BIN")?,
            );
        }
        let started = tokio::time::timeout(Duration::from_secs(20), async {
            loop {
                if healthy(&origin).await {
                    return Ok(());
                }
                if let Some(status) = child.as_mut().expect("LAMU child started").0.try_wait()? {
                    return Err(anyhow!("LAMU exited before becoming ready: {status}"));
                }
                tokio::time::sleep(Duration::from_millis(200)).await;
            }
        })
        .await
        .context("LAMU did not become ready within 20 seconds");
        if let Err(failure) = started.and_then(|result| result) {
            discard(&mut child).await;
            return Err(failure);
        }
    }
    Ok(format!("{origin}/v1"))
}

/// A LAMU failure as the client sees it: a separate service on this computer
/// failed, and its message says what to do about it.
pub(crate) fn upstream(error: anyhow::Error) -> ApiError {
    ApiError::Upstream(error.to_string())
}

/// LAMU owns model residency, but its chat gateway does not forward grammar.
pub(crate) async fn knightlm_move_endpoint(child: &Mutex<Option<Lamu>>) -> Result<String> {
    let base = ensure_runtime(child).await?;
    tokio::task::spawn_blocking(move || {
        let agent: ureq::Agent = crate::net::config(Duration::from_secs(4))
            .max_redirects(0)
            .build()
            .into();
        let vram: Value = agent.get(format!("{base}/admin/vram")).call()
            .context("could not find KnightLM's llama.cpp backend in LAMU")?
            .body_mut().read_json()?;
        let port = vram["loaded"].as_array()
            .and_then(|entries| entries.iter().find(|entry| {
                entry["model"] == rbc_wire::LAMU_KNIGHTLM_MODEL && entry["state"] == "loaded"
            }))
            .and_then(|entry| entry["port"].as_u64())
            .and_then(|port| u16::try_from(port).ok())
            .filter(|port| *port != 0)
            .context("KnightLM is not loaded with a local llama.cpp endpoint. Use Load model in Play, then retry.")?;
        Ok(format!("http://127.0.0.1:{port}/v1/chat/completions"))
    })
    .await
    .context("KnightLM backend lookup failed")?
}

/// Whether a request came from this computer and was addressed to it. This
/// local app has no remote administrator. The socket alone is not enough: a
/// browser page reached through DNS rebinding connects over loopback with a
/// foreign Host.
fn from_this_computer(peer: std::net::IpAddr, host: Option<&str>) -> bool {
    let local_host = host
        .and_then(|host| host.parse::<Authority>().ok())
        .is_some_and(|host| {
            host.host().eq_ignore_ascii_case("localhost")
                || host
                    .host()
                    .trim_matches(['[', ']'])
                    .parse::<std::net::IpAddr>()
                    .is_ok_and(|ip| ip.is_loopback())
        });
    peer.is_loopback() && local_host
}

pub(crate) async fn manage_model(
    State(state): State<AppState>,
    ConnectInfo(peer): ConnectInfo<std::net::SocketAddr>,
    Path(action): Path<String>,
    headers: HeaderMap,
    Json(selection): Json<rbc_wire::LamuModel>,
) -> Result<Json<Value>, ApiError> {
    let host = headers.get(HOST).and_then(|host| host.to_str().ok());
    if !from_this_computer(peer.ip(), host) {
        return Err(ApiError::Unauthorized);
    }
    let action = LamuAction::parse(&action)
        .filter(|_| !selection.model.trim().is_empty())
        .ok_or_else(|| ApiError::BadRequest("choose one LAMU model to load or unload".into()))?;
    let base = match action {
        LamuAction::Load => ensure_runtime(&state.lamu_child).await.map_err(upstream)?,
        LamuAction::Unload => base_url()?,
    };
    crate::api::blocking(move || {
        model_action(&base, action, &selection.model)
            .map(Json)
            .map_err(upstream)
    })
    .await?
}

fn model_action(base: &str, action: LamuAction, model: &str) -> Result<Value> {
    let word = action.as_str();
    let agent: ureq::Agent = crate::net::config(Duration::from_secs(10))
        .http_status_as_error(false)
        .max_redirects(0)
        .build()
        .into();
    // An untimed chess game needs a short context. Keep the KV cache small
    // enough for larger opponents to fit alongside the desktop.
    let request = match action {
        LamuAction::Load => json!({ "model": model, "context": 8192 }),
        LamuAction::Unload => json!({ "model": model }),
    };
    let mut response = agent
        .post(format!("{base}/admin/models/{word}"))
        .send_json(request)
        .with_context(|| format!("could not reach LAMU to {word} {model}"))?;
    let status = response.status();
    let result: Value = response
        .body_mut()
        .read_json()
        .with_context(|| format!("LAMU returned HTTP {status} while trying to {word} {model}"))?;
    let already_unloaded = action == LamuAction::Unload && result["error"]["code"] == "not_loaded";
    ensure!(
        status.is_success() || already_unloaded,
        "{}",
        result["error"]["message"]
            .as_str()
            .unwrap_or("LAMU refused the model operation")
    );
    if action == LamuAction::Load && status.as_u16() == 202 {
        let deadline = std::time::Instant::now() + Duration::from_secs(120);
        loop {
            let mut response = agent.get(format!("{base}/models")).call()?;
            ensure!(
                response.status().is_success(),
                "could not read LAMU model status"
            );
            let catalog: Value = response.body_mut().read_json()?;
            let entry = catalog["data"]
                .as_array()
                .and_then(|models| models.iter().find(|entry| entry["id"] == model))
                .with_context(|| format!("{model} is missing from LAMU's catalog"))?;
            if entry["loaded"] == true {
                break;
            }
            if let Some(error) = entry["last_error"].as_str() {
                return Err(anyhow!("LAMU could not load {model}: {error}"));
            }
            ensure!(
                std::time::Instant::now() < deadline,
                "LAMU is still loading {model}. Try again when it is ready."
            );
            std::thread::sleep(Duration::from_millis(500));
        }
    }
    Ok(json!({ "model": model, "loaded": action == LamuAction::Load }))
}

#[cfg(test)]
mod tests {
    use super::from_this_computer;

    /// A stand-in LAMU running `script` once it has set its traps; it touches `ready` then.
    #[cfg(unix)]
    async fn stand_in(script: &str, ready: &std::path::Path) -> super::Lamu {
        let script = format!(
            "{script}; touch \"{}\"; while :; do sleep 0.05; done",
            ready.display()
        );
        let lamu = super::Lamu::spawn(super::Command::new("sh").args(["-c", &script])).unwrap();
        while !ready.exists() {
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
        lamu
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_lamu_this_app_started_is_asked_to_stop_before_it_is_killed() {
        let dir = tempfile::tempdir().unwrap();
        let marker = dir.path().join("stopped");
        let trap = format!(
            "trap 'echo stopped > \"{}\"; exit 0' TERM",
            marker.display()
        );
        drop(stand_in(&trap, &dir.path().join("ready")).await);
        assert_eq!(std::fs::read_to_string(&marker).unwrap().trim(), "stopped");
    }

    #[cfg(target_os = "linux")]
    #[tokio::test]
    async fn a_lamu_that_ignores_the_request_is_killed_after_the_wait() {
        let dir = tempfile::tempdir().unwrap();
        let lamu = stand_in("trap '' TERM", &dir.path().join("ready")).await;
        let pid = lamu.0.id().unwrap();
        let started = std::time::Instant::now();
        drop(lamu);
        assert!(started.elapsed() >= super::LAMU_STOP_WAIT);
        // Killed: gone, or a zombie until the runtime reaps it.
        let dead = (0..100).any(|_| {
            std::thread::sleep(std::time::Duration::from_millis(50));
            std::fs::read_to_string(format!("/proc/{pid}/stat")).map_or(true, |stat| {
                stat.rsplit(')')
                    .next()
                    .unwrap_or("")
                    .trim_start()
                    .starts_with('Z')
            })
        });
        assert!(dead, "pid {pid} is still running");
    }

    #[cfg(unix)]
    #[tokio::test(flavor = "current_thread")]
    async fn discarding_a_lamu_that_is_slow_to_stop_leaves_the_runtime_free() {
        let dir = tempfile::tempdir().unwrap();
        let mut slot = Some(stand_in("trap '' TERM", &dir.path().join("ready")).await);
        let ticks = std::sync::Arc::new(std::sync::atomic::AtomicU32::new(0));
        let counter = ticks.clone();
        let ticker = tokio::spawn(async move {
            loop {
                counter.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                tokio::time::sleep(std::time::Duration::from_millis(100)).await;
            }
        });
        super::discard(&mut slot).await;
        ticker.abort();
        assert!(slot.is_none());
        // On the only worker thread, a blocking drop would have stopped the ticker for 10 s.
        assert!(ticks.load(std::sync::atomic::Ordering::Relaxed) >= 50);
    }

    #[test]
    fn only_this_computer_addressed_by_a_local_name_may_manage_models() {
        let loopback = std::net::IpAddr::from([127, 0, 0, 1]);
        let ipv6 = std::net::IpAddr::from(std::net::Ipv6Addr::LOCALHOST);
        for host in [
            "localhost:3000",
            "LOCALHOST",
            "127.0.0.1:3000",
            "[::1]:3000",
        ] {
            assert!(from_this_computer(loopback, Some(host)), "{host}");
            assert!(from_this_computer(ipv6, Some(host)), "{host}");
        }
        for host in [
            Some("evil.example:3000"),
            Some("localhost.evil.example"),
            Some("127.0.0.1.evil.example"),
            Some("192.168.1.2:3000"),
            Some(""),
            None,
        ] {
            assert!(!from_this_computer(loopback, host), "{host:?}");
        }
        let remote = std::net::IpAddr::from([192, 168, 1, 2]);
        assert!(!from_this_computer(remote, Some("localhost:3000")));
    }
}
