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

/// Only `latest` spawns. A task spawned under whatever owner is current at the
/// call ends with the innermost block, so one whose own answer redraws that
/// block dies half done (this shipped three times). A view's task goes through
/// its `Tasks`; one that must outlive the view says so with `spawn_detached`.
#[test]
fn tasks_are_spawned_through_latest() {
    let mut files = Vec::new();
    rust_sources(&root().join("src"), &mut files);
    let mut offenders = Vec::new();
    for path in files {
        if path.ends_with("latest.rs") || path.ends_with("source_rules.rs") {
            continue;
        }
        let text = std::fs::read_to_string(&path).expect("read source");
        for (n, line) in text.lines().enumerate() {
            if [
                "spawn_local",
                "leptos::task",
                "reactive::spawn",
                "Executor::",
            ]
            .iter()
            .any(|spawn| line.contains(spawn))
            {
                offenders.push(format!("{}:{}: {}", path.display(), n + 1, line.trim()));
            }
        }
    }
    assert!(
        offenders.is_empty(),
        "spawn through the view's Tasks, or spawn_detached:\n{}",
        offenders.join("\n")
    );
}

/// `Tasks::new()` and `alive()` hold on to the owner current where they run.
/// In a closure (an event handler, an effect, a block the view redraws) that
/// is the closure's block, which a redraw ends early: they are statements of
/// the view function itself.
#[test]
fn view_lifetimes_are_taken_at_the_top_of_a_view() {
    let mut files = Vec::new();
    rust_sources(&root().join("src"), &mut files);
    let mut offenders = Vec::new();
    for path in files {
        if path.ends_with("latest.rs") || path.ends_with("source_rules.rs") {
            continue;
        }
        let text = std::fs::read_to_string(&path).expect("read source");
        // The signature of the top-level function the line is in.
        let mut signature = String::new();
        let mut in_signature = false;
        for (n, line) in text.lines().enumerate() {
            if line == "#[cfg(test)]" {
                break;
            }
            let item = line
                .trim_start_matches("pub(crate) ")
                .trim_start_matches("pub ");
            if item.starts_with("fn ") {
                signature.clear();
                in_signature = true;
            }
            if in_signature {
                signature.push_str(line);
                in_signature = !line.trim_end().ends_with('{');
            }
            let takes = line.contains("Tasks::new()") || line.contains("alive()");
            // rustfmt indents a function body's own statements by four spaces.
            if takes && !(line.starts_with("    let ") && signature.contains("IntoView")) {
                offenders.push(format!("{}:{}: {}", path.display(), n + 1, line.trim()));
            }
        }
    }
    assert!(
        offenders.is_empty(),
        "make these with `let` at the top of the view function:\n{}",
        offenders.join("\n")
    );
}
