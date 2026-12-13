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

/// Names that read the same in every language: brands and key names. A
/// literal whose every word is one of these, or an acronym, is not English.
const UNTRANSLATED_WORDS: &[&str] = &[
    "BrickChess",
    "Chess960",
    "Ctrl",
    "Alt",
    "Shift",
    "Tab",
    "Esc",
    "KnightLM",
    "LAMU",
    "Lichess",
    "MCP",
    "Ollama",
    "RustyBrickChess",
    "Stockfish",
    "Syzygy",
];

/// Whole literals that are names, not prose: PGN tags, UCI options, sound
/// themes and sample input. Each is listed whole, so the English word inside
/// one ("White", "Hash") is still caught anywhere else.
const UNTRANSLATED_LITERALS: &[&str] = &[
    // PGN tags
    "Event",
    "Site",
    "Date",
    "Round",
    "White",
    "Black",
    "Result",
    "WhiteElo",
    "BlackElo",
    "TimeControl",
    "Variant",
    "SetUp",
    // UCI options
    "Hash",
    "Threads",
    "MultiPV",
    "Skill Level",
    "UCI_Elo",
    "SyzygyPath",
    // A site, a sound theme and sample input in the reader's own notation
    "Chess.com",
    "Piano",
    "1. e4 e5 2. Nf3 (2. Bc4 Nf6) …",
    "PuzzleId,FEN,Moves,Rating,…",
];

/// The string literals of Rust `source`: (byte offset of the opening quote,
/// offset after the closing one, contents). Comments and char literals are
/// skipped, so a quote in either starts nothing.
fn string_literals(source: &str) -> Vec<(usize, usize, &str)> {
    let bytes = source.as_bytes();
    let mut found = Vec::new();
    let mut at = 0;
    while at < bytes.len() {
        let rest = &source[at..];
        if rest.starts_with("//") {
            at += rest.find('\n').unwrap_or(rest.len());
        } else if rest.starts_with("/*") {
            at += rest.find("*/").map_or(rest.len(), |end| end + 2);
        } else if rest.starts_with('r')
            && (at == 0 || !bytes[at - 1].is_ascii_alphanumeric() || bytes[at - 1] == b'b')
            && rest[1..].trim_start_matches('#').starts_with('"')
        {
            let hashes = rest[1..].len() - rest[1..].trim_start_matches('#').len();
            let open = at + 2 + hashes;
            let close = format!("\"{}", "#".repeat(hashes));
            let end = source[open..]
                .find(&close)
                .map_or(source.len(), |n| open + n);
            found.push((at, end + close.len(), &source[open..end]));
            at = end + close.len();
        } else if let Some(body) = rest.strip_prefix('\'') {
            // A char literal ('"', '\'', '\u{2014}'); otherwise a lifetime.
            // The length between the quotes; an escape's first character may
            // itself be a quote.
            let len = if let Some(escaped) = body.strip_prefix('\\') {
                let first = escaped.chars().next().map_or(0, char::len_utf8);
                escaped[first..].find('\'').map(|n| 1 + first + n)
            } else {
                body.chars()
                    .next()
                    .filter(|c| body[c.len_utf8()..].starts_with('\''))
                    .map(char::len_utf8)
            };
            at += len.map_or(1, |n| n + 2);
        } else if rest.starts_with('"') {
            let mut end = at + 1;
            while end < bytes.len() && bytes[end] != b'"' {
                end += if bytes[end] == b'\\' { 2 } else { 1 };
            }
            found.push((at, end + 1, &source[at + 1..end]));
            at = end + 1;
        } else {
            at += rest.chars().next().map_or(1, char::len_utf8);
        }
    }
    found
}

