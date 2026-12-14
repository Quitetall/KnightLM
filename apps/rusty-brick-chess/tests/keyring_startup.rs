//! A keyring that never answers must not keep the server from starting.

#![cfg(unix)]

use std::io::{Read, Write};
use std::os::unix::fs::PermissionsExt;
use std::time::{Duration, Instant};

#[tokio::test(flavor = "multi_thread")]
async fn a_hung_keyring_does_not_hold_up_startup() {
    let dir = tempfile::tempdir().unwrap();
    let bin = dir.path().join("bin");
    std::fs::create_dir(&bin).unwrap();
    let fake = bin.join("secret-tool");
    // Reads the secret, then hangs like a keyring waiting on a prompt nobody sees.
    std::fs::write(&fake, "#!/bin/sh\ncat >/dev/null\nexec sleep 20\n").unwrap();
    std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();
    let db_path = dir.path().join("t.db");
    rbc_db::Db::open(db_path.to_str().unwrap())
        .unwrap()
        .set_setting("lichess_token", "lip_not-a-real-token-for-tests")
        .unwrap();
    let path = format!(
        "{}:{}",
        bin.display(),
        std::env::var("PATH").unwrap_or_default()
    );
    // SAFETY: this is the only test in this binary; nothing else reads the environment.
    unsafe {
        std::env::set_var("PATH", path);
        std::env::set_var("RBC_DB", &db_path);
    }

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(rusty_brick_chess::serve_listener(
        listener,
        None,
        std::future::pending(),
    ));
    let answered = tokio::task::spawn_blocking(move || {
        let started = Instant::now();
        let mut stream = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        stream
            .write_all(b"GET /api/health HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n")
            .unwrap();
        let mut out = String::new();
        let _ = stream.read_to_string(&mut out);
        (out, started.elapsed())
    })
    .await
    .unwrap();
    assert!(answered.0.starts_with("HTTP/1.1 200"), "{answered:?}");
    assert!(answered.1 < Duration::from_secs(5), "{answered:?}");
}
