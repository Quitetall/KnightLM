//! Rules about the sources themselves, checked as tests so a whole class of
//! bug cannot come back one call site at a time.

use std::path::{Path, PathBuf};

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn rust_sources(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).expect("read dir") {
        let path = entry.expect("entry").path();
        if path.is_dir() {
            rust_sources(&path, out);
        } else if path.extension().is_some_and(|ext| ext == "rs") {
            out.push(path);
        }
    }
}

/// A failed request is turned into words in one place, `api::checked`, so no
/// screen shows a raw JSON body or an empty message. Code that inspects a
/// response's status by hand would bypass it.
#[test]
fn requests_report_failures_through_api_checked() {
    let mut files = Vec::new();
    rust_sources(&root().join("src"), &mut files);
    let mut offenders = Vec::new();
    for path in files {
        if path.ends_with("api/mod.rs") || path.ends_with("source_rules.rs") {
            continue;
        }
        let text = std::fs::read_to_string(&path).expect("read source");
        for (n, line) in text.lines().enumerate() {
            if line.contains(".ok()") && (line.contains("resp.") || line.contains("response.")) {
                offenders.push(format!("{}:{}: {}", path.display(), n + 1, line.trim()));
            }
        }
    }
    assert!(
        offenders.is_empty(),
        "check responses with api::checked instead:\n{}",
        offenders.join("\n")
    );
}

/// `public/` keeps tracked copies of the stylesheets, fonts and sounds (the
/// desktop build reads them before deploy.sh runs). A copy that differs from
/// its source ships a stale look.
#[test]
fn public_copies_match_their_sources() {
    let pairs = [
        ("public/styles", "styles"),
        ("public/fonts", "fonts"),
        ("public/sounds", "assets/sounds"),
    ];
    let mut stale = Vec::new();
    for (copy, source) in pairs {
        let mut stack = vec![root().join(copy)];
        while let Some(dir) = stack.pop() {
            let Ok(entries) = std::fs::read_dir(&dir) else {
                continue;
            };
            for entry in entries {
                let path = entry.expect("entry").path();
                if path.is_dir() {
                    stack.push(path);
                    continue;
                }
                let rel = path.strip_prefix(root().join(copy)).expect("under copy");
                let original = root().join(source).join(rel);
                if std::fs::read(&path).ok() != std::fs::read(&original).ok() {
                    stale.push(format!("{copy}/{}", rel.display()));
                }
            }
        }
    }
    stale.sort();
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

/// A view's async work is cancelled with the view (`spawn_in_view`), so it
/// can never read the view's signals after they are gone; that read panics
/// and takes the whole app down. A task that must finish anyway (a write) uses
/// `spawn_local`, says so with an "Outlives the view" comment just above, and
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

/// checks an `alive()` ticket or uses `try_` reads after each await.
#[test]
fn view_tasks_are_cancelled_with_their_view_or_say_why_not() {
    let mut files = Vec::new();
    rust_sources(&root().join("src/views"), &mut files);
    let mut offenders = Vec::new();
    for path in files {
        let text = std::fs::read_to_string(&path).expect("read source");
        let lines: Vec<&str> = text.lines().collect();
        for (n, line) in lines.iter().enumerate() {
            if !line.contains("spawn_local(") {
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
