//! The model server: a child process on a free loopback port, watched until it answers, and the
//! "KnightLM server" provider row that points at it.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, ensure};

use super::{Activity, Code, RunningChild, Runtime, coded, failed};
use crate::api::lock;

fn stopped_while_starting() -> anyhow::Error {
    coded(
        Code::StartCancelled,
        "The model was stopped while it was starting.",
    )
}

/// The provider row the managed server owns. One a person added under another label is theirs:
/// it is neither repointed nor reported.
fn managed_row(rows: &[rbc_db::ProviderRow]) -> Option<&rbc_db::ProviderRow> {
    rows.iter().find(|row| {
        row.kind == crate::providers::KNIGHTLM_KIND
            && row.label == crate::providers::KNIGHTLM_PRESET_LABEL
    })
}

impl Runtime {
    /// Where the serving code (`model/`, `crates/contract/schemas`) is.
    pub(super) fn code_dir(&self) -> Result<PathBuf> {
        let has = |dir: &Path| dir.join("model/serve/server.py").is_file();
        if let Some(dir) = &self.config.code_dir {
            ensure!(
                has(dir),
                "RBC_MODEL_CODE does not hold model/serve/server.py"
            );
            return Ok(dir.clone());
        }
        let mut options = Vec::new();
        if let Ok(exe) = std::env::current_exe()
            && let Some(dir) = exe.parent()
        {
            options.push(dir.join("../share/rustybrickchess/model-runtime"));
            options.push(dir.join("model-runtime"));
            options.push(dir.join("../../../.."));
        }
        options.push(PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../..")));
        options.into_iter().find(|dir| has(dir)).ok_or_else(|| {
            coded(
                Code::ModelCodeMissing,
                "The model server code is not installed with this app.",
            )
        })
    }

    /// Start the server and register it as a provider. Returns its base URL.
    pub fn start(&self, db: &rbc_db::Db) -> Result<String> {
        let stops = self.inner().stops;
        let _one_at_a_time = lock(&self.starting);
        {
            let mut inner = self.inner();
            if inner.stops != stops {
                return Err(stopped_while_starting());
            }
            match &inner.activity {
                Activity::Running(running) => {
                    let url = running.url.clone();
                    drop(inner);
                    self.register(db, &url)?;
                    return Ok(url);
                }
                Activity::Installing(_) => {
                    return Err(coded(Code::Busy, "the model is still being installed"));
                }
                _ => inner.activity = Activity::Starting,
            }
        }
        let started = self.spawn_and_wait(stops);
        let mut inner = self.inner();
        if inner.stops != stops {
            return Err(stopped_while_starting());
        }
        match started {
            Ok(running) => {
                let url = running.url.clone();
                inner.activity = Activity::Running(running);
                drop(inner);
                self.register(db, &url)?;
                Ok(url)
            }
            Err(error) => {
                inner.activity = failed(&error, Code::StartFailed);
                Err(error)
            }
        }
    }

    /// Spawn the server and wait until it answers, giving up once a stop came after `stops`.
    fn spawn_and_wait(&self, stops: u64) -> Result<RunningChild> {
        if !self.files_installed() {
            return Err(coded(
                Code::NotInstalled,
                "The model is not installed yet. Press Get the model first.",
            ));
        }
        let python = self.python_info(true);
        let Some(path) = python.path.clone().filter(|_| python.ready) else {
            return Err(coded(
                Code::PythonMissing,
                format!(
                    "Python with the model's packages was not found. Run this once, then try again: {}",
                    self.manual_command()
                ),
            ));
        };
        let code = self.code_dir()?;
        let port = std::net::TcpListener::bind("127.0.0.1:0")?
            .local_addr()?
            .port();
        let wrapper = "import os,sys,threading,runpy\n\
def _w():\n    try:\n        sys.stdin.buffer.read()\n    except Exception:\n        pass\n    os._exit(0)\n\
threading.Thread(target=_w,daemon=True).start()\n\
m=sys.argv[1]; sys.argv=[m]+sys.argv[2:]\n\
runpy.run_module(m,run_name='__main__',alter_sys=True)\n";
        let mut command = Command::new(&path);
        command.arg("-c").arg(wrapper);
        if self.config.fake {
            command.args(["model.serve.fake_server", "--port", &port.to_string()]);
        } else {
            command
                .args(["model.serve.server", "--base-dir"])
                .arg(self.base_dir())
                .arg("--adapter-dir")
                .arg(self.adapter_dir())
                .args(["--port", &port.to_string()])
                .args(["--device", if python.cuda { "cuda" } else { "cpu" }]);
        }
        crate::no_window::NoWindow::no_window(&mut command)
            .current_dir(&code)
            .env("PYTHONPATH", &code)
            .env("PYTHONUNBUFFERED", "1")
            .env("HF_HUB_OFFLINE", "1")
            .env("TRANSFORMERS_OFFLINE", "1")
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        let mut child = command.spawn().context("could not start Python")?;
        let stdin = child.stdin.take();
        let mut running = RunningChild {
            child,
            stdin,
            url: format!("http://127.0.0.1:{port}/v1"),
        };
        let limit = if self.config.fake { 60 } else { 300 };
        let deadline = Instant::now() + Duration::from_secs(limit);
        let probe = format!("{}/models", running.url);
        loop {
            if self.inner().stops != stops {
                return Err(stopped_while_starting());
            }
            if let Ok(Some(status)) = running.child.try_wait() {
                return Err(coded(
                    Code::ServerExited,
                    format!(
                        "The model server exited while starting ({status}). Try Get the model again to repair the install."
                    ),
                ));
            }
            if http_ok(&probe) {
                return Ok(running);
            }
            if Instant::now() > deadline {
                return Err(coded(
                    Code::StartTimeout,
                    "The model server did not become ready in time.",
                ));
            }
            std::thread::sleep(Duration::from_millis(300));
        }
    }

    /// Point the managed provider row at the running server, adding it if absent.
    fn register(&self, db: &rbc_db::Db, url: &str) -> Result<()> {
        match managed_row(&db.list_providers()?) {
            Some(row) if row.base_url == url => {}
            Some(row) => {
                db.update_provider(&row.id, None, Some(url), None)?;
            }
            None => {
                db.add_provider(
                    crate::providers::KNIGHTLM_PRESET_LABEL,
                    crate::providers::KNIGHTLM_KIND,
                    url,
                    None,
                )?;
            }
        }
        Ok(())
    }

    /// The id of the managed provider row, if it is registered.
    pub fn provider_id(&self, db: &rbc_db::Db) -> Option<String> {
        managed_row(&db.list_providers().ok()?).map(|row| row.id.clone())
    }

    /// End the server, or the start in flight.
    pub fn stop(&self) {
        let mut inner = self.inner();
        inner.stops += 1;
        if matches!(inner.activity, Activity::Running(_) | Activity::Starting) {
            inner.activity = Activity::Idle;
        }
    }

    /// The process id of the running server (tests).
    #[doc(hidden)]
    pub fn child_pid(&self) -> Option<u32> {
        match &self.inner().activity {
            Activity::Running(running) => Some(running.child.id()),
            _ => None,
        }
    }

    /// Let go of the server the way a dying app would: close its stdin and do nothing else (tests).
    #[doc(hidden)]
    pub fn abandon(&self) {
        if let Activity::Running(running) = &mut self.inner().activity {
            drop(running.stdin.take());
        }
    }
}

fn http_ok(url: &str) -> bool {
    crate::net::agent(Duration::from_secs(2))
        .get(url)
        .call()
        .is_ok()
}
