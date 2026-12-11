//! The managed KnightLM runtime: get the model, check it, run it, register it.
//!
//! One click should turn "no model" into "a model you can play against":
//!
//! 1. **install** downloads the pinned base weights and the adapter (only from the URLs in
//!    `knightlm_manifest.json`), verifies every sha256, and moves the verified files into
//!    `<RBC_DATA>/knightlm/` atomically. A partial or corrupt download is never visible as
//!    installed. It also builds the venv: from the app's private Python (downloaded on demand,
//!    pinned like everything else), or a suitable system Python; see [`python`].
//! 2. **start** runs `python -m model.serve.server` on a free loopback port, waits for
//!    `/v1/models`, and registers (or updates) its own provider row, "KnightLM server", to
//!    that URL.
//! 3. **stop**, or the app exiting, ends the child. The child also watches its stdin, which
//!    the app holds: if the app dies for any reason the pipe closes and the child exits, so
//!    no server is left behind.
//!
//! `fake` mode serves `model.serve.fake_server` (no torch, no weights) so CI can run the
//! whole flow offline. It is configured by `RBC_KNIGHTLM_FAKE=1`, never by a request.
//!
//! Dev-only overrides (not for users): `RBC_KNIGHTLM_MANIFEST` (a manifest file, `file://`
//! URLs allowed), `RBC_KNIGHTLM_DEV_BASE_DIR` (copy the base files from a local directory
//! instead of downloading; they are still hash-checked against the pinned manifest).
//! `RBC_KNIGHTLM_PYTHON` (a Python to use as is, never downloaded over) is a user setting.
//!
//! One file per concern: `manifest.rs` (what to fetch, the pins), `download.rs` (fetch, resume,
//! hash), `extract.rs` (the archives), `python.rs` (which Python), `python_env.rs` (the private
//! Python, the venv, pip), `install.rs`, `server.rs` (the child process and its provider row)
//! and `http.rs` (the routes). The state they share lives here.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Child;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use std::time::Instant;

use anyhow::{Context, Result};
use rbc_wire::{Code, Phase, PythonInfo};

use crate::api::lock;

mod download;
mod extract;
mod http;
mod install;
mod manifest;
mod python;
mod python_env;
mod server;

pub(crate) use download::hex;
pub use download::{sha256_file, verify_file};
pub use extract::extract_adapter;
pub(crate) use http::{get_status, post_install, post_start, post_stop};
pub use manifest::{AdapterSet, BaseSet, FileSpec, Manifest, PythonBuild};
pub use python::host_target;
pub(crate) use python::output_within;

/// How a runtime is set up. `from_env` is what the app uses; tests build their own.
#[derive(Debug, Clone)]
pub struct Config {
    pub manifest: Manifest,
    /// The manifest is not the pinned one (dev or test): URLs are not restricted.
    pub unpinned: bool,
    /// Serve `model.serve.fake_server`: no weights, no torch.
    pub fake: bool,
    /// Copy base files from here instead of downloading them (dev only).
    pub dev_base_dir: Option<PathBuf>,
    /// A python to use as is (`RBC_KNIGHTLM_PYTHON`).
    pub python: Option<PathBuf>,
    /// Where `model/` (the serving code) lives. Resolved when starting if absent.
    pub code_dir: Option<PathBuf>,
}

impl Config {
    fn from_env() -> Result<Config> {
        let (manifest, unpinned) = match std::env::var_os("RBC_KNIGHTLM_MANIFEST") {
            Some(path) => (
                serde_json::from_slice(
                    &std::fs::read(&path).context("read RBC_KNIGHTLM_MANIFEST")?,
                )
                .context("parse RBC_KNIGHTLM_MANIFEST")?,
                true,
            ),
            None => (Manifest::pinned(), false),
        };
        manifest.check_shape()?;
        if !unpinned {
            manifest.check_pinned()?;
        }
        Ok(Config {
            manifest,
            unpinned,
            fake: std::env::var("RBC_KNIGHTLM_FAKE").is_ok_and(|v| v == "1"),
            dev_base_dir: std::env::var_os("RBC_KNIGHTLM_DEV_BASE_DIR").map(PathBuf::from),
            python: std::env::var_os("RBC_KNIGHTLM_PYTHON").map(PathBuf::from),
            code_dir: std::env::var_os("RBC_MODEL_CODE").map(PathBuf::from),
        })
    }
}

