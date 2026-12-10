//! Boundaries the code must keep, checked by reading the source (this test does not link the app).
//!
//! - The UI (`src/ui/**`) never reaches into storage or the MetaTrader 5 bridge: no `crate::db`,
//!   `crate::mt5`, `rusqlite` or `reqwest`, and it never writes engine state directly
//!   (`.state.write()`); it takes shared data from `crate::model` and acts through `Engine` methods.
//! - Every dashed line in the UI goes through `overlays/draw.rs`, which never draws a dash too
//!   short to reach the screen: no egui `dashed_line*` anywhere else.
//! - `src/model/money.rs` and `src/order_math.rs` use nothing but `std`, `serde` and the money
//!   types, because `tests/compile_fail` includes them as they are.
//!
//! A failure names the file and line. Design: docs/ui-rebuild/checks-before-phase-5.md (task 4).

use std::fs;
use std::path::{Path, PathBuf};

/// The source with every `//` comment removed (a `//` right after `:` is kept, as in a URL), so a
/// comment that mentions a forbidden path is not a violation.
fn without_comments(text: &str) -> String {
    text.lines()
        .map(|line| {
            let bytes = line.as_bytes();
            let cut = (0..bytes.len().saturating_sub(1))
                .find(|&i| bytes[i] == b'/' && bytes[i + 1] == b'/' && (i == 0 || bytes[i - 1] != b':'))
                .unwrap_or(line.len());
            &line[..cut]
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn line_of(text: &str, offset: usize) -> usize {
    text[..offset].matches('\n').count() + 1
}

fn is_ident(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// The offset after any whitespace (newlines too) from `i`.
fn skip_ws(s: &str, i: usize) -> usize {
    i + s[i..].len() - s[i..].trim_start().len()
}

/// The identifier starting at `i`, if one does.
fn ident_at(s: &str, i: usize) -> Option<&str> {
    let len = s[i..].find(|c: char| !is_ident(c)).unwrap_or(s.len() - i);
    (len > 0).then(|| &s[i..i + len])
}

/// After `::` (whitespace allowed around it) at `i`: the offset past it.
fn after_colons(s: &str, i: usize) -> Option<usize> {
    let j = skip_ws(s, i);
    s[j..].starts_with("::").then(|| skip_ws(s, j + 2))
}

/// Every place `word` stands alone (not inside a longer name).
fn word_hits(text: &str, word: &str) -> Vec<usize> {
    text.match_indices(word)
        .map(|(i, _)| i)
        .filter(|&i| {
            !text[..i].chars().next_back().is_some_and(is_ident) && !text[i + word.len()..].chars().next().is_some_and(is_ident)
        })
        .collect()
}

/// The first name of each top-level item in the `{..}` group opening at `open`, with its offset:
/// `{a::{b}, db as d}` gives `a` and `db`.
fn group_heads(s: &str, open: usize) -> Vec<(usize, &str)> {
    let mut heads = Vec::new();
    let (mut depth, mut expect_head) = (0, true);
    for (i, c) in s[open..].char_indices().map(|(k, c)| (open + k, c)) {
        match c {
            '{' => {
                depth += 1;
                expect_head = depth == 1;
            }
            '}' => {
                depth -= 1;
                if depth == 0 {
                    break;
                }
            }
            ',' if depth == 1 => expect_head = true,
            c if expect_head && depth == 1 && is_ident(c) => {
                heads.extend(ident_at(s, i).map(|name| (i, name)));
                expect_head = false;
            }
            _ => {}
        }
    }
    heads
}

/// Where each `crate::<first>` path starts, whether its first segment is a `{..}` group, and that
/// segment's names: one, or the group's.
fn crate_paths(code: &str) -> Vec<(usize, bool, Vec<(usize, &str)>)> {
    let mut paths = Vec::new();
    for at in word_hits(code, "crate") {
        let Some(j) = after_colons(code, at + "crate".len()) else { continue };
        if code[j..].starts_with('{') {
            paths.push((at, true, group_heads(code, j)));
        } else if let Some(name) = ident_at(code, j) {
            paths.push((at, false, vec![(j, name)]));
        }
    }
    paths
}

/// The UI rule, for one file's text: each violation as "line N: what".
fn ui_violations(text: &str) -> Vec<String> {
    let code = without_comments(text);
    let mut found = Vec::new();
    for (at, grouped, heads) in crate_paths(&code) {
        for (_, name) in heads.into_iter().filter(|(_, n)| ["db", "mt5"].contains(n)) {
            found.push((at, if grouped { format!("imports `{name}` in a `crate::{{..}}` group") } else { format!("uses `crate::{name}`") }));
        }
    }
    for needle in ["rusqlite", "reqwest"] {
        found.extend(word_hits(&code, needle).into_iter().map(|at| (at, format!("uses `{needle}`"))));
    }
    // `.state.write()` and the other write locks, with any whitespace around the dots.
    for at in word_hits(&code, "state") {
        let dot_before = code[..at].trim_end().ends_with('.');
        let j = skip_ws(&code, at + "state".len());
        let writes = code[j..].starts_with('.') && {
            let k = skip_ws(&code, j + 1);
            // write, write_arc, try_write, try_write_for, ...: every way to take the write lock.
            ident_at(&code, k).is_some_and(|m| m.starts_with("write") || m.starts_with("try_write"))
        };
        if dot_before && writes {
            found.push((at, "writes engine state directly (use an Engine method)".to_string()));
        }
    }
    found.sort();
    found.into_iter().map(|(at, what)| format!("line {}: {what}", line_of(&code, at))).collect()
}

/// The rule for the two files the compile-fail probe includes: `use` only `std`, `serde`,
/// `super::*` and the money types, and no other `crate::` path anywhere.
fn probe_file_violations(text: &str) -> Vec<String> {
    let code = without_comments(text);
    let mut found = Vec::new();
    for at in word_hits(&code, "use") {
        let j = skip_ws(&code, at + "use".len());
        let ok = match ident_at(&code, j) {
            Some("std" | "serde" | "crate") => true,
            Some("super") => after_colons(&code, j + "super".len()).is_some_and(|k| code[k..].starts_with('*')),
            _ => false,
        };
        if !ok {
            let what: String = code[j..].chars().take_while(|&c| c != ';' && c != '\n').collect();
            found.push(format!("line {}: `use {what}` (only std, serde, super::* and crate::model::money)", line_of(&code, at)));
        }
    }
    for (at, _, heads) in crate_paths(&code) {
        let money = heads.iter().all(|&(i, name)| {
            name == "model"
                && after_colons(&code, i + "model".len()).is_some_and(|k| {
                    if code[k..].starts_with('{') {
                        group_heads(&code, k).iter().all(|&(_, n)| n == "money")
                    } else {
                        ident_at(&code, k) == Some("money")
                    }
                })
        });
        if heads.is_empty() || !money {
            found.push(format!("line {}: reaches outside crate::model::money", line_of(&code, at)));
        }
    }
    found
}

/// egui's own dashed lines (`dashed_line`, `dashed_line_many`, `dashed_line_with_offset`, ...),
/// which draw any dash length, even one that never reaches the screen.
fn dash_violations(text: &str) -> Vec<String> {
    let code = without_comments(text);
    code.match_indices("dashed_line")
        .filter(|(i, _)| !code[..*i].chars().next_back().is_some_and(is_ident))
        .map(|(i, _)| format!("line {}: egui's dashed line (use overlays::draw::hdash, vdash or dashed_polyline)", line_of(&code, i)))
        .collect()
}

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn rust_files(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(dir).unwrap_or_else(|e| panic!("{}: {e}", dir.display())) {
        let path = entry.unwrap().path();
        if path.is_dir() {
            rust_files(&path, out);
        } else if path.extension().is_some_and(|e| e == "rs") {
            out.push(path);
        }
    }
}

fn report(failures: Vec<String>, what: &str) {
    assert!(failures.is_empty(), "{what}:\n{}", failures.join("\n"));
}

#[test]
fn the_ui_never_reaches_into_storage_or_the_bridge() {
    let mut files = Vec::new();
    rust_files(&root().join("src/ui"), &mut files);
    assert!(files.len() > 10, "found only {} UI files", files.len());
    let mut failures = Vec::new();
    for file in files {
        let text = fs::read_to_string(&file).unwrap();
        let name = file.strip_prefix(root()).unwrap().display().to_string();
        failures.extend(ui_violations(&text).into_iter().map(|v| format!("{name} {v}")));
    }
    report(failures, "the UI must take shared data from crate::model and act through Engine methods");
}

#[test]
fn every_dashed_line_in_the_ui_goes_through_the_draw_helpers() {
    let mut files = Vec::new();
    rust_files(&root().join("src/ui"), &mut files);
    let helpers = root().join("src/ui/chart/overlays/draw.rs");
    let mut failures = Vec::new();
    for file in files.into_iter().filter(|f| *f != helpers) {
        let text = fs::read_to_string(&file).unwrap();
        let name = file.strip_prefix(root()).unwrap().display().to_string();
        failures.extend(dash_violations(&text).into_iter().map(|v| format!("{name} {v}")));
    }
    report(failures, "dashes shorter than 2 px never reach the screen (the news stems vanished that way)");
}

#[test]
fn the_files_the_compile_fail_probe_includes_stay_self_contained() {
    let mut failures = Vec::new();
    for rel in ["src/model/money.rs", "src/order_math.rs"] {
        let path = root().join(rel);
        let Ok(text) = fs::read_to_string(&path) else {
            failures.push(format!("{rel} is missing: tests/compile_fail includes it by path"));
            continue;
        };
        failures.extend(probe_file_violations(&text).into_iter().map(|v| format!("{rel} {v}")));
    }
    report(failures, "these files are compiled on their own by tests/compile_fail");
}

// The scanners themselves.

#[test]
fn the_ui_scanner_catches_every_spelling_and_ignores_comments() {
    assert_eq!(ui_violations("use crate::db;"), ["line 1: uses `crate::db`"]);
    assert_eq!(ui_violations("let t: crate :: mt5::Tick = x;"), ["line 1: uses `crate::mt5`"]);
    assert_eq!(ui_violations("use crate::{config, db};"), ["line 1: imports `db` in a `crate::{..}` group"]);
    assert_eq!(ui_violations("use crate::{\n    engine,\n    mt5::Tick,\n};"), ["line 1: imports `mt5` in a `crate::{..}` group"]);
    assert_eq!(ui_violations("fn f() {\n    engine.state.write().x = y;\n}"), ["line 2: writes engine state directly (use an Engine method)"]);
    assert_eq!(ui_violations("let c = rusqlite::Connection::open(p);"), ["line 1: uses `rusqlite`"]);
    // Comments, other names and the model are fine.
    assert!(ui_violations("// use crate::db;\nuse crate::model::Candle; // not crate::mt5").is_empty());
    assert!(ui_violations("use crate::dbx;\nlet my_crate::db = 1;\nuse crate::{config, model};").is_empty());
    assert!(ui_violations("let s = engine.state.read();").is_empty(), "reading is fine");
    // Review of f60e0c0: nested groups and paths split across lines.
    assert_eq!(ui_violations("use crate::{a::{b}, db};"), ["line 1: imports `db` in a `crate::{..}` group"]);
    assert_eq!(ui_violations("use crate::{engine::{X, Y}, mt5::Tick};"), ["line 1: imports `mt5` in a `crate::{..}` group"]);
    assert_eq!(ui_violations("use crate::\n    db::X;"), ["line 1: uses `crate::db`"]);
    assert_eq!(ui_violations("x;\nuse crate\n    ::mt5::Tick;"), ["line 2: uses `crate::mt5`"]);
    assert_eq!(ui_violations("e . state . write().x = 1;"), ["line 1: writes engine state directly (use an Engine method)"]);
    assert!(ui_violations("use crate::{model::{Candle, Tick}, engine};").is_empty());
    // Re-check of 0faaa1a: every write lock, called or not.
    for spelling in ["e.state.write_arc()", "e.state.try_write()", "e.state.write::<X>()"] {
        assert_eq!(ui_violations(spelling).len(), 1, "{spelling}");
    }
    assert_eq!(ui_violations("let u = \"https://example.test\"; use crate::db;").len(), 1, "a URL's // is not a comment");
}

#[test]
fn the_dash_scanner_catches_egui_dashed_lines() {
    assert_eq!(dash_violations("f.painter.extend(Shape::dashed_line(&pts, s, 5.0, 4.0));").len(), 1);
    assert_eq!(dash_violations("let v = egui::Shape::dashed_line_many(&p, s, 2.0, 2.0, &mut out);").len(), 1);
    assert!(dash_violations("draw::dashed_polyline(&p, &pts, 5.0, 4.0, s); // not Shape::dashed_line").is_empty());
    assert!(dash_violations("let my_dashed_line = 1;").is_empty());
}

#[test]
fn the_probe_file_scanner_allows_only_std_serde_money_and_super() {
    assert!(probe_file_violations("use std::fmt;\nuse serde::{Deserialize, Serialize};\nuse crate::model::money::{Price};\n    use super::*;").is_empty());
    assert!(!probe_file_violations("use crate::config::AppConfig;").is_empty());
    assert_eq!(probe_file_violations("let x = crate::engine::NOW;").len(), 1);
    assert!(probe_file_violations("// use crate::db;").is_empty());
    // Review of f60e0c0.
    assert!(probe_file_violations("use crate::model::money;\nuse crate::model::{money::Price};").is_empty());
    assert!(!probe_file_violations("use super::super::engine::X;").is_empty());
    assert!(!probe_file_violations("mod t { use other::X; }").is_empty());
    assert!(!probe_file_violations("use crate::\n    config::X;").is_empty());
}
