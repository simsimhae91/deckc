//! Input reading and checks (spec/ir.md 2–6): file → JSON → schema → typed deck → semantic
//! checks in the order of spec/ir.md 6.2.

use crate::chart;
use crate::fonts::{self, Fonts};
use crate::image::{self, Image};
use crate::ir::{self, Cell, Deck, Node};
use crate::json::{self, Parsed};
use crate::report::Diag;
use crate::schema;
use crate::values;
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
use std::path::{Component, Path, PathBuf};

/// normalized image path → decoded image
pub type Images = HashMap<PathBuf, Image>;

/// A deck that passed every input check, with its fonts and images loaded.
pub struct Input {
    pub deck: Deck,
    pub fonts: Fonts,
    pub images: Images,
    pub base: PathBuf,
}

/// The lexical normalized path (spec/ir.md 1): joined to the base folder, `.` removed, `..`
/// removed with the piece before it; symbolic links are not followed.
pub fn normalize(base: &Path, p: &str) -> PathBuf {
    let joined = base.join(p);
    let mut out = PathBuf::new();
    for c in joined.components() {
        match c {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
}

fn base_dir(deck_arg: &str) -> PathBuf {
    let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("/"));
    if deck_arg == "-" {
        return cwd;
    }
    let p = Path::new(deck_arg);
    let dir = p.parent().map(Path::to_path_buf).unwrap_or_default();
    if dir.is_absolute() { dir } else { cwd.join(dir) }
}

fn codepoint(c: char) -> String {
    format!("U+{:04X}", c as u32)
}

/// Bidi classes that are not allowed: right-to-left letters and direction controls (spec/ir.md 1).
fn bad_bidi(c: char) -> bool {
    use unicode_bidi::BidiClass::*;
    matches!(unicode_bidi::bidi_class(c), R | AL | LRE | RLE | LRO | RLO | PDF | LRI | RLI | FSI | PDI)
}

#[derive(Clone, Copy)]
enum Strs {
    /// text boxes and cells: U+000A allowed
    Text,
    /// chart names: no U+000A
    Chart,
    /// alt and family: no U+000A, U+2060 and bidi allowed
    Plain,
}

/// The first forbidden character of a string (spec/ir.md 3.9).
fn bad_char(s: &str, k: Strs) -> Option<char> {
    s.chars().find(|&c| {
        let ctrl = (c as u32) < 0x20;
        match k {
            Strs::Text => (ctrl && c != '\n') || c == '\u{2060}' || c == '\u{FFFE}' || c == '\u{FFFF}' || bad_bidi(c),
            Strs::Chart => ctrl || c == '\u{2060}' || c == '\u{FFFE}' || c == '\u{FFFF}' || bad_bidi(c),
            Strs::Plain => ctrl || c == '\u{FFFE}' || c == '\u{FFFF}',
        }
    })
}

fn name_ok(s: &str) -> bool {
    let b = s.as_bytes();
    !b.is_empty() && b.len() <= 64 && b[0].is_ascii_alphanumeric() && b[1..].iter().all(|c| c.is_ascii_alphanumeric() || matches!(c, b'.' | b'_' | b'-'))
}

/// (slide number, element id) of the nearest node holding a JSON Pointer (spec/cli.md 3.1).
pub fn locate(root: &Value, ptr: &str) -> (Option<usize>, Option<String>) {
    let toks: Vec<String> = ptr.split('/').skip(1).map(|t| t.replace("~1", "/").replace("~0", "~")).collect();
    if toks.len() < 2 || toks[0] != "slides" {
        return (None, None);
    }
    let Ok(si) = toks[1].parse::<usize>() else { return (None, None) };
    let Some(mut node) = root.get("slides").and_then(|s| s.get(si)) else { return (None, None) };
    let mut path: Vec<usize> = Vec::new();
    let mut best = node;
    let mut best_path = path.clone();
    let mut k = 2;
    while k + 1 < toks.len() && toks[k] == "children" {
        let Ok(ci) = toks[k + 1].parse::<usize>() else { break };
        let Some(child) = node.get("children").and_then(|c| c.get(ci)) else { break };
        node = child;
        path.push(ci);
        best = node;
        best_path = path.clone();
        k += 2;
    }
    let id = match best.get("id").and_then(Value::as_str) {
        Some(s) if name_ok(s) => s.to_string(),
        _ => ir::auto_id(si + 1, &best_path),
    };
    (Some(si + 1), Some(id))
}

/// Reads the deck. Ok = valid input; Err = the input diagnostics (exit code 3).
pub fn read(deck_arg: &str) -> Result<Input, Vec<Diag>> {
    let bytes = if deck_arg == "-" {
        let mut b = Vec::new();
        match std::io::Read::read_to_end(&mut std::io::stdin(), &mut b) {
            Ok(_) => Ok(b),
            Err(e) => Err(e),
        }
    } else {
        std::fs::read(deck_arg)
    };
    let bytes = match bytes {
        Ok(b) => b,
        Err(e) => {
            let name = if deck_arg == "-" { "<stdin>" } else { deck_arg };
            return Err(vec![Diag::input("file-unreadable", None, format!("cannot read {name}: {e}"))]);
        }
    };
    let parsed = match json::parse(bytes) {
        Ok(p) => p,
        Err(e) => {
            let mut d = Diag::input("json-syntax", None, e.message);
            d.details["location"] = json!({"line": e.line, "column": e.column});
            return Err(vec![d]);
        }
    };
    if let Some(mut d) = schema::check(&parsed) {
        let (slide, el) = locate(&parsed.value, d.path.as_deref().unwrap_or(""));
        d.slide = slide;
        d.element = el;
        return Err(vec![d]);
    }
    let deck = match ir::from_value(&parsed.value) {
        Ok(d) => d,
        Err(e) => {
            let mut d = Diag::input("schema", None, format!("internal: {e}"));
            d.details = json!({"location": null, "file": null, "keyword": null, "schemaPath": null});
            return Err(vec![d]);
        }
    };
    semantic(deck, &parsed, base_dir(deck_arg))
}

struct Ctx<'a> {
    deck: &'a Deck,
    parsed: &'a Parsed,
    base: PathBuf,
    diags: Vec<Diag>,
    /// declared (family, weight) pairs (non-duplicate entries)
    declared: HashSet<(String, i64)>,
    seen_ids: HashSet<String>,
    images: HashMap<PathBuf, Result<Image, String>>,
    /// each image file as written (joined to the base folder): why it cannot be read, if it cannot
    opened: HashMap<PathBuf, Option<String>>,
}

