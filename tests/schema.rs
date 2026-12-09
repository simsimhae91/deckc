//! Schema corpus and single-schema tests (spec/tests.md 3 and 5 "스키마 하나").

mod common;

use common::*;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::path::PathBuf;

fn corpus(kind: &str) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = std::fs::read_dir(root().join("tests/schema").join(kind))
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|e| e == "json") && !p.to_string_lossy().ends_with(".expected.json"))
        .collect();
    v.sort();
    v
}

fn lint(w: &Work, path: &PathBuf) -> (i32, Value) {
    let name = path.file_name().unwrap().to_string_lossy().to_string();
    std::fs::copy(path, w.dir().join(&name)).unwrap();
    w.lint_json(&name)
}

fn input_diags(r: &Value) -> Vec<Value> {
    r["diagnostics"].as_array().unwrap().iter().filter(|d| d["kind"] == "input").cloned().collect()
}

#[test]
fn corpus_sizes() {
    assert!(corpus("valid").len() >= 20, "need 20+ valid decks");
    assert!(corpus("invalid").len() >= 30, "need 30+ invalid decks");
}

#[test]
fn valid_decks_have_no_input_diagnostics() {
    let w = Work::new();
    for p in corpus("valid") {
        let (code, r) = lint(&w, &p);
        assert!(code == 0 || code == 1, "{}: exit {code}\n{}", p.display(), pretty(&r));
        assert!(input_diags(&r).is_empty(), "{}: {}", p.display(), pretty(&r));
    }
}

#[test]
fn invalid_decks_give_one_schema_error() {
    let w = Work::new();
    for p in corpus("invalid") {
        let (code, r) = lint(&w, &p);
        assert_eq!(code, 3, "{}", p.display());
        let d = r["diagnostics"].as_array().unwrap();
        assert_eq!(d.len(), 1, "{}: {}", p.display(), pretty(&r));
        assert_eq!(d[0]["rule"], "schema", "{}", p.display());
        let got = json!({
            "path": d[0]["path"],
            "keyword": d[0]["details"]["keyword"],
            "schemaPath": d[0]["details"]["schemaPath"],
            "location": d[0]["details"]["location"],
        });
        let exp_path = p.with_extension("expected.json");
        if update_expected() {
            std::fs::write(&exp_path, pretty(&got) + "\n").unwrap();
        }
        assert_eq!(got, read_json(&exp_path), "{}", p.display());
    }
}

/// Byte offset of the value at each JSON Pointer, found by a small scanner written for this
/// test (independent of deckc's own).
fn starts(text: &[u8]) -> HashMap<String, usize> {
    struct S<'a> {
        t: &'a [u8],
        i: usize,
        out: HashMap<String, usize>,
    }
    impl S<'_> {
        fn ws(&mut self) {
            while self.i < self.t.len() && matches!(self.t[self.i], b' ' | b'\n' | b'\r' | b'\t') {
                self.i += 1;
            }
        }
        fn string(&mut self) -> String {
            let start = self.i;
            self.i += 1;
            while self.t[self.i] != b'"' {
                if self.t[self.i] == b'\\' {
                    self.i += 1;
                }
                self.i += 1;
            }
            self.i += 1;
            serde_json::from_slice::<String>(&self.t[start..self.i]).unwrap()
        }
        fn value(&mut self, ptr: String) {
            self.ws();
            self.out.insert(ptr.clone(), self.i);
            match self.t[self.i] {
                b'{' => {
                    self.i += 1;
                    loop {
                        self.ws();
                        if self.t[self.i] == b'}' {
                            self.i += 1;
                            break;
                        }
                        let k = self.string();
                        self.ws();
                        self.i += 1; // ':'
                        self.value(format!("{ptr}/{}", k.replace('~', "~0").replace('/', "~1")));
                        self.ws();
                        if self.t[self.i] == b',' {
                            self.i += 1;
                        }
                    }
                }
                b'[' => {
                    self.i += 1;
                    let mut n = 0;
                    loop {
                        self.ws();
                        if self.t[self.i] == b']' {
                            self.i += 1;
                            break;
                        }
                        self.value(format!("{ptr}/{n}"));
                        n += 1;
                        self.ws();
                        if self.t[self.i] == b',' {
                            self.i += 1;
                        }
                    }
                }
                b'"' => {
                    self.string();
                }
                _ => {
                    while self.i < self.t.len() && !matches!(self.t[self.i], b',' | b'}' | b']' | b' ' | b'\n' | b'\r' | b'\t') {
                        self.i += 1;
                    }
                }
            }
        }
    }
    let mut s = S { t: text, i: 0, out: HashMap::new() };
    s.value(String::new());
    s.out
}

