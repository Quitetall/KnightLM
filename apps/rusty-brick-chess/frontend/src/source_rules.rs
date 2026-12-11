//! Rules about the sources themselves, checked as tests so a whole class of
//! bug cannot come back one call site at a time.

use std::path::{Path, PathBuf};

pub(super) fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

pub(super) fn rust_sources(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).expect("read dir") {
        let path = entry.expect("entry").path();
        if path.is_dir() {
            rust_sources(&path, out);
        } else if path.extension().is_some_and(|ext| ext == "rs") {
            out.push(path);
        }
    }
}

/// Every request is an `api::Call`, which turns a failure into words in one
/// place, so no screen shows a raw JSON body, an empty message or a failure as
/// a success. Code that sends its own request would bypass it.
#[test]
fn requests_go_through_api_call() {
    let mut files = Vec::new();
    rust_sources(&root().join("src"), &mut files);
    files.retain(|path| !path.ends_with("api/mod.rs") && !path.ends_with("source_rules.rs"));
    let offenders: Vec<_> = files
        .iter()
        .filter(|path| {
            let text = std::fs::read_to_string(path).expect("read source");
            text.contains("gloo_net")
        })
        .collect();
    assert!(
        offenders.is_empty(),
        "send these with the functions in api/mod.rs: {offenders:?}"
    );
}

fn files_under(base: &Path) -> std::collections::BTreeSet<PathBuf> {
    let mut found = std::collections::BTreeSet::new();
    let mut stack = vec![base.to_path_buf()];
    while let Some(dir) = stack.pop() {
        for entry in std::fs::read_dir(&dir).expect("read dir") {
            let path = entry.expect("entry").path();
            if path.is_dir() {
                stack.push(path);
            } else {
                found.insert(path.strip_prefix(base).expect("under base").to_owned());
            }
        }
    }
    found
}

/// `public/` keeps tracked copies of index.html, the stylesheets, fonts and
/// sounds: the desktop build reads them before deploy.sh runs. A copy that is
/// missing, extra or different ships a stale app.
#[test]
fn public_copies_match_their_sources() {
    let same = |copy: &Path, source: &Path| matches!((std::fs::read(copy), std::fs::read(source)), (Ok(a), Ok(b)) if a == b);
    let mut stale = Vec::new();
    if !same(
        &root().join("public/index.html"),
        &root().join("index.html"),
    ) {
        stale.push("public/index.html".to_owned());
    }
    for (copy, source) in [
        ("public/styles", "styles"),
        ("public/fonts", "fonts"),
        ("public/sounds", "assets/sounds"),
    ] {
        let (copies, sources) = (root().join(copy), root().join(source));
        for file in files_under(&copies).union(&files_under(&sources)) {
            if !same(&copies.join(file), &sources.join(file)) {
                stale.push(format!("{copy}/{}", file.display()));
            }
        }
    }
    assert!(
        stale.is_empty(),
        "copy the sources over these (deploy.sh does): {stale:?}"
    );
}

/// Key names (`"Enter"`, `"Escape"`) are the same in every language; a key
/// compared with a translated word never matches in that language.
#[test]
fn keys_are_never_compared_with_translations() {
    let mut files = Vec::new();
    rust_sources(&root().join("src"), &mut files);
    let mut offenders = Vec::new();
    for path in files {
        if path.ends_with("source_rules.rs") {
            continue;
        }
        let text = std::fs::read_to_string(&path).expect("read source");
        for (n, line) in text.lines().enumerate() {
            if line.contains(".key()") && line.contains("i18n::t") {
                offenders.push(format!("{}:{}: {}", path.display(), n + 1, line.trim()));
            }
        }
    }
    assert!(
        offenders.is_empty(),
        "compare key names, not translations:\n{}",
        offenders.join("\n")
    );
}

/// A timer outlives the board that set it, and a gone board's signals panic
/// the whole app when read: every board timer goes through `later`, which does
/// nothing once the board is gone.
#[test]
fn board_timers_stop_with_their_board() {
    let mut files = Vec::new();
    rust_sources(&root().join("src/board"), &mut files);
    let timers: usize = files
        .iter()
        .map(|path| std::fs::read_to_string(path).expect("read source"))
        .map(|text| text.matches("Timeout::new(").count())
        .sum();
    assert_eq!(timers, 1, "only `later` in board/mod.rs sets a timer");
}

/// A view's async work is cancelled with the view (`spawn_in_view`), so it
/// can never read the view's signals after they are gone; that read panics
/// and takes the whole app down. A task that must finish anyway (a write, or a
/// load into state that outlives the view) uses `spawn_detached`, says why with
/// an "Outlives the view" comment just above, and checks an `alive()` ticket or
/// uses `try_` reads after each await.
#[test]
fn view_tasks_are_cancelled_with_their_view_or_say_why_not() {
    let mut files = Vec::new();
    rust_sources(&root().join("src/views"), &mut files);
    let mut offenders = Vec::new();
    for path in files {
        let text = std::fs::read_to_string(&path).expect("read source");
        let lines: Vec<&str> = text.lines().collect();
        for (n, line) in lines.iter().enumerate() {
            if !line.contains("spawn_detached(") {
                continue;
            }
            let said = lines[n.saturating_sub(3)..n]
                .iter()
                .any(|above| above.contains("Outlives the view"));
            if !said {
                offenders.push(format!("{}:{}", path.display(), n + 1));
            }
        }
    }
    assert!(
        offenders.is_empty(),
        "use spawn_in_view, or mark the task \"Outlives the view\":\n{}",
        offenders.join("\n")
    );
}
