//! Structural input check against the embedded `deck.schema.json` (spec/ir.md 6.1, spec/cli.md 4).

use crate::json::Parsed;
use crate::report::Diag;
use serde_json::json;
use std::sync::OnceLock;

/// The schema bytes, the same file as the spec's `deck.schema.json`.
pub const DECK_SCHEMA: &[u8] = include_bytes!("../schema/deck.schema.json");

fn validator() -> &'static jsonschema::Validator {
    static V: OnceLock<jsonschema::Validator> = OnceLock::new();
    V.get_or_init(|| {
        let schema: serde_json::Value = serde_json::from_slice(DECK_SCHEMA).expect("embedded schema is JSON");
        jsonschema::draft202012::new(&schema).expect("embedded schema compiles")
    })
}

struct Candidate {
    instance: String,
    schema_path: String,
    message: String,
    start: usize,
}

/// The one `schema` diagnostic for a document that fails the schema, or None when it passes.
pub fn check(doc: &Parsed) -> Option<Diag> {
    let mut all: Vec<Candidate> = validator()
        .iter_errors(&doc.value)
        .map(|e| {
            let instance = e.instance_path.to_string();
            let start = doc.starts.get(&instance).copied().unwrap_or(0);
            Candidate { instance, schema_path: e.schema_path.to_string(), message: e.to_string(), start }
        })
        .collect();
    if all.is_empty() {
        return None;
    }
    // 1. drop errors about a value that contains another error's value
    let paths: Vec<String> = all.iter().map(|c| c.instance.clone()).collect();
    all.retain(|c| !paths.iter().any(|p| p != &c.instance && p.starts_with(&format!("{}/", c.instance))));
    // 2-3. earliest value in the source, then schemaPath, then message (UTF-8 byte order)
    all.sort_by(|a, b| a.start.cmp(&b.start).then_with(|| a.schema_path.cmp(&b.schema_path)).then_with(|| a.message.cmp(&b.message)));
    let c = &all[0];
    let (line, column) = doc.line_col(c.start);
    let keyword = c.schema_path.rsplit('/').next().unwrap_or("").to_string();
    let mut d = Diag::input("schema", Some(c.instance.clone()), c.message.clone());
    d.details = json!({"location": {"line": line, "column": column}, "file": null, "keyword": keyword, "schemaPath": c.schema_path});
    Some(d)
}