impl Ctx<'_> {
    fn push(&mut self, rule: &'static str, path: String, message: String, file: Option<&Path>) {
        let (slide, el) = locate(&self.parsed.value, &path);
        let mut d = Diag::input(rule, Some(path), message);
        d.slide = slide;
        d.element = el;
        if let Some(f) = file {
            d.details["file"] = json!(f.to_string_lossy());
        }
        self.diags.push(d);
    }
}

fn semantic(deck: Deck, parsed: &Parsed, base: PathBuf) -> Result<Input, Vec<Diag>> {
    let mut cx = Ctx { deck: &deck, parsed, base: base.clone(), diags: vec![], declared: HashSet::new(), seen_ids: HashSet::new(), images: HashMap::new(), opened: HashMap::new() };
    // 1. fonts
    let mut loaded: Vec<(String, i64, Vec<u8>)> = Vec::new();
    for (i, f) in deck.fonts.iter().enumerate() {
        let key = (f.family.clone(), f.weight);
        if cx.declared.contains(&key) {
            cx.push("font-duplicate", format!("/fonts/{i}"), format!("font \"{}\" weight {} is declared more than once", f.family, f.weight), None);
            continue;
        }
        cx.declared.insert(key);
        if let Some(c) = bad_char(&f.family, Strs::Plain) {
            cx.push("text-control-char", format!("/fonts/{i}/family"), format!("character {} is not allowed in this string", codepoint(c)), None);
        }
        let Some(rel) = &f.file else {
            match fonts::builtin(&f.family, f.weight) {
                Some(data) => loaded.push((f.family.clone(), f.weight, data.to_vec())),
                None => {
                    let list = fonts::BUILTIN.iter().map(|(f, w, _)| format!("\"{f}\" {w}")).collect::<Vec<_>>().join(", ");
                    cx.push("font-unreadable", format!("/fonts/{i}"), format!("font \"{}\" weight {} has no file and is not built in (built-in: {list})", f.family, f.weight), None);
                }
            }
            continue;
        };
        let file = normalize(&base, rel);
        let data = std::fs::read(base.join(rel));
        if let Some(reason) = fonts::unreadable_reason(&data) {
            cx.push("font-unreadable", format!("/fonts/{i}/file"), format!("cannot load font file {}: {reason}", file.display()), Some(&file));
            continue;
        }
        let data = data.unwrap();
        let names = fonts::family_names(&data);
        if !names.contains(&f.family) {
            let list = if names.is_empty() { "none".to_string() } else { names.iter().map(|n| format!("\"{n}\"")).collect::<Vec<_>>().join(", ") };
            cx.push("font-family-mismatch", format!("/fonts/{i}/family"), format!("{} has family name(s) {list}, not \"{}\"", file.display(), f.family), Some(&file));
        }
        let (bold, italic) = fonts::style_bits(&data);
        if !weight_matches(f.weight, bold, italic) {
            let face = if f.weight == 400 { "regular" } else { "bold" };
            cx.push("font-weight-mismatch", format!("/fonts/{i}/weight"), format!("{} is not a {face} face", file.display()), Some(&file));
        }
        loaded.push((f.family.clone(), f.weight, data));
    }
    // 2. slides, depth first
    for (si, s) in deck.slides.iter().enumerate() {
        walk(&mut cx, s, &format!("/slides/{si}"), None);
    }
    if !cx.diags.is_empty() {
        return Err(cx.diags);
    }
    let images = cx.images.into_iter().filter_map(|(k, v)| v.ok().map(|i| (k, i))).collect();
    let fonts = Fonts::new(loaded);
    Ok(Input { deck, fonts, images, base })
}

