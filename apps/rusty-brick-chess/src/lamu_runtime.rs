//! On-demand loopback LAMU and explicit model residency controls.

use std::time::Duration;

use anyhow::{Context, Result, anyhow, ensure};
use axum::Json;
use axum::extract::{ConnectInfo, Path, State};
use axum::http::{HeaderMap, header::HOST, uri::Authority};
use serde::Deserialize;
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

pub(crate) async fn ensure_runtime(child: &Mutex<Option<Child>>) -> Result<String> {
    let port = lamu_port()?;
    let origin = format!("http://127.0.0.1:{port}");
    let mut child = child.lock().await;
    if !healthy(&origin).await {
        if let Some(process) = child.as_mut()
            && process.try_wait()?.is_some()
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
                Command::new(program)
                    .args(["serve", "--port", &port.to_string()])
                    .env("LAMU_BIND_HOST", "127.0.0.1")
                    .env("LAMU_NO_PRELOAD", "1")
                    .kill_on_drop(true)
                    .spawn()
                    .context("could not start LAMU; install lamu or set RBC_LAMU_BIN")?,
            );
        }
        let started = tokio::time::timeout(Duration::from_secs(20), async {
            loop {
                if healthy(&origin).await {
                    return Ok(());
                }
                if let Some(status) = child.as_mut().expect("LAMU child started").try_wait()? {
                    return Err(anyhow!("LAMU exited before becoming ready: {status}"));
                }
                tokio::time::sleep(Duration::from_millis(200)).await;
            }
        })
        .await
        .context("LAMU did not become ready within 20 seconds");
        if let Err(failure) = started.and_then(|result| result) {
            *child = None;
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
pub(crate) async fn knightlm_move_endpoint(child: &Mutex<Option<Child>>) -> Result<String> {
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
                entry["model"] == rbc_ai::provider::LAMU_KNIGHTLM_MODEL && entry["state"] == "loaded"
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

#[derive(Deserialize)]
pub(crate) struct ModelSelection {
    model: String,
}

/// What a request may ask LAMU to do with a model.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ModelAction {
    Load,
    Unload,
}

impl ModelAction {
    fn parse(action: &str) -> Option<Self> {
        match action {
            "load" => Some(Self::Load),
            "unload" => Some(Self::Unload),
            _ => None,
        }
    }
}

/// The word LAMU's admin route uses.
impl std::fmt::Display for ModelAction {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Load => "load",
            Self::Unload => "unload",
        })
    }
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
    Json(selection): Json<ModelSelection>,
) -> Result<Json<Value>, ApiError> {
    let host = headers.get(HOST).and_then(|host| host.to_str().ok());
    if !from_this_computer(peer.ip(), host) {
        return Err(ApiError::Unauthorized);
    }
    let action = ModelAction::parse(&action)
        .filter(|_| !selection.model.trim().is_empty())
        .ok_or_else(|| ApiError::BadRequest("choose one LAMU model to load or unload".into()))?;
    let base = match action {
        ModelAction::Load => ensure_runtime(&state.lamu_child).await.map_err(upstream)?,
        ModelAction::Unload => base_url()?,
    };
    crate::api::blocking(move || {
        model_action(&base, action, &selection.model)
            .map(Json)
            .map_err(upstream)
    })
    .await?
}

fn model_action(base: &str, action: ModelAction, model: &str) -> Result<Value> {
    let agent: ureq::Agent = crate::net::config(Duration::from_secs(10))
        .http_status_as_error(false)
        .max_redirects(0)
        .build()
        .into();
    // An untimed chess game needs a short context. Keep the KV cache small
    // enough for larger opponents to fit alongside the desktop.
    let request = match action {
        ModelAction::Load => json!({ "model": model, "context": 8192 }),
        ModelAction::Unload => json!({ "model": model }),
    };
    let mut response = agent
        .post(format!("{base}/admin/models/{action}"))
        .send_json(request)
        .with_context(|| format!("could not reach LAMU to {action} {model}"))?;
    let status = response.status();
    let result: Value = response
        .body_mut()
        .read_json()
        .with_context(|| format!("LAMU returned HTTP {status} while trying to {action} {model}"))?;
    let already_unloaded = action == ModelAction::Unload && result["error"]["code"] == "not_loaded";
    ensure!(
        status.is_success() || already_unloaded,
        "{}",
        result["error"]["message"]
            .as_str()
            .unwrap_or("LAMU refused the model operation")
    );
    if action == ModelAction::Load && status.as_u16() == 202 {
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
    Ok(json!({ "model": model, "loaded": action == ModelAction::Load }))
}

#[cfg(test)]
mod tests {
    use super::{ModelAction, from_this_computer};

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

    #[test]
    fn an_action_is_load_or_unload() {
        assert_eq!(ModelAction::parse("load"), Some(ModelAction::Load));
        assert_eq!(ModelAction::parse("unload"), Some(ModelAction::Unload));
        for unknown in ["", "Load", "delete", "load "] {
            assert!(ModelAction::parse(unknown).is_none(), "{unknown}");
        }
        assert_eq!(ModelAction::Unload.to_string(), "unload");
    }
}
