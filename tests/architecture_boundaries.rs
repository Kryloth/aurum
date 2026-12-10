//! Boundaries the code must keep, checked by reading the source (this test does not link the app).
//!
//! - The UI (`src/ui/**`) never reaches into storage or the MetaTrader 5 bridge: no `crate::db`,
//!   `crate::mt5`, `rusqlite` or `reqwest`, and it never writes engine state directly
//!   (`.state.write()`); it takes shared data from `crate::model` and acts through `Engine` methods.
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

/// `crate :: db` and `crate::db` read the same.
fn tight(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(i) = rest.find("::") {
        out.push_str(rest[..i].trim_end_matches([' ', '\t']));
        out.push_str("::");
        rest = rest[i + 2..].trim_start_matches([' ', '\t']);
    }
    out.push_str(rest);
    out
}

fn line_of(text: &str, offset: usize) -> usize {
    text[..offset].matches('\n').count() + 1
}

fn is_ident(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// Every place `needle` appears as a whole path segment or word (not inside a longer name).
fn word_hits(text: &str, needle: &str) -> Vec<usize> {
    let mut hits = Vec::new();
    let mut from = 0;
    while let Some(i) = text[from..].find(needle).map(|i| i + from) {
        let before_ok = !text[..i].chars().next_back().is_some_and(is_ident);
        let after_ok = !text[i + needle.len()..].chars().next().is_some_and(is_ident);
        if before_ok && after_ok {
            hits.push(i);
        }
        from = i + needle.len();
    }
    hits
}

/// The UI rule, for one file's text: each violation as "line N: what".
fn ui_violations(text: &str) -> Vec<String> {
    let code = tight(&without_comments(text));
    let mut found = Vec::new();
    for needle in ["crate::db", "crate::mt5", "rusqlite", "reqwest"] {
        for at in word_hits(&code, needle) {
            found.push((at, format!("uses `{needle}`")));
        }
    }
    // `use crate::{config, db};` and its multi-line forms.
    let mut from = 0;
    while let Some(start) = code[from..].find("crate::{").map(|i| i + from) {
        let end = code[start..].find('}').map_or(code.len(), |i| start + i);
        let group = &code[start..end];
        for name in ["db", "mt5"] {
            if !word_hits(group, name).is_empty() {
                found.push((start, format!("imports `{name}` in a `crate::{{..}}` group")));
            }
        }
        from = start + 1;
    }
    for (i, _) in code.match_indices(".state") {
        let rest = code[i + ".state".len()..].trim_start();
        if rest.starts_with('.') && rest[1..].trim_start().starts_with("write") {
            found.push((i, "writes engine state directly (use an Engine method)".to_string()));
        }
    }
    found.sort();
    found.into_iter().map(|(at, what)| format!("line {}: {what}", line_of(&code, at))).collect()
}

/// The rule for the two files the compile-fail probe includes.
fn probe_file_violations(text: &str) -> Vec<String> {
    let code = tight(&without_comments(text));
    let mut found = Vec::new();
    for (n, line) in code.lines().enumerate() {
        let t = line.trim_start();
        if let Some(path) = t.strip_prefix("use ") {
            let ok = ["std::", "serde::", "crate::model::money::", "super::"].iter().any(|p| path.starts_with(p));
            if !ok {
                found.push(format!("line {}: `{}` (only std, serde, crate::model::money and super)", n + 1, t));
            }
        }
        for (i, _) in line.match_indices("crate::") {
            if !line[i..].starts_with("crate::model::money::") {
                found.push(format!("line {}: reaches `{}`", n + 1, line[i..].split_whitespace().next().unwrap_or("")));
            }
        }
    }
    found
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
    assert_eq!(ui_violations("let u = \"https://example.test\"; use crate::db;").len(), 1, "a URL's // is not a comment");
}

#[test]
fn the_probe_file_scanner_allows_only_std_serde_money_and_super() {
    assert!(probe_file_violations("use std::fmt;\nuse serde::{Deserialize, Serialize};\nuse crate::model::money::{Price};\n    use super::*;").is_empty());
    assert!(!probe_file_violations("use crate::config::AppConfig;").is_empty());
    assert_eq!(probe_file_violations("let x = crate::engine::NOW;").len(), 1);
    assert!(probe_file_violations("// use crate::db;").is_empty());
}
