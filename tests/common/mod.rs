//! Shared test helpers: a temporary folder with the deck, `fonts/` links and `assets/`
//! (spec/tests.md 1), and running the built `deckc`.
#![allow(dead_code)]

use serde_json::Value;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

pub const FONTS: [&str; 4] = ["Pretendard-Regular.otf", "Pretendard-Bold.otf", "NotoSansKR-Regular.ttf", "NotoSansKR-Bold.ttf"];

pub fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

pub fn deckc() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_deckc"))
}

/// Where the test fonts are: `$DECKC_TEST_FONTS`, or `$HOME/Library/Fonts`.
pub fn font_dir() -> PathBuf {
    match std::env::var_os("DECKC_TEST_FONTS") {
        Some(d) => PathBuf::from(d),
        None => PathBuf::from(std::env::var_os("HOME").expect("HOME")).join("Library/Fonts"),
    }
}

/// A temporary working folder: `fonts/` links to [`font_dir`], `assets/` copies of
/// `tests/assets`, and any decks copied in with [`Work::deck`].
pub struct Work {
    pub tmp: tempfile::TempDir,
}

impl Work {
    pub fn new() -> Work {
        let tmp = tempfile::tempdir().expect("temp dir");
        let src = font_dir();
        let fonts = tmp.path().join("fonts");
        std::fs::create_dir(&fonts).unwrap();
        let missing: Vec<&str> = FONTS.iter().copied().filter(|f| !src.join(f).exists()).collect();
        assert!(missing.is_empty(), "missing fonts in {}: {}", src.display(), missing.join(", "));
        for f in FONTS {
            std::os::unix::fs::symlink(src.join(f), fonts.join(f)).unwrap();
        }
        let assets = tmp.path().join("assets");
        std::fs::create_dir(&assets).unwrap();
        for e in std::fs::read_dir(root().join("tests/assets")).unwrap() {
            let e = e.unwrap();
            std::fs::copy(e.path(), assets.join(e.file_name())).unwrap();
        }
        Work { tmp }
    }

    pub fn dir(&self) -> &Path {
        self.tmp.path()
    }

    /// Copies a deck from `tests/fixtures/{rel}` into the folder and returns its file name.
    pub fn deck(&self, rel: &str) -> String {
        let src = root().join("tests/fixtures").join(rel);
        let name = src.file_name().unwrap().to_string_lossy().to_string();
        std::fs::copy(&src, self.dir().join(&name)).unwrap_or_else(|e| panic!("copy {}: {e}", src.display()));
        name
    }

    pub fn write(&self, name: &str, text: &str) -> String {
        std::fs::write(self.dir().join(name), text).unwrap();
        name.to_string()
    }

    pub fn run(&self, args: &[&str]) -> Output {
        Command::new(deckc()).args(args).current_dir(self.dir()).output().expect("run deckc")
    }

    pub fn run_stdin(&self, args: &[&str], input: &[u8]) -> Output {
        use std::io::Write;
        let mut c = Command::new(deckc()).args(args).current_dir(self.dir()).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap();
        c.stdin.take().unwrap().write_all(input).unwrap();
        c.wait_with_output().unwrap()
    }

    /// `lint --json` report with the folder path replaced by `{dir}`.
    pub fn lint_json(&self, deck: &str) -> (i32, Value) {
        let o = self.run(&["lint", deck, "--json"]);
        let text = String::from_utf8(o.stdout).unwrap();
        let text = self.strip_dir(&text);
        (o.status.code().unwrap_or(-1), serde_json::from_str(&text).unwrap_or_else(|e| panic!("bad report: {e}\n{text}")))
    }

    /// Replaces the folder path (both its given and canonical forms) by `{dir}`.
    pub fn strip_dir(&self, s: &str) -> String {
        let a = self.dir().to_string_lossy().to_string();
        let b = std::fs::canonicalize(self.dir()).unwrap().to_string_lossy().to_string();
        let mut out = s.replace(&b, "{dir}");
        if a != b {
            out = out.replace(&a, "{dir}");
        }
        out
    }
}

pub fn read_json(p: &Path) -> Value {
    serde_json::from_slice(&std::fs::read(p).unwrap_or_else(|e| panic!("read {}: {e}", p.display()))).unwrap_or_else(|e| panic!("parse {}: {e}", p.display()))
}

/// Pretty JSON for diffs in assertion messages.
pub fn pretty(v: &Value) -> String {
    serde_json::to_string_pretty(v).unwrap()
}

/// Numbers equal within `tol`, everything else exactly.
pub fn approx_eq(a: &Value, b: &Value, tol: f64) -> bool {
    match (a, b) {
        (Value::Number(x), Value::Number(y)) => (x.as_f64().unwrap() - y.as_f64().unwrap()).abs() <= tol,
        (Value::Array(x), Value::Array(y)) => x.len() == y.len() && x.iter().zip(y).all(|(p, q)| approx_eq(p, q, tol)),
        (Value::Object(x), Value::Object(y)) => x.len() == y.len() && x.iter().all(|(k, v)| y.get(k).is_some_and(|w| approx_eq(v, w, tol))),
        _ => a == b,
    }
}

/// The `UPDATE_EXPECTED=1` switch rewrites expected files from actual output (for review in git).
pub fn update_expected() -> bool {
    std::env::var("UPDATE_EXPECTED").is_ok_and(|v| v == "1")
}
