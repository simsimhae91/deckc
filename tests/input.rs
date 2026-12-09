//! Input rule tests (spec/tests.md 3): one deck per rule of spec/ir.md plus the ordering deck.

mod common;

use common::*;
use serde_json::{Value, json};
use std::process::Command;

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

/// A font declared without `file` uses the copy built into deckc: a deck in an otherwise empty
/// folder lints, builds and previews, and the faces measure like the font files.
#[test]
fn builtin_fonts() {
    let dir = tempfile::tempdir().unwrap();
    let deck = r##"{"version": 1,
      "fonts": [{"family": "Pretendard", "weight": 400}, {"family": "Pretendard", "weight": 700}],
      "textStyles": {"title": {"font": "Pretendard", "size": 40, "weight": 700}, "body": {"font": "Pretendard", "size": 20}},
      "slides": [{"padding": 56, "gap": 16, "children": [
        {"type": "text", "style": "title", "text": "첫 덱 First deck"},
        {"type": "text", "style": "body", "text": "폰트 파일 없이 내장 Pretendard 로 만든 슬라이드입니다."}]}]}"##;
    std::fs::write(dir.path().join("deck.json"), deck).unwrap();
    let run = |args: &[&str]| Command::new(deckc()).args(args).current_dir(dir.path()).output().unwrap();
    let o = run(&["build", "deck.json", "--out", "deck.pptx"]);
    assert_eq!(o.status.code(), Some(0), "{}", String::from_utf8_lossy(&o.stderr));
    assert!(dir.path().join("deck.pptx").is_file());
    let o = run(&["preview", "deck.json", "--out-dir", "png"]);
    assert_eq!(o.status.code(), Some(0), "{}", String::from_utf8_lossy(&o.stderr));
    assert!(dir.path().join("png/slide-1.png").is_file());

    // the same deck with the repository's font files gives the same report and the same slide XML
    let w = Work::new();
    let builtin = r#"[{"family": "Pretendard", "weight": 400}, {"family": "Pretendard", "weight": 700}]"#;
    let files = r#"[{"family": "Pretendard", "weight": 400, "file": "files/Pretendard-Regular.otf"}, {"family": "Pretendard", "weight": 700, "file": "files/Pretendard-Bold.otf"}]"#;
    assert!(deck.contains(builtin));
    let with_files = deck.replace(builtin, files);
    std::os::unix::fs::symlink(root().join("fonts"), w.dir().join("files")).unwrap();
    w.write("a.json", deck);
    w.write("b.json", &with_files);
    assert_eq!(w.lint_json("a.json").1["diagnostics"], w.lint_json("b.json").1["diagnostics"]);
    for (d, out) in [("a.json", "a.pptx"), ("b.json", "b.pptx")] {
        assert_eq!(w.run(&["build", d, "--out", out]).status.code(), Some(0));
    }
    let slide = |p: &str| {
        let mut z = zip::ZipArchive::new(std::fs::File::open(w.dir().join(p)).unwrap()).unwrap();
        let mut s = String::new();
        std::io::Read::read_to_string(&mut z.by_name("ppt/slides/slide1.xml").unwrap(), &mut s).unwrap();
        s
    };
    assert_eq!(slide("a.pptx"), slide("b.pptx"));
}

/// A font without `file` that is not built in is `font-unreadable` at the declaration.
#[test]
fn builtin_font_unknown() {
    let w = Work::new();
    w.write("deck.json", r#"{"version": 1, "fonts": [{"family": "Inter", "weight": 400}], "slides": [{}]}"#);
    let (code, r) = w.lint_json("deck.json");
    assert_eq!(code, 3);
    let d = &r["diagnostics"][0];
    assert_eq!((d["rule"].as_str(), d["path"].as_str()), (Some("font-unreadable"), Some("/fonts/0")), "{}", pretty(&r));
    assert_eq!(d["message"], r#"font "Inter" weight 400 has no file and is not built in (built-in: "Pretendard" 400, "Pretendard" 700)"#);
}