fn walk(cx: &mut Ctx, n: &Node, ptr: &str, parent: Option<&Node>) {
    let deck = cx.deck;
    // 2.1 duplicate-id
    if let Some(id) = &n.id {
        if !cx.seen_ids.insert(id.clone()) {
            cx.push("duplicate-id", format!("{ptr}/id"), format!("id \"{id}\" is used more than once"), None);
        }
    }
    // 2.2 grid-placement-in-flex
    if (n.column.is_some() || n.row.is_some()) && parent.is_some_and(|p| p.display.as_deref() != Some("grid")) {
        let at = if n.column.is_some() { "column" } else { "row" };
        cx.push("grid-placement-in-flex", format!("{ptr}/{at}"), "column/row placement needs a grid parent".into(), None);
    }
    // 2.3 text values
    text_values(cx, n, ptr);
    // 2.4 forbidden characters, in document order
    match n.kind() {
        "text" => {
            if let Some(t) = &n.text {
                check_str(cx, t, Strs::Text, format!("{ptr}/text"));
            }
            for (k, r) in n.runs.iter().flatten().enumerate() {
                check_str(cx, &r.text, Strs::Text, format!("{ptr}/runs/{k}/text"));
            }
        }
        "table" => {
            for (r, row) in n.table_rows().iter().enumerate() {
                for (c, cell) in row.cells.iter().enumerate() {
                    let cp = format!("{ptr}/rows/{r}/cells/{c}");
                    match cell {
                        Cell::Plain(s) => check_str(cx, s, Strs::Text, cp),
                        Cell::Rich(rc) => {
                            if let Some(t) = &rc.text {
                                check_str(cx, t, Strs::Text, format!("{cp}/text"));
                            }
                            for (k, run) in rc.runs.iter().flatten().enumerate() {
                                check_str(cx, &run.text, Strs::Text, format!("{cp}/runs/{k}/text"));
                            }
                        }
                    }
                }
            }
        }
        "chart" => {
            for (j, c) in n.categories.iter().flatten().enumerate() {
                check_str(cx, c, Strs::Chart, format!("{ptr}/categories/{j}"));
            }
            for (k, s) in n.series.iter().flatten().enumerate() {
                check_str(cx, &s.name, Strs::Chart, format!("{ptr}/series/{k}/name"));
            }
        }
        "image" => {
            if let Some(a) = &n.alt {
                check_str(cx, a, Strs::Plain, format!("{ptr}/alt"));
            }
        }
        _ => {}
    }
    // 2.5 image-unreadable
    if n.kind() == "image" {
        let src = n.src.clone().unwrap_or_default();
        let path = normalize(&cx.base, &src);
        // every element's file is opened as written (the file system follows links), so each one is
        // checked; the normalized path names it in messages and is the dedup key, so the first
        // spelling's image serves every element with that key
        let file = cx.base.join(&src);
        if !cx.opened.contains_key(&file) {
            let res = image::load(&file);
            cx.opened.insert(file.clone(), res.as_ref().err().cloned());
            cx.images.entry(path.clone()).or_insert(res);
        }
        if let Some(reason) = cx.opened[&file].clone() {
            let msg = format!("cannot read image {}: {reason}", path.display());
            cx.push("image-unreadable", format!("{ptr}/src"), msg, Some(&path));
        }
    }
    // 2.6 table-shape
    if n.is_table() {
        let cols = n.table_columns().len();
        let rows = n.table_rows();
        for (r, row) in rows.iter().enumerate() {
            if row.cells.len() != cols {
                cx.push("table-shape", format!("{ptr}/rows/{r}"), format!("row {} has {} cells but there are {cols} columns", r + 1, row.cells.len()), None);
            }
        }
        let h = n.header_rows.unwrap_or(0);
        if h as usize > rows.len() {
            cx.push("table-shape", format!("{ptr}/headerRows"), format!("headerRows {h} is more than the {} rows", rows.len()), None);
        }
    }
    // 2.7 chart-shape, then chart-axis
    if n.kind() == "chart" {
        let m = n.categories.as_ref().map_or(0, Vec::len);
        let mut shape_ok = true;
        for (k, s) in n.series.iter().flatten().enumerate() {
            if s.values.len() != m {
                shape_ok = false;
                cx.push("chart-shape", format!("{ptr}/series/{k}/values"), format!("series \"{}\" has {} values but there are {m} categories", s.name, s.values.len()), None);
            }
        }
        if shape_ok {
            if let Err(cond) = chart::axis(n) {
                let at = if n.value_axis.is_some() { format!("{ptr}/valueAxis") } else { ptr.to_string() };
                cx.push("chart-axis", at, cond.to_string(), None);
            }
        }
    }
    let _ = deck;
    for (i, c) in n.children.iter().enumerate() {
        walk(cx, c, &format!("{ptr}/children/{i}"), Some(n));
    }
}