/// What the runtime is doing. `Phase::Ready` and `Phase::NotInstalled` are never stored:
/// `Idle` reads them off the disk.
enum Activity {
    Idle,
    /// How far an install is (`Downloading`, `Verifying` or `SettingUp`).
    Installing(Phase),
    Starting,
    Running(RunningChild),
    Failed {
        code: Code,
        message: String,
    },
}

struct Inner {
    activity: Activity,
    /// How often the server was told to stop, so a start can tell that it was overtaken.
    stops: u64,
    python: Option<(Instant, PythonInfo)>,
}

struct RunningChild {
    child: Child,
    /// Held open: dropping it closes the child's stdin, which makes the child exit.
    stdin: Option<std::process::ChildStdin>,
    url: String,
}

impl Drop for RunningChild {
    fn drop(&mut self) {
        drop(self.stdin.take());
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

pub struct Runtime {
    data_dir: PathBuf,
    config: Config,
    inner: Mutex<Inner>,
    /// Held for the whole of a start, so a second one waits and then finds the server running.
    starting: Mutex<()>,
}

type Registry = Mutex<HashMap<PathBuf, Arc<Runtime>>>;

fn registry() -> &'static Registry {
    static REGISTRY: OnceLock<Registry> = OnceLock::new();
    REGISTRY.get_or_init(Default::default)
}

/// The runtime for an app data directory. Created from the environment on first use.
fn runtime_for(data_dir: &Path) -> Result<Arc<Runtime>> {
    let mut map = lock(registry());
    if let Some(existing) = map.get(data_dir) {
        return Ok(existing.clone());
    }
    let runtime = Arc::new(Runtime::new(data_dir, Config::from_env()?));
    map.insert(data_dir.to_path_buf(), runtime.clone());
    Ok(runtime)
}

/// Register a runtime with an explicit configuration (tests).
#[doc(hidden)]
pub fn install_runtime(data_dir: &Path, config: Config) -> Arc<Runtime> {
    let runtime = Arc::new(Runtime::new(data_dir, config));
    lock(registry()).insert(data_dir.to_path_buf(), runtime.clone());
    runtime
}

/// Stop every managed server (the app is exiting).
pub fn shutdown_all() {
    let runtimes: Vec<_> = lock(registry()).values().cloned().collect();
    for runtime in runtimes {
        runtime.stop();
    }
}

/// An error with a stable code, carried through `anyhow`.
#[derive(Debug)]
struct Coded(Code, String);
impl std::fmt::Display for Coded {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.1)
    }
}
impl std::error::Error for Coded {}
fn coded(code: Code, message: impl Into<String>) -> anyhow::Error {
    anyhow::Error::new(Coded(code, message.into()))
}

/// What a failed step leaves behind for the next status: the error's own code, else `code`.
fn failed(error: &anyhow::Error, code: Code) -> Activity {
    match error.downcast_ref::<Coded>() {
        Some(Coded(code, message)) => Activity::Failed {
            code: *code,
            message: message.clone(),
        },
        None => Activity::Failed {
            code,
            message: format!("{error:#}"),
        },
    }
}

impl Runtime {
    fn new(data_dir: &Path, config: Config) -> Runtime {
        Runtime {
            data_dir: data_dir.to_path_buf(),
            config,
            inner: Mutex::new(Inner {
                activity: Activity::Idle,
                stops: 0,
                python: None,
            }),
            starting: Mutex::new(()),
        }
    }

    fn root(&self) -> PathBuf {
        self.data_dir.join("knightlm")
    }
    fn base_dir(&self) -> PathBuf {
        self.root().join("base")
    }
    fn adapter_dir(&self) -> PathBuf {
        self.root()
            .join("adapter")
            .join(&self.config.manifest.adapter.dir)
    }
    fn marker(&self) -> PathBuf {
        self.root().join("installed.json")
    }
    fn venv_dir(&self) -> PathBuf {
        self.root().join("venv")
    }
    /// The private Python: an unpacked python-build-standalone tree.
    fn private_python_dir(&self) -> PathBuf {
        self.root().join("python")
    }

