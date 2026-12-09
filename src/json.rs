//! Reading the deck JSON: syntax errors, duplicate keys and source positions of values
//! (spec/ir.md 6 steps 2 and 6.1).

use serde_json::Value;
use std::collections::{HashMap, HashSet};

/// A syntax problem: serde_json's message and 1-based line/column (columns count bytes).
#[derive(Debug)]
pub struct SyntaxError {
    pub message: String,
    pub line: usize,
    pub column: usize,
}

/// Parsed document plus the byte offset where every value starts, keyed by JSON Pointer.
pub struct Parsed {
    pub value: Value,
    pub starts: HashMap<String, usize>,
    pub text: Vec<u8>,
}

impl Parsed {
    /// (line, column) of a byte offset, both from 1; the column counts bytes on that line.
    pub fn line_col(&self, offset: usize) -> (usize, usize) {
        line_col(&self.text, offset)
    }
}

pub fn line_col(text: &[u8], offset: usize) -> (usize, usize) {
    let before = &text[..offset.min(text.len())];
    let line = before.iter().filter(|&&b| b == b'\n').count() + 1;
    let col = before.len() - before.iter().rposition(|&b| b == b'\n').map_or(0, |p| p + 1) + 1;
    (line, col)
}

pub fn escape_pointer_token(s: &str) -> String {
    s.replace('~', "~0").replace('/', "~1")
}

pub fn parse(text: Vec<u8>) -> Result<Parsed, SyntaxError> {
    // serde_json gives the first syntax error (its default recursion limit is 128 levels).
    let serde = serde_json::from_slice::<Value>(&text);
    let limit = match &serde {
        Ok(_) => text.len(),
        Err(e) => offset_of(&text, e.line(), e.column()),
    };
    // Duplicate keys found before that point come first: reading stops at the first problem.
    let mut scan = Scanner { t: &text, i: 0, starts: HashMap::new(), limit, dup: None };
    let _ = scan.value(String::new());
    if let Some((key, at)) = scan.dup {
        let (line, column) = line_col(&text, at);
        return Err(SyntaxError { message: format!("duplicate key \"{key}\""), line, column });
    }
    match serde {
        Ok(value) => {
            let starts = scan.starts;
            Ok(Parsed { value, starts, text })
        }
        Err(e) => {
            let msg = e.to_string();
            Err(SyntaxError { message: msg, line: e.line(), column: e.column() })
        }
    }
}

/// Byte offset of serde_json's (line, column); serde_json counts columns in bytes.
fn offset_of(text: &[u8], line: usize, column: usize) -> usize {
    let mut l = 1;
    let mut i = 0;
    while l < line && i < text.len() {
        if text[i] == b'\n' {
            l += 1;
        }
        i += 1;
    }
    (i + column.saturating_sub(1)).min(text.len())
}

/// A tolerant scanner over (possibly invalid) JSON that records value starts and the first
/// duplicate key whose opening quote lies before `limit`. It never reports syntax errors itself.
struct Scanner<'a> {
    t: &'a [u8],
    i: usize,
    starts: HashMap<String, usize>,
    limit: usize,
    dup: Option<(String, usize)>,
}

impl Scanner<'_> {
    fn ws(&mut self) {
        while self.i < self.t.len() && matches!(self.t[self.i], b' ' | b'\t' | b'\n' | b'\r') {
            self.i += 1;
        }
    }
    fn stop(&self) -> bool {
        self.dup.is_some() || self.i >= self.t.len() || self.i >= self.limit
    }
    /// Returns the end offset of a string starting at `self.i` (on the opening quote).
    fn string_end(&self) -> Option<usize> {
        let mut j = self.i + 1;
        while j < self.t.len() {
            match self.t[j] {
                b'\\' => j += 2,
                b'"' => return Some(j + 1),
                _ => j += 1,
            }
        }
        None
    }
    fn value(&mut self, ptr: String) -> Option<()> {
        self.ws();
        if self.stop() {
            return None;
        }
        self.starts.insert(ptr.clone(), self.i);
        match self.t[self.i] {
            b'{' => {
                self.i += 1;
                let mut seen = HashSet::new();
                loop {
                    self.ws();
                    if self.stop() {
                        return None;
                    }
                    match self.t[self.i] {
                        b'}' => {
                            self.i += 1;
                            return Some(());
                        }
                        b',' => {
                            self.i += 1;
                            continue;
                        }
                        b'"' => {
                            let at = self.i;
                            let end = self.string_end()?;
                            if end > self.limit {
                                return None;
                            }
                            let key: String = serde_json::from_slice(&self.t[at..end]).ok()?;
                            if !seen.insert(key.clone()) {
                                self.dup = Some((key, at));
                                return None;
                            }
                            self.i = end;
                            self.ws();
                            if self.stop() || self.t[self.i] != b':' {
                                return None;
                            }
                            self.i += 1;
                            self.value(format!("{ptr}/{}", escape_pointer_token(&key)))?;
                        }
                        _ => return None,
                    }
                }
            }
            b'[' => {
                self.i += 1;
                let mut n = 0usize;
                loop {
                    self.ws();
                    if self.stop() {
                        return None;
                    }
                    match self.t[self.i] {
                        b']' => {
                            self.i += 1;
                            return Some(());
                        }
                        b',' => {
                            self.i += 1;
                        }
                        _ => {
                            self.value(format!("{ptr}/{n}"))?;
                            n += 1;
                        }
                    }
                }
            }
            b'"' => {
                self.i = self.string_end()?;
                Some(())
            }
            _ => {
                while self.i < self.t.len() && !matches!(self.t[self.i], b',' | b'}' | b']' | b' ' | b'\t' | b'\n' | b'\r') {
                    self.i += 1;
                }
                Some(())
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn duplicate_key_points_at_second_key() {
        let e = parse(b"{\"a\": 1,\n  \"a\": 2}".to_vec()).err().unwrap();
        assert_eq!(e.message, "duplicate key \"a\"");
        assert_eq!((e.line, e.column), (2, 3));
    }

    #[test]
    fn syntax_error_before_duplicate_wins() {
        let e = parse(b"{\"a\": ,\n \"a\": 2}".to_vec()).err().unwrap();
        assert!(e.message.starts_with("expected value"), "{}", e.message);
    }

    #[test]
    fn duplicate_before_syntax_error_wins() {
        let e = parse(b"{\"a\": 1, \"a\": 2, \"b\": }".to_vec()).err().unwrap();
        assert_eq!(e.message, "duplicate key \"a\"");
    }

    #[test]
    fn starts_by_pointer() {
        let p = parse(b"{\"a/b\": [1, {\"c\": \"x\"}]}".to_vec()).unwrap();
        assert_eq!(p.starts["/a~1b/1/c"], 18);
        assert_eq!(p.line_col(18), (1, 19));
    }

    #[test]
    fn recursion_limit_is_a_syntax_error() {
        let deep = "[".repeat(200) + &"]".repeat(200);
        let e = parse(deep.into_bytes()).err().unwrap();
        assert!(e.message.contains("recursion limit exceeded"), "{}", e.message);
    }
}
