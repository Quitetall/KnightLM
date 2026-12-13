//! Custom SVG piece sets uploaded by the operator.
//!
//! A set is a directory of twelve SVGs (`K Q R B N P k q r b n p`) under
//! `data_dir/pieces/<name>`. They are served read-only and referenced from the
//! board as `<img>` (image contexts never execute SVG scripts). A set may still
//! carry script, so the route serves each file under a sandboxing CSP in case
//! it is opened as a page.

use anyhow::{Context, Result, bail, ensure};
use rbc_db::Refusal;
use rbc_wire::PieceSet;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

pub const CODES: [&str; 12] = ["K", "Q", "R", "B", "N", "P", "k", "q", "r", "b", "n", "p"];
const MAX_SVG: usize = 512 * 1024;
/// The request body limit of a piece-set upload: every piece at its largest,
/// doubled for the escaping of SVG text in JSON.
pub const UPLOAD_BODY_LIMIT: usize = 2 * CODES.len() * MAX_SVG + 64 * 1024;

pub fn root(data_dir: &Path) -> PathBuf {
    data_dir.join("pieces")
}

pub fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 32
        && name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_')
}

pub fn list(data_dir: &Path) -> Result<Vec<PieceSet>> {
    let dir = root(data_dir);
    if !dir.exists() {
        return Ok(Vec::new());
    }
    let mut sets = Vec::new();
    for entry in std::fs::read_dir(&dir)? {
        let entry = entry?;
        if !entry.file_type()?.is_dir() {
            continue;
        }
        let name = entry.file_name().to_string_lossy().to_string();
        if !valid_name(&name) {
            continue;
        }
        let pieces = CODES
            .iter()
            .filter(|code| entry.path().join(format!("{code}.svg")).exists())
            .count();
        sets.push(PieceSet { name, pieces });
    }
    sets.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(sets)
}

pub fn save(data_dir: &Path, name: &str, files: &BTreeMap<String, String>) -> Result<usize> {
    ensure!(
        valid_name(name),
        Refusal::Invalid("piece set names use a-z, 0-9, - and _".into())
    );
    for code in files.keys() {
        ensure!(
            CODES.contains(&code.as_str()),
            Refusal::Invalid(format!("unknown piece code: {code}"))
        );
    }
    for code in CODES {
        let Some(svg) = files.get(code) else {
            bail!(Refusal::Invalid(format!("missing piece {code}")));
        };
        ensure!(
            svg.len() <= MAX_SVG,
            Refusal::Invalid(format!("piece {code} is too large"))
        );
        let trimmed = svg.trim_start();
        ensure!(
            trimmed.starts_with("<svg") || trimmed.starts_with("<?xml"),
            Refusal::Invalid(format!("piece {code} is not an SVG"))
        );
    }
    let dir = root(data_dir).join(name);
    std::fs::create_dir_all(&dir)?;
    for (code, svg) in files {
        std::fs::write(dir.join(format!("{code}.svg")), svg.as_bytes())?;
    }
    Ok(CODES.len())
}

pub fn read(data_dir: &Path, name: &str, code: &str) -> Result<Vec<u8>> {
    let missing = || Refusal::NotFound("not found".into());
    ensure!(valid_name(name) && CODES.contains(&code), missing());
    match std::fs::read(root(data_dir).join(name).join(format!("{code}.svg"))) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Err(missing().into()),
        // Without the path: it would tell the page where the data folder is.
        read => read.with_context(|| format!("read piece {code} of {name}")),
    }
}

pub fn delete(data_dir: &Path, name: &str) -> Result<()> {
    ensure!(
        valid_name(name),
        Refusal::Invalid("invalid piece set".into())
    );
    let dir = root(data_dir).join(name);
    if dir.exists() {
        std::fs::remove_dir_all(&dir)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bad_input_and_missing_pieces_are_the_callers_problem() {
        let dir = tempfile::tempdir().unwrap();
        let dir = dir.path();
        let refusal = |error: anyhow::Error| error.downcast::<Refusal>().unwrap();
        for (name, code) in [("none", "K"), ("../x", "K"), ("none", "../K")] {
            let error = refusal(read(dir, name, code).unwrap_err());
            assert_eq!(error, Refusal::NotFound("not found".into()));
        }
        let mut files = BTreeMap::from(CODES.map(|code| (code.to_owned(), "<svg/>".to_owned())));
        save(dir, "mine", &files).unwrap();
        assert_eq!(read(dir, "mine", "K").unwrap(), b"<svg/>");
        files.insert("K".into(), "not a picture".into());
        assert_eq!(
            refusal(save(dir, "mine", &files).unwrap_err()),
            Refusal::Invalid("piece K is not an SVG".into())
        );
    }
}
