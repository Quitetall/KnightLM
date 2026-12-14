//! Making a Python able to serve the model: the private Python download, the venv and pip, and
//! the one command a person can run when that fails.

use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail, ensure};

use super::extract::extract_python;
use super::python::{self, Candidate, Kind};
use super::{Code, Phase, PythonInfo, Runtime, coded};

/// How long making the venv may take.
const VENV_LIMIT: Duration = Duration::from_secs(5 * 60);
/// How long pip may take. About 1 GB over a slow link takes well over half an hour, and pip
/// prints nothing while it fetches one file, so this only catches a pip, or a build it started,
/// that hangs.
const PIP_LIMIT: Duration = Duration::from_secs(2 * 60 * 60);

impl Runtime {
    fn requirements_file(&self) -> Result<PathBuf> {
        let code = self.code_dir()?;
        let file = code.join("model/serve/requirements.txt");
        ensure!(file.is_file(), "the model code has no requirements file");
        Ok(file)
    }

    /// The one command a person can run themselves when automatic setup cannot.
    pub(super) fn manual_command(&self) -> String {
        let venv = self.venv_dir();
        let requirements = self
            .requirements_file()
            .map(|p| p.display().to_string())
            .unwrap_or_else(|_| "model/serve/requirements.txt".into());
        let (python, pip) = if cfg!(windows) {
            ("py -3.12", format!("{}\\Scripts\\pip", venv.display()))
        } else {
            ("python3", format!("{}/bin/pip", venv.display()))
        };
        format!(
            "{python} -m venv \"{v}\" && \"{pip}\" install --extra-index-url https://download.pytorch.org/whl/cpu -r \"{r}\"",
            v = venv.display(),
            r = requirements
        )
    }

    /// Bytes the private Python would add to this install (0 when one is not needed).
    pub(super) fn python_download_bytes(&self, fresh: bool) -> u64 {
        if self.config.fake || self.python_info(fresh).found {
            return 0;
        }
        self.config
            .manifest
            .python_for(python::host_target())
            .map_or(0, |build| build.size)
    }

    /// Download, verify and unpack the private Python (a no-op when it is already there and
    /// works). `done_before` and `total` position the byte progress within the whole install.
    pub fn ensure_private_python(&self, done_before: u64, total: u64) -> Result<PathBuf> {
        let exe = self.private_python_exe();
        if let Some(version) = python::probe_version(&exe)
            && python::suitable(Kind::Private, version)
        {
            return Ok(exe);
        }
        let build = self
            .config
            .manifest
            .python_for(python::host_target())
            .ok_or_else(|| {
                coded(
                    Code::PythonMissing,
                    "Python 3.10 to 3.13 was not found, and this computer has no built-in download of it. Install Python from python.org (or set RBC_KNIGHTLM_PYTHON), then press Get the model again.",
                )
            })?;
        let parts = self.root().join("partial");
        std::fs::create_dir_all(&parts)?;
        let tgz = parts.join("python.tar.gz");
        self.download_verified(
            &build.url,
            &parts.join("python.tar.gz.part"),
            &tgz,
            build.size,
            &build.sha256,
            done_before,
            total,
            "python",
        )?;
        self.set_phase(Phase::SettingUp {
            step: "Unpacking Python".into(),
        });
        let staging = self.root().join("python.staging");
        let _ = std::fs::remove_dir_all(&staging);
        extract_python(&tgz, &staging).map_err(|e| {
            coded(
                Code::PythonSetupFailed,
                format!("The downloaded Python could not be unpacked: {e:#}"),
            )
        })?;
        let live = self.private_python_dir();
        let _ = std::fs::remove_dir_all(&live);
        std::fs::rename(staging.join("python"), &live)?;
        let _ = std::fs::remove_dir_all(&staging);
        let _ = std::fs::remove_file(&tgz);
        match python::probe_version(&exe) {
            Some(version) if python::suitable(Kind::Private, version) => Ok(exe),
            _ => Err(coded(
                Code::PythonSetupFailed,
                "The downloaded Python does not run on this computer. Install Python 3.10 to 3.13 from python.org, then press Get the model again.",
            )),
        }
    }

