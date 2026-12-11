//! Installing: Python first, then the weights and the adapter into staging, then one move into
//! place with the marker written last.

use std::panic::UnwindSafe;
use std::sync::Arc;

use anyhow::{Context, Result, bail};
use serde_json::json;

use super::extract::extract_adapter;
use super::{Activity, Code, Phase, Runtime, coded, failed};

impl Runtime {
    /// Start installing in the background. Returns at once; poll [`Runtime::phase`].
    pub fn install(self: &Arc<Self>) -> Result<()> {
        {
            let mut inner = self.inner();
            let busy = match &inner.activity {
                Activity::Installing(_) => Some("the model is already being installed"),
                Activity::Starting => {
                    Some("wait for the model to finish starting before reinstalling it")
                }
                Activity::Running(_) => Some("stop the model before reinstalling it"),
                Activity::Idle | Activity::Failed { .. } => None,
            };
            if let Some(reason) = busy {
                return Err(coded(Code::Busy, reason));
            }
            inner.activity = Activity::Installing(Phase::Downloading {
                bytes: 0,
                total: self.config.manifest.total_bytes(),
                file: String::new(),
            });
        }
        let me = self.clone();
        std::thread::Builder::new()
            .spawn(move || me.record_install(|| me.run_install()))
            .inspect_err(|_| self.inner().activity = Activity::Idle)
            .context("could not start installing the model")?;
        Ok(())
    }

    /// Run the install and store how it ended. A panic is a failure like any other: left
    /// unrecorded, it would read as "installing" until the app is restarted.
    fn record_install(&self, install: impl FnOnce() -> Result<()> + UnwindSafe) {
        let result = std::panic::catch_unwind(install).unwrap_or_else(|_| {
            bail!("The install stopped unexpectedly. Press Get the model again.")
        });
        let mut inner = self.inner();
        match result {
            Ok(()) => {
                inner.activity = Activity::Idle;
                inner.python = None;
            }
            Err(error) => inner.activity = failed(&error, Code::InstallFailed),
        }
    }

    /// Install and wait (tests, and the thread above).
    pub fn run_install(&self) -> Result<()> {
        let manifest = &self.config.manifest;
        if !self.config.unpinned {
            manifest.check_pinned()?;
        }
        std::fs::create_dir_all(self.root())?;
        let _ = std::fs::remove_file(self.marker());
        // Python first, before the big weights: the private Python download (about 50 MB) and
        // the pip install are the likelier failures, and they are cheap to retry. A system
        // Python that is new enough is used as is; otherwise the pinned standalone one is fetched.
        let python_bytes = self.python_download_bytes(true);
        let total = manifest.total_bytes() + python_bytes;
        if !self.config.fake {
            self.set_phase(Phase::Downloading {
                bytes: 0,
                total,
                file: "python".into(),
            });
            self.ensure_python(total)?;
        }
        // Staging: nothing here is ever seen as installed.
        let staging = self.root().join("staging");
        let parts = self.root().join("partial");
        let _ = std::fs::remove_dir_all(&staging);
        std::fs::create_dir_all(staging.join("base"))?;
        std::fs::create_dir_all(&parts)?;
        let mut finished = python_bytes;
        let set_progress = |this: &Self, bytes: u64, file: &str| {
            this.set_phase(Phase::Downloading {
                bytes,
                total,
                file: file.to_string(),
            });
        };

        for spec in &manifest.base.files {
            set_progress(self, finished, &spec.name);
            let target = staging.join("base").join(&spec.name);
            let part = parts.join(format!("{}.part", spec.name));
            let url = format!("{}{}", manifest.base.url_prefix, spec.name);
            let source = match &self.config.dev_base_dir {
                Some(dir) => format!("file://{}", dir.join(&spec.name).display()),
                None => url,
            };
            self.download_verified(
                &source,
                &part,
                &target,
                spec.size,
                &spec.sha256,
                finished,
                total,
                &spec.name,
            )?;
            finished += spec.size;
        }

        // The adapter tarball.
        set_progress(self, finished, "adapter");
        let tgz_part = parts.join("adapter.tar.gz.part");
        let tgz = parts.join("adapter.tar.gz");
        self.download_verified(
            &manifest.adapter.url,
            &tgz_part,
            &tgz,
            manifest.adapter.size,
            &manifest.adapter.sha256,
            finished,
            total,
            "adapter",
        )?;
        self.set_phase(Phase::Verifying);
        let adapter_stage = staging.join("adapter").join(&manifest.adapter.dir);
        extract_adapter(&tgz, &adapter_stage, &manifest.adapter).map_err(|e| {
            coded(
                Code::AdapterInvalid,
                format!("The adapter archive was refused: {e:#}"),
            )
        })?;

        // Atomic move into place, marker last.
        self.set_phase(Phase::Verifying);
        for name in ["base", "adapter"] {
            let live = self.root().join(name);
            if live.exists() {
                std::fs::remove_dir_all(&live)?;
            }
            std::fs::rename(staging.join(name), &live)?;
        }
        let _ = std::fs::remove_dir_all(&staging);
        let _ = std::fs::remove_dir_all(&parts);
        std::fs::write(
            self.marker(),
            json!({"revision": manifest.base.revision, "adapter_sha256": manifest.adapter.sha256, "fake": self.config.fake}).to_string(),
        )?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model_runtime::{Config, Manifest};

    #[test]
    fn an_install_that_panics_is_a_failure_not_an_endless_install() {
        let dir = tempfile::tempdir().unwrap();
        let config = Config {
            manifest: Manifest::pinned(),
            unpinned: false,
            fake: true,
            dev_base_dir: None,
            python: None,
            code_dir: None,
        };
        let runtime = Runtime::new(dir.path(), config);
        runtime.inner().activity = Activity::Installing(Phase::Verifying);
        runtime.record_install(|| panic!("no thread to read pip's output"));
        let phase = runtime.phase();
        assert!(
            matches!(
                phase,
                Phase::Error {
                    code: Code::InstallFailed,
                    ..
                }
            ),
            "{phase:?}"
        );
    }
}
