//! Diagnostics and their two output forms (spec/cli.md 3, spec/lint.md 6).

use serde_json::{Value, json};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Input,
    Lint,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Severity {
    Error,
    Warning,
}

/// A rectangle in slide points.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    pub fn new(x: f32, y: f32, w: f32, h: f32) -> Rect {
        Rect { x, y, w, h }
    }
    pub fn right(&self) -> f32 {
        self.x + self.w
    }
    pub fn bottom(&self) -> f32 {
        self.y + self.h
    }
    pub fn union(&self, o: &Rect) -> Rect {
        let x = self.x.min(o.x);
        let y = self.y.min(o.y);
        Rect::new(x, y, self.right().max(o.right()) - x, self.bottom().max(o.bottom()) - y)
    }
    /// Grows every side by `d`.
    pub fn grow(&self, d: f32) -> Rect {
        Rect::new(self.x - d, self.y - d, self.w + 2.0 * d, self.h + 2.0 * d)
    }
    pub fn to_json(&self) -> Value {
        json!({"x": r2(self.x), "y": r2(self.y), "w": r2(self.w), "h": r2(self.h)})
    }
}

/// Rounds a length to two decimals, 0.005 away from zero (spec/lint.md 1).
pub fn r2(v: f32) -> f64 {
    let r = (v as f64 * 100.0).round() / 100.0;
    if r == 0.0 { 0.0 } else { r }
}

/// A length as written in messages: two decimals.
pub fn pt(v: f32) -> String {
    format!("{:.2}", r2(v))
}

#[derive(Clone, Debug)]
pub struct Diag {
    pub rule: &'static str,
    pub kind: Kind,
    pub severity: Severity,
    pub slide: Option<usize>,
    pub element: Option<String>,
    pub path: Option<String>,
    pub frame: Option<Rect>,
    pub message: String,
    pub details: Value,
}

/// Replaces U+000A and U+000D with a space in strings put into messages (spec/lint.md 6).
pub fn one_line(s: &str) -> String {
    s.replace(['\n', '\r'], " ")
}

impl Diag {
    pub fn input(rule: &'static str, path: Option<String>, message: String) -> Diag {
        Diag {
            rule,
            kind: Kind::Input,
            severity: Severity::Error,
            slide: None,
            element: None,
            path,
            frame: None,
            message: one_line(&message),
            details: json!({"location": null, "file": null, "keyword": null, "schemaPath": null}),
        }
    }

    pub fn to_json(&self) -> Value {
        json!({
            "rule": self.rule,
            "kind": match self.kind { Kind::Input => "input", Kind::Lint => "lint" },
            "severity": match self.severity { Severity::Error => "error", Severity::Warning => "warning" },
            "slide": self.slide,
            "element": self.element,
            "path": self.path,
            "frame": self.frame.map(|f| f.to_json()),
            "message": self.message,
            "details": self.details,
        })
    }

    /// `{severity}[{rule}] slide {slide} {element}: {message}` (spec/cli.md 3.2).
    pub fn human(&self) -> String {
        let sev = match self.severity {
            Severity::Error => "error",
            Severity::Warning => "warning",
        };
        let mut s = format!("{sev}[{}]", self.rule);
        if let Some(n) = self.slide {
            s.push_str(&format!(" slide {n}"));
        }
        if let Some(e) = &self.element {
            s.push(' ');
            s.push_str(e);
            if let Some(c) = self.details.get("cell").filter(|c| c.is_object()) {
                s.push_str(&format!(" r{}c{}", c["row"], c["column"]));
            }
        }
        s.push_str(": ");
        s.push_str(&self.message);
        s
    }
}

pub fn counts(diags: &[Diag]) -> (usize, usize) {
    let e = diags.iter().filter(|d| d.severity == Severity::Error).count();
    (e, diags.len() - e)
}

pub fn summary_line(diags: &[Diag]) -> String {
    let (e, w) = counts(diags);
    format!("{e} error(s), {w} warning(s)")
}

/// The `lint --json` document (spec/lint-report.schema.json).
pub fn json_report(deck_arg: &str, diags: &[Diag]) -> Value {
    let (e, w) = counts(diags);
    json!({
        "version": 1,
        "deckc": env!("CARGO_PKG_VERSION"),
        "deck": deck_arg,
        "ok": e == 0,
        "errors": e,
        "warnings": w,
        "diagnostics": diags.iter().map(Diag::to_json).collect::<Vec<_>>(),
    })
}
