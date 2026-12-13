//! Frontend API client (gloo-net).

use gloo_net::http::{Request, RequestBuilder, Response};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::i18n;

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
mod tournaments;
mod you;

/// The language the page is shown in, for words written where no signal can
/// be read (a request answered after its view is gone).
fn page_lang() -> String {
    web_sys::window()
        .and_then(|window| window.document())
        .and_then(|document| document.document_element())
        .and_then(|root| root.get_attribute("lang"))
        .unwrap_or_default()
}

/// One request to the server, read with `json`, `text` or `done`. Every
/// request of the app is one of these, so every failure goes through
/// `checked`.
pub(crate) struct Call(Result<Request, gloo_net::Error>);

/// Marks a request as the app's own; the server refuses a form post or a
/// power-granting write without it (origin_guard.rs).
fn ours(request: RequestBuilder) -> RequestBuilder {
    request.header("x-rbc", "1")
}

pub(crate) fn get(url: &str) -> Call {
    Call(ours(Request::get(url)).build())
}

/// A GET of `path` with `query` (one of rbc-wire's `...Query` types) as its
/// query string, encoded as the server's `Query` extractor decodes it.
pub(crate) fn get_with(path: &str, query: &impl Serialize) -> Call {
    Call(
        url_with(path, query)
            .map_err(gloo_net::Error::GlooError)
            .and_then(|url| ours(Request::get(&url)).build()),
    )
}

/// The JSON answer of a GET like `get_with`'s, which the browser ends when
/// this future is dropped (the view that asked went), so the server stops
/// work whose answer nobody would read.
pub(crate) async fn get_with_abort_on_drop<T: DeserializeOwned>(
    path: &str,
    query: &impl Serialize,
) -> Result<T, String> {
    let mut abort = AbortOnDrop(web_sys::AbortController::new().ok());
    let signal = abort.0.as_ref().map(web_sys::AbortController::signal);
    let answer = Call(
        url_with(path, query)
            .map_err(gloo_net::Error::GlooError)
            .and_then(|url| {
                ours(Request::get(&url))
                    .abort_signal(signal.as_ref())
                    .build()
            }),
    )
    .json()
    .await;
    // Answered: an abort now would still error every other reader of the
    // response's body (a clone of it, a service worker), so disarm it.
    abort.0 = None;
    answer
}

/// Aborts its request when dropped, unless disarmed by taking the controller.
struct AbortOnDrop(Option<web_sys::AbortController>);

impl Drop for AbortOnDrop {
    fn drop(&mut self) {
        if let Some(controller) = &self.0 {
            controller.abort();
        }
    }
}

/// `path?query`, or `path` alone when every field of `query` is `None`.
fn url_with(path: &str, query: &impl Serialize) -> Result<String, String> {
    let query = serde_urlencoded::to_string(query).map_err(|e| e.to_string())?;
    Ok(if query.is_empty() {
        path.to_owned()
    } else {
        format!("{path}?{query}")
    })
}

pub(crate) fn delete(url: &str) -> Call {
    Call(ours(Request::delete(url)).build())
}

/// A POST whose URL says it all.
pub(crate) fn post_empty(url: &str) -> Call {
    Call(ours(Request::post(url)).build())
}

pub(crate) fn post(url: &str, body: &impl Serialize) -> Call {
    Call(ours(Request::post(url)).json(body))
}

pub(crate) fn put(url: &str, body: &impl Serialize) -> Call {
    Call(ours(Request::put(url)).json(body))
}