    /// Whether the verified files are in place. The marker is written last, after every hash
    /// has matched and both directories are renamed in; a partial download has no marker.
    pub fn files_installed(&self) -> bool {
        if self.config.fake {
            return self.marker().is_file();
        }
        self.marker().is_file()
            && self.config.manifest.base.files.iter().all(|f| {
                std::fs::metadata(self.base_dir().join(&f.name)).is_ok_and(|m| m.len() == f.size)
            })
            && self.config.manifest.adapter.files.iter().all(|f| {
                std::fs::metadata(self.adapter_dir().join(&f.name)).is_ok_and(|m| m.len() == f.size)
            })
    }

    /// The state, after noticing a server that has exited on its own.
    fn inner(&self) -> MutexGuard<'_, Inner> {
        let mut inner = lock(&self.inner);
        if let Activity::Running(running) = &mut inner.activity
            && !matches!(running.child.try_wait(), Ok(None))
        {
            inner.activity = Activity::Failed {
                code: Code::ServerExited,
                message: "The model server stopped unexpectedly. Press Play to start it again."
                    .into(),
            };
        }
        inner
    }

    /// The state, derived from the live process and the disk when nothing is in flight.
    pub fn phase(&self) -> Phase {
        match &self.inner().activity {
            Activity::Installing(progress) => progress.clone(),
            Activity::Starting => Phase::Starting,
            Activity::Running(running) => Phase::Running {
                url: running.url.clone(),
            },
            Activity::Failed { code, message } => Phase::Error {
                code: *code,
                message: message.clone(),
            },
            Activity::Idle if self.files_installed() => Phase::Ready,
            Activity::Idle => Phase::NotInstalled,
        }
    }

    /// Report how far the install is.
    fn set_phase(&self, phase: Phase) {
        if let Activity::Installing(progress) = &mut self.inner().activity {
            *progress = phase;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The status keeps the shape the Play screen and the browser suites read.
    #[test]
    fn the_status_keeps_its_json_shape() {
        let status = rbc_wire::RuntimeStatus {
            phase: Phase::Downloading {
                bytes: 1,
                total: 2,
                file: "f".into(),
            },
            mode: rbc_wire::RuntimeMode::Fake,
            installed: false,
            download_bytes: 3,
            python_download_bytes: 4,
            python_downloadable: true,
            python: PythonInfo {
                found: false,
                path: None,
                ready: false,
                cuda: false,
            },
            device_note: "n".into(),
            dev_source: false,
            base: rbc_wire::BaseModel {
                repo: "r".into(),
                revision: "v".into(),
                license: "l".into(),
            },
            provider_id: Some("p".into()),
        };
        assert_eq!(
            serde_json::to_value(&status).unwrap(),
            serde_json::json!({
                "phase": {"state": "downloading", "bytes": 1, "total": 2, "file": "f"},
                "mode": "fake", "installed": false, "download_bytes": 3,
                "python_download_bytes": 4, "python_downloadable": true,
                "python": {"found": false, "path": null, "ready": false, "cuda": false},
                "device_note": "n", "dev_source": false,
                "base": {"repo": "r", "revision": "v", "license": "l"},
                "provider_id": "p",
            })
        );
    }

    #[test]
    fn every_code_keeps_the_name_the_status_reports() {
        for (code, name) in [
            (Code::Busy, "busy"),
            (Code::NotInstalled, "not_installed"),
            (Code::StartCancelled, "start_cancelled"),
            (Code::PythonMissing, "python_missing"),
            (Code::PythonSetupFailed, "python_setup_failed"),
            (Code::DownloadFailed, "download_failed"),
            (Code::HashMismatch, "hash_mismatch"),
            (Code::AdapterInvalid, "adapter_invalid"),
            (Code::ModelCodeMissing, "model_code_missing"),
            (Code::ServerExited, "server_exited"),
            (Code::StartTimeout, "start_timeout"),
            (Code::InstallFailed, "install_failed"),
            (Code::StartFailed, "start_failed"),
        ] {
            let phase = Phase::Error {
                code,
                message: "m".into(),
            };
            assert_eq!(
                serde_json::to_value(&phase).unwrap(),
                serde_json::json!({"state": "error", "code": name, "message": "m"})
            );
        }
    }
}
