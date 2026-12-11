//! Which Python the model's environment is built from and run with.
//!
//! The rules (also in `docs/app/models.md`):
//!
//! 1. `RBC_KNIGHTLM_PYTHON` wins when set (any CPython 3.10 or newer; the person chose it).
//! 2. Otherwise the app's own **private Python** under `<data>/knightlm/python/`, when it is
//!    already there. It is a pinned python-build-standalone CPython, so the model runs the same
//!    way on every machine.
//! 3. Otherwise a **system** Python that is CPython 3.10 to 3.13 (torch has no wheels for 3.14
//!    yet, and 3.9 is too old). A candidate is only believed after it prints its own version:
//!    the Windows Store stub `python.exe` (which opens the Store, or exits 9009) never does.
//! 4. Otherwise "Get the model" downloads the private Python for this OS and CPU (pinned URL,
//!    pinned sha256, see `knightlm_manifest.json`). It is also the fallback when a system
//!    Python cannot create a venv (Debian without `python3-venv`).
//!
//! The rules are pure functions, unit-tested with fake probes (including a Store stub) without a
//! network; [`Runtime::python_info`] applies them to this machine.

use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::time::{Duration, Instant};

use serde::Serialize;

use super::Runtime;

/// `(major, minor, micro)`.
pub(super) type Version = (u32, u32, u32);

/// Where a candidate came from; the order of this enum is the order of preference.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Kind {
    /// `RBC_KNIGHTLM_PYTHON`.
    Override,
    /// The app's venv (only believed when its imports work; see `python_info`).
    Venv,
    /// The python-build-standalone the app downloaded.
    Private,
    /// `python3` / `python` / `py -3.x` found on the machine.
    System,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Candidate {
    pub(super) path: PathBuf,
    pub(super) kind: Kind,
}

/// Parse `3.12.4`, `Python 3.12.4`, `Python 3.13.0rc1`, with or without a newline.
fn parse_version(text: &str) -> Option<Version> {
    let text = text.trim();
    let text = text.strip_prefix("Python").unwrap_or(text).trim();
    let mut parts = text.split('.');
    let major = parts.next()?.trim().parse().ok()?;
    let minor = parts.next()?.trim().parse().ok()?;
    let micro: String = parts
        .next()
        .unwrap_or("0")
        .chars()
        .take_while(char::is_ascii_digit)
        .collect();
    Some((major, minor, micro.parse().unwrap_or(0)))
}

/// Whether a Python of this kind and version may build or run the model environment.
pub(super) fn suitable(kind: Kind, version: Version) -> bool {
    match kind {
        // A person's explicit choice, and our own venv, only need to be new enough.
        Kind::Override | Kind::Venv => version >= (3, 10, 0),
        Kind::Private | Kind::System => version.0 == 3 && (10..=13).contains(&version.1),
    }
}

/// The first candidate whose probed version is suitable for its kind. `probe` returns `None`
/// for anything that did not report a version (missing file, Store stub, crash, timeout).
fn select(
    candidates: &[Candidate],
    probe: &dyn Fn(&Path) -> Option<Version>,
) -> Option<(Candidate, Version)> {
    candidates.iter().find_map(|candidate| {
        let version = probe(&candidate.path)?;
        suitable(candidate.kind, version).then(|| (candidate.clone(), version))
    })
}

/// Ask a Python for its version. It must exit 0 and print a parseable version within 10
/// seconds. The Windows Store stub fails all three ways: it prints a hint and exits 9009 (or
/// opens the Store), so it can never be selected.
pub(super) fn probe_version(path: &Path) -> Option<Version> {
    let output = output_within(
        Command::new(path).args(["-c", "import sys; print('%d.%d.%d' % sys.version_info[:3])"]),
        Duration::from_secs(10),
    )
    .ok()?;
    if !output.status.success() {
        return None;
    }
    parse_version(&String::from_utf8_lossy(&output.stdout))
}

