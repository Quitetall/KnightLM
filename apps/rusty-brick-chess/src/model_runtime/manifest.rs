//! What the runtime fetches: the pinned manifest, and the checks that keep it to the pinned
//! sources and to plain file names.

use anyhow::{Result, ensure};
use serde::Deserialize;

const EMBEDDED_MANIFEST: &str = include_str!("../knightlm_manifest.json");
/// The only places the real runtime downloads from.
const PINNED_BASE_PREFIX: &str = "https://huggingface.co/HuggingFaceTB/SmolVLM-500M-Instruct/resolve/a7da5b986cb59b408707209984f360a5f4ad7e47/";
/// A checkpoint is a `model-*` release of this repository: `<prefix><tag>/<file>.tar.gz`. Which
/// one the app downloads is the manifest's business (scripts/publish_checkpoint.py edits it).
const PINNED_ADAPTER_PREFIX: &str =
    "https://github.com/Quitetall/KnightLM/releases/download/model-";
/// The only place the private Python is downloaded from.
const PINNED_PYTHON_PREFIX: &str =
    "https://github.com/astral-sh/python-build-standalone/releases/download/20261123/";

#[derive(Debug, Clone, Deserialize)]
pub struct FileSpec {
    pub name: String,
    pub size: u64,
    pub sha256: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct BaseSet {
    pub repo: String,
    pub revision: String,
    pub license: String,
    pub url_prefix: String,
    pub files: Vec<FileSpec>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct AdapterSet {
    pub url: String,
    pub sha256: String,
    pub size: u64,
    pub dir: String,
    pub files: Vec<FileSpec>,
}

/// One pinned python-build-standalone `install_only` tarball for an OS and CPU
/// (`target` is `linux-x86_64`, `windows-x86_64`, `macos-aarch64`, `macos-x86_64`).
#[derive(Debug, Clone, Deserialize)]
pub struct PythonBuild {
    pub target: String,
    pub version: String,
    pub url: String,
    pub size: u64,
    pub sha256: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Manifest {
    pub schema: u32,
    pub base: BaseSet,
    pub adapter: AdapterSet,
    #[serde(default)]
    pub python: Vec<PythonBuild>,
}

impl Manifest {
    /// The manifest compiled into this build.
    pub fn pinned() -> Manifest {
        serde_json::from_str(EMBEDDED_MANIFEST).expect("embedded KnightLM manifest parses")
    }

    /// Whether every URL is one of the pinned sources. The real runtime refuses anything else.
    pub fn check_pinned(&self) -> Result<()> {
        ensure!(self.schema == 1, "unsupported manifest schema");
        ensure!(
            self.base.url_prefix == PINNED_BASE_PREFIX,
            "the base weights are not at the pinned Hugging Face revision"
        );
        ensure!(
            adapter_url_is_pinned(&self.adapter.url),
            "the adapter is not at a pinned model release URL"
        );
        for build in &self.python {
            ensure!(
                build.url.starts_with(PINNED_PYTHON_PREFIX)
                    && build.url.ends_with("-install_only.tar.gz")
                    && !build.url[PINNED_PYTHON_PREFIX.len()..].contains('/'),
                "the Python download for {} is not at the pinned release",
                build.target
            );
        }
        self.check_shape()
    }

    /// The private Python for this OS and CPU, if one is pinned.
    pub fn python_for(&self, target: Option<&str>) -> Option<&PythonBuild> {
        let target = target?;
        self.python.iter().find(|build| build.target == target)
    }

    /// Names are plain file names and hashes are 64 hex digits.
    pub fn check_shape(&self) -> Result<()> {
        let hex = |s: &str| s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit());
        for file in self.base.files.iter().chain(&self.adapter.files) {
            ensure!(plain_name(&file.name), "unsafe file name {:?}", file.name);
            ensure!(hex(&file.sha256), "bad sha256 for {}", file.name);
        }
        ensure!(hex(&self.adapter.sha256), "bad adapter sha256");
        for build in &self.python {
            ensure!(
                hex(&build.sha256),
                "bad sha256 for the {} Python",
                build.target
            );
            ensure!(build.size > 0, "bad size for the {} Python", build.target);
            ensure!(plain_name(&build.target), "unsafe Python target");
        }
        ensure!(plain_name(&self.adapter.dir), "unsafe adapter directory");
        Ok(())
    }

    pub(super) fn total_bytes(&self) -> u64 {
        self.base.files.iter().map(|f| f.size).sum::<u64>() + self.adapter.size
    }
}

/// `<prefix><tag>/<file>.tar.gz` and nothing else: no query, no extra path, no traversal.
fn adapter_url_is_pinned(url: &str) -> bool {
    let Some(rest) = url.strip_prefix(PINNED_ADAPTER_PREFIX) else {
        return false;
    };
    let mut parts = rest.split('/');
    let (Some(tag), Some(file), None) = (parts.next(), parts.next(), parts.next()) else {
        return false;
    };
    let plain = |s: &str| {
        !s.is_empty()
            && s.bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
    };
    plain(tag)
        && plain(file)
        && file.ends_with(".tar.gz")
        && !tag.contains("..")
        && !file.contains("..")
}

fn plain_name(name: &str) -> bool {
    !name.is_empty()
        && name != "."
        && name != ".."
        && !name.contains(['/', '\\', '\0', ':'])
        && !name.starts_with('.')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_plain_name_is_one_visible_file_name_and_nothing_else() {
        for name in ["model.safetensors", "adapter_config.json", "linux-x86_64"] {
            assert!(plain_name(name), "{name}");
        }
        for name in [
            "",
            ".",
            "..",
            ".hidden",
            "a/b",
            "../escape",
            "a\\b",
            "C:x",
            "a\0b",
        ] {
            assert!(!plain_name(name), "{name:?} must be refused");
        }
    }
}