    fn make_venv(&self, base: &Path) -> Result<()> {
        let venv = self.venv_dir();
        let _ = std::fs::remove_dir_all(&venv);
        let (status, stderr) = run_within(
            Command::new(base).args(["-m", "venv"]).arg(&venv),
            VENV_LIMIT,
            |_| {},
        )
        .context("could not run Python")?;
        ensure!(status.success(), "venv failed: {}", tail_text(&stderr, 3));
        Ok(())
    }

    /// `pip install -r requirements.txt` into the venv, reporting the package being fetched.
    fn run_pip(&self, python: &Path, requirements: &Path) -> Result<()> {
        let cache = self.root().join("pip-cache");
        let finished = run_within(
            Command::new(python)
                .args([
                    "-m",
                    "pip",
                    "install",
                    "--disable-pip-version-check",
                    "--no-input",
                    "--progress-bar",
                    "off",
                    "--extra-index-url",
                    "https://download.pytorch.org/whl/cpu",
                    "-r",
                ])
                .arg(requirements)
                .env("PIP_CACHE_DIR", &cache),
            PIP_LIMIT,
            |line| {
                let line = line.trim();
                if let Some(what) = line
                    .strip_prefix("Collecting ")
                    .or_else(|| line.strip_prefix("Downloading "))
                {
                    // "torch-2.9.1%2Bcpu-cp312-..." and "x.whl.metadata" both read as "torch".
                    let word = what.split_whitespace().next().unwrap_or("");
                    let word = word.split(['=', '<', '>', '~', '!']).next().unwrap_or(word);
                    let cut = word
                        .char_indices()
                        .find(|(i, c)| {
                            *c == '-' && word[i + 1..].starts_with(|d: char| d.is_ascii_digit())
                        })
                        .map_or(word.len(), |(i, _)| i);
                    let what: String = word[..cut].chars().take(40).collect();
                    self.set_phase(Phase::SettingUp {
                        step: format!(
                            "Installing the Python packages (about 1 GB, a few minutes): {what}"
                        ),
                    });
                }
            },
        );
        let _ = std::fs::remove_dir_all(&cache);
        let (status, stderr) = finished.context("could not run pip")?;
        ensure!(status.success(), "pip failed: {}", tail_text(&stderr, 4));
        Ok(())
    }

    /// Make sure a Python with the serving dependencies exists, building a venv if needed.
    /// `total` is the whole install's byte count (the private Python is its first part).
    pub(super) fn ensure_python(&self, total: u64) -> Result<PythonInfo> {
        let info = self.python_info(true);
        if info.ready {
            return Ok(info);
        }
        if self.config.fake {
            return Err(coded(
                Code::PythonMissing,
                "The fake model server needs Python with fastapi and uvicorn.",
            ));
        }
        let requirements = self.requirements_file()?;
        let mut base = match self.base_python() {
            Some(base) => base,
            None => Candidate {
                path: self.ensure_private_python(0, total)?,
                kind: Kind::Private,
            },
        };
        self.set_phase(Phase::SettingUp {
            step: "Creating the Python environment".into(),
        });
        let mut made = self.make_venv(&base.path);
        if made.is_err()
            && base.kind == Kind::System
            && self
                .config
                .manifest
                .python_for(python::host_target())
                .is_some()
        {
            // A system Python that cannot make a venv (Debian without python3-venv): use ours.
            base = Candidate {
                path: self.ensure_private_python(0, total)?,
                kind: Kind::Private,
            };
            self.set_phase(Phase::SettingUp {
                step: "Creating the Python environment".into(),
            });
            made = self.make_venv(&base.path);
        }
        if let Err(error) = made {
            return Err(coded(
                Code::PythonSetupFailed,
                format!(
                    "Python could not create its environment ({error:#}). Run this once, then try again: {}",
                    self.manual_command()
                ),
            ));
        }
        let venv_python = python::venv_python(&self.venv_dir(), cfg!(windows));
        ensure!(
            venv_python.is_file(),
            "the new Python environment has no python"
        );
        self.set_phase(Phase::SettingUp {
            step: "Installing the Python packages (about 1 GB, a few minutes)".into(),
        });
        if let Err(error) = self.run_pip(&venv_python, &requirements) {
            return Err(coded(
                Code::PythonSetupFailed,
                format!(
                    "Installing the Python packages failed (is the network up? {error:#}). Run this once, then try again: {}",
                    self.manual_command()
                ),
            ));
        }
        let info = self.python_info(true);
        ensure!(info.ready, "the Python packages did not install correctly");
        Ok(info)
    }
}

