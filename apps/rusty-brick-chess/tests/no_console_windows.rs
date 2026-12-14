//! On Windows every program the app starts must get no console window (see src/no_window.rs).
//! A windowed app that starts a console program without the flag pops a terminal up: a flash
//! for a quick probe, a window that stays for an engine. This scans the app's sources, the
//! desktop shell's and the engine crate's for process starts and requires the flag nearby.

use std::path::{Path, PathBuf};

/// How far above a start the flag may be set: the builder chain and its setup.
const REACH: usize = 20;

/// The lines (1-based) of `source` that start a program with no `no_window`/`creation_flags`
/// within [`REACH`] lines above. Test modules (from the first `#[cfg(test)]` or
/// `#[cfg(all(test` line on) are not scanned.
fn offenders(source: &str) -> (usize, Vec<usize>) {
    let lines: Vec<&str> = source
        .lines()
        .take_while(|line| {
            let line = line.trim_start();
            !(line.starts_with("#[cfg(test)]") || line.starts_with("#[cfg(all(test"))
        })
        .collect();
    let starts_program = |line: &str| {
        let code = line.split("//").next().unwrap_or("");
        code.contains(".spawn()")
            || (code.contains("Command::new(")
                && (code.contains(".status()") || code.contains(".output()")))
    };
    let mut starts = 0;
    let mut bad = Vec::new();
    for (index, line) in lines.iter().enumerate() {
        if !starts_program(line) {
            continue;
        }
        starts += 1;
        let from = index.saturating_sub(REACH);
        let flagged = lines[from..=index]
            .iter()
            .any(|line| line.contains("no_window") || line.contains("creation_flags"));
        if !flagged {
            bad.push(index + 1);
        }
    }
    (starts, bad)
}

fn rust_files(dir: &Path, into: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            rust_files(&path, into);
        } else if path.extension().is_some_and(|ext| ext == "rs") {
            into.push(path);
        }
    }
}

#[test]
fn every_program_the_app_starts_gets_no_console_window() {
    let app = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut files = Vec::new();
    for dir in ["src", "src-tauri/src", "../../crates/engine/src"] {
        rust_files(&app.join(dir), &mut files);
    }
    let mut starts = 0;
    let mut bad = Vec::new();
    for file in &files {
        let (found, lines) = offenders(&std::fs::read_to_string(file).unwrap());
        starts += found;
        bad.extend(
            lines
                .into_iter()
                .map(|line| format!("{}:{line}", file.display())),
        );
    }
    // The engine, console, Python probes, install runner, model server, LAMU and browser
    // opener: a scan that finds fewer is not looking at the right files.
    assert!(starts >= 8, "found only {starts} program starts");
    assert!(
        bad.is_empty(),
        "these start a program without NoWindow::no_window (a console window on Windows):\n{}",
        bad.join("\n")
    );
}

#[test]
fn the_scan_tells_a_flagged_start_from_a_bare_one() {
    let bare = "fn go() {\n    let child = Command::new(path)\n        .stdin(Stdio::piped())\n        .spawn()?;\n}\n";
    assert_eq!(offenders(bare), (1, vec![4]));
    let flagged =
        "fn go() {\n    let child = no_window(&mut Command::new(path))\n        .spawn()?;\n}\n";
    assert_eq!(offenders(flagged), (1, vec![]));
    let quick = "let ok = Command::new(\"git\").status();\n";
    assert_eq!(offenders(quick), (1, vec![1]));
    let in_tests =
        "fn a() {}\n#[cfg(test)]\nmod tests {\n    fn t() { Command::new(\"sh\").spawn(); }\n}\n";
    assert_eq!(offenders(in_tests), (0, vec![]));
}
