//! Fetching a pinned file: resume, progress, and the hash check that decides whether it is kept.

use std::io::{Read, Write};
use std::path::Path;

use anyhow::{Context, Result, anyhow, bail, ensure};
use sha2::{Digest, Sha256};

use super::{Code, Phase, Runtime, coded};

pub fn sha256_file(path: &Path) -> Result<String> {
    let mut file = std::fs::File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0u8; 1 << 20];
    loop {
        let n = file.read(&mut buffer)?;
        if n == 0 {
            break;
        }
        hasher.update(&buffer[..n]);
    }
    Ok(hex(&hasher.finalize()))
}

/// Lowercase hex, the form the published checksums use. sha2 0.11 digests no longer format with `{:x}`.
pub(crate) fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// Check a file against its pinned size and hash.
pub fn verify_file(path: &Path, spec_size: u64, spec_sha: &str) -> Result<()> {
    let size = std::fs::metadata(path)
        .with_context(|| format!("missing {}", path.display()))?
        .len();
    ensure!(
        size == spec_size,
        "{} has {size} bytes, expected {spec_size}",
        path.display()
    );
    let digest = sha256_file(path)?;
    ensure!(
        digest == spec_sha,
        "{} does not match its pinned sha256",
        path.display()
    );
    Ok(())
}

/// Fetch `url` into `part`, resuming at the bytes already there when the server allows it.
/// `progress` is told the number of bytes of this file now on disk.
fn fetch(url: &str, part: &Path, expected: u64, progress: &mut dyn FnMut(u64)) -> Result<()> {
    if let Some(path) = url.strip_prefix("file://") {
        // Dev and tests only (`check_pinned` refuses it for the real runtime).
        let mut source = std::fs::File::open(path).with_context(|| format!("open {path}"))?;
        let mut out = std::fs::File::create(part)?;
        copy_progress(&mut source, &mut out, 0, progress)?;
        return Ok(());
    }
    let have = std::fs::metadata(part).map(|m| m.len()).unwrap_or(0);
    let have = if have > expected { 0 } else { have };
    let mut request = crate::net::resumable(crate::net::STALL).get(url);
    if have > 0 {
        request = request.header("Range", format!("bytes={have}-"));
    }
    let mut response = request
        .call()
        .map_err(|e| anyhow!("download failed: {e}"))?;
    let status = response.status().as_u16();
    let (mut out, start) = match status {
        206 => (std::fs::OpenOptions::new().append(true).open(part)?, have),
        200 => (std::fs::File::create(part)?, 0),
        416 if have == expected => return Ok(()),
        other => bail!("download failed: the server answered HTTP {other}"),
    };
    let mut reader = response.body_mut().as_reader();
    copy_progress(&mut reader, &mut out, start, progress)?;
    Ok(())
}

fn copy_progress(
    from: &mut dyn Read,
    to: &mut dyn Write,
    start: u64,
    progress: &mut dyn FnMut(u64),
) -> Result<()> {
    let mut buffer = vec![0u8; 256 * 1024];
    let mut done = start;
    loop {
        let n = from.read(&mut buffer).context("download interrupted")?;
        if n == 0 {
            break;
        }
        to.write_all(&buffer[..n])?;
        done += n as u64;
        progress(done);
    }
    to.flush()?;
    Ok(())
}

impl Runtime {
    /// Fetch `url` through `part` and move it to `target` once its size and sha256 match.
    /// `done_before` and `total` place its bytes within the whole install's progress.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn download_verified(
        &self,
        url: &str,
        part: &Path,
        target: &Path,
        size: u64,
        sha: &str,
        done_before: u64,
        total: u64,
        label: &str,
    ) -> Result<()> {
        let fail = |e: anyhow::Error| {
            coded(
                Code::DownloadFailed,
                format!(
                    "Downloading {label} failed: {e:#}. Check your connection and press Get the model again; the download resumes."
                ),
            )
        };
        // A complete part from an earlier run still has to pass the hash below.
        let mut progress = |bytes: u64| {
            self.set_phase(Phase::Downloading {
                bytes: done_before + bytes,
                total,
                file: label.to_string(),
            });
        };
        if std::fs::metadata(part).map(|m| m.len()).unwrap_or(0) != size {
            fetch(url, part, size, &mut progress).map_err(fail)?;
        }
        self.set_phase(Phase::Verifying);
        if let Err(error) = verify_file(part, size, sha) {
            let _ = std::fs::remove_file(part);
            return Err(coded(
                Code::HashMismatch,
                format!(
                    "{label} did not match its pinned checksum and was discarded ({error:#}). Press Get the model again."
                ),
            ));
        }
        if let Some(parent) = target.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::rename(part, target)?;
        Ok(())
    }
}
