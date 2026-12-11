//! Locations shared by the stages: the Python payload, the KnightLM checkout,
//! the run ledger, and the run-state marker.

use std::io::Write;
use std::path::{Path, PathBuf};

use blut::framework::error::StageError;
use blut_backends::backends::hf_trainer::venv::{IMAGE_TEXT_PROFILE, profile_root, python_path};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

/// Directory holding the `knightlm_blut` Python package.
pub fn payload_dir() -> PathBuf {
    std::env::var_os("KNIGHTLM_BLUT_PAYLOAD").map_or_else(
        || Path::new(env!("CARGO_MANIFEST_DIR")).join("python"),
        PathBuf::from,
    )
}

/// The KnightLM checkout (`model.*` lives here): `$KNIGHTLM_REPO`, else the
/// repository this crate sits in (`apps/blut-knightlm/../..`).
pub fn repo_root() -> PathBuf {
    let raw = std::env::var_os("KNIGHTLM_REPO").map_or_else(
        || Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."),
        PathBuf::from,
    );
    raw.canonicalize().unwrap_or(raw)
}

pub fn pythonpath(repo: &Path) -> String {
    format!("{}:{}", repo.display(), payload_dir().display())
}

pub fn sha256_file(path: &Path) -> std::io::Result<String> {
    use std::io::Read;
    let mut f = std::fs::File::open(path)?;
    let mut h = Sha256::new();
    let mut buffer = vec![0u8; 1 << 20];
    loop {
        let n = f.read(&mut buffer)?;
        if n == 0 {
            break;
        }
        h.update(&buffer[..n]);
    }
    // Lowercase hex; sha2 0.11 digests no longer format with `{:x}`.
    Ok(h.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

pub fn io_err(path: &Path, source: std::io::Error) -> StageError {
    StageError::Io {
        path: path.to_path_buf(),
        source,
    }
}

pub fn now_unix() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// Append one record to `<run_dir>/ledger.jsonl`. The ledger is append-only: one
/// JSON object per line, never rewritten, so a crashed run leaves a readable
/// history and a resumed run continues it.
pub fn ledger_append(
    run_dir: &Path,
    stage: &str,
    status: &str,
    detail: Value,
) -> Result<(), StageError> {
    std::fs::create_dir_all(run_dir).map_err(|e| io_err(run_dir, e))?;
    let path = run_dir.join("ledger.jsonl");
    let record = json!({
        "schema": "knightlm.run-ledger/v1",
        "unix": now_unix(),
        "stage": stage,
        "status": status,
        "detail": detail,
    });
    let mut f = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)
        .map_err(|e| io_err(&path, e))?;
    writeln!(f, "{record}").map_err(|e| io_err(&path, e))?;
    f.sync_all().map_err(|e| io_err(&path, e))
}

/// Run a Python module with the KnightLM repo and payload on `PYTHONPATH`.
/// Returns stdout; a non-zero exit becomes `BadInput(stderr)`.
pub async fn run_python(
    python: &Path,
    module: &str,
    args: &[String],
) -> Result<String, StageError> {
    let repo = repo_root();
    let out = tokio::process::Command::new(python)
        .arg("-m")
        .arg(module)
        .args(args)
        .current_dir(&repo)
        .env("PYTHONPATH", pythonpath(&repo))
        .output()
        .await
        .map_err(|e| io_err(python, e))?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        let tail: String = err
            .chars()
            .rev()
            .take(2000)
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .collect();
        return Err(StageError::BadInput(format!(
            "{module} exited with {}: {}",
            out.status,
            tail.trim()
        )));
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

pub fn last_json_line(stdout: &str) -> Result<Value, StageError> {
    let line = stdout
        .lines()
        .rev()
        .find(|l| !l.trim().is_empty())
        .ok_or_else(|| StageError::BadInput("python printed nothing".into()))?;
    serde_json::from_str(line)
        .map_err(|e| StageError::BadInput(format!("python result is not JSON ({e}): {line}")))
}

/// Short revision of the blut-cookbook-standard checkout this crate is pinned
/// to (the directory name cargo uses under `~/.cargo/git/checkouts`). A test
/// keeps it equal to the `rev` in Cargo.toml.
pub const STANDARD_REV_SHORT: &str = "081b685";

/// cargo's checkouts of blut-cookbooks at the pinned rev. The binary is built
/// from a git dependency, so the cookbooks' Python is read from there.
fn cookbook_checkouts() -> Vec<PathBuf> {
    let Some(cargo_home) = std::env::var_os("CARGO_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".cargo")))
    else {
        return Vec::new();
    };
    let Ok(repos) = std::fs::read_dir(cargo_home.join("git/checkouts")) else {
        return Vec::new();
    };
    repos
        .flatten()
        .filter(|repo| {
            repo.file_name()
                .to_string_lossy()
                .starts_with("blut-cookbooks-")
        })
        .map(|repo| repo.path().join(STANDARD_REV_SHORT))
        .collect()
}

/// Where the standard cookbook's `hf_trainer_runner.py` (and its sibling
/// modules) live. `None` when the pinned checkout cannot be found.
pub fn locate_hf_runner() -> Option<PathBuf> {
    cookbook_checkouts()
        .into_iter()
        .map(|c| c.join("src/backends/hf_trainer/python/hf_trainer_runner.py"))
        .find(|runner| runner.is_file())
}

/// The directory holding the `blut_core` package (the generic trainer):
/// `$BLUT_CORE_PYTHON_DIR`, else the pinned checkout's `python`.
pub fn cookbook_python() -> Option<PathBuf> {
    std::env::var_os("BLUT_CORE_PYTHON_DIR")
        .map(PathBuf::from)
        .into_iter()
        .chain(cookbook_checkouts().into_iter().map(|c| c.join("python")))
        .find(|python| python.join("blut_core/trainer.py").is_file())
}

/// Set up the trainers' environment for a binary built from a git dependency.
/// A variable that is already set wins. Call before any thread starts.
///
/// * `BLUT_HF_TRAINER_RUNNER`: the standard trainer's wrapper script, which the
///   engine looks for next to the binary or in a development tree.
/// * `BLUT_PYTHON`: the generic trainer's interpreter (`train_model`, else
///   `python3`), set to the image-text venv's when there is one.
pub fn ensure_trainer_env() {
    let set = |key: &str, value: Option<PathBuf>| {
        if std::env::var_os(key).is_none()
            && let Some(value) = value
        {
            // SAFETY: called from `main` before the async runtime spawns threads.
            unsafe { std::env::set_var(key, value) };
        }
    };
    set("BLUT_HF_TRAINER_RUNNER", locate_hf_runner());
    let python = image_text_python();
    set("BLUT_PYTHON", python.is_file().then_some(python));
}

/// The image-text venv's interpreter (`$BLUT_HF_VENV_IMAGE_TEXT`, else the
/// engine's default place for it), whether or not it exists.
pub fn image_text_python() -> PathBuf {
    python_path(&profile_root(&IMAGE_TEXT_PROFILE))
}

#[cfg(test)]
mod tests {
    #[test]
    fn standard_rev_constant_matches_cargo_toml() {
        let toml =
            std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/Cargo.toml")).unwrap();
        let rev = toml
            .lines()
            .find(|l| l.starts_with("blut-backends"))
            .and_then(|l| l.split("rev = \"").nth(1))
            .and_then(|r| r.split('"').next())
            .unwrap();
        assert!(rev.starts_with(super::STANDARD_REV_SHORT), "{rev}");
    }
}