/// Behaviour test: a validator compiled by this test from `deckc schema` output agrees with
/// `deckc lint --json` on every corpus deck, including which error spec/ir.md 6.1 picks.
#[test]
fn deckc_schema_output_is_the_check() {
    let w = Work::new();
    let out = w.run(&["schema"]);
    assert!(out.status.success());
    let schema: Value = serde_json::from_slice(&out.stdout).unwrap();
    let v = jsonschema::draft202012::new(&schema).unwrap();
    for p in corpus("valid").into_iter().chain(corpus("invalid")) {
        let text = std::fs::read(&p).unwrap();
        let doc: Value = serde_json::from_slice(&text).unwrap();
        let errs: Vec<(String, String, String)> = v.iter_errors(&doc).map(|e| (e.instance_path.to_string(), e.schema_path.to_string(), e.to_string())).collect();
        let (_, r) = lint(&w, &p);
        let schema_diag = input_diags(&r).into_iter().find(|d| d["rule"] == "schema");
        assert_eq!(errs.is_empty(), schema_diag.is_none(), "{}", p.display());
        if let Some(d) = schema_diag {
            let at = starts(&text);
            let paths: Vec<String> = errs.iter().map(|e| e.0.clone()).collect();
            let mut kept: Vec<&(String, String, String)> = errs.iter().filter(|e| !paths.iter().any(|q| q != &e.0 && q.starts_with(&format!("{}/", e.0)))).collect();
            kept.sort_by(|a, b| at[&a.0].cmp(&at[&b.0]).then_with(|| a.1.cmp(&b.1)).then_with(|| a.2.cmp(&b.2)));
            let pick = kept[0];
            assert_eq!((d["path"].as_str().unwrap(), d["details"]["schemaPath"].as_str().unwrap(), d["message"].as_str().unwrap()), (pick.0.as_str(), pick.1.as_str(), pick.2.as_str()), "{}", p.display());
        }
    }
}

/// `deckc schema`, `schema/deck.schema.json` and the spec's file are the same bytes; so are
/// the two lint-report schemas.
#[test]
fn schema_files_are_the_same_bytes() {
    let w = Work::new();
    let out = w.run(&["schema"]);
    let repo = std::fs::read(root().join("schema/deck.schema.json")).unwrap();
    let spec = std::fs::read(root().join(".sz/spec/deck.schema.json")).expect("spec deck.schema.json");
    assert_eq!(out.stdout, repo);
    assert_eq!(repo, spec);
    let a = std::fs::read(root().join("schema/lint-report.schema.json")).unwrap();
    let b = std::fs::read(root().join(".sz/spec/lint-report.schema.json")).expect("spec lint-report.schema.json");
    assert_eq!(a, b);
}

/// Code-shape test (spec/tests.md 5): one `include_bytes!` of the schema (the constant
/// `DECK_SCHEMA`), one jsonschema constructor in the whole source taking
/// `serde_json::from_slice(DECK_SCHEMA)`, and `deckc schema` writing `DECK_SCHEMA`.
#[test]
fn one_schema_in_the_source() {
    let mut src = String::new();
    for e in std::fs::read_dir(root().join("src")).unwrap() {
        let p = e.unwrap().path();
        if p.extension().is_some_and(|x| x == "rs") {
            src.push_str(&std::fs::read_to_string(&p).unwrap());
            src.push('\n');
        }
    }
    let includes: Vec<&str> = src.lines().filter(|l| l.contains("include_bytes!") && l.contains("deck.schema.json")).collect();
    assert_eq!(includes, vec![r#"pub const DECK_SCHEMA: &[u8] = include_bytes!("../schema/deck.schema.json");"#]);
    // constructor calls: jsonschema::{validator_for, options, draftNN::new, Validator::new, ...}
    let is_ctor = |l: &str| {
        l.match_indices("jsonschema::").any(|(i, _)| {
            let rest = &l[i + "jsonschema::".len()..];
            ["validator_for(", "options(", "Validator::new(", "Validator::options("].iter().any(|c| rest.starts_with(c)) || (rest.starts_with("draft") && rest.split_once("::").is_some_and(|(_, r)| r.starts_with("new(") || r.starts_with("options(")))
        })
    };
    let ctors: Vec<&str> = src.lines().filter(|l| is_ctor(l)).collect();
    assert_eq!(ctors.len(), 1, "{ctors:?}");
    assert!(ctors[0].contains("jsonschema::draft202012::new(&schema)"), "{ctors:?}");
    assert!(src.contains("let schema: serde_json::Value = serde_json::from_slice(DECK_SCHEMA)"));
    assert!(src.contains("Cmd::Schema => stdout(schema::DECK_SCHEMA)"));
}
