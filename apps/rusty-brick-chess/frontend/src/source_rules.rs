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

/// A view builds each handler it calls (`handlers::x(ctx)`), so a handler is
/// built once per view, and again each time that view is drawn. State made in
/// a handler would be one copy per view and go with it: an answer for a page
/// you left would be dropped, and two views would not share a newest request.
/// A handler's state lives in `AppState`.
#[test]
fn handlers_keep_their_state_in_app_state() {
    let mut files = Vec::new();
    rust_sources(&root().join("src/handlers"), &mut files);
    let mut offenders = Vec::new();
    for path in files {
        let text = std::fs::read_to_string(&path).expect("read source");
        for (n, line) in text.lines().enumerate() {
            if [
                "RwSignal::new",
                "signal(",
                "Memo::new",
                "Effect::new",
                "StoredValue::new",
                "Latest::new",
                "Tasks::new",
                "alive()",
            ]
            .iter()
            .any(|made| line.contains(made))
            {
                offenders.push(format!("{}:{}: {}", path.display(), n + 1, line.trim()));
            }
        }
    }
    assert!(
        offenders.is_empty(),
        "keep these in AppState and read them from there:\n{}",
        offenders.join("\n")
    );
}

/// Where a view takes its lifetime (`Tasks::new()`, `alive()`): a page, which
/// lib.rs's tab match draws, or a part whose tasks touch only its own signals.
/// A part drawn inside a block of its page (a `move ||`, a <Show>, a <For> row)
/// lives until that block redraws, so a task of its own that writes what the
/// block reads cancels itself: such a part takes its page's `Tasks` instead.
const VIEW_LIFETIMES: [(&str, &str); 14] = [
    ("board/mod.rs", "Board"), // its own move animations
    ("views/analysis/mod.rs", "analysis"),
    ("views/assistant/mod.rs", "assistant"),
    ("views/compare.rs", "CompareView"),
    ("views/home.rs", "home"),
    ("views/opening.rs", "opening"),
    ("views/play/mod.rs", "play"),
    ("views/practice.rs", "practice"),
    ("views/puzzle.rs", "puzzle"),
    ("views/review.rs", "review_game"), // one game's review, drawn again for the next game
    ("views/settings.rs", "settings"),
    ("views/study/mod.rs", "study"),
    ("views/tournaments/mod.rs", "tournaments"),
    ("views/you.rs", "your_chess"), // drawn by home outside any block
];

/// The function a top-level item line declares, if it declares one.
fn declared_fn(item: &str) -> Option<&str> {
    let mut words = item.split_whitespace();
    loop {
        match words.next()? {
            "fn" => return words.next()?.split(['(', '<']).next(),
            "async" | "const" | "unsafe" => {}
            word if word.starts_with("pub") => {}
            _ => return None,
        }
    }
}

/// The lines of `text`, the source at `path`, that take a view lifetime
/// anywhere but in a `let` at the top of a function in `VIEW_LIFETIMES`.
/// Made in a closure (an event handler, an effect, a block the view redraws),
/// one would hold that closure's block, which a redraw ends early.
fn misplaced_view_lifetimes<'a>(path: &Path, text: &'a str) -> Vec<(usize, &'a str)> {
    let mut misplaced = Vec::new();
    // The top-level function the line is in; whether the next item is behind
    // `#[cfg(test)]`, and whether the line is in a test module.
    let (mut function, mut cfg_test, mut in_tests) = (None, false, false);
    for (n, line) in text.lines().enumerate() {
        if in_tests {
            in_tests = line != "}";
            continue;
        }
        // rustfmt starts a top-level item at column 0 and indents a function
        // body's own statements by four spaces.
        if line.starts_with(char::is_alphabetic) {
            in_tests = cfg_test && line.starts_with("mod ") && line.ends_with('{');
            function = declared_fn(line);
        }
        cfg_test = line == "#[cfg(test)]" || (cfg_test && line.starts_with("#["));
        let listed = VIEW_LIFETIMES
            .iter()
            .any(|(file, name)| path.ends_with(file) && function == Some(*name));
        let takes = line.contains("Tasks::new()") || line.contains("alive()");
        if takes && !(listed && line.starts_with("    let ")) {
            misplaced.push((n + 1, line));
        }
    }
    misplaced
}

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
        for (n, line) in misplaced_view_lifetimes(&path, &text) {
            offenders.push(format!("{}:{n}: {}", path.display(), line.trim()));
        }
    }
    assert!(
        offenders.is_empty(),
        "make these with `let` at the top of a view in VIEW_LIFETIMES, or pass the page's Tasks in:\n{}",
        offenders.join("\n")
    );
}

#[test]
fn the_view_lifetime_rule_reads_past_a_test_module_declaration_and_refuses_unlisted_parts() {
    let planted = "\
#[cfg(test)]
mod helpers;

pub fn play(ctx: AppState) -> impl IntoView {
    let tasks = Tasks::new();
    let alive = crate::latest::alive();
    Effect::new(move |_| {
        let tasks = Tasks::new();
    });
}

fn game_panel(play: Play) -> impl IntoView {
    let tasks = Tasks::new();
}

pub(super) async fn drive() {
    let alive = alive();
}

#[cfg(test)]
mod tests {
    fn play() {
        let tasks = Tasks::new();
    }
}
";
    let lines: Vec<usize> = misplaced_view_lifetimes(Path::new("src/views/play/mod.rs"), planted)
        .into_iter()
        .map(|(n, _)| n)
        .collect();
    assert_eq!(lines, [8, 13, 17]);
}
