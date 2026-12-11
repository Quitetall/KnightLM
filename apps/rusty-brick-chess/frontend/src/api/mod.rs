//! Frontend API client (gloo-net).

use gloo_net::http::{Request, Response};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

mod accounts;
mod analysis;
mod boards;
mod games;
mod library;
mod providers;
mod puzzles;
mod repertoire;
mod runtime;
mod settings;
mod studies;
mod you;

/// One request to the server, read with `json`, `text` or `done`. Every
/// request of the app is one of these, so every failure goes through
/// `checked`.
pub(crate) struct Call(Result<Request, gloo_net::Error>);

pub(crate) fn get(url: &str) -> Call {
    Call(Request::get(url).build())
}

pub(crate) fn delete(url: &str) -> Call {
    Call(Request::delete(url).build())
}

/// A POST whose URL says it all.
pub(crate) fn post_empty(url: &str) -> Call {
    Call(Request::post(url).build())
}

pub(crate) fn post(url: &str, body: &impl Serialize) -> Call {
    Call(Request::post(url).json(body))
}

pub(crate) fn put(url: &str, body: &impl Serialize) -> Call {
    Call(Request::put(url).json(body))
}

pub(crate) fn patch(url: &str, body: &impl Serialize) -> Call {
    Call(Request::patch(url).json(body))
}

impl Call {
    async fn send(self) -> Result<Response, String> {
        let request = self.0.map_err(|e| e.to_string())?;
        checked(request.send().await.map_err(|e| e.to_string())?).await
    }

    /// The answer's JSON.
    pub(crate) async fn json<T: DeserializeOwned>(self) -> Result<T, String> {
        self.send().await?.json().await.map_err(|e| e.to_string())
    }

    /// The answer as text.
    pub(crate) async fn text(self) -> Result<String, String> {
        self.send().await?.text().await.map_err(|e| e.to_string())
    }

    /// Only whether it succeeded.
    pub(crate) async fn done(self) -> Result<(), String> {
        self.send().await.map(drop)
    }
}

/// The response of a request that reached the server and succeeded, or the
/// failure as words for a person: the server's `{"error": ...}` message, its
/// plain-text body, or the status when the body is empty, so no screen shows a
/// raw JSON error body.
async fn checked(resp: Response) -> Result<Response, String> {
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
fn error_text(body: String) -> String {
    serde_json::from_str::<Value>(&body)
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
pub use runtime::*;
pub use settings::*;
pub use studies::*;
pub use you::*;

/// Percent-encodes one query value or path segment.
pub(crate) fn encode(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char)
            }
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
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
    use super::{encode, error_text};

    #[test]
    fn encode_leaves_only_unreserved_characters() {
        assert_eq!(encode("a b#c/d?é~"), "a%20b%23c%2Fd%3F%C3%A9~");
    }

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