/// Whether a literal shown to a person is English that the i18n table should
/// hold. `attribute` is an aria-label, title or placeholder, which is never an
/// identifier, so a bare lowercase word there counts.
fn reads_as_english(text: &str, attribute: bool) -> bool {
    if UNTRANSLATED_LITERALS.contains(&text) {
        return false;
    }
    // `{name}` is a value put in at run time, not a word.
    let mut words_only = String::new();
    let mut depth = 0;
    for c in text.chars() {
        match c {
            '{' => depth += 1,
            '}' => depth -= 1,
            _ if depth == 0 => words_only.push(c),
            _ => {}
        }
    }
    let identifier =
        !text.contains(char::is_whitespace) && (!attribute || text.contains(['/', ':', '.']));
    words_only
        .split(|c: char| !c.is_ascii_alphanumeric() && c != '_')
        .filter(|word| word.chars().filter(char::is_ascii_alphabetic).count() >= 2)
        .any(|word| {
            let acronym = !word.contains(|c: char| c.is_ascii_lowercase());
            let lowercase = !word.contains(|c: char| c.is_ascii_uppercase());
            !(acronym || UNTRANSLATED_WORDS.contains(&word) || (identifier && lowercase))
        })
}

/// The English a person would see in `source`, as (line, what, literal): a
/// text node in `view!`, a `.set("…")` (a message or status), or an
/// aria-label, title or placeholder written as a literal. A test module at
/// the end of the file is not read.
fn english_literals(source: &str) -> Vec<(usize, &'static str, &str)> {
    let source = source
        .find("\n#[cfg(test)]\nmod ")
        .map_or(source, |end| &source[..end]);
    let mut found = Vec::new();
    for (start, end, text) in string_literals(source) {
        let before = source[..start].trim_end();
        let after = source[end..].trim_start();
        let attribute = before.strip_suffix('=').is_some_and(|name| {
            let name = name.trim_end();
            ["aria-label", " title", "placeholder"]
                .iter()
                .any(|attr| name.ends_with(attr))
        });
        let set = before.ends_with(".set(")
            || before
                .strip_suffix("format!(")
                .is_some_and(|b| b.trim_end().ends_with(".set("));
        let text_node =
            (before.ends_with('>') && !before.ends_with("=>") && !before.ends_with("->"))
                || after.starts_with('<');
        let what = if attribute {
            "attribute"
        } else if set {
            "set"
        } else if text_node {
            "text"
        } else {
            continue;
        };
        if reads_as_english(text, attribute) {
            found.push((source[..start].matches('\n').count() + 1, what, text));
        }
    }
    found
}

/// A person reads the app in their language, so everything views, handlers
/// and the board show goes through i18n. A literal written straight into the
/// page shows English to everyone.
#[test]
fn user_visible_text_comes_from_i18n() {
    let mut files = Vec::new();
    for dir in ["views", "handlers", "board"] {
        rust_sources(&root().join("src").join(dir), &mut files);
    }
    let mut offenders = Vec::new();
    for path in files {
        let text = std::fs::read_to_string(&path).expect("read source");
        for (n, what, literal) in english_literals(&text) {
            offenders.push(format!("{}:{n}: {what} {literal:?}", path.display()));
        }
    }
    assert!(
        offenders.is_empty(),
        "move these to i18n.rs (en and es), or list a name that is the same in every language in UNTRANSLATED_WORDS:\n{}",
        offenders.join("\n")
    );
}

#[test]
fn the_english_literal_rule_finds_each_kind_and_passes_names() {
    let planted = r##"
fn page(status: RwSignal<String>) -> impl IntoView {
    status.set("Saved the game".into());
    status.set(format!("Loaded {count} games"));
    status.set("custom".into());
    let quotes = ['"', '\'', '\u{201c}'];
    let arm = match kind { "a" => "Not a text node", _ => "x" };
    view! {
        <p>"Nothing here yet"</p>
        <button aria-label="close dialog" title="Stockfish" placeholder="max">"KnightLM (LAMU)"</button>
        <input placeholder="/path/to/stockfish" title=r#"Raw words"#/>
        <span>"Ctrl W"</span>" · "<b>"White"</b>
        // "A comment is not shown"
    }
}

#[cfg(test)]
mod tests {
    fn f() { status.set("Only a test".into()); }
}
"##;
    assert_eq!(
        english_literals(planted),
        [
            (3, "set", "Saved the game"),
            (4, "set", "Loaded {count} games"),
            (9, "text", "Nothing here yet"),
            (10, "attribute", "close dialog"),
            (10, "attribute", "max"),
            (11, "attribute", "Raw words"),
        ]
    );
}
