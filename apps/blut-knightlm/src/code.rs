//! The code a `train_model` node runs, copied into one hashed directory.
//!
//! The generic trainer imports project code from the node's `code_dirs` and
//! refuses to start when their contents do not hash to `code_sha256`. The
//! `model` package's parent is the repository root, which holds far more than
//! code, so a recipe gives the node a copy instead: `model/`, the tool schemas
//! its prompts read (`crates/contract/schemas`), `knightlm_blut/`, and
//! `blut_core/` (the trainer itself) from the pinned blut-cookbooks checkout.
//!
//! The copy is made when the recipe compiles, because the hash is a stage
//! argument. It is named by its content (`<run_dir>/code/<sha16>`): compiling
//! the same code again reuses it, and an edit to the checkout does not reach a
//! run that is already queued or training. Compiling after an edit makes another
//! copy with another hash, so that training starts over instead of resuming.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use blut_cookbook_core::stages::train_model::code_dirs_sha256;

use crate::runctx::{cookbook_python, payload_dir, repo_root};

/// A code directory and the hash `train_model` checks it against.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct CodeSnapshot {
    pub dir: PathBuf,
    pub sha256: String,
}

/// A directory removed on drop unless it was renamed away.
struct Scratch(PathBuf);

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn at(path: &Path, e: std::io::Error) -> String {
    format!("{}: {e}", path.display())
}

/// Copy a directory tree without what [`code_dirs_sha256`] leaves out of the
/// hash: dot entries and Python's bytecode caches.
fn copy_tree(from: &Path, to: &Path) -> Result<(), String> {
    std::fs::create_dir_all(to).map_err(|e| at(to, e))?;
    for entry in std::fs::read_dir(from).map_err(|e| at(from, e))? {
        let entry = entry.map_err(|e| at(from, e))?;
        let name = entry.file_name();
        let text = name.to_string_lossy();
        if text.starts_with('.') || text == "__pycache__" || text.ends_with(".pyc") {
            continue;
        }
        let path = entry.path();
        if path.is_dir() {
            copy_tree(&path, &to.join(&name))?;
        } else {
            std::fs::copy(&path, to.join(&name)).map_err(|e| at(&path, e))?;
        }
    }
    Ok(())
}

/// Copy the training code into `<run_dir>/code/<sha16>`, with `files` (paths
/// relative to the copy, and their text) written into it, and return the
/// directory with its hash.
pub fn snapshot(run_dir: &Path, files: &[(&str, String)]) -> Result<CodeSnapshot, String> {
    let cookbook = cookbook_python().ok_or_else(|| {
        "blut_core (the generic trainer) was not found: it ships with the pinned blut-cookbooks \
         checkout in cargo's git checkouts; set BLUT_CORE_PYTHON_DIR to that checkout's python \
         directory"
            .to_string()
    })?;
    let repo = repo_root();
    let sources = [
        (repo.join("model"), "model"),
        (
            repo.join("crates/contract/schemas"),
            "crates/contract/schemas",
        ),
        (payload_dir().join("knightlm_blut"), "knightlm_blut"),
        (cookbook.join("blut_core"), "blut_core"),
    ];

    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let root = run_dir.join("code");
    let scratch = Scratch(root.join(format!(
        ".new-{}-{}",
        std::process::id(),
        COUNTER.fetch_add(1, Ordering::Relaxed)
    )));
    for (from, to) in &sources {
        copy_tree(from, &scratch.0.join(to))?;
    }
    for (rel, text) in files {
        let path = scratch.0.join(rel);
        std::fs::write(&path, text).map_err(|e| at(&path, e))?;
    }
    let hash = |dir: &PathBuf| code_dirs_sha256(std::slice::from_ref(dir)).map_err(|e| at(dir, e));
    let sha256 = hash(&scratch.0)?;
    let dir = root.join(&sha256[..16]);
    // Renaming onto an existing copy fails (it is not empty), whether an
    // earlier compile made it or another process just did.
    if let Err(e) = std::fs::rename(&scratch.0, &dir)
        && !dir.is_dir()
    {
        return Err(at(&dir, e));
    }
    let found = hash(&dir)?;
    if found != sha256 {
        return Err(format!(
            "{} was edited since it was made (it hashes to {found}); delete it and compile again",
            dir.display()
        ));
    }
    Ok(CodeSnapshot { dir, sha256 })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_copy_is_named_by_its_content_and_reused() {
        let td = tempfile::tempdir().unwrap();
        let a = snapshot(td.path(), &[]).unwrap();
        for rel in [
            "model/prompt.py",
            "crates/contract/schemas",
            "knightlm_blut/joint.py",
            "blut_core/trainer.py",
        ] {
            assert!(a.dir.join(rel).exists(), "{rel}");
        }
        assert_eq!(snapshot(td.path(), &[]).unwrap(), a);
        let b = snapshot(td.path(), &[("knightlm_blut/extra.json", "{}".into())]).unwrap();
        assert_ne!(a.sha256, b.sha256);
        let left: Vec<_> = std::fs::read_dir(td.path().join("code")).unwrap().collect();
        assert_eq!(left.len(), 2, "no scratch directory stays behind");
    }

    #[test]
    fn an_edited_copy_is_refused() {
        let td = tempfile::tempdir().unwrap();
        let a = snapshot(td.path(), &[]).unwrap();
        std::fs::write(a.dir.join("model/prompt.py"), "edited").unwrap();
        let e = snapshot(td.path(), &[]).unwrap_err();
        assert!(e.contains("was edited since it was made"), "{e}");
    }
}