/// Run a short command with stdin closed and stderr discarded, and return what it printed. It
/// is killed, and the error is `TimedOut`, when it has not exited within `limit`.
pub(crate) fn output_within(command: &mut Command, limit: Duration) -> std::io::Result<Output> {
    command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    let deadline = Instant::now() + limit;
    // A program written a moment ago can still be open for writing in a process this app
    // started meanwhile (an engine, say), until that one has loaded. Linux refuses to run it
    // for that long.
    let mut child = loop {
        match command.spawn() {
            Err(error)
                if error.kind() == std::io::ErrorKind::ExecutableFileBusy
                    && Instant::now() < deadline =>
            {
                std::thread::sleep(Duration::from_millis(20));
            }
            started => break started?,
        }
    };
    while child.try_wait()?.is_none() {
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            return Err(std::io::ErrorKind::TimedOut.into());
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    child.wait_with_output()
}

/// The names to try on `PATH`. On Windows `py -3.x` resolves to a real path first (see
/// [`windows_launcher_paths`]); a bare `python.exe` may be the Store stub, which [`probe_version`]
/// rejects.
fn system_names() -> Vec<PathBuf> {
    [
        "python3.13",
        "python3.12",
        "python3.11",
        "python3.10",
        "python3",
        "python",
    ]
    .into_iter()
    .map(PathBuf::from)
    .collect()
}

/// Ask the Windows `py` launcher where its 3.13 to 3.10 interpreters are (no-op elsewhere).
fn windows_launcher_paths() -> Vec<PathBuf> {
    if !cfg!(windows) {
        return Vec::new();
    }
    ["3.13", "3.12", "3.11", "3.10"]
        .into_iter()
        .filter_map(|minor| {
            let out = output_within(
                Command::new("py")
                    .arg(format!("-{minor}"))
                    .args(["-c", "import sys; print(sys.executable)"]),
                Duration::from_secs(10),
            )
            .ok()?;
            out.status
                .success()
                .then(|| String::from_utf8_lossy(&out.stdout).trim().to_owned())
                .filter(|path| !path.is_empty())
                .map(PathBuf::from)
        })
        .collect()
}

// --- the private Python on disk --------------------------------------------------------------

/// Where the interpreter is inside an unpacked python-build-standalone `install_only` tree:
/// `python/python.exe` on Windows, `python/bin/python3` elsewhere.
pub(super) fn python_exe_in(unpacked: &Path, windows: bool) -> PathBuf {
    if windows {
        unpacked.join("python.exe")
    } else {
        unpacked.join("bin/python3")
    }
}

/// The interpreter inside a venv: `Scripts/python.exe` on Windows, `bin/python` elsewhere.
pub(super) fn venv_python(venv: &Path, windows: bool) -> PathBuf {
    if windows {
        venv.join("Scripts/python.exe")
    } else {
        venv.join("bin/python")
    }
}

/// The manifest key for an OS and CPU, or `None` when no standalone Python is pinned for it.
fn target_for(os: &str, arch: &str) -> Option<&'static str> {
    match (os, arch) {
        ("linux", "x86_64") => Some("linux-x86_64"),
        ("windows", "x86_64") => Some("windows-x86_64"),
        ("macos", "aarch64") => Some("macos-aarch64"),
        ("macos", "x86_64") => Some("macos-x86_64"),
        _ => None,
    }
}

pub fn host_target() -> Option<&'static str> {
    target_for(std::env::consts::OS, std::env::consts::ARCH)
}

// --- the runtime's choice --------------------------------------------------------------------

/// How long a Python may take to import the serving packages; torch's first import is slow on
/// some machines. One that runs out counts as not ready, and installing then rebuilds the venv.
const IMPORT_LIMIT: Duration = Duration::from_secs(300);

#[derive(Debug, Clone, Serialize)]
pub struct PythonInfo {
    pub found: bool,
    pub path: Option<String>,
    /// Whether the serving dependencies import (torch etc., or fastapi in fake mode).
    pub ready: bool,
    pub cuda: bool,
}

impl Runtime {
    /// The private Python's interpreter, whether or not it is there yet.
    pub(super) fn private_python_exe(&self) -> PathBuf {
        python_exe_in(&self.private_python_dir(), cfg!(windows))
    }

    /// Every Python worth asking, best first: the override, our venv, the private Python, then
    /// the system's (Windows: the `py` launcher's answers before bare names).
    fn candidates(&self) -> Vec<Candidate> {
        let mut list = Vec::new();
        if let Some(python) = &self.config.python {
            list.push(Candidate {
                path: python.clone(),
                kind: Kind::Override,
            });
        }
        let venv = venv_python(&self.venv_dir(), cfg!(windows));
        if venv.is_file() {
            list.push(Candidate {
                path: venv,
                kind: Kind::Venv,
            });
        }
        let private = self.private_python_exe();
        if private.is_file() {
            list.push(Candidate {
                path: private,
                kind: Kind::Private,
            });
        }
        let system = windows_launcher_paths().into_iter().chain(system_names());
        list.extend(system.map(|path| Candidate {
            path,
            kind: Kind::System,
        }));
        list
    }

