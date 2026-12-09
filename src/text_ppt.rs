//! The text model against PowerPoint (spec/tests.md 2, "줄바꿈" and "잉크"): the 30 text boxes of the spike
//! deck (`tests/fixtures/spike-lines.json`) and the 11 boxes of `probe.pptx` slide 3
//! (`tests/fixtures/probe-text.json`), compared under the conditions of spec/tests.md 6. The fixtures hold
//! the box inputs, PowerPoint's measured lines, words and ink, and the Unicode category / NFKC form of each
//! input character (measured from PowerPoint for Mac PDF exports during development).

use crate::fonts::Fonts;
use crate::ir::Hex;
use crate::text::{self, Align, Block, Placed, TRun};
use serde_json::Value;
use std::collections::HashMap;

/// Where the four test fonts are: `$DECKC_TEST_FONTS`, or `$HOME/Library/Fonts` (spec/tests.md 1).
pub fn test_font_dir() -> String {
    std::env::var("DECKC_TEST_FONTS").unwrap_or_else(|_| format!("{}/Library/Fonts", std::env::var("HOME").unwrap()))
}

/// The four test fonts from [`test_font_dir`] (spec/tests.md 1).
pub fn test_fonts() -> Fonts {
    let dir = test_font_dir();
    let files = [("Pretendard", 400, "Pretendard-Regular.otf"), ("Pretendard", 700, "Pretendard-Bold.otf"), ("Noto Sans KR", 400, "NotoSansKR-Regular.ttf"), ("Noto Sans KR", 700, "NotoSansKR-Bold.ttf")];
    let mut list = Vec::new();
    let mut missing = Vec::new();
    for (family, weight, file) in files {
        match std::fs::read(format!("{dir}/{file}")) {
            Ok(d) => list.push((family.to_string(), weight, d)),
            Err(_) => missing.push(file),
        }
    }
    assert!(missing.is_empty(), "missing fonts in {dir}: {}", missing.join(", "));
    Fonts::new(list)
}

pub fn fixture(name: &str) -> Value {
    let p = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures").join(name);
    serde_json::from_slice(&std::fs::read(&p).unwrap()).unwrap()
}

/// A fixture deck read by the input checks from a temporary folder with `fonts/` links to
/// [`test_font_dir`] and `assets/` copied from `tests/assets` (spec/tests.md 1).
pub fn fixture_input(name: &str) -> (tempfile::TempDir, crate::check::Input) {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let dir = tempfile::tempdir().unwrap();
    let fonts = test_font_dir();
    std::fs::create_dir(dir.path().join("fonts")).unwrap();
    for f in ["Pretendard-Regular.otf", "Pretendard-Bold.otf", "NotoSansKR-Regular.ttf", "NotoSansKR-Bold.ttf"] {
        std::os::unix::fs::symlink(format!("{fonts}/{f}"), dir.path().join("fonts").join(f)).unwrap();
    }
    std::fs::create_dir(dir.path().join("assets")).unwrap();
    for e in std::fs::read_dir(root.join("tests/assets")).unwrap() {
        let e = e.unwrap();
        std::fs::copy(e.path(), dir.path().join("assets").join(e.file_name())).unwrap();
    }
    let deck = dir.path().join(name);
    std::fs::copy(root.join("tests/fixtures").join(name), &deck).unwrap();
    let input = crate::check::read(deck.to_str().unwrap()).unwrap_or_else(|d| panic!("{name}: {d:?}"));
    (dir, input)
}

pub fn block_of(b: &Value) -> Block {
    Block {
        font: b["family"].as_str().unwrap().into(),
        size: b["size"].as_f64().unwrap() as f32,
        line: b["line"].as_f64().unwrap() as f32,
        align: Align::parse(b["align"].as_str().unwrap()),
        runs: b["runs"].as_array().unwrap().iter().map(|r| TRun { text: r["text"].as_str().unwrap().into(), weight: r["weight"].as_i64().unwrap(), color: Hex([0, 0, 0]) }).collect(),
    }
}

struct Uni(HashMap<char, (char, String)>);

impl Uni {
    fn new(b: &Value) -> Uni {
        let mut m = HashMap::new();
        for (k, v) in b["unicode"].as_object().unwrap() {
            let c = k.chars().next().unwrap();
            let cat = v["cat"].as_str().unwrap().chars().next().unwrap();
            m.insert(c, (cat, v.get("nfkc").and_then(Value::as_str).map_or(k.clone(), str::to_string)));
        }
        Uni(m)
    }
    /// General category letter; characters deckc adds (WORD JOINER) are format characters.
    fn cat(&self, c: char) -> char {
        self.0.get(&c).map_or('C', |e| e.0)
    }
    fn ln(&self, s: &str) -> String {
        s.chars().filter(|c| matches!(self.cat(*c), 'L' | 'N')).collect()
    }
    fn lnp_nfkc(&self, s: &str) -> String {
        let n: String = s.chars().map(|c| self.0.get(&c).map_or(c.to_string(), |e| e.1.clone())).collect();
        n.chars().filter(|c| matches!(self.cat(*c), 'L' | 'N' | 'P')).collect()
    }
    fn lnp(&self, c: char) -> bool {
        matches!(self.cat(c), 'L' | 'N' | 'P')
    }
}