fn check_str(cx: &mut Ctx, s: &str, k: Strs, path: String) {
    if let Some(c) = bad_char(s, k) {
        cx.push("text-control-char", path, format!("character {} is not allowed in this string", codepoint(c)), None);
    }
}

/// spec/ir.md 6.2 step 3 for one node.
fn text_values(cx: &mut Ctx, n: &Node, ptr: &str) {
    let deck = cx.deck;
    let style = match n.kind() {
        "text" => n.style.as_ref().map(|s| (s, "style")),
        "table" => n.text_style.as_ref().map(|s| (s, "textStyle")),
        _ => None,
    };
    if let Some((name, key)) = style {
        if !deck.text_styles.contains_key(name) {
            cx.push("style-unknown", format!("{ptr}/{key}"), format!("text style \"{name}\" is not defined"), None);
            return;
        }
    }
    match n.kind() {
        "text" => {
            let v = values::text_node(deck, n);
            if incomplete(cx, &v.font, Some(v.size), ptr.to_string()) {
                return;
            }
            let font = v.font.clone().unwrap();
            let mut done = HashSet::new();
            match &n.runs {
                Some(rs) => {
                    for (k, r) in rs.iter().enumerate() {
                        let w = r.weight.unwrap_or(v.weight);
                        missing(cx, &font, w, format!("{ptr}/runs/{k}"), &mut done);
                    }
                }
                None => missing(cx, &font, v.weight, ptr.to_string(), &mut done),
            }
        }
        "table" => {
            for (r, row) in n.table_rows().iter().enumerate() {
                for (c, cell) in row.cells.iter().enumerate() {
                    let cp = format!("{ptr}/rows/{r}/cells/{c}");
                    let v = values::table_cell(deck, n, r, cell);
                    if incomplete(cx, &v.font, Some(v.size), cp.clone()) {
                        continue;
                    }
                    let font = v.font.clone().unwrap();
                    let mut done = HashSet::new();
                    let (_, runs) = values::cell_text(cell);
                    match runs {
                        Some(rs) => {
                            for (k, run) in rs.iter().enumerate() {
                                missing(cx, &font, run.weight.unwrap_or(v.weight), format!("{cp}/runs/{k}"), &mut done);
                            }
                        }
                        None => missing(cx, &font, v.weight, cp.clone(), &mut done),
                    }
                }
            }
        }
        "chart" => {
            let font = values::chart_font(deck, n);
            if incomplete(cx, &font, None, ptr.to_string()) {
                return;
            }
            let mut done = HashSet::new();
            missing(cx, &font.unwrap(), 400, ptr.to_string(), &mut done);
        }
        _ => {}
    }
}