    fn imports(&self) -> &'static str {
        if self.config.fake {
            "import fastapi, uvicorn"
        } else {
            "import torch, torchvision, transformers, peft, PIL, numpy, fastapi, uvicorn"
        }
    }

    /// Probe the Python the runtime would use, cached for a short while.
    pub fn python_info(&self, fresh: bool) -> PythonInfo {
        if !fresh {
            let inner = self.inner();
            if let Some((when, info)) = &inner.python
                && when.elapsed() < Duration::from_secs(60)
            {
                return info.clone();
            }
        }
        let mut found: Option<PathBuf> = None;
        let mut info = PythonInfo {
            found: false,
            path: None,
            ready: false,
            cuda: false,
        };
        for candidate in self.candidates() {
            let Candidate {
                path: candidate,
                kind,
            } = candidate;
            // It must say its own version, and be one we can run the model on. A Windows Store
            // stub, a Python 3.9 and a Python 3.14 are all skipped here.
            let Some(version) = probe_version(&candidate) else {
                continue;
            };
            if !suitable(kind, version) {
                continue;
            }
            if kind != Kind::Venv {
                found.get_or_insert_with(|| candidate.clone());
            }
            let runs = |script: &str| {
                output_within(Command::new(&candidate).args(["-c", script]), IMPORT_LIMIT)
                    .is_ok_and(|output| output.status.success())
            };
            if runs(self.imports()) {
                let cuda = !self.config.fake
                    && runs("import sys, torch; sys.exit(0 if torch.cuda.is_available() else 1)");
                info = PythonInfo {
                    found: true,
                    path: Some(candidate.display().to_string()),
                    ready: true,
                    cuda,
                };
                break;
            }
        }
        if !info.found
            && let Some(path) = found
        {
            info.found = true;
            info.path = Some(path.display().to_string());
        }
        self.inner().python = Some((Instant::now(), info.clone()));
        info
    }

    /// The Python to build the venv from: override, private, then system, never our own venv.
    pub(super) fn base_python(&self) -> Option<Candidate> {
        let list: Vec<Candidate> = self
            .candidates()
            .into_iter()
            .filter(|c| c.kind != Kind::Venv)
            .collect();
        select(&list, &probe_version).map(|(candidate, _)| candidate)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cand(path: &str, kind: Kind) -> Candidate {
        Candidate {
            path: PathBuf::from(path),
            kind,
        }
    }

    #[test]
    fn versions_parse_in_the_shapes_pythons_print() {
        assert_eq!(parse_version("3.12.4\n"), Some((3, 12, 4)));
        assert_eq!(parse_version("Python 3.10.0"), Some((3, 10, 0)));
        assert_eq!(parse_version("Python 3.13.0rc1"), Some((3, 13, 0)));
        assert_eq!(parse_version("3.9"), Some((3, 9, 0)));
        // The Store stub's hint, an empty answer and noise are not versions.
        assert_eq!(
            parse_version(
                "Python was not found; run without arguments to install from the Microsoft Store"
            ),
            None
        );
        assert_eq!(parse_version(""), None);
        assert_eq!(parse_version("hello"), None);
    }

    #[test]
    fn system_and_private_pythons_must_be_3_10_to_3_13() {
        for (v, ok) in [
            ((3, 9, 18), false),
            ((3, 10, 0), true),
            ((3, 13, 9), true),
            ((3, 14, 0), false),
            ((2, 7, 18), false),
        ] {
            assert_eq!(suitable(Kind::System, v), ok, "{v:?}");
            assert_eq!(suitable(Kind::Private, v), ok, "{v:?}");
        }
        // A person's own choice may be newer; it only has to be 3.10 or later.
        assert!(suitable(Kind::Override, (3, 14, 1)));
        assert!(!suitable(Kind::Override, (3, 9, 0)));
    }

    #[test]
    fn selection_prefers_override_then_private_then_system_in_list_order() {
        let list = [
            cand("override", Kind::Override),
            cand("private", Kind::Private),
            cand("sys-a", Kind::System),
        ];
        let all = |_: &Path| Some((3, 12, 1));
        assert_eq!(select(&list, &all).unwrap().0.kind, Kind::Override);
        let no_override = |p: &Path| (p != Path::new("override")).then_some((3, 12, 1));
        assert_eq!(select(&list, &no_override).unwrap().0.kind, Kind::Private);
        let only_system = |p: &Path| (p == Path::new("sys-a")).then_some((3, 11, 0));
        assert_eq!(
            select(&list, &only_system).unwrap().0.path,
            Path::new("sys-a")
        );
        assert!(select(&list, &|_: &Path| None).is_none());
    }

    #[test]
    fn a_store_stub_a_py39_and_a_py314_are_never_selected() {
        // `stub` models the Windows Store python.exe: it answers no version at all.
        let list = [
            cand("stub", Kind::System),
            cand("py39", Kind::System),
            cand("py314", Kind::System),
            cand("py312", Kind::System),
        ];
        let probe = |p: &Path| match p.to_str().unwrap() {
            "stub" => None,
            "py39" => Some((3, 9, 13)),
            "py314" => Some((3, 14, 0)),
            "py312" => Some((3, 12, 7)),
            _ => None,
        };
        let (found, version) = select(&list, &probe).unwrap();
        assert_eq!(found.path, Path::new("py312"));
        assert_eq!(version, (3, 12, 7));
        // With only the stub, nothing is found and the private Python is downloaded.
        assert!(select(&list[..1], &probe).is_none());
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_python_still_open_for_writing_is_waited_for() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("python");
        std::fs::write(&path, "#!/bin/sh\necho 3.12.2\n").unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        let writer = std::fs::OpenOptions::new()
            .append(true)
            .open(&path)
            .unwrap();
        let busy = Command::new(&path).spawn().unwrap_err();
        assert_eq!(busy.kind(), std::io::ErrorKind::ExecutableFileBusy);
        let closing = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(100));
            drop(writer);
        });
        assert_eq!(probe_version(&path), Some((3, 12, 2)));
        closing.join().unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn probing_a_real_store_stub_script_finds_no_version() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let dir = dir.path();
        let write = |name: &str, body: &str| {
            let path = dir.join(name);
            std::fs::write(&path, body).unwrap();
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
            path
        };
        // What the Store stub does with arguments: a hint on stdout, exit 9009 (here: 127).
        let stub = write(
            "stub",
            "#!/bin/sh\necho 'Python was not found; run without arguments to install from the Microsoft Store'\nexit 127\n",
        );
        // Exit 0 but not a version is not a Python either.
        let chatty = write("chatty", "#!/bin/sh\necho 'Opening the Store'\n");
        let good = write("good", "#!/bin/sh\necho 3.12.2\n");
        assert_eq!(probe_version(&stub), None);
        assert_eq!(probe_version(&chatty), None);
        assert_eq!(probe_version(&good), Some((3, 12, 2)));
        assert_eq!(probe_version(&dir.join("missing")), None);
        let list = [
            Candidate {
                path: stub,
                kind: Kind::System,
            },
            Candidate {
                path: good.clone(),
                kind: Kind::System,
            },
        ];
        assert_eq!(select(&list, &probe_version).unwrap().0.path, good);
    }

    #[test]
    fn layouts_follow_the_os() {
        let root = Path::new("/d/python");
        assert_eq!(
            python_exe_in(root, false),
            Path::new("/d/python/bin/python3")
        );
        assert_eq!(python_exe_in(root, true), Path::new("/d/python/python.exe"));
        let venv = Path::new("/d/venv");
        assert_eq!(venv_python(venv, false), Path::new("/d/venv/bin/python"));
        assert_eq!(
            venv_python(venv, true),
            Path::new("/d/venv/Scripts/python.exe")
        );
    }

    #[test]
    fn targets_map_each_pinned_platform_and_nothing_else() {
        assert_eq!(target_for("linux", "x86_64"), Some("linux-x86_64"));
        assert_eq!(target_for("windows", "x86_64"), Some("windows-x86_64"));
        assert_eq!(target_for("macos", "aarch64"), Some("macos-aarch64"));
        assert_eq!(target_for("macos", "x86_64"), Some("macos-x86_64"));
        assert_eq!(target_for("linux", "aarch64"), None);
        assert_eq!(target_for("windows", "aarch64"), None);
    }
}
