//! The browser boundary, for every build.
//!
//! The server listens on a loopback port that any page in any browser on this
//! computer can address. Three things keep such a page out:
//!
//! - DNS rebinding reaches the port under a name the attacker controls, so the
//!   Host must be `localhost` or an IP literal. An IP-literal Host means the
//!   page itself is served from that address, which is this server (a tablet
//!   on `RBC_ADDR=0.0.0.0` asks for `192.168.x.y:8090`). An MCP call is
//!   exempt: its bearer token already keeps a rebound page out, and agents
//!   reach the port under names such as `host.docker.internal`.
//! - A cross-site request carries the page's Origin, which must then be this
//!   server's own. A browser that leaves Origin off a form post still sends a
//!   form Content-Type, which needs the app's `X-RBC` header.
//! - No other site may frame the app to steer clicks (an Approve button).
//!
//! The few routes that hand an agent more power (scopes, token rotation,
//! approving a request) also want the app's header or a same-origin Origin.
//! That stops a client that was only given a URL, not a local process that
//! sets headers on purpose.

use axum::{
    body::Body,
    extract::Request,
    http::{HeaderValue, Method, StatusCode, header, uri::Authority},
    middleware::Next,
    response::Response,
};

/// Sent by every request the app's own pages make.
pub const APP_HEADER: &str = "x-rbc";

pub async fn guard(request: Request, next: Next) -> Response {
    let mut response = match refusal(&request) {
        Some(reason) => refuse(reason),
        None => next.run(request).await,
    };
    let headers = response.headers_mut();
    headers.insert(header::X_FRAME_OPTIONS, HeaderValue::from_static("DENY"));
    // A route with its own, stricter policy (uploaded piece SVGs are sandboxed)
    // keeps it; framing is forbidden on top of it.
    let policy = match headers.get(header::CONTENT_SECURITY_POLICY) {
        Some(own) => own
            .to_str()
            .ok()
            .filter(|own| !own.contains("frame-ancestors"))
            .and_then(|own| HeaderValue::from_str(&format!("{own}; frame-ancestors 'none'")).ok())
            .unwrap_or_else(|| own.clone()),
        None => HeaderValue::from_static("frame-ancestors 'none'"),
    };
    headers.insert(header::CONTENT_SECURITY_POLICY, policy);
    response
}

fn refusal(request: &Request) -> Option<&'static str> {
    let headers = request.headers();
    let host = headers
        .get(header::HOST)
        .and_then(|host| host.to_str().ok())
        .or_else(|| request.uri().authority().map(Authority::as_str));
    if host.is_some_and(|host| !local_name(host)) && !crate::launch_guard::mcp_call(request) {
        return Some("this server answers only to localhost or an IP address");
    }
    let origin = headers.get(header::ORIGIN);
    if let Some(origin) = origin
        && !origin
            .to_str()
            .ok()
            .and_then(|origin| origin.split_once("://"))
            .zip(host)
            .is_some_and(|((_, authority), host)| authority.eq_ignore_ascii_case(host))
    {
        return Some("a request from another site was refused");
    }
    let from_app = headers
        .get(APP_HEADER)
        .is_some_and(|value| value.as_bytes() == b"1");
    let safe = matches!(*request.method(), Method::GET | Method::HEAD);
    if !safe && !from_app && form_body(request) {
        return Some("a form post needs the app's x-rbc header");
    }
    if grants_power(request) && !from_app && origin.is_none() {
        return Some("this route answers only the app's own pages");
    }
    None
}

fn local_name(host: &str) -> bool {
    host.parse::<Authority>().is_ok_and(|authority| {
        let name = authority.host();
        name.eq_ignore_ascii_case("localhost")
            || name
                .trim_start_matches('[')
                .trim_end_matches(']')
                .parse::<std::net::IpAddr>()
                .is_ok()
    })
}

/// A Content-Type a cross-site `<form>` can send.
fn form_body(request: &Request) -> bool {
    request
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .map(|value| {
            value
                .split(';')
                .next()
                .unwrap_or("")
                .trim()
                .to_ascii_lowercase()
        })
        .is_some_and(|kind| {
            matches!(
                kind.as_str(),
                "application/x-www-form-urlencoded" | "multipart/form-data" | "text/plain"
            )
        })
}

fn grants_power(request: &Request) -> bool {
    let path = request.uri().path();
    match *request.method() {
        Method::PUT => path == "/api/mcp/scopes",
        Method::POST => {
            path == "/api/mcp/rotate"
                || path.strip_prefix("/api/ai/approvals/").is_some_and(|rest| {
                    rest.split_once('/').is_some_and(|(id, action)| {
                        !id.is_empty() && matches!(action, "approve" | "deny")
                    })
                })
        }
        _ => false,
    }
}

fn refuse(reason: &str) -> Response {
    Response::builder()
        .status(StatusCode::FORBIDDEN)
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(
            serde_json::json!({ "error": reason }).to_string(),
        ))
        .expect("static response")
}

/// What to print when the server is reachable from other computers without a
/// launch token.
pub fn exposure_warning(bound: std::net::SocketAddr, guarded: bool) -> Option<String> {
    (!guarded && !bound.ip().is_loopback()).then(|| {
        format!(
            "WARNING: listening on {bound}, which other computers can reach. Anyone who can \
             reach it can read and change every game, setting and key in this app. Bind \
             127.0.0.1 unless every device on this network is yours."
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_other_than_localhost_is_not_local() {
        for host in [
            "127.0.0.1:8090",
            "localhost:8090",
            "LOCALHOST",
            "[::1]:8090",
            "192.168.1.5:8090",
        ] {
            assert!(local_name(host), "{host}");
        }
        for host in [
            "evil.example:8090",
            "localhost.evil.example",
            "127.0.0.1.nip.io:8090",
            "",
        ] {
            assert!(!local_name(host), "{host}");
        }
    }

    #[test]
    fn only_a_reachable_unguarded_address_warns() {
        let at = |addr: &str| addr.parse::<std::net::SocketAddr>().unwrap();
        assert!(exposure_warning(at("0.0.0.0:8090"), false).is_some());
        assert!(exposure_warning(at("192.168.1.5:8090"), false).is_some());
        assert!(exposure_warning(at("0.0.0.0:8090"), true).is_none());
        assert!(exposure_warning(at("127.0.0.1:8090"), false).is_none());
        assert!(exposure_warning(at("[::1]:8090"), false).is_none());
    }
}
