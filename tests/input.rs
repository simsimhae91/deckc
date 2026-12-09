//! Input rule tests (spec/tests.md 3): one deck per rule of spec/ir.md plus the ordering deck.

mod common;

use common::*;
use serde_json::{Value, json};

const RULES: [&str; 17] = [
    "file-unreadable",
    "json-syntax",
    "schema",
    "duplicate-id",
    "font-duplicate",
    "font-unreadable",
    "font-family-mismatch",
    "font-weight-mismatch",
    "style-unknown",
    "style-incomplete",
    "font-missing",
    "text-control-char",
    "image-unreadable",
    "table-shape",
    "chart-shape",
    "chart-axis",
    "grid-placement-in-flex",
];

/// Runs `lint --json` on `tests/fixtures/input/{name}.json` and compares with `{name}.expected.json`.
fn check(name: &str) -> Value {
    let w = Work::new();
    let deck = if name == "file-unreadable" {
        // a folder in place of the deck file: open succeeds, read fails (EISDIR)
        std::fs::create_dir(w.dir().join("file-unreadable.json")).unwrap();
        "file-unreadable.json".to_string()
    } else {
        w.deck(&format!("input/{name}.json"))
    };
    let (code, mut report) = w.lint_json(&deck);
    assert_eq!(code, 3, "{name}: exit code");
    report["deckc"] = json!("{version}");
    let exp_path = root().join(format!("tests/fixtures/input/{name}.expected.json"));
    if update_expected() {
        std::fs::write(&exp_path, pretty(&report) + "\n").unwrap();
    }
    let expected = read_json(&exp_path);
    assert_eq!(report, expected, "{name}: report differs\nactual:\n{}", pretty(&report));
    report
}

#[test]
fn each_input_rule() {
    for rule in RULES {
        let r = check(rule);
        let diags = r["diagnostics"].as_array().unwrap();
        assert!(!diags.is_empty(), "{rule}: no diagnostics");
        assert!(diags.iter().all(|d| d["rule"] == rule && d["kind"] == "input" && d["severity"] == "error"), "{rule}: other rules\n{}", pretty(&r));
    }
}

#[test]
fn input_order() {
    let r = check("order");
    let got: Vec<(String, String)> = r["diagnostics"].as_array().unwrap().iter().map(|d| (d["rule"].as_str().unwrap().to_string(), d["path"].as_str().unwrap_or("").to_string())).collect();
    let want: Vec<(&str, &str)> = vec![
        ("font-duplicate", "/fonts/1"),
        ("duplicate-id", "/slides/0/children/1/id"),
        ("style-unknown", "/slides/0/children/1/style"),
        ("font-missing", "/slides/0/children/2/runs/1"),
        ("font-missing", "/slides/0/children/3/runs/0"),
        ("text-control-char", "/slides/0/children/4/text"),
        ("duplicate-id", "/slides/1/children/0/id"),
        // header cells default to weight 700, which this deck does not declare
        ("font-missing", "/slides/1/children/0/children/0/rows/0/cells/0"),
        ("font-missing", "/slides/1/children/0/children/0/rows/0/cells/1"),
        ("font-missing", "/slides/1/children/0/children/0/rows/0/cells/2"),
        ("table-shape", "/slides/1/children/0/children/0/rows/0"),
        ("table-shape", "/slides/1/children/0/children/0/headerRows"),
        ("chart-axis", "/slides/1/children/1/valueAxis"),
    ];
    let want: Vec<(String, String)> = want.into_iter().map(|(a, b)| (a.to_string(), b.to_string())).collect();
    assert_eq!(got, want);
}

/// A deck with only a semantic error (two categories, one value) is caught by the semantic
/// rule, not by `schema` (spec/tests.md 3, corpus point 1).
#[test]
fn semantic_error_is_not_schema() {
    let r = check("chart-shape");
    assert_eq!(r["diagnostics"][0]["rule"], "chart-shape");
}
