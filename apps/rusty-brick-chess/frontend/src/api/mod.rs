//! Frontend API client (gloo-net).

use gloo_net::http::Request;
use serde::{Deserialize, Serialize};

mod accounts;
mod analysis;
mod boards;
mod games;
mod library;
mod providers;
mod puzzles;
mod repertoire;
mod settings;
mod studies;
mod you;

/// The response of a request that reached the server and succeeded, or the
/// failure as words for a person: the server's `{"error": ...}` message, its
/// plain-text body, or the status when the body is empty. Every request goes
/// through here, so no screen shows a raw JSON error body.
pub async fn checked(resp: gloo_net::http::Response) -> Result<gloo_net::http::Response, String> {
    if resp.ok() {
        return Ok(resp);
    }
    let status = resp.status();
    let text = error_text(resp.text().await.unwrap_or_default());
    Err(if text.trim().is_empty() {
        format!("The request failed (HTTP {status}).")
    } else {
        text
    })
}

/// A failed request's body as words for a person: the server's
/// `{"error": "..."}` message when it sent one, else the body as it came.
pub fn error_text(body: String) -> String {
    serde_json::from_str::<serde_json::Value>(&body)
        .ok()
        .and_then(|value| value.get("error")?.as_str().map(str::to_owned))
        .unwrap_or(body)
}

pub use accounts::*;
pub use analysis::*;
pub use boards::*;
pub use games::*;
pub use library::*;
pub use providers::*;
pub use puzzles::*;
pub use repertoire::*;
pub use settings::*;
pub use studies::*;
pub use you::*;

fn encode(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char)
            }
            b' ' => out.push_str("%20"),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

pub(crate) async fn json_or_error<T: for<'de> Deserialize<'de>>(
    resp: gloo_net::http::Response,
) -> Result<T, String> {
    let resp = checked(resp).await?;
    resp.json().await.map_err(|e| e.to_string())
}

/// Run `attempt` until it succeeds, up to five times, waiting 0.5, 1, 2 and
/// 4 s between tries: for loads the app cannot start well without (settings,
/// the saved session) while the server may still be starting up.
pub async fn with_retries<T, F, Fut>(mut attempt: F) -> Result<T, String>
where
    F: FnMut() -> Fut,
    Fut: std::future::Future<Output = Result<T, String>>,
{
    let mut wait_ms = 500;
    let mut tries = 1;
    loop {
        match attempt().await {
            Ok(value) => return Ok(value),
            Err(error) if tries >= 5 => return Err(error),
            Err(_) => {
                gloo_timers::future::TimeoutFuture::new(wait_ms).await;
                wait_ms *= 2;
                tries += 1;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::error_text;

    #[test]
    fn error_text_unwraps_the_server_message() {
        assert_eq!(
            error_text(r#"{"error":"No chess engine found."}"#.into()),
            "No chess engine found."
        );
        assert_eq!(error_text("plain failure".into()), "plain failure");
        assert_eq!(error_text(r#"{"other":1}"#.into()), r#"{"other":1}"#);
    }
}
