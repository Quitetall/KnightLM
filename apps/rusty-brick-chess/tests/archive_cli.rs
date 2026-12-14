//! The archive commands take the database from `--db` when given, so they run
//! where no per-user data folder is known (a container or service account).

use std::process::Command;

#[test]
fn export_with_an_explicit_db_needs_no_per_user_folder() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("games.db");
    let out = dir.path().join("games.parquet");
    let output = Command::new(env!("CARGO_BIN_EXE_rusty-brick-chess"))
        .env_clear()
        .arg("export-parquet")
        .arg("--db")
        .arg(&db)
        .arg("--out")
        .arg(&out)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(out.exists());
}