struct Word {
    text: String,
    x0: f32,
    x1: f32,
}

struct MLine {
    baseline: f32,
    letters: String,
    words: Vec<Word>,
    ink: Option<[f32; 4]>,
}

fn model_lines(fonts: &mut Fonts, bx: &Value, uni: &Uni) -> (Vec<MLine>, Option<[f32; 4]>) {
    let block = block_of(bx);
    let (x, y, w) = (bx["x"].as_f64().unwrap() as f32, bx["y"].as_f64().unwrap() as f32, bx["w"].as_f64().unwrap() as f32);
    let laid = text::lay(fonts, &block, Some(w));
    let placed = Placed { laid: &laid, bx: x, by: y, w, align: block.align };
    let meas: Vec<String> = text::paragraphs(&block.runs).iter().map(|p| text::measurement(p).0).collect();
    let mut out = Vec::new();
    for (i, l) in laid.lines.iter().enumerate() {
        let (lx, bl) = (placed.line_x(i), placed.baseline(i));
        let src = &meas[l.para];
        let mut gs: Vec<_> = l.glyphs.iter().collect();
        gs.sort_by_key(|g| g.start);
        let mut words: Vec<Word> = Vec::new();
        let mut letters = String::new();
        let mut open = false;
        for g in gs {
            let t = &src[g.start..g.end];
            letters.push_str(&uni.ln(t));
            if t.chars().all(char::is_whitespace) {
                open = false;
                continue;
            }
            if !open {
                words.push(Word { text: String::new(), x0: lx + g.x, x1: lx + g.x + g.w });
                open = true;
            }
            let wd = words.last_mut().unwrap();
            wd.text.push_str(t);
            wd.x1 = lx + g.x + g.w;
        }
        let ink = l.ink.map(|k| [lx + k[0], bl + k[1], lx + k[2], bl + k[3]]);
        out.push(MLine { baseline: bl, letters, words, ink });
    }
    let whole = placed.ink().map(|r| [r.x, r.y, r.right(), r.bottom()]);
    (out, whole)
}

/// Line breaks (tests.md 6 "줄바꿈" (1)–(2), and with `words` also (3)–(4)); returns the predicted
/// block ink and records failures and the largest differences.
fn compare_box(fonts: &mut Fonts, bx: &Value, words: bool, fails: &mut Vec<String>, worst: &mut [f32; 2]) -> Option<[f32; 4]> {
    let id = bx["id"].as_str().unwrap();
    let uni = Uni::new(bx);
    let p = bx["line"].as_f64().unwrap() as f32;
    let (mlines, whole) = model_lines(fonts, bx, &uni);
    let ppt = bx["ppt"]["lines"].as_array().unwrap();
    let with_letters: Vec<(usize, &MLine)> = mlines.iter().enumerate().filter(|(_, l)| !l.letters.is_empty()).collect();
    if with_letters.len() != ppt.len() {
        fails.push(format!("{id}: {} lines with letters, PowerPoint {}", with_letters.len(), ppt.len()));
        return whole;
    }
    for (i, m) in &with_letters {
        let Some(pl) = ppt.iter().find(|pl| (pl["baseline"].as_f64().unwrap() as f32 - m.baseline).abs() < p / 2.0) else {
            fails.push(format!("{id} line {}: no PowerPoint line near baseline {:.2}", i + 1, m.baseline));
            continue;
        };
        // (2) letters and digits
        if pl["letters"].as_str().unwrap() != m.letters {
            fails.push(format!("{id} line {}: letters {:?}, PowerPoint {:?}", i + 1, m.letters, pl["letters"]));
            continue;
        }
        if !words {
            continue;
        }
        // (3) words
        let pw = pl["words"].as_array().unwrap();
        if pw.len() != m.words.len() {
            fails.push(format!("{id} line {}: {} words, PowerPoint {}", i + 1, m.words.len(), pw.len()));
            continue;
        }
        for (mw, pw) in m.words.iter().zip(pw) {
            let key = uni.lnp_nfkc(&mw.text);
            if key != pw["key"].as_str().unwrap() {
                fails.push(format!("{id} line {}: word {:?} ({key:?}), PowerPoint {:?}", i + 1, mw.text, pw["key"]));
                continue;
            }
            let first = mw.text.chars().find(|c| *c != '\u{2060}').unwrap();
            let last = mw.text.chars().rev().find(|c| *c != '\u{2060}').unwrap();
            for (has, a, b, side) in [(uni.lnp(first), mw.x0, pw["x0"].as_f64().unwrap() as f32, "start"), (uni.lnp(last), mw.x1, pw["x1"].as_f64().unwrap() as f32, "end")] {
                if has {
                    let d = (a - b).abs();
                    worst[0] = worst[0].max(d);
                    if d > 1.0 {
                        fails.push(format!("{id} line {}: word {:?} {side} x {a:.2}, PowerPoint {b:.2}", i + 1, mw.text));
                    }
                }
            }
        }
        // (4) line ink ends, unless another line's predicted ink (1 pt wider) enters the band
        let Some(ink) = m.ink else { continue };
        let band = (m.baseline - 0.75 * p - 1.0, m.baseline + 0.25 * p + 1.0);
        let crowded = mlines.iter().enumerate().any(|(j, o)| j != *i && o.ink.is_some_and(|k| k[1] - 1.0 < band.1 && k[3] + 1.0 > band.0));
        if crowded {
            continue;
        }
        let Some(pi) = pl["ink"].as_array() else {
            fails.push(format!("{id} line {}: no PowerPoint ink", i + 1));
            continue;
        };
        for (a, b, side) in [(ink[0], pi[0].as_f64().unwrap() as f32, "left"), (ink[2], pi[1].as_f64().unwrap() as f32, "right")] {
            let d = (a - b).abs();
            worst[1] = worst[1].max(d);
            if d > 1.0 {
                fails.push(format!("{id} line {}: ink {side} {a:.2}, PowerPoint {b:.2}", i + 1));
            }
        }
    }
    whole
}

