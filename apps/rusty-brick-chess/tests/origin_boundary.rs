//! The browser boundary: a foreign Host (DNS rebinding), a foreign Origin, a
//! cross-site form post and a framing page are refused in every build, and
//! the app's own requests still pass.

mod common;

use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use http_body_util::BodyExt;
use rusty_brick_chess::api::AppState;
use serde_json::{Value, json};
use tower::ServiceExt;

/// One request with exactly these headers: the status, the response headers
/// and the body as JSON (or a JSON string).
async fn send(
    state: &AppState,
    method: &str,
    path: &str,
    headers: &[(&str, &str)],
    body: &str,
) -> (StatusCode, axum::http::HeaderMap, Value) {
    let mut request = Request::builder().method(method).uri(path);
    for (name, value) in headers {
        request = request.header(*name, *value);
    }
    let response = rusty_brick_chess::router(state.clone())
        .oneshot(request.body(Body::from(body.to_owned())).unwrap())
        .await
        .unwrap();
    let status = response.status();
    let headers = response.headers().clone();
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    let text = String::from_utf8_lossy(&bytes).to_string();
    (
        status,
        headers,
        serde_json::from_str(&text).unwrap_or(Value::String(text)),
    )
}

async fn mcp_token(state: &AppState) -> String {
    let (status, _, config) = send(
        state,
        "GET",
        "/api/mcp/config",
        &[("host", "127.0.0.1:8090")],
        "",
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{config}");
    config["token"].as_str().unwrap().to_owned()
}

#[tokio::test]
async fn a_rebinding_host_does_not_read_the_mcp_token() {
    let state = common::state();
    let (status, _, body) = send(
        &state,
        "GET",
        "/api/mcp/config",
        &[("host", "evil.example:8090")],
        "",
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{body}");
    assert!(body.get("token").is_none(), "{body}");
    for host in ["127.0.0.1.nip.io:8090", "localhost.evil.example:8090"] {
        let (status, _, _) = send(&state, "GET", "/api/health", &[("host", host)], "").await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{host}");
    }
    // The app's own addresses, and a LAN address a tablet uses, still answer.
    for host in [
        "127.0.0.1:8090",
        "localhost:8090",
        "[::1]:8090",
        "192.168.1.5:8090",
    ] {
        let (status, _, body) = send(&state, "GET", "/api/mcp/config", &[("host", host)], "").await;
        assert_eq!(status, StatusCode::OK, "{host}: {body}");
    }
}

/// An agent in a container reaches the port as `host.docker.internal`; its
/// bearer token, not the Host, is what keeps a rebound page out of `/mcp`.
#[tokio::test]
async fn an_mcp_client_with_its_token_may_use_a_hostname() {
    let state = common::state();
    let token = mcp_token(&state).await;
    let call = r#"{"jsonrpc":"2.0","id":1,"method":"tools/list","params":{}}"#;
    let host = ("host", "host.docker.internal:8090");
    let json = ("content-type", "application/json");
    let bearer = format!("Bearer {token}");
    let (status, _, body) = send(
        &state,
        "POST",
        "/mcp",
        &[host, json, ("authorization", &bearer)],
        call,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let (status, _, _) = send(&state, "POST", "/mcp", &[host, json], call).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let (status, _, _) = send(
        &state,
        "POST",
        "/mcp",
        &[host, json, ("authorization", "Bearer mcp-wrong")],
        call,
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    // The name is still refused everywhere else.
    let (status, _, _) = send(
        &state,
        "GET",
        "/api/mcp/config",
        &[host, ("authorization", &bearer)],
        "",
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn a_cross_site_post_does_not_rotate_the_mcp_token() {
    let state = common::state();
    let before = mcp_token(&state).await;
    for origin in ["http://evil.example", "null", "http://127.0.0.1:9999"] {
        let (status, _, body) = send(
            &state,
            "POST",
            "/api/mcp/rotate",
            &[("host", "127.0.0.1:8090"), ("origin", origin)],
            "",
        )
        .await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{origin}: {body}");
    }
    assert_eq!(mcp_token(&state).await, before);
    // The app's own page sends its own origin and header.
    let (status, _, body) = send(
        &state,
        "POST",
        "/api/mcp/rotate",
        &[
            ("host", "127.0.0.1:8090"),
            ("origin", "http://127.0.0.1:8090"),
            ("x-rbc", "1"),
        ],
        "",
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_ne!(mcp_token(&state).await, before);
}

#[tokio::test]
async fn a_form_post_without_the_app_header_is_refused() {
    let state = common::state();
    for kind in [
        "application/x-www-form-urlencoded",
        "multipart/form-data; boundary=x",
        "text/plain;charset=UTF-8",
    ] {
        let (status, _, body) = send(
            &state,
            "POST",
            "/api/ai/ratings/rebuild",
            &[("content-type", kind)],
            "a=b",
        )
        .await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{kind}: {body}");
    }
    let (status, _, body) = send(
        &state,
        "POST",
        "/api/ai/sessions",
        &[("content-type", "application/json")],
        &json!({"title": "kept"}).to_string(),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
}

#[tokio::test]
async fn power_granting_routes_answer_only_the_apps_pages() {
    let state = common::state();
    let scopes = json!({"scopes": ["board-write"]}).to_string();
    let json = ("content-type", "application/json");
    let (status, _, body) = send(&state, "PUT", "/api/mcp/scopes", &[json], &scopes).await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{body}");
    let (status, _, body) = send(&state, "POST", "/api/mcp/rotate", &[], "").await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{body}");
    for action in ["approve", "deny"] {
        let path = format!("/api/ai/approvals/some-request/{action}");
        let (status, _, body) = send(&state, "POST", &path, &[], "").await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{action}: {body}");
        // With the header it reaches the route, which knows no such request.
        let (status, _, body) = send(&state, "POST", &path, &[("x-rbc", "1")], "").await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{action}: {body}");
    }
    let (status, _, body) = send(
        &state,
        "PUT",
        "/api/mcp/scopes",
        &[
            json,
            ("origin", "http://localhost:8090"),
            ("host", "localhost:8090"),
        ],
        &scopes,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let (_, _, config) = send(&state, "GET", "/api/mcp/config", &[], "").await;
    assert_eq!(config["auto_approve"], json!(["board-write"]));
}

#[tokio::test]
async fn no_site_may_frame_the_app() {
    let state = common::state();
    for path in ["/", "/api/health", "/api/no-such-route"] {
        let (_, headers, _) = send(&state, "GET", path, &[], "").await;
        assert_eq!(headers[header::X_FRAME_OPTIONS], "DENY", "{path}");
        assert_eq!(
            headers[header::CONTENT_SECURITY_POLICY],
            "frame-ancestors 'none'",
            "{path}"
        );
    }
    let (_, headers, _) = send(&state, "GET", "/", &[("host", "evil.example")], "").await;
    assert_eq!(headers[header::X_FRAME_OPTIONS], "DENY");
}