/// `style-incomplete`; `size` None means "not checked" (charts). Returns true when reported.
fn incomplete(cx: &mut Ctx, font: &Option<String>, size: Option<Option<f32>>, path: String) -> bool {
    let no_font = font.is_none();
    let no_size = matches!(size, Some(None));
    let fields = match (no_font, no_size) {
        (true, true) => "font and size",
        (true, false) => "font",
        (false, true) => "size",
        (false, false) => return false,
    };
    cx.push("style-incomplete", path, format!("no {fields} is set for this text"), None);
    true
}

fn missing(cx: &mut Ctx, font: &str, weight: i64, path: String, done: &mut HashSet<(String, i64)>) {
    let key = (font.to_string(), weight);
    if cx.declared.contains(&key) || !done.insert(key) {
        return;
    }
    cx.push("font-missing", path, format!("font \"{font}\" weight {weight} is not declared"), None);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalize_is_lexical() {
        let b = Path::new("/a/b");
        assert_eq!(normalize(b, "./c/../d.png"), PathBuf::from("/a/b/d.png"));
        assert_eq!(normalize(b, "../x.png"), PathBuf::from("/a/x.png"));
        assert_eq!(normalize(b, "/abs/y.png"), PathBuf::from("/abs/y.png"));
    }

    #[test]
    fn forbidden_chars() {
        assert_eq!(bad_char("a\tb", Strs::Text), Some('\t'));
        assert_eq!(bad_char("a\nb", Strs::Text), None);
        assert_eq!(bad_char("a\nb", Strs::Chart), Some('\n'));
        assert_eq!(bad_char("שלום", Strs::Text), Some('ש'));
        assert_eq!(bad_char("a\u{202E}b", Strs::Text), Some('\u{202E}'));
        assert_eq!(bad_char("a\u{200E}b", Strs::Text), None);
        assert_eq!(bad_char("a\u{2060}", Strs::Plain), None);
        assert_eq!(bad_char("a\u{2060}", Strs::Text), Some('\u{2060}'));
    }
}

/// Whether a font file's OS/2 fsSelection bits fit the declared weight: 700 is bold and upright, 400 is
/// neither bold nor italic (the .pptx asks PowerPoint for the family with b="1" or without, never italic).
fn weight_matches(weight: i64, bold: bool, italic: bool) -> bool {
    if weight == 700 { bold && !italic } else { !bold && !italic }
}

#[cfg(test)]
mod weight_tests {
    use super::weight_matches;

    #[test]
    fn italic_faces_do_not_match() {
        assert!(weight_matches(700, true, false));
        assert!(!weight_matches(700, true, true), "Bold Italic declared as 700");
        assert!(!weight_matches(700, false, false));
        assert!(weight_matches(400, false, false));
        assert!(!weight_matches(400, false, true));
        assert!(!weight_matches(400, true, false));
    }
}
