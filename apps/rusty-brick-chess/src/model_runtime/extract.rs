//! Unpacking the archives the runtime downloads. Each is hash-checked before it gets here; the
//! unpackers still refuse any entry that could land outside its destination.

use std::ffi::OsStr;
use std::io::Read;
use std::path::{Component, Path};

use anyhow::{Context, Result, anyhow, ensure};

use super::{AdapterSet, verify_file};

const MAX_ADAPTER_FILE: u64 = 64 * 1024 * 1024;

/// The names along an archive entry's path. Only plain names (and `.`) may appear: a `..`, a
/// root or a drive prefix anywhere refuses the whole archive.
fn entry_names<'a>(raw: &'a Path, archive: &str) -> Result<Vec<&'a OsStr>> {
    raw.components()
        .filter_map(|component| match component {
            Component::Normal(name) => Some(Ok(name)),
            Component::CurDir => None,
            _ => Some(Err(anyhow!(
                "the {archive} archive has an unsafe path: {}",
                raw.display()
            ))),
        })
        .collect()
}

/// Unpack the adapter tarball into `dest` (which must be empty or new). Every entry must be a
/// plain file or directory inside `<dir>/`, with a name the manifest lists; anything else (a
/// `..`, an absolute path, a link, an unlisted file, an oversized file) refuses the whole
/// archive. Files are written by hand, never with `unpack`, so no path from the archive is
/// ever joined onto the disk without being checked first.
pub fn extract_adapter(tgz: &Path, dest: &Path, set: &AdapterSet) -> Result<()> {
    let file = std::fs::File::open(tgz)?;
    let mut archive = tar::Archive::new(flate2::read::GzDecoder::new(file));
    std::fs::create_dir_all(dest)?;
    let mut seen = Vec::new();
    for entry in archive.entries()? {
        let mut entry = entry?;
        let kind = entry.header().entry_type();
        let raw = entry.path()?.into_owned();
        let parts = entry_names(&raw, "adapter")?
            .into_iter()
            .map(|name| {
                name.to_str()
                    .context("non-UTF-8 name in the adapter archive")
            })
            .collect::<Result<Vec<_>>>()?;
        if parts.is_empty() {
            continue;
        }
        ensure!(
            parts[0] == set.dir,
            "the adapter archive has an entry outside {}/: {}",
            set.dir,
            raw.display()
        );
        if kind.is_dir() {
            ensure!(
                parts.len() == 1,
                "unexpected directory in the adapter archive"
            );
            continue;
        }
        ensure!(
            kind.is_file() && parts.len() == 2,
            "the adapter archive has an entry that is not a plain file: {}",
            raw.display()
        );
        let name = parts[1];
        ensure!(
            set.files.iter().any(|f| f.name == name),
            "the adapter archive has an unlisted file: {name}"
        );
        ensure!(
            entry.size() <= MAX_ADAPTER_FILE,
            "{name} is larger than an adapter file may be"
        );
        let mut out = std::fs::File::create(dest.join(name))?;
        let copied = std::io::copy(&mut (&mut entry).take(MAX_ADAPTER_FILE + 1), &mut out)?;
        ensure!(
            copied <= MAX_ADAPTER_FILE,
            "{name} is larger than an adapter file may be"
        );
        seen.push(name.to_owned());
    }
    for file in &set.files {
        ensure!(
            seen.contains(&file.name),
            "the adapter archive is missing {}",
            file.name
        );
        verify_file(&dest.join(&file.name), file.size, &file.sha256)?;
    }
    Ok(())
}

/// Unpack a python-build-standalone `install_only` tarball (`python/...`) into `dest`, which
/// must not exist yet. The archive is already hash-checked; this still refuses every entry
/// that is not under `python/`, has a `..`, or is an absolute path, and never writes outside
/// `dest` (`unpack_in`). Links inside the tree (`python3 -> python3.12`) are kept.
pub(super) fn extract_python(tgz: &Path, dest: &Path) -> Result<()> {
    let file = std::fs::File::open(tgz).with_context(|| format!("open {}", tgz.display()))?;
    let mut archive = tar::Archive::new(flate2::read::GzDecoder::new(file));
    archive.set_preserve_permissions(true);
    std::fs::create_dir_all(dest)?;
    for entry in archive.entries()? {
        let mut entry = entry?;
        let raw = entry.path()?.into_owned();
        let Some(first) = entry_names(&raw, "Python")?.first().copied() else {
            continue; // "." or an empty name
        };
        ensure!(
            first == "python",
            "the Python archive has an entry outside python/: {}",
            raw.display()
        );
        ensure!(
            entry.unpack_in(dest)?,
            "the Python archive has an unsafe path: {}",
            raw.display()
        );
    }
    ensure!(dest.join("python").is_dir(), "the Python archive was empty");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model_runtime::python::python_exe_in;

    #[test]
    fn an_entry_path_is_plain_names_or_refused() {
        let names = |path: &str| {
            entry_names(Path::new(path), "test").map(|names| {
                names
                    .iter()
                    .map(|name| name.to_str().unwrap().to_owned())
                    .collect::<Vec<_>>()
            })
        };
        assert_eq!(
            names("python/bin/python3").unwrap(),
            ["python", "bin", "python3"]
        );
        assert_eq!(names("./python/lib").unwrap(), ["python", "lib"]);
        assert!(names(".").unwrap().is_empty());
        for unsafe_path in [
            "../evil",
            "python/../../evil",
            "/etc/passwd",
            "python/bin/..",
        ] {
            let error = names(unsafe_path).unwrap_err();
            assert!(
                error.to_string().contains("unsafe path"),
                "{unsafe_path}: {error}"
            );
        }
    }

    fn tgz_of(entries: &[(&str, &[u8])]) -> Vec<u8> {
        let mut tar_bytes = Vec::new();
        {
            let mut builder = tar::Builder::new(&mut tar_bytes);
            for (name, body) in entries {
                let mut header = tar::Header::new_gnu();
                header.set_size(body.len() as u64);
                header.set_mode(0o755);
                header.set_cksum();
                builder.append_data(&mut header, name, *body).unwrap();
            }
            builder.finish().unwrap();
        }
        let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        std::io::Write::write_all(&mut gz, &tar_bytes).unwrap();
        gz.finish().unwrap()
    }

    #[test]
    fn the_python_archive_unpacks_under_python_and_refuses_strays() {
        let dir = tempfile::tempdir().unwrap();
        let dir = dir.path();

        let good = dir.join("good.tgz");
        std::fs::write(
            &good,
            tgz_of(&[
                ("python/bin/python3", b"#!/bin/sh\n"),
                ("python/python.exe", b"MZ"),
            ]),
        )
        .unwrap();
        extract_python(&good, &dir.join("out")).unwrap();
        assert!(python_exe_in(&dir.join("out/python"), false).is_file());
        assert!(python_exe_in(&dir.join("out/python"), true).is_file());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(dir.join("out/python/bin/python3"))
                .unwrap()
                .permissions()
                .mode();
            assert!(
                mode & 0o111 != 0,
                "the interpreter keeps its executable bit"
            );
        }

        let stray = dir.join("stray.tgz");
        std::fs::write(&stray, tgz_of(&[("other/evil", b"x")])).unwrap();
        let error = extract_python(&stray, &dir.join("out2")).unwrap_err();
        assert!(
            format!("{error:#}").contains("outside python/"),
            "{error:#}"
        );

        let empty = dir.join("empty.tgz");
        std::fs::write(&empty, tgz_of(&[])).unwrap();
        assert!(extract_python(&empty, &dir.join("out3")).is_err());
    }
}
