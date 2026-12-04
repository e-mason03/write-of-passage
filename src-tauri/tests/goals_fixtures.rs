//! Goal fixtures in tests/fixtures/goals (Phase 4 spec §8). Each case has one
//! or more `<device>.jsonl` logs and a `case.json`:
//!
//! ```jsonc
//! { "today": "2026-11-27", "rules": { … },     // rules are optional
//!   "expect": { "writing_streak": 3, "goals": { "<id>": { "progress": 450, … } },
//!               "goal_ids": ["…"] } }          // the exact set of goals, if given
//! ```
//!
//! Only the fields given are compared; numbers within 1e-6.

use serde_json::{Value, json};
use std::fs;
use std::path::{Path, PathBuf};
use wop_lib::goals::eval::{self, Rules};
use wop_lib::goals::{periods, stats};
use wop_lib::storage::index::Index;

fn cases() -> Vec<PathBuf> {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../tests/fixtures/goals");
    let mut dirs: Vec<PathBuf> = fs::read_dir(root)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.is_dir())
        .collect();
    dirs.sort();
    dirs
}

fn rules(v: Option<&Value>) -> Rules {
    let mut r = Rules::default();
    let Some(v) = v else { return r };
    if let Some(w) = v.get("week_start").and_then(Value::as_str) {
        r.week_start = periods::parse_weekday(w).expect("a weekday");
    }
    if let Some(b) = v.get("count_external_edits").and_then(Value::as_bool) {
        r.count_external_edits = b;
    }
    if let Some(b) = v.get("count_drafts").and_then(Value::as_bool) {
        r.count_drafts = b;
    }
    if let Some(n) = v.get("words_per_page").and_then(Value::as_u64) {
        r.words_per_page = n as u32;
    }
    if let Some(n) = v.get("daily_streak_threshold").and_then(Value::as_u64) {
        r.daily_streak_threshold = n as u32;
    }
    r
}

/// Differences between `expected` and the matching parts of `got`.
fn compare(path: &str, expected: &Value, got: &Value, out: &mut Vec<String>) {
    match (expected, got) {
        (Value::Object(e), Value::Object(g)) => {
            for (k, ev) in e {
                match g.get(k) {
                    Some(gv) => compare(&format!("{path}.{k}"), ev, gv, out),
                    None => out.push(format!("{path}.{k}: missing")),
                }
            }
        }
        (Value::Array(e), Value::Array(g)) => {
            if e.len() != g.len() {
                out.push(format!("{path}: {} items, expected {}", g.len(), e.len()));
                return;
            }
            for (i, (ev, gv)) in e.iter().zip(g).enumerate() {
                compare(&format!("{path}[{i}]"), ev, gv, out);
            }
        }
        (Value::Number(e), Value::Number(g)) => {
            let (e, g) = (e.as_f64().unwrap(), g.as_f64().unwrap());
            if (e - g).abs() > 1e-6 {
                out.push(format!("{path}: got {g}, expected {e}"));
            }
        }
        (e, g) if e != g => out.push(format!("{path}: got {g}, expected {e}")),
        _ => {}
    }
}

fn run(dir: &Path) -> Vec<String> {
    let case: Value = serde_json::from_slice(&fs::read(dir.join("case.json")).unwrap()).unwrap();
    let lib = tempfile::tempdir().unwrap();
    let logs = wop_lib::goals::log::dir(lib.path());
    fs::create_dir_all(&logs).unwrap();
    for e in fs::read_dir(dir).unwrap() {
        let p = e.unwrap().path();
        if p.extension().is_some_and(|x| x == "jsonl") {
            fs::copy(&p, logs.join(p.file_name().unwrap())).unwrap();
        }
    }
    let mut conn = Index::memory_connection();
    stats::catch_up(&mut conn, lib.path()).unwrap();
    let today = case["today"].as_str().unwrap().parse().unwrap();
    let r = rules(case.get("rules"));
    let goals = stats::goals(&conn).unwrap();
    let status = eval::status(&conn, &goals, &r, today, &[]).unwrap();

    let mut got = serde_json::to_value(&status).unwrap();
    let by_id: serde_json::Map<String, Value> = status
        .goals
        .iter()
        .map(|g| (g.goal.id.clone(), serde_json::to_value(g).unwrap()))
        .collect();
    let ids: Vec<&String> = by_id.keys().collect();
    got["goal_ids"] = json!(ids);
    got["goals"] = Value::Object(by_id);

    // A replay must give the same result as reading the logs as they grew.
    let mut again = Index::memory_connection();
    stats::rebuild(&mut again, lib.path()).unwrap();
    let replayed = eval::status(&again, &stats::goals(&again).unwrap(), &r, today, &[]).unwrap();

    let mut out = Vec::new();
    if replayed != status {
        out.push("a rebuild gave different results".into());
    }
    compare("", &case["expect"], &got, &mut out);
    out
}

#[test]
fn goal_fixtures() {
    let dirs = cases();
    assert!(dirs.len() >= 10, "the fixture suite has gone missing");
    let mut failures = Vec::new();
    for dir in dirs {
        let name = dir.file_name().unwrap().to_string_lossy().into_owned();
        for problem in run(&dir) {
            failures.push(format!("{name}{problem}"));
        }
    }
    assert!(failures.is_empty(), "\n{}", failures.join("\n"));
}
