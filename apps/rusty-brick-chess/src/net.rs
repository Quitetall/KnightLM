//! Outbound HTTP. Every request the server makes has a time limit: a stalled
//! site must not hold a blocking thread (and the request that waits on it)
//! forever.

use std::time::Duration;

/// Explorer, cloud eval and other lookups answered while you wait.
pub const LOOKUP: Duration = Duration::from_secs(20);
/// Downloading a game archive (Lichess, Chess.com).
pub const ARCHIVE: Duration = Duration::from_secs(120);
/// A local model's answer, which can take a while on a slow machine.
pub const MODEL: Duration = Duration::from_secs(300);
/// A large one-time file download.
pub const DOWNLOAD: Duration = Duration::from_secs(900);

/// An HTTP agent whose every request ends within `limit`.
pub fn agent(limit: Duration) -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_global(Some(limit))
        .user_agent("RustyBrickChess/0.1 (local chess app)")
        .build()
        .into()
}

/// Percent-encode one URL query value (RFC 3986 unreserved characters kept).
pub fn url_component(value: &str) -> String {
    let mut out = String::new();
    for byte in value.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(byte as char)
            }
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_fen_is_encoded_as_one_query_value() {
        assert_eq!(
            url_component("8/8/8/8/8/8/8/K6k w - - 0 1&x=y"),
            "8%2F8%2F8%2F8%2F8%2F8%2F8%2FK6k%20w%20-%20-%200%201%26x%3Dy"
        );
    }

    /// Every agent the server builds goes through `agent`, which sets a
    /// time limit; ureq's default agent has none.
    #[test]
    fn no_outbound_request_is_without_a_time_limit() {
        fn walk(dir: &std::path::Path, out: &mut Vec<String>) {
            for entry in std::fs::read_dir(dir).unwrap().flatten() {
                let path = entry.path();
                if path.is_dir() {
                    walk(&path, out);
                } else if path.extension().is_some_and(|e| e == "rs") {
                    let text = std::fs::read_to_string(&path).unwrap();
                    for (n, line) in text.lines().enumerate() {
                        if line.contains(concat!("new_with_", "defaults")) {
                            out.push(format!("{}:{}", path.display(), n + 1));
                        }
                    }
                }
            }
        }
        let mut offenders = Vec::new();
        walk(
            &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src"),
            &mut offenders,
        );
        assert!(
            offenders.is_empty(),
            "use net::agent(limit):\n{}",
            offenders.join("\n")
        );
    }
}
