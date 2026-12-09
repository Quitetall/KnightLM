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

async fn json_or_error<T: for<'de> Deserialize<'de>>(
    resp: gloo_net::http::Response,
) -> Result<T, String> {
    if !resp.ok() {
        return Err(resp.text().await.unwrap_or_default());
    }
    resp.json().await.map_err(|e| e.to_string())
}
