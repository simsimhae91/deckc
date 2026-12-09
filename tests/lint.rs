//! Lint rule tests (spec/tests.md 4).

mod common;

use common::*;
use serde_json::{Value, json};

const RULES: [&str; 13] = [
    "glyph-missing",
    "text-overflow-y",
    "text-overflow-x",
    "table-overflow-y",
    "chart-plot-too-small",
    "chart-value-range",
    "chart-label-overflow",
    "chart-legend-overflow",
    "out-of-bounds",
    "outside-parent",
    "overlap",
    "text-ink-outside",
    "text-tight-line",
];

fn report_validator() -> jsonschema::Validator {
    let s: Value = serde_json::from_slice(&std::fs::read(root().join("schema/lint-report.schema.json")).unwrap()).unwrap();
    jsonschema::draft202012::new(&s).unwrap()
}

fn assert_valid_report(v: &jsonschema::Validator, r: &Value, what: &str) {
    let errs: Vec<String> = v.iter_errors(r).map(|e| format!("{} at {}", e, e.instance_path)).collect();
    assert!(errs.is_empty(), "{what}: report does not match lint-report.schema.json:\n{}", errs.join("\n"));
}

/// `lint --json` of a fixture, compared with `{name}.expected.json` (order exact, numbers within 0.01).
fn check(w: &Work, rel: &str, expected: &str) -> Value {
    let deck = w.deck(rel);
    let (code, mut r) = w.lint_json(&deck);
    assert!(code == 0 || code == 1, "{rel}: exit {code}\n{}", pretty(&r));
    assert_valid_report(&report_validator(), &r, rel);
    assert_eq!(r["deckc"], env!("CARGO_PKG_VERSION"));
    r["deckc"] = json!("{version}");
    let exp = root().join("tests/fixtures").join(expected);
    if update_expected() {
        std::fs::write(&exp, pretty(&r) + "\n").unwrap();
    }
    let e = read_json(&exp);
    assert!(approx_eq(&r, &e, 0.01), "{rel}: report differs from {expected}\nactual:\n{}", pretty(&r));
    r
}

fn rules_of(r: &Value) -> Vec<String> {
    r["diagnostics"].as_array().unwrap().iter().map(|d| d["rule"].as_str().unwrap().to_string()).collect()
}

#[test]
fn each_lint_rule_and_its_boundary() {
    let w = Work::new();
    for rule in RULES {
        let r = check(&w, &format!("lint/{rule}.json"), &format!("lint/{rule}.expected.json"));
        assert!(rules_of(&r).iter().any(|x| x == rule), "{rule}: rule not reported\n{}", pretty(&r));
        let b = check(&w, &format!("lint/{rule}.boundary.json"), &format!("lint/{rule}.boundary.expected.json"));
        assert!(!rules_of(&b).iter().any(|x| x == rule), "{rule}: boundary deck reports the rule\n{}", pretty(&b));
    }
}

/// The deliberately overflowing deck: every case of spec/tests.md 4 with its coordinates.
#[test]
fn overflow_ko_en() {
    let w = Work::new();
    let r = check(&w, "overflow-ko-en.json", "overflow-ko-en.expected.json");
    let has = |rule: &str, el: &str| r["diagnostics"].as_array().unwrap().iter().any(|d| d["rule"] == rule && d["element"] == el);
    for (rule, el) in [
        ("text-overflow-y", "ko-body"),
        ("text-overflow-y", "en-body"),
        ("text-overflow-x", "en-word"),
        ("text-ink-outside", "ko-title"),
        ("overlap", "header-band"),
        ("overlap", "card-a"),
        ("out-of-bounds", "ko-photo"),
        ("outside-parent", "card-a-note"),
        ("table-overflow-y", "en-table"),
        ("text-overflow-x", "en-table"),
        ("chart-label-overflow", "en-chart-names"),
        ("chart-label-overflow", "en-chart-axis"),
    ] {
        assert!(has(rule, el), "missing {rule} on {el}");
    }
    let d = r["diagnostics"].as_array().unwrap();
    let title_ink = d.iter().find(|d| d["rule"] == "text-ink-outside" && d["element"] == "ko-title").unwrap();
    assert!(title_ink["details"]["outside"]["top"].as_f64().unwrap() > 0.01);
    let band = d.iter().find(|d| d["rule"] == "overlap" && d["element"] == "header-band").unwrap();
    assert_eq!(band["details"]["other"], "ko-title");
    let cell = d.iter().find(|d| d["rule"] == "text-overflow-x" && d["element"] == "en-table").unwrap();
    assert_eq!(cell["details"]["cell"], json!({"row": 2, "column": 1}));
    let names = d.iter().find(|d| d["element"] == "en-chart-names").unwrap();
    assert_eq!(names["details"]["check"], "width");
    let axis = d.iter().find(|d| d["element"] == "en-chart-axis").unwrap();
    assert_eq!(axis["details"]["check"], "spacing");
}

/// The human-readable lines (spec/cli.md 3.2), compared once on the overflowing deck.
#[test]
fn human_output_lines() {
    let w = Work::new();
    let deck = w.deck("overflow-ko-en.json");
    let o = w.run(&["lint", &deck]);
    assert_eq!(o.status.code(), Some(1));
    let text = String::from_utf8(o.stdout).unwrap();
    let exp = root().join("tests/fixtures/overflow-ko-en.expected.txt");
    if update_expected() {
        std::fs::write(&exp, &text).unwrap();
    }
    assert_eq!(text, std::fs::read_to_string(&exp).unwrap());
    assert!(o.stderr.is_empty());
    let last = text.lines().last().unwrap();
    assert!(last.ends_with("warning(s)") && last.contains(" error(s), "), "{last}");
    assert!(text.contains("error[text-overflow-x] slide 2 en-table r2c1: word \"Infrastructure\""), "{text}");
}