/// Run `command` to its end, handing each line it prints to `on_line`, and return its exit
/// status and what it wrote to stderr. Once `limit` has passed it is killed, with every process
/// it started, and that is an error.
fn run_within(
    command: &mut Command,
    limit: Duration,
    mut on_line: impl FnMut(&str),
) -> Result<(ExitStatus, Vec<u8>)> {
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(command, 0);
    let mut child = crate::no_window::NoWindow::no_window(command)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    // Read on threads of their own: a process the command started can hold its pipes open
    // after the command itself is gone.
    let (line_tx, lines) = mpsc::channel();
    if let Some(stdout) = child.stdout.take() {
        std::thread::spawn(move || {
            for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                if line_tx.send(line).is_err() {
                    break;
                }
            }
        });
    }
    let (stderr_tx, stderr) = mpsc::channel();
    if let Some(mut pipe) = child.stderr.take() {
        std::thread::spawn(move || {
            let mut text = Vec::new();
            let _ = pipe.read_to_end(&mut text);
            let _ = stderr_tx.send(text);
        });
    }
    let deadline = Instant::now() + limit;
    let status = loop {
        match lines.recv_timeout(Duration::from_millis(200)) {
            Ok(line) => on_line(&line),
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                std::thread::sleep(Duration::from_millis(200))
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
        }
        if let Some(status) = child.try_wait()? {
            break status;
        }
        if Instant::now() >= deadline {
            kill_all(&mut child);
            bail!(
                "it did not finish within {} minutes",
                limit.as_secs().div_ceil(60)
            );
        }
    };
    lines.try_iter().for_each(|line| on_line(&line));
    let stderr = stderr
        .recv_timeout(Duration::from_secs(5))
        .unwrap_or_default();
    Ok((status, stderr))
}

/// Kill `child` and, on Unix, the process group it leads.
fn kill_all(child: &mut Child) {
    #[cfg(unix)]
    if let Ok(group) = i32::try_from(child.id()) {
        // SAFETY: `run_within` made the child lead its own group, and it is not reaped yet.
        unsafe { libc::killpg(group, libc::SIGKILL) };
    }
    let _ = child.kill();
    let _ = child.wait();
}

/// The last `lines` non-empty lines of some output, for an error a person can read.
fn tail_text(bytes: &[u8], lines: usize) -> String {
    let text = String::from_utf8_lossy(bytes);
    let mut last: Vec<&str> = text.lines().filter(|l| !l.trim().is_empty()).collect();
    let start = last.len().saturating_sub(lines);
    last.drain(..start);
    let joined = last.join(" / ");
    joined.chars().take(400).collect()
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn a_command_is_read_line_by_line_and_its_errors_kept() {
        let mut seen = Vec::new();
        let (status, stderr) = run_within(
            Command::new("sh").args(["-c", "echo one; echo two; echo broken >&2; exit 3"]),
            Duration::from_secs(30),
            |line| seen.push(line.to_owned()),
        )
        .expect("ran");
        assert_eq!(seen, ["one", "two"]);
        assert_eq!(status.code(), Some(3));
        assert_eq!(tail_text(&stderr, 3), "broken");
    }

    #[test]
    fn a_command_that_hangs_is_killed_with_what_it_started() {
        let dir = tempfile::tempdir().unwrap();
        let pid_file = dir.path().join("pid");
        // A build pip started that hangs, holding pip's output open.
        let script = format!("sleep 600 & echo $! > \"{}\"; wait", pid_file.display());
        let started = Instant::now();
        let error = run_within(
            Command::new("sh").args(["-c", &script]),
            Duration::from_secs(1),
            |_| {},
        )
        .expect_err("hung");
        assert!(error.to_string().contains("did not finish"), "{error}");
        assert!(started.elapsed() < Duration::from_secs(10));
        let pid: i32 = std::fs::read_to_string(&pid_file)
            .unwrap()
            .trim()
            .parse()
            .unwrap();
        let gone = (0..100).any(|_| {
            std::thread::sleep(Duration::from_millis(50));
            // SAFETY: signal 0 only asks whether the pid exists.
            (unsafe { libc::kill(pid, 0) }) != 0
        });
        assert!(gone, "the sleep it started ({pid}) is still running");
    }
}
