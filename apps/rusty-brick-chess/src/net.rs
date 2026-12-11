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
/// How long a resumable download may go without receiving anything.
pub const STALL: Duration = Duration::from_secs(60);

const USER_AGENT: &str = "RustyBrickChess/0.1 (local chess app)";

/// The start of an agent whose every request ends within `limit`, for a caller
/// that needs another setting too.
pub fn config(limit: Duration) -> ureq::config::ConfigBuilder<ureq::typestate::AgentScope> {
    ureq::Agent::config_builder()
        .timeout_global(Some(limit))
        .user_agent(USER_AGENT)
}

/// An HTTP agent whose every request ends within `limit`.
pub fn agent(limit: Duration) -> ureq::Agent {
    config(limit).build().into()
}

/// An agent for gigabyte downloads that can resume. There is no limit on the
/// whole, which would cut off a slow but steady link; an attempt ends once
/// nothing has arrived for `stall`.
pub fn resumable(stall: Duration) -> ureq::Agent {
    ureq::Agent::config_builder()
        .user_agent(USER_AGENT)
        .http_status_as_error(false)
        .timeout_connect(Some(Duration::from_secs(20)))
        .timeout_recv_response(Some(Duration::from_secs(60)))
        .timeout_per_read(Some(stall))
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

    #[test]
    fn a_download_that_stalls_ends_instead_of_hanging() {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/", listener.local_addr().unwrap());
        let server = std::thread::spawn(move || {
            let (mut peer, _) = listener.accept().unwrap();
            peer.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
            let _ = peer.read(&mut [0; 1024]);
            peer.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 10\r\n\r\nhalf")
                .unwrap();
            // Say nothing more until the client gives up.
            let _ = peer.read(&mut [0; 1]);
        });
        let started = std::time::Instant::now();
        let mut response = resumable(Duration::from_millis(200))
            .get(&url)
            .call()
            .unwrap();
        let mut got = Vec::new();
        let error = response.body_mut().as_reader().read_to_end(&mut got);
        assert!(error.is_err());
        assert_eq!(got, b"half");
        assert!(started.elapsed() < Duration::from_secs(3));
        drop(response);
        server.join().unwrap();
    }

    /// Every agent the server and the desktop shell use is built in this file,
    /// with a time limit; ureq's default agent has none.
    #[test]
    fn no_outbound_request_is_without_a_time_limit() {
        const HAND_BUILT: [&str; 9] = [
            "new_with_defaults",
            "new_with_config",
            "config_builder",
            "Config::builder",
            "ureq::get(",
            "ureq::post(",
            "ureq::put(",
            "ureq::delete(",
            "ureq::agent(",
        ];
        fn walk(dir: &std::path::Path, out: &mut Vec<String>) {
            for entry in std::fs::read_dir(dir).unwrap().flatten() {
                let path = entry.path();
                if path.is_dir() {
                    walk(&path, out);
                } else if path.extension().is_some_and(|e| e == "rs") {
                    let text = std::fs::read_to_string(&path).unwrap();
                    for (n, line) in text.lines().enumerate() {
                        if HAND_BUILT.iter().any(|call| line.contains(call)) {
                            out.push(format!("{}:{}", path.display(), n + 1));
                        }
                    }
                }
            }
        }
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
        let mut offenders = Vec::new();
        for sources in ["src", "src-tauri/src"] {
            walk(&root.join(sources), &mut offenders);
        }
        offenders.retain(|place| !place.contains("/src/net.rs:"));
        assert!(
            offenders.is_empty(),
            "use net::agent(limit), net::config(limit) or net::resumable(stall):\n{}",
            offenders.join("\n")
        );
    }
}