/// Whole-block ink against PowerPoint: the given sides within `tol`.
fn compare_ink(bx: &Value, whole: Option<[f32; 4]>, sides: &[&str], tol: f32, fails: &mut Vec<String>, worst: &mut f32) {
    let id = bx["id"].as_str().unwrap();
    let Some(m) = whole else {
        fails.push(format!("{id}: no predicted ink"));
        return;
    };
    let pi = &bx["ppt"]["ink"];
    for side in sides {
        let k = ["left", "top", "right", "bottom"].iter().position(|s| s == side).unwrap();
        let d = (m[k] - pi[*side].as_f64().unwrap() as f32).abs();
        *worst = worst.max(d);
        if d > tol {
            fails.push(format!("{id}: ink {side} {:.2}, PowerPoint {}", m[k], pi[*side]));
        }
    }
}

/// The spike boxes: lines with letters, the letters of each line, and the block ink top, bottom and left
/// within 0.75 pt (tests.md 2). Word positions and line ink ends ((3)–(4)) are compared on the probe boxes
/// only: the spike's PowerPoint file was written with `kern="100"` (PowerPoint kerned the glyphs; deckc
/// writes `kern="0"` and its model has no kerning, text.md), which moves word ends on long lines by up to
/// 1.3 pt, and pdftotext dropped `%`, `×`, `-`, `(` and `)` from that PDF, splitting words where they stood.
#[test]
fn spike_lines_against_powerpoint() {
    let f = fixture("spike-lines.json");
    let boxes = f["boxes"].as_array().unwrap();
    assert_eq!(boxes.len(), 30);
    let mut fonts = test_fonts();
    let (mut fails, mut worst, mut worst_ink) = (Vec::new(), [0f32; 2], 0f32);
    let mut tops = HashMap::new();
    for bx in boxes {
        let whole = compare_box(&mut fonts, bx, false, &mut fails, &mut worst);
        compare_ink(bx, whole, &["top", "bottom", "left"], 0.75, &mut fails, &mut worst_ink);
        if let Some(w) = whole {
            tops.insert(bx["id"].as_str().unwrap().to_string(), bx["y"].as_f64().unwrap() as f32 - w[1]);
        }
    }
    eprintln!("spike: block ink max diff {worst_ink:.2}");
    // tight line spacing: the ink of s3.p6 and s3.p7 goes above the box
    for id in ["s3.p6", "s3.p7"] {
        assert!(tops[id] > 0.0, "{id}: ink above the box {}", tops[id]);
    }
    assert!(fails.is_empty(), "{} differences:\n{}", fails.len(), fails.join("\n"));
}

#[test]
fn probe_text_against_powerpoint() {
    let f = fixture("probe-text.json");
    let boxes = f["boxes"].as_array().unwrap();
    assert_eq!(boxes.len(), 11);
    assert!(boxes.iter().any(|b| b["runs"].as_array().unwrap().iter().any(|r| r["weight"] == 700)), "a bold run");
    let mut fonts = test_fonts();
    let (mut fails, mut worst, mut worst_ink) = (Vec::new(), [0f32; 2], 0f32);
    for bx in boxes {
        let whole = compare_box(&mut fonts, bx, true, &mut fails, &mut worst);
        compare_ink(bx, whole, &["left", "top", "right", "bottom"], 1.0, &mut fails, &mut worst_ink);
    }
    eprintln!("probe: word x max diff {:.2}, line ink max diff {:.2}, block ink max diff {:.2}", worst[0], worst[1], worst_ink);
    assert!(fails.is_empty(), "{} differences:\n{}", fails.len(), fails.join("\n"));
}