pub(crate) fn patch(url: &str, body: &impl Serialize) -> Call {
    Call(ours(Request::patch(url)).json(body))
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
        i18n::tf(
            &page_lang(),
            "api.request_failed",
            &[("status", status.to_string())],
        )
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
pub use tournaments::*;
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
    use super::{Filters, compare_query, encode, error_text, url_with};
    use rbc_wire::{CompareQuery, ContextQuery, GameQuery, OpeningQuery, YouQuery};
    use serde::{Serialize, de::DeserializeOwned};

    /// The URL `get_with` asks for, after checking that the server's `Query`
    /// (serde_urlencoded, as axum uses it) reads the same struct back from it.
    fn url_read_back<Q>(path: &str, query: Q) -> String
    where
        Q: Serialize + DeserializeOwned + PartialEq + std::fmt::Debug,
    {
        let url = url_with(path, &query).unwrap();
        let string = url.split_once('?').map_or("", |(_, string)| string);
        assert_eq!(
            serde_urlencoded::from_str::<Q>(string).unwrap(),
            query,
            "{url}"
        );
        url
    }

    #[test]
    fn a_query_string_reads_back_as_the_struct_it_was_written_from() {
        let fen = "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1";
        let local = OpeningQuery {
            fen: fen.into(),
            variant: None,
            source: None,
        };
        // The local explorer sends no source at all: None is left out.
        assert_eq!(
            url_read_back("/api/openings", local.clone()),
            "/api/openings?fen=rnbqkbnr%2Fpppppppp%2F8%2F8%2F8%2F8%2FPPPPPPPP%2FRNBQKBNR+w+KQkq+-+0+1"
        );
        let lichess = OpeningQuery {
            source: Some("lichess".into()),
            ..local
        };
        assert!(url_read_back("/api/openings", lichess).ends_with("&source=lichess"));
        assert_eq!(
            url_read_back("/api/you", YouQuery { player: None }),
            "/api/you"
        );
        let player = YouQuery {
            player: Some("Anna & Bo+b?".into()),
        };
        assert_eq!(
            url_read_back("/api/you", player),
            "/api/you?player=Anna+%26+Bo%2Bb%3F"
        );
        let replay = ContextQuery {
            fen: Some(fen.into()),
        };
        assert_eq!(
            url_read_back("/api/ai/sessions/s/replay/3", replay),
            "/api/ai/sessions/s/replay/3?fen=rnbqkbnr%2Fpppppppp%2F8%2F8%2F8%2F8%2FPPPPPPPP%2FRNBQKBNR+w+KQkq+-+0+1"
        );
    }

    #[test]
    fn the_game_list_asks_for_what_the_filters_keep() {
        let filters = Filters {
            player: " Magnus Carlsen ".into(),
            event: Some(String::new()),
            collection: Some(3),
            date_from: "2024.01.01".into(),
            elo_min: "2500".into(),
            elo_max: "high".into(),
            variant: "any".into(),
            sort: "newest".into(),
            ..Filters::default()
        };
        assert_eq!(
            url_read_back("/api/games", filters.query(0)),
            "/api/games?player=Magnus+Carlsen&collection_id=3&date_from=2024.01.01&elo_min=2500&limit=100"
        );
        // The next page keeps every filter and starts after the games shown.
        assert_eq!(
            url_read_back("/api/games", filters.query(100)),
            "/api/games?player=Magnus+Carlsen&collection_id=3&date_from=2024.01.01&elo_min=2500&limit=100&offset=100"
        );
        let chosen = Filters {
            variant: "chess960".into(),
            sort: "oldest".into(),
            ..Filters::default()
        };
        assert_eq!(
            chosen.query(0),
            GameQuery {
                variant: Some("chess960".into()),
                sort: Some("oldest".into()),
                limit: Some(100),
                ..GameQuery::default()
            }
        );
    }

    #[test]
    fn a_comparison_names_both_studies_your_progress_and_its_format() {
        assert_eq!(
            url_read_back("/api/compare", compare_query("a b", "c", None)),
            "/api/compare?left=a+b&right=c&user=you"
        );
        let markdown = compare_query("a", "c", Some(CompareQuery::MARKDOWN));
        assert_eq!(
            url_read_back("/api/compare", markdown),
            "/api/compare?left=a&right=c&user=you&format=markdown"
        );
    }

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
