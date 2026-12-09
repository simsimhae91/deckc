//! Measures deckc previews against PowerPoint's export of the same `.pptx` (spec/tests.md 6) and writes
//! a report. Not part of the deckc binary: it is a separate program that compiles deckc's own model
//! (input checks, layout, text, charts) from `../../src`, so every prediction it compares against is the
//! one deckc made when it wrote the file.
//!
//! Usage: deckc-compare <deck.json> <deckc-png-dir> <ppt-png-dir> <ppt.xhtml> <out-dir> <name>
//!   deckc-png-dir: `deckc preview` output (slide-{n}.png)
//!   ppt-png-dir:   `pdftoppm -r 144 -png ppt.pdf <dir>/p` output (p-{n}.png, zero padded when 10+ pages)
//!   ppt.xhtml:     `pdftotext -bbox-layout ppt.pdf ppt.xhtml`
//! Writes <out-dir>/<name>.md and <out-dir>/<name>-diff-{n}.png (pixels that differ, in red), and exits
//! 1 when a condition fails.
#![allow(dead_code)]

#[path = "../../../src/chart.rs"]
mod chart;
#[path = "../../../src/check.rs"]
mod check;
#[path = "../../../src/fonts.rs"]
mod fonts;
#[path = "../../../src/image.rs"]
mod image;
#[path = "../../../src/ir.rs"]
mod ir;
#[path = "../../../src/json.rs"]
mod json;
#[path = "../../../src/layout.rs"]
mod layout;
#[path = "../../../src/report.rs"]
mod report;
#[path = "../../../src/schema.rs"]
mod schema;
#[path = "../../../src/text.rs"]
mod text;
#[path = "../../../src/values.rs"]
mod values;

use fonts::Fonts;
use ir::Hex;
use layout::{Elem, Kind, SlideLayout};
use report::Rect;
use std::collections::HashSet;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use unicode_general_category::{GeneralCategory as G, get_general_category};
use unicode_normalization::UnicodeNormalization;

// ---------------------------------------------------------------- images

struct Img {
    w: i32,
    h: i32,
    rgb: Vec<[u8; 3]>,
    /// pixels per point: 2 for both images (deckc previews and `pdftoppm -r 144`, tests.md 6), not
    /// inferred from the pixel height, which is rounded up for a fractional slide size
    k: f32,
}

impl Img {
    fn load(p: &Path) -> Img {
        let f = std::fs::File::open(p).unwrap_or_else(|e| panic!("{}: {e}", p.display()));
        let mut d = png::Decoder::new(std::io::BufReader::new(f));
        d.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
        let mut r = d.read_info().unwrap();
        let mut buf = vec![0; r.output_buffer_size().unwrap()];
        let info = r.next_frame(&mut buf).unwrap();
        let ch = info.color_type.samples();
        let rgb = buf[..info.buffer_size()].chunks(ch).map(|p| if ch >= 3 { [p[0], p[1], p[2]] } else { [p[0]; 3] }).collect();
        Img { w: info.width as i32, h: info.height as i32, rgb, k: 2.0 }
    }
    fn at(&self, x: i32, y: i32) -> Option<[u8; 3]> {
        (x >= 0 && y >= 0 && x < self.w && y < self.h).then(|| self.rgb[(y * self.w + x) as usize])
    }
    /// Pixel range whose centres lie in the pt rectangle.
    fn range(&self, r: Rect) -> (i32, i32, i32, i32) {
        let lo = |v: f32| ((v * self.k - 0.5).ceil() as i32).max(0);
        let hi = |v: f32, m: i32| ((v * self.k - 0.5).floor() as i32 + 1).min(m);
        (lo(r.x), lo(r.y), hi(r.right(), self.w), hi(r.bottom(), self.h))
    }
    fn centre(&self, px: i32, py: i32) -> (f32, f32) {
        ((px as f32 + 0.5) / self.k, (py as f32 + 0.5) / self.k)
    }
}

fn diff(a: [u8; 3], b: [u8; 3]) -> i32 {
    (0..3).map(|i| (a[i] as i32 - b[i] as i32).abs()).max().unwrap()
}

/// Whether pixel (px, py) of `img` shows `colour`: within 48 of it and closer to it than to anything
/// else the deckc model has there: the background (`bg_at`), and on a chart's gridline or category axis
/// line that line's colour and its anti-aliased blends with the background (so neither a pale colour
/// on its own background nor a grey line on a gridline is taken for the colour).
fn shows(img: &Img, sl: &SlideLayout, px: i32, py: i32, colour: [u8; 3]) -> bool {
    let Some(p) = img.at(px, py) else { return false };
    let (fx, fy) = img.centre(px, py);
    let d = diff(p, colour);
    let bg = bg_at(sl, fx, fy);
    let other = match chart_rule_at(sl, fx, fy) {
        Some(rule) => (0..=4).map(|t| diff(p, mix(bg, rule, t as f32 / 4.0))).min().unwrap(),
        None => diff(p, bg),
    };
    d <= 48 && d < other
}

fn mix(a: [u8; 3], b: [u8; 3], t: f32) -> [u8; 3] {
    std::array::from_fn(|i| (a[i] as f32 + (b[i] as f32 - a[i] as f32) * t).round() as u8)
}

/// The colour of a chart gridline or category axis line (chart.md 9, 0.75 pt) through (x, y), counting
/// the pixel on either side that its anti-aliasing reaches.
fn chart_rule_at(sl: &SlideLayout, x: f32, y: f32) -> Option<[u8; 3]> {
    let mut out = None;
    for e in &sl.elems {
        let Kind::Chart { geom: Some(g) } = &e.kind else { continue };
        let p = g.plot;
        if p.w <= 0.0 || p.h <= 0.0 || x < p.x - 1.0 || x > p.right() + 1.0 {
            continue;
        }
        let near = |ry: f32| (y - ry).abs() <= 0.375 + 1.0;
        if near(g.y(g.axis.minf())) {
            out = Some([0x9C, 0xA3, 0xAF]);
        } else if (1..=g.axis.n()).any(|i| near(g.y(g.axis.tick(i) as f64 / 10000.0))) {
            out = Some([0xE5, 0xE7, 0xEB]);
        }
    }
    out
}

/// Sample positions every 4 pt from `lo + d` to `hi − d`; the middle when that range is empty (thin shapes).
fn steps(lo: f32, hi: f32, d: f32) -> Vec<f32> {
    let mut v = Vec::new();
    let mut t = lo + d;
    while t <= hi - d {
        v.push(t);
        t += 4.0;
    }
    if v.is_empty() {
        v.push((lo + hi) / 2.0);
    }
    v
}

fn contains(r: &Rect, x: f32, y: f32) -> bool {
    x >= r.x && x <= r.right() && y >= r.y && y <= r.bottom()
}

fn hex(c: Hex) -> String {
    format!("#{:02X}{:02X}{:02X}", c.0[0], c.0[1], c.0[2])
}

// ---------------------------------------------------------------- pdftotext words

#[derive(Clone)]
struct Word {
    x0: f32,
    y0: f32,
    x1: f32,
    y1: f32,
    text: String,
}

fn words(xhtml: &str) -> Vec<Vec<Word>> {
    let attr = |s: &str, name: &str| -> f32 {
        let i = s.find(&format!("{name}=\"")).unwrap() + name.len() + 2;
        s[i..].split('"').next().unwrap().parse().unwrap()
    };
    let un = |s: &str| s.replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&apos;", "'").replace("&amp;", "&");
    xhtml
        .split("<page ")
        .skip(1)
        .map(|page| {
            page.split("<word ")
                .skip(1)
                .map(|w| {
                    let (head, rest) = w.split_once('>').unwrap();
                    let text = un(rest.split("</word>").next().unwrap());
                    Word { x0: attr(head, "xMin"), y0: attr(head, "yMin"), x1: attr(head, "xMax"), y1: attr(head, "yMax"), text }
                })
                .collect()
        })
        .collect()
}

// ---------------------------------------------------------------- Unicode

fn cat(c: char) -> char {
    match get_general_category(c) {
        G::UppercaseLetter | G::LowercaseLetter | G::TitlecaseLetter | G::ModifierLetter | G::OtherLetter => 'L',
        G::DecimalNumber | G::LetterNumber | G::OtherNumber => 'N',
        G::ConnectorPunctuation | G::DashPunctuation | G::OpenPunctuation | G::ClosePunctuation | G::InitialPunctuation | G::FinalPunctuation | G::OtherPunctuation => 'P',
        _ => 'X',
    }
}

fn ln(s: &str) -> String {
    s.chars().filter(|c| matches!(cat(*c), 'L' | 'N')).collect()
}

fn lnp_nfkc(s: &str) -> String {
    s.nfkc().filter(|c| matches!(cat(*c), 'L' | 'N' | 'P')).collect()
}

// ---------------------------------------------------------------- report

#[derive(Default)]
struct Section {
    title: String,
    rows: Vec<String>,
    fails: Vec<String>,
    notes: Vec<String>,
    worst: f32,
    count: usize,
}

impl Section {
    fn new(title: &str) -> Section {
        Section { title: title.into(), ..Default::default() }
    }
    fn diff(&mut self, what: &str, got: f32, want: f32, tol: f32) {
        let d = (got - want).abs();
        self.count += 1;
        self.worst = self.worst.max(d);
        if d > tol {
            self.fails.push(format!("{what}: PowerPoint {got:.2}, deckc {want:.2} (차이 {d:.2} > {tol})"));
        }
    }
}

// ---------------------------------------------------------------- the deckc model of one slide

/// A text block: a text box or a table cell.
struct Block<'a> {
    id: String,
    placed: text::Placed<'a>,
    block: &'a text::Block,
    /// text frame (cell: the cell rectangle inside its padding)
    frame: Rect,
    ink: Option<Rect>,
    area: Rect,
    /// index of the element in draw order
    elem: usize,
}

fn blocks<'a>(sl: &'a SlideLayout) -> Vec<Block<'a>> {
    let mut out = Vec::new();
    for (k, e) in sl.elems.iter().enumerate() {
        match &e.kind {
            Kind::Text { block, .. } => {
                let p = e.placed_text().unwrap();
                out.push(Block { id: e.id.clone(), ink: p.ink(), placed: p, block, frame: e.frame, area: e.frame, elem: k });
            }
            Kind::Table { geom, .. } => {
                for (r, row) in geom.cells.iter().enumerate() {
                    for (c, cell) in row.iter().enumerate() {
                        let (p, rect) = e.placed_cell(r, c).unwrap();
                        let frame = Rect::new(p.bx, p.by, cell.w.max(0.0), (rect.h - geom.pad[0] - geom.pad[2]).max(0.0));
                        out.push(Block { id: format!("{} r{}c{}", e.id, r + 1, c + 1), ink: p.ink(), placed: p, block: &cell.block, frame, area: frame, elem: k });
                    }
                }
            }
            _ => {}
        }
    }
    for b in &mut out {
        if let Some(i) = b.ink {
            b.area = b.frame.union(&i.grow(2.0));
        }
    }
    out
}

/// Background colour under a point: the topmost of the slide background, box fills and table cell fills
/// (tests.md 6 "배경색").
fn bg_at(sl: &SlideLayout, x: f32, y: f32) -> [u8; 3] {
    let mut c = sl.node.background.unwrap_or(Hex([255, 255, 255])).0;
    for e in &sl.elems {
        match &e.kind {
            Kind::Box => {
                if let Some(f) = e.node.fill {
                    if contains(&e.frame, x, y) {
                        c = f.0;
                    }
                }
            }
            Kind::Table { geom, .. } => {
                for (r, row) in geom.cells.iter().enumerate() {
                    for (cc, cell) in row.iter().enumerate() {
                        let (_, rect) = e.placed_cell(r, cc).unwrap();
                        if let Some(f) = cell.fill {
                            if contains(&rect, x, y) {
                                c = f.0;
                            }
                        }
                    }
                }
            }
            _ => {}
        }
    }
    c
}

/// Table grid line positions: (vertical x list, horizontal y list).
fn grid(e: &Elem) -> Option<(Vec<f32>, Vec<f32>, f32)> {
    let Kind::Table { geom, .. } = &e.kind else { return None };
    let mut xs = vec![e.frame.x];
    for w in &geom.col_w {
        xs.push(xs.last().unwrap() + w);
    }
    let mut ys = vec![e.frame.y];
    for h in &geom.row_h {
        ys.push(ys.last().unwrap() + h);
    }
    Some((xs, ys, geom.border.width))
}

/// Others' areas for block `i` (tests.md 6 "남의 영역"): other blocks' areas 1 pt wider, extents of
/// lines, images and charts, box borders, and table grid lines.
fn others(sl: &SlideLayout, bs: &[Block], i: usize) -> Vec<Rect> {
    let mut v: Vec<Rect> = bs.iter().enumerate().filter(|(j, _)| *j != i).map(|(_, b)| b.area.grow(1.0)).collect();
    for e in &sl.elems {
        match &e.kind {
            Kind::Line { .. } | Kind::Image { .. } | Kind::Chart { .. } => v.push(e.extent()),
            Kind::Box => {
                if let Some(b) = e.node.border {
                    let f = e.frame;
                    let d = b.width / 2.0 + 1.0;
                    v.push(Rect::new(f.x - d, f.y - d, f.w + 2.0 * d, 2.0 * d));
                    v.push(Rect::new(f.x - d, f.bottom() - d, f.w + 2.0 * d, 2.0 * d));
                    v.push(Rect::new(f.x - d, f.y - d, 2.0 * d, f.h + 2.0 * d));
                    v.push(Rect::new(f.right() - d, f.y - d, 2.0 * d, f.h + 2.0 * d));
                }
            }
            Kind::Table { .. } => {
                let (xs, ys, bw) = grid(e).unwrap();
                if bw > 0.0 {
                    let d = bw / 2.0 + 1.0;
                    for x in &xs {
                        v.push(Rect::new(x - d, e.frame.y - d, 2.0 * d, e.frame.h + 2.0 * d));
                    }
                    for y in &ys {
                        v.push(Rect::new(e.frame.x - d, y - d, e.frame.w + 2.0 * d, 2.0 * d));
                    }
                }
            }
            Kind::Text { .. } => {}
        }
    }
    v
}

/// Ink pixels (a channel differs from the background by more than 64) in `region`, outside `excl`:
/// left, top, right, bottom in pt.
fn ink_box(img: &Img, sl: &SlideLayout, region: Rect, excl: &[Rect]) -> Option<[f32; 4]> {
    let (x0, y0, x1, y1) = img.range(region);
    let mut e: Option<[i32; 4]> = None;
    for py in y0..y1 {
        for px in x0..x1 {
            let (cx, cy) = img.centre(px, py);
            if excl.iter().any(|r| contains(r, cx, cy)) {
                continue;
            }
            if diff(img.at(px, py).unwrap(), bg_at(sl, cx, cy)) > 64 {
                e = Some(e.map_or([px, py, px + 1, py + 1], |b| [b[0].min(px), b[1].min(py), b[2].max(px + 1), b[3].max(py + 1)]));
            }
        }
    }
    e.map(|b| [b[0] as f32 / img.k, b[1] as f32 / img.k, b[2] as f32 / img.k, b[3] as f32 / img.k])
}

struct MWord {
    text: String,
    x0: f32,
    x1: f32,
    /// the word's L·N·P letters after NFKC (tests.md 6 (3)), each with its glyph's predicted ink
    chars: Vec<(char, Option<Rect>)>,
}

struct MLine {
    baseline: f32,
    letters: String,
    words: Vec<MWord>,
    ink: Option<[f32; 4]>,
}

fn model_lines(fonts: &Fonts, b: &Block) -> Vec<MLine> {
    let meas: Vec<String> = text::paragraphs(&b.block.runs).iter().map(|p| text::measurement(p).0).collect();
    let mut out = Vec::new();
    for (i, l) in b.placed.laid.lines.iter().enumerate() {
        let (lx, bl) = (b.placed.line_x(i), b.placed.baseline(i));
        let src = &meas[l.para];
        let mut gs: Vec<_> = l.glyphs.iter().collect();
        gs.sort_by_key(|g| g.start);
        let (mut words, mut letters, mut open) = (Vec::<MWord>::new(), String::new(), false);
        for g in gs {
            let t = &src[g.start..g.end];
            letters.push_str(&ln(t));
            if t.chars().all(char::is_whitespace) {
                open = false;
                continue;
            }
            if !open {
                words.push(MWord { text: String::new(), x0: lx + g.x, x1: 0.0, chars: Vec::new() });
                open = true;
            }
            let w = words.last_mut().unwrap();
            w.text.push_str(t);
            w.x1 = lx + g.x + g.w;
            let ink = glyph_ink(fonts, g, lx, bl);
            w.chars.extend(lnp_nfkc(t).chars().map(|c| (c, ink)));
        }
        out.push(MLine { baseline: bl, letters, words, ink: l.ink.map(|k| [lx + k[0], bl + k[1], lx + k[2], bl + k[3]]) });
    }
    out
}

/// PowerPoint lines of a block: its words grouped by reconstructed baseline (bottom − desc × size).
fn ppt_lines(ws: &[Word], desc: f32, size: f32, p: f32) -> Vec<(f32, Vec<Word>)> {
    let mut groups: Vec<(f32, Vec<Word>)> = Vec::new();
    let mut sorted: Vec<&Word> = ws.iter().collect();
    sorted.sort_by(|a, b| a.y1.total_cmp(&b.y1).then(a.x0.total_cmp(&b.x0)));
    for w in sorted {
        let base = w.y1 - desc * size;
        match groups.iter_mut().find(|g| (g.0 - base).abs() < p / 2.0) {
            Some(g) => g.1.push(w.clone()),
            None => groups.push((base, vec![w.clone()])),
        }
    }
    for g in &mut groups {
        g.1.sort_by(|a, b| a.x0.total_cmp(&b.x0));
    }
    groups.sort_by(|a, b| a.0.total_cmp(&b.0));
    groups
}

// ---------------------------------------------------------------- per-glyph ink (text.md 7) for run colours

fn glyph_ink(fonts: &Fonts, g: &cosmic_text::LayoutGlyph, lx: f32, bl: f32) -> Option<Rect> {
    let data = fonts.bytes.get(&g.font_id)?;
    let face = ttf_parser::Face::parse(data, 0).ok()?;
    let bb = face.glyph_bounding_box(ttf_parser::GlyphId(g.glyph_id))?;
    let s = g.font_size / face.units_per_em() as f32;
    let (ox, oy) = (lx + g.x + g.font_size * g.x_offset, bl + g.y - g.font_size * g.y_offset);
    Some(Rect::new(ox + bb.x_min as f32 * s, oy - bb.y_max as f32 * s, (bb.x_max - bb.x_min) as f32 * s, (bb.y_max - bb.y_min) as f32 * s))
}

// ---------------------------------------------------------------- the comparison

struct Ctx<'a> {
    sl: &'a SlideLayout<'a>,
    a: &'a Img,
    b: &'a Img,
    fonts: &'a Fonts,
    slide: usize,
}

/// Indices of `want` left out to give `got`, when `got` is `want` with only punctuation (P) left out.
/// pdftotext leaves out some punctuation of PowerPoint's PDF (`%`, parentheses, `_`) that the page
/// shows; the letters around it stay in order.
fn dropped_p(want: &[char], got: &[char]) -> Option<Vec<usize>> {
    let (mut j, mut out) = (0, Vec::new());
    for (i, c) in want.iter().enumerate() {
        if j < got.len() && got[j] == *c {
            j += 1;
        } else if cat(*c) == 'P' {
            out.push(i);
        } else {
            return None;
        }
    }
    (j == got.len()).then_some(out)
}

/// Ink of one predicted glyph in the PowerPoint image, looked for in its ink rectangle widened by
/// `wide` = (left, right) pt and by 1 pt above and below: its (left, right) edges in pt.
fn glyph_ink_x(cx: &Ctx, r: Rect, wide: (f32, f32), excl: &[Rect]) -> Option<(f32, f32)> {
    let region = Rect::new(r.x - wide.0, r.y - 1.0, r.w + wide.0 + wide.1, r.h + 2.0);
    ink_box(cx.b, cx.sl, region, excl).map(|e| (e[0], e[2]))
}

/// tests.md 6 "줄바꿈" (3) for one pair of lines. Each deckc word takes the fewest following PowerPoint
/// words whose L·N·P letters are its own with only punctuation left out (pdftotext splits a word where
/// it left a mark out: `40%를` comes back as `40`, `를`). A left-out mark is looked for in the PowerPoint
/// pixels at its predicted ink instead; when it is the word's first or last letter, the word's start or
/// end is the ink edge of that glyph (1.0 pt, as for the word boxes).
fn word_checks(cx: &Ctx, what: &str, mws: &[MWord], pws: &[&Word], excl: &[Rect], sec: &mut Section) {
    let mut j = 0;
    for mw in mws {
        let want: Vec<char> = mw.chars.iter().map(|c| c.0).collect();
        let mut got: Vec<char> = Vec::new();
        let mut matched = None;
        for m in 1..=pws.len().saturating_sub(j) {
            got.extend(lnp_nfkc(&pws[j + m - 1].text).chars());
            if let Some(d) = dropped_p(&want, &got) {
                matched = Some((m, d));
                break;
            }
            if got.len() >= want.len() {
                break;
            }
        }
        let Some((m, dropped)) = matched else {
            let next = pws.get(j).map_or(String::new(), |w| w.text.clone());
            sec.fails.push(format!("{what}: 단어 deckc {:?}, PowerPoint {next:?}", mw.text));
            return;
        };
        let group = &pws[j..j + m];
        j += m;
        if !dropped.is_empty() {
            let marks: String = dropped.iter().map(|i| want[*i]).collect();
            sec.notes.push(format!("{what} 단어 {:?}: pdftotext 가 {marks:?} 를 빠뜨림 — 그 글리프는 화소로 확인", mw.text));
        }
        for &i in &dropped {
            let Some(r) = mw.chars[i].1 else { continue };
            if glyph_ink_x(cx, r, (1.0, 1.0), excl).is_none() {
                sec.fails.push(format!("{what} 단어 {:?}: PowerPoint 에 {:?} 의 잉크가 없음", mw.text, want[i]));
            }
        }
        let first = mw.text.chars().find(|c| *c != '\u{2060}').unwrap();
        let last = mw.text.chars().rev().find(|c| *c != '\u{2060}').unwrap();
        // a left-out first or last mark with no ink was already reported above
        if matches!(cat(first), 'L' | 'N' | 'P') {
            if dropped.first() != Some(&0) {
                sec.diff(&format!("{what} 단어 {:?} 시작 x", mw.text), group[0].x0, mw.x0, 1.0);
            } else if let Some(r) = mw.chars[0].1 {
                if let Some((l, _)) = glyph_ink_x(cx, r, (2.0, 0.0), excl) {
                    sec.diff(&format!("{what} 단어 {:?} 시작 잉크", mw.text), l, r.x, 1.0);
                }
            }
        }
        if matches!(cat(last), 'L' | 'N' | 'P') {
            if dropped.last() != Some(&(want.len() - 1)) {
                sec.diff(&format!("{what} 단어 {:?} 끝 x", mw.text), group[m - 1].x1, mw.x1, 1.0);
            } else if let Some(r) = mw.chars[want.len() - 1].1 {
                if let Some((_, right)) = glyph_ink_x(cx, r, (0.0, 2.0), excl) {
                    sec.diff(&format!("{what} 단어 {:?} 끝 잉크", mw.text), right, r.right(), 1.0);
                }
            }
        }
    }
    if j != pws.len() {
        sec.fails.push(format!("{what}: 단어 수 deckc {}, PowerPoint 는 남는 단어 {:?}", mws.len(), pws[j..].iter().map(|w| &w.text).collect::<Vec<_>>()));
    }
}

fn text_checks(cx: &Ctx, bs: &[Block], words: &[Word], lines: &mut Section, ink: &mut Section, owned: &mut HashSet<usize>) {
    // word ownership: the block area holding the word's centre; two areas stop the tool
    let mut own: Vec<Vec<Word>> = vec![vec![]; bs.len()];
    for (wi, w) in words.iter().enumerate() {
        let (x, y) = ((w.x0 + w.x1) / 2.0, (w.y0 + w.y1) / 2.0);
        let hit: Vec<usize> = (0..bs.len()).filter(|i| contains(&bs[*i].area, x, y)).collect();
        assert!(hit.len() <= 1, "slide {}: word {:?} is in the areas of {:?}", cx.slide, w.text, hit.iter().map(|i| &bs[*i].id).collect::<Vec<_>>());
        if let Some(i) = hit.first() {
            own[*i].push(w.clone());
            owned.insert(wi);
        }
    }
    for (i, b) in bs.iter().enumerate() {
        let id = format!("slide {} {}", cx.slide, b.id);
        let excl = others(cx.sl, bs, i);
        let p = b.block.line;
        let desc = cx.fonts.asc_desc(&b.block.font, 400).1;
        let m = model_lines(cx.fonts, b);
        let pl = ppt_lines(&own[i], desc, b.block.size, p);
        let with: Vec<(usize, &MLine)> = m.iter().enumerate().filter(|(_, l)| !l.letters.is_empty()).collect();
        lines.count += 1;
        // (1)
        if with.len() != pl.len() {
            lines.fails.push(format!("{id}: 글자가 있는 줄 deckc {}, PowerPoint {}", with.len(), pl.len()));
        } else {
            for (li, ml) in &with {
                let Some((_, pws)) = pl.iter().find(|g| (g.0 - ml.baseline).abs() < p / 2.0) else {
                    lines.fails.push(format!("{id} 줄 {}: 기준선 {:.2} 근처에 PowerPoint 줄이 없다", li + 1, ml.baseline));
                    continue;
                };
                // (2)
                let pletters: String = pws.iter().map(|w| ln(&w.text)).collect();
                if pletters != ml.letters {
                    lines.fails.push(format!("{id} 줄 {}: 글자 deckc {:?}, PowerPoint {:?}", li + 1, ml.letters, pletters));
                    continue;
                }
                // (3)
                let pws: Vec<&Word> = pws.iter().collect();
                word_checks(cx, &format!("{id} 줄 {}", li + 1), &ml.words, &pws, &excl, lines);
                // (4)
                let Some(k) = ml.ink else { continue };
                let band = (ml.baseline - 0.75 * p - 1.0, ml.baseline + 0.25 * p + 1.0);
                if m.iter().enumerate().any(|(j, o)| j != *li && o.ink.is_some_and(|q| q[1] - 1.0 < band.1 && q[3] + 1.0 > band.0)) {
                    continue;
                }
                let x0 = b.frame.x.min(k[0] - 2.0);
                let x1 = b.frame.right().max(k[2] + 2.0);
                match ink_box(cx.b, cx.sl, Rect::new(x0, band.0, x1 - x0, band.1 - band.0), &excl) {
                    Some(e) => {
                        lines.diff(&format!("{id} 줄 {} 잉크 왼쪽", li + 1), e[0], k[0], 1.0);
                        lines.diff(&format!("{id} 줄 {} 잉크 오른쪽", li + 1), e[2], k[2], 1.0);
                    }
                    None => lines.fails.push(format!("{id} 줄 {}: PowerPoint 잉크 없음", li + 1)),
                }
            }
        }
        // 글자 잉크
        if let Some(k) = b.ink {
            match ink_box(cx.b, cx.sl, b.area, &excl) {
                Some(e) => {
                    for (s, got, want) in [("왼쪽", e[0], k.x), ("위", e[1], k.y), ("오른쪽", e[2], k.right()), ("아래", e[3], k.bottom())] {
                        ink.diff(&format!("{id} 잉크 {s}"), got, want, 1.0);
                    }
                }
                None => ink.fails.push(format!("{id}: PowerPoint 잉크 없음")),
            }
        }
    }
}

/// Weighted centre of a thin line near `at` (pt), across `span` (pt range on the other axis).
fn line_pos(cx: &Ctx, vertical: bool, at: f32, span: (f32, f32), colour: [u8; 3]) -> Option<f32> {
    let img = cx.b;
    let (lo, hi) = (((at - 3.0) * img.k) as i32, ((at + 3.0) * img.k) as i32);
    let (s0, s1) = ((span.0 * img.k) as i32, (span.1 * img.k) as i32);
    let (mut sum, mut wsum) = (0.0f64, 0.0f64);
    for q in lo..=hi {
        let mut score = 0.0f64;
        for t in (s0..s1).step_by(2) {
            let (px, py) = if vertical { (q, t) } else { (t, q) };
            let Some(c) = img.at(px, py) else { continue };
            let (fx, fy) = img.centre(px, py);
            let bg = bg_at(cx.sl, fx, fy);
            let toward = diff(c, bg) as f64 - diff(c, colour) as f64;
            if toward > 0.0 {
                score += toward;
            }
        }
        sum += score * (q as f64 + 0.5);
        wsum += score;
    }
    (wsum > 0.0).then(|| (sum / wsum) as f32 / img.k)
}

fn table_checks(cx: &Ctx, sec: &mut Section) {
    for e in &cx.sl.elems {
        let Some((xs, ys, bw)) = grid(e) else { continue };
        let id = format!("slide {} {}", cx.slide, e.id);
        if bw == 0.0 {
            sec.notes.push(format!("{id}: 선 없음(border.width 0) — 칸 채우기는 '색' 항목이 본다"));
            continue;
        }
        let Kind::Table { geom, .. } = &e.kind else { continue };
        let colour = geom.border.color.0;
        // sample along the middle of each row / column so text is not crossed
        for (k, x) in xs.iter().enumerate() {
            let span = (e.frame.y + 2.0, e.frame.bottom() - 2.0);
            match line_pos(cx, true, *x, span, colour) {
                Some(m) => sec.diff(&format!("{id} 세로선 {k}"), m, *x, 1.0),
                None => sec.fails.push(format!("{id} 세로선 {k}: PowerPoint 에서 찾지 못함")),
            }
        }
        for (k, y) in ys.iter().enumerate() {
            let span = (e.frame.x + 2.0, e.frame.right() - 2.0);
            match line_pos(cx, false, *y, span, colour) {
                Some(m) => sec.diff(&format!("{id} 가로선 {k}"), m, *y, 1.0),
                None => sec.fails.push(format!("{id} 가로선 {k}: PowerPoint 에서 찾지 못함")),
            }
        }
    }
}

/// An image edge in `im`: the first pixel line of `range` (from outside in) where half of the 20 samples
/// (at `across`, pixel positions along the line) differ from the background by more than 12.
fn find_edge(im: &Img, sl: &SlideLayout, across: &[i32], range: Vec<i32>, vertical: bool) -> Option<i32> {
    range.into_iter().find(|q| {
        let n = across
            .iter()
            .filter(|t| {
                let (px, py) = if vertical { (*q, **t) } else { (**t, *q) };
                let (fx, fy) = im.centre(px, py);
                im.at(px, py).is_some_and(|c| diff(c, bg_at(sl, fx, fy)) > 12)
            })
            .count();
        n * 2 >= across.len()
    })
}

fn image_checks(cx: &Ctx, sec: &mut Section) {
    for (ei, e) in cx.sl.elems.iter().enumerate() {
        let Kind::Image { rect, .. } = &e.kind else { continue };
        let id = format!("slide {} {}", cx.slide, e.id);
        let img = cx.b;
        let k = img.k;
        let r = *rect;
        let ys: Vec<i32> = (0..20).map(|t| ((r.y + r.h * (0.1 + 0.04 * t as f32)) * k) as i32).collect();
        let xs: Vec<i32> = (0..20).map(|t| ((r.x + r.w * (0.1 + 0.04 * t as f32)) * k) as i32).collect();
        // an edge on the slide border has no outside to step in from. On the outermost pixel line, the
        // samples where the deckc preview differs from the background by more than 12 tell: the picture
        // reaches that border when at half of them PowerPoint also differs from the background by more
        // than 12 and matches the preview (within 48, 2 px along the line). Some(true/false); None when
        // the picture is the background's colour there in the preview too
        let reaches = |vertical: bool, q: i32| -> Option<bool> {
            let (mut seen, mut ok) = (0, 0);
            for t in if vertical { &ys } else { &xs } {
                let (px, py) = if vertical { (q, *t) } else { (*t, q) };
                let (fx, fy) = img.centre(px, py);
                let bg = bg_at(cx.sl, fx, fy);
                let (Some(a), Some(c)) = (cx.a.at(px, py), img.at(px, py)) else { continue };
                if diff(a, bg) <= 12 {
                    continue;
                }
                seen += 1;
                let same = (-2..=2).any(|d| {
                    let (ax, ay) = if vertical { (px, py + d) } else { (px + d, py) };
                    cx.a.at(ax, ay).is_some_and(|a| diff(a, c) <= 48)
                });
                if same && diff(c, bg) > 12 {
                    ok += 1;
                }
            }
            (seen > 0).then_some(ok * 2 >= seen)
        };
        let (sw, sh) = (cx.b.w as f32 / k, cx.b.h as f32 / k);
        let span = |at: f32| ((at - 4.0) * k) as i32..=((at + 4.0) * k) as i32;
        let sides = [
            ("왼쪽", r.x, r.x <= 0.0, true, false),
            ("위", r.y, r.y <= 0.0, false, false),
            ("오른쪽", r.right(), r.right() >= sw, true, true),
            ("아래", r.bottom(), r.bottom() >= sh, false, true),
        ];
        for (s, want, border, vertical, far) in sides {
            let what = format!("{id} {s}");
            if border {
                let q = match (vertical, far) {
                    (true, false) | (false, false) => 0,
                    (true, true) => cx.b.w - 1,
                    (false, true) => cx.b.h - 1,
                };
                let at = if far { if vertical { sw } else { sh } } else { 0.0 };
                match reaches(vertical, q) {
                    Some(true) => sec.diff(&what, at, want.clamp(0.0, if vertical { sw } else { sh }), 1.0),
                    Some(false) => sec.fails.push(format!("{what}: 슬라이드 가장자리에 그림이 없다")),
                    None => sec.notes.push(format!("{what}: 그림 가장자리가 배경과 거의 같은 색이라 잴 수 없음(슬라이드 전체 비교가 본다)")),
                }
                continue;
            }
            let across = if vertical { &ys } else { &xs };
            let range: Vec<i32> = if far { span(want).rev().collect() } else { span(want).collect() };
            let to_pt = |q: i32| if far { (q + 1) as f32 / k } else { q as f32 / k };
            match (find_edge(cx.b, cx.sl, across, range.clone(), vertical), find_edge(cx.a, cx.sl, across, range, vertical).map(to_pt)) {
                // a picture whose own border is the background's colour (a white margin) shows its edge
                // inside the frame: the deckc preview's visible edge is then the place to compare
                (Some(q), Some(a)) if (a - want).abs() > 1.0 => {
                    sec.notes.push(format!("{what}: 그림 테두리가 배경색이라 보이는 가장자리(deckc {a:.2})가 틀({want:.2})과 다름 — 보이는 가장자리끼리 비교"));
                    sec.diff(&what, to_pt(q), a, 1.0);
                }
                (Some(q), _) => sec.diff(&what, to_pt(q), want, 1.0),
                (None, Some(_)) => sec.fails.push(format!("{what}: deckc 프리뷰에는 가장자리가 있는데 PowerPoint 에는 없다")),
                (None, None) => sec.notes.push(format!("{what}: 그림 가장자리가 배경과 거의 같은 색이라 두 그림 모두에서 잴 수 없음(아래 내용 비교가 본다)")),
            }
        }
        // the picture's content, which the edges miss when the picture is close to the background:
        // inside the frame 2 pt in, away from later elements, in 8 × 8 pt tiles, the mean colour of
        // the deckc tile against the mean of the same pixels in the PowerPoint image moved by up to
        // 2 px each way (1 pt, the edge tolerance), the closest of those 25. Resampling keeps a tile's
        // mean (deckc scales a picture bilinearly, PowerPoint more sharply), the move absorbs a crop
        // offset under 1 pt, and a missing subject moves the mean of a tile it covers by its own
        // contrast however pale it is
        let over: Vec<Rect> = cx.sl.elems.iter().skip(ei + 1).map(|o| o.extent().grow(1.0)).collect();
        let inner = Rect::new(r.x + 2.0, r.y + 2.0, r.w - 4.0, r.h - 4.0);
        let (x0, y0, x1, y1) = img.range(inner);
        let tile = (TILE * k) as i32;
        // per tile: pixel count, deckc sum, PowerPoint sums for the 25 moves
        let mut tiles: std::collections::BTreeMap<(i32, i32), (u64, [u64; 3], Vec<[u64; 3]>)> = Default::default();
        for py in y0..y1 {
            for px in x0..x1 {
                let (fx, fy) = img.centre(px, py);
                if over.iter().any(|o| contains(o, fx, fy)) {
                    continue;
                }
                let Some(a) = cx.a.at(px, py) else { continue };
                let moved: Vec<[u8; 3]> = (-2..=2).flat_map(|dy| (-2..=2).map(move |dx| (dx, dy))).map(|(dx, dy)| img.at((px + dx).clamp(0, img.w - 1), (py + dy).clamp(0, img.h - 1)).unwrap()).collect();
                let t = tiles.entry(((px - x0) / tile, (py - y0) / tile)).or_insert_with(|| (0, [0; 3], vec![[0; 3]; 25]));
                t.0 += 1;
                (0..3).for_each(|c| t.1[c] += a[c] as u64);
                for (m, b) in moved.iter().enumerate() {
                    (0..3).for_each(|c| t.2[m][c] += b[c] as u64);
                }
            }
        }
        // a tile cut short by the frame or a later element counts when it holds a quarter of a tile
        let full = (tile * tile) as u64;
        let score = |t: &(u64, [u64; 3], Vec<[u64; 3]>)| -> f32 {
            let n = t.0 as f32;
            t.2.iter().map(|b| (0..3).map(|c| (t.1[c] as f32 - b[c] as f32).abs() / n).fold(0.0, f32::max)).fold(f32::INFINITY, f32::min)
        };
        match tiles.iter().filter(|(_, t)| t.0 * 4 >= full).map(|(q, t)| (score(t), *q)).max_by(|a, b| a.0.total_cmp(&b.0)) {
            Some((m, (tx, ty))) => {
                let at = img.centre(x0 + tx * tile, y0 + ty * tile);
                sec.diff(&format!("{id} 내용(가장 다른 {TILE}pt 칸 평균색 채널 차이, 칸 왼쪽 위 {:.0},{:.0})", at.0, at.1), m, 0.0, IMAGE_TILE);
            }
            None => sec.notes.push(format!("{id} 내용: 잴 칸이 없음")),
        }
    }
}

/// Smallest slope difference at which a line chart point's x is measured (chart_checks)
const BEND: f32 = 0.1;

/// Side of the tiles in which a picture's content is compared, in pt (image_checks)
const TILE: f32 = 8.0;
/// Largest channel difference of a picture tile's mean colour (image_checks). On the PowerPoint exports the
/// worst tile is 6.7: a strongly coloured edge of the cover JPEG, whose chroma deckc's decoder and
/// PowerPoint's upsample differently. A missing subject whose colour is more than 8 from what is behind
/// it (#F5F5F5 on white: 10) fails; a paler one is below what the two renderers agree on.
const IMAGE_TILE: f32 = 8.0;

#[derive(Clone, Copy)]
enum Edge {
    Left,
    Top,
    Right,
    Bottom,
}

/// One edge of a filled rectangle of `colour`, measured near the expected rectangle `r`: on lines across
/// the middle 60% of the rectangle, the pixels within 48 of the colour in a window 3 pt either side of
/// the expected edge (not past the rectangle's middle) that show the colour (`shows`) are counted; the edge lies that many pixels in from the window's outer end. The
/// median over the lines is returned (a neighbour's anti-aliased edge then moves no line by more than a
/// pixel, unlike a bounding box).
fn edge_of(img: &Img, sl: &SlideLayout, r: Rect, edge: Edge, colour: [u8; 3]) -> Option<f32> {
    let k = img.k;
    let horizontal = matches!(edge, Edge::Left | Edge::Right);
    let (a0, a1) = if horizontal { (r.y + 0.2 * r.h, r.bottom() - 0.2 * r.h) } else { (r.x + 0.2 * r.w, r.right() - 0.2 * r.w) };
    let at = match edge {
        Edge::Left => r.x,
        Edge::Top => r.y,
        Edge::Right => r.right(),
        Edge::Bottom => r.bottom(),
    };
    // the window stops at the middle of the rectangle so a thin one (a legend line) is not overrun
    let mid = if horizontal { r.x + r.w / 2.0 } else { r.y + r.h / 2.0 };
    let (lo, hi) = match edge {
        Edge::Left | Edge::Top => (at - 3.0, (at + 3.0).min(mid)),
        Edge::Right | Edge::Bottom => ((at - 3.0).max(mid), at + 3.0),
    };
    let (w0, w1) = ((lo * k).round() as i32, (hi * k).round() as i32);
    let mut found: Vec<f32> = Vec::new();
    let mut lines: Vec<i32> = ((a0 * k).ceil() as i32..).take_while(|t| (*t as f32) < a1 * k).collect();
    if lines.is_empty() {
        // a rectangle under 2 px across: its middle pixel line
        lines.push((((a0 + a1) / 2.0) * k) as i32);
    }
    for t in lines {
        let n = (w0..w1)
            .filter(|q| {
                let (px, py) = if horizontal { (*q, t) } else { (t, *q) };
                shows(img, sl, px, py, colour)
            })
            .count() as i32;
        if n > 0 {
            found.push(match edge {
                Edge::Left | Edge::Top => (w1 - n) as f32 / k,
                Edge::Right | Edge::Bottom => (w0 + n) as f32 / k,
            });
        }
    }
    if found.is_empty() {
        return None;
    }
    found.sort_by(f32::total_cmp);
    Some(found[found.len() / 2])
}

/// A chart label's first visible glyph: its first L·N·P letter, advance x, and predicted ink.
fn first_glyph(fonts: &Fonts, l: &chart::Label) -> Option<(char, f32, Option<Rect>)> {
    let meas: Vec<String> = text::paragraphs(&l.block.runs).iter().map(|p| text::measurement(p).0).collect();
    let line = l.laid.lines.first()?;
    let mut gs: Vec<_> = line.glyphs.iter().collect();
    gs.sort_by_key(|g| g.start);
    gs.into_iter().find_map(|g| {
        let c = lnp_nfkc(&meas[line.para][g.start..g.end]).chars().next()?;
        Some((c, l.x + g.x, glyph_ink(fonts, g, l.x, l.base)))
    })
}

fn chart_checks(cx: &Ctx, words: &[Word], used: &mut HashSet<usize>, marks: &mut Section, labels: &mut Section) {
    for e in &cx.sl.elems {
        let Kind::Chart { geom: Some(g) } = &e.kind else { continue };
        let id = format!("slide {} {}", cx.slide, e.id);
        let n = e.node;
        // bars and line points
        if g.bar {
            for (i, j, r) in chart::bars(g, n) {
                if r.h <= 0.0 {
                    // a zero value draws nothing
                    continue;
                }
                let c = chart::series_color(n, i).0;
                for (s, edge, want) in [("왼쪽", Edge::Left, r.x), ("위", Edge::Top, r.y), ("오른쪽", Edge::Right, r.right()), ("아래", Edge::Bottom, r.bottom())] {
                    let what = format!("{id} 막대 {}·{} {s}", i + 1, j + 1);
                    match (edge_of(cx.b, cx.sl, r, edge, c), edge_of(cx.a, cx.sl, r, edge, c)) {
                        (Some(got), _) => marks.diff(&what, got, want, 1.0),
                        (None, Some(_)) => marks.fails.push(format!("{what}: PowerPoint 에서 찾지 못함")),
                        (None, None) => marks.notes.push(format!("{what}: 화소에 다 차지 않아 배경과 섞인 막대라 deckc 프리뷰에서도 잴 수 없음(슬라이드 전체 비교가 본다)")),
                    }
                }
            }
        } else {
            for i in 0..n.series.as_ref().map_or(0, |s| s.len()) {
                let c = chart::series_color(n, i).0;
                let pts = chart::points(g, n, i);
                let k = cx.b.k;
                let is_line = |px: i32, py: i32| shows(cx.b, cx.sl, px, py, c);
                // centre y of the line's pixels in the column at x (pt), searched 8 pt around y
                let y_at = |x: f32, y: f32| -> Option<f32> {
                    let px = (x * k) as i32;
                    let rows: Vec<i32> = (((y - 8.0) * k) as i32..=((y + 8.0) * k) as i32).filter(|py| is_line(px, *py)).collect();
                    (!rows.is_empty()).then(|| rows.iter().map(|r| *r as f32 + 0.5).sum::<f32>() / rows.len() as f32 / k)
                };
                // a straight line fitted to the measured centre of the segment between two points (every
                // pixel column from 20% to 80% of its run, away from the bends and caps): (slope, intercept)
                let fit = |a: (f32, f32), b: (f32, f32)| -> Option<(f32, f32)> {
                    let (mut n, mut sx, mut sy, mut sxx, mut sxy) = (0.0f64, 0.0, 0.0, 0.0, 0.0);
                    let cols = (((b.0 - a.0) * 0.6 * k) as i32).max(10);
                    for t in 0..=cols {
                        let f = 0.2 + 0.6 * t as f32 / cols as f32;
                        let x = a.0 + (b.0 - a.0) * f;
                        if let Some(y) = y_at(x, a.1 + (b.1 - a.1) * f) {
                            let (x, y) = (x as f64, y as f64);
                            (n, sx, sy, sxx, sxy) = (n + 1.0, sx + x, sy + y, sxx + x * x, sxy + x * y);
                        }
                    }
                    let den = n * sxx - sx * sx;
                    (n >= 4.0 && den.abs() > 1e-9).then(|| {
                        let m = (n * sxy - sx * sy) / den;
                        (m as f32, ((sy - m * sx) / n) as f32)
                    })
                };
                if pts.len() < 2 {
                    // one category: a line through one point has no segment, so neither deckc nor
                    // PowerPoint (no markers) draws anything there. Both images must agree on that
                    let what = format!("{id} 선 {} 점 1", i + 1);
                    let near = |im: &Img| {
                        let (x0, y0, x1, y1) = im.range(Rect::new(pts[0].0 - 3.0, pts[0].1 - 3.0, 6.0, 6.0));
                        (y0..y1).flat_map(|py| (x0..x1).map(move |px| (px, py))).filter(|(px, py)| shows(im, cx.sl, *px, *py, c)).count()
                    };
                    match (near(cx.a), near(cx.b)) {
                        (0, 0) => marks.notes.push(format!("{what}: 항목이 하나라 그리는 선이 없음(두 그림 모두 없음)")),
                        (a, b) => marks.fails.push(format!("{what}: 항목이 하나인 선 자리에 계열 색 화소 deckc {a}개, PowerPoint {b}개")),
                    }
                    continue;
                }
                let last = pts.len() - 1;
                let fits: Vec<Option<(f32, f32)>> = (0..last).map(|j| fit(pts[j], pts[j + 1])).collect();
                for (j, &(x, y)) in pts.iter().enumerate() {
                    let what = format!("{id} 선 {} 점 {}", i + 1, j + 1);
                    // a point is where its segments' fitted lines meet (an end point: its one segment's
                    // line at the point's x). The crossing's x moves by (intercept error) / (slope
                    // difference). On the PowerPoint exports the fits over every pixel column hold the
                    // intercept to under 0.08 pt: at a slope difference of 0.05 the crossings already
                    // scatter by 1.0–1.6 pt, at BEND (0.1) by under 0.8 pt. So x is measured when the
                    // slopes differ by BEND or more. Below that, moving the bend along x moves the drawn
                    // line by under BEND × shift (0.3 pt for a 3 pt shift), which the y check and the
                    // whole-slide pixels see as well as any picture of the line can: y only
                    let before = if j > 0 { Some(fits[j - 1]) } else { None };
                    let after = if j < last { Some(fits[j]) } else { None };
                    let slope = |o: (f32, f32)| (o.1 - y) / (o.0 - x);
                    let bend = j > 0 && j < last && (slope(pts[j - 1]) - slope(pts[j + 1])).abs() >= BEND;
                    match (before, after) {
                        (Some(Some((m1, c1))), Some(Some((m2, c2)))) if bend => {
                            let mx = (c2 - c1) / (m1 - m2);
                            marks.diff(&format!("{what} x"), mx, x, 1.0);
                            marks.diff(&format!("{what} y"), m1 * mx + c1, y, 1.0);
                        }
                        (Some(Some((m1, c1))), Some(Some((m2, c2)))) => {
                            marks.notes.push(format!("{what} x: 양쪽 선의 기울기 차이가 {BEND} 미만이라 꺾인 곳의 x 를 1pt 안으로 정할 수 없음(y 만 봄)"));
                            marks.diff(&format!("{what} y"), (m1 * x + c1 + m2 * x + c2) / 2.0, y, 1.0);
                        }
                        (Some(Some((m, c))), None) | (None, Some(Some((m, c)))) => marks.diff(&format!("{what} y"), m * x + c, y, 1.0),
                        _ => {
                            marks.fails.push(format!("{what}: 이웃 선을 PowerPoint 에서 찾지 못함"));
                            continue;
                        }
                    }
                    // an end point's x: where the round-capped line ends on its row (x ∓ lineWidth/2)
                    if j == 0 || j == last {
                        let py = (y * k) as i32;
                        let (from, to, step) = if j == 0 { (((x - 6.0) * k) as i32, ((x + 2.0) * k) as i32, 1) } else { (((x + 6.0) * k) as i32, ((x - 2.0) * k) as i32, -1) };
                        let end = |im: &Img| {
                            let mut q = from;
                            while q != to {
                                if (py - 1..=py + 1).any(|r| shows(im, cx.sl, q, r, c)) {
                                    return Some(if step > 0 { q as f32 / k } else { (q + 1) as f32 / k });
                                }
                                q += step;
                            }
                            None
                        };
                        let want = if j == 0 { x - g.line_width / 2.0 } else { x + g.line_width / 2.0 };
                        match (end(cx.b), end(cx.a)) {
                            (Some(e), _) => marks.diff(&format!("{what} 선 끝 x"), e, want, 1.0),
                            (None, Some(_)) => marks.fails.push(format!("{what}: 선 끝을 PowerPoint 에서 찾지 못함")),
                            (None, None) => marks.notes.push(format!("{what}: 선 끝이 그 자리의 눈금선·배경과 색으로 갈리지 않아 deckc 프리뷰에서도 잴 수 없음(슬라이드 전체 비교가 본다)")),
                        }
                    }
                }
            }
        }
        // labels: value axis, categories, legend, in that order
        let desc = g.desc;
        let all = g.values.iter().map(|l| ("값", l)).chain(g.categories.iter().map(|l| ("항목", l))).chain(g.legend_labels.iter().map(|l| ("범례", l)));
        for (kind, l) in all {
            let mut got: Vec<usize> = (0..words.len())
                .filter(|wi| !used.contains(wi))
                .filter(|wi| {
                    let w = &words[*wi];
                    (w.y1 - desc * g.s - l.base).abs() <= 1.5 && w.x0 >= l.x - 1.5 && w.x1 <= l.x + l.w + 1.5
                })
                .collect();
            got.sort_by(|a, b| words[*a].x0.total_cmp(&words[*b].x0));
            let what = format!("{id} {kind} 글자 {:?}", l.text);
            if got.is_empty() {
                labels.fails.push(format!("{what}: PowerPoint 에서 찾지 못함 (deckc 시작 x {:.2}, 기준선 {:.2})", l.x, l.base));
                continue;
            }
            used.extend(got.iter().copied());
            let text: String = got.iter().map(|wi| ln(&words[*wi].text)).collect();
            if text != ln(&l.text) {
                labels.fails.push(format!("{what}: PowerPoint 글자 {text:?}"));
                continue;
            }
            let first = &words[got[0]];
            // the start is the first visible glyph's (a leading space has no word box)
            let Some((c0, gx, ink)) = first_glyph(cx.fonts, l) else { continue };
            if cat(c0) == 'P' && lnp_nfkc(&first.text).chars().next() != Some(c0) {
                // pdftotext left that mark out (`_` of `_x0041_`): its ink edge in the PowerPoint pixels,
                // away from the legend key
                let keys: Vec<Rect> = (0..g.legend_labels.len()).map(|i| g.key(i).grow(1.0)).collect();
                match ink.and_then(|r| glyph_ink_x(cx, r, (1.5, 0.0), &keys)) {
                    Some((x, _)) => labels.diff(&format!("{what} 시작 잉크 (pdftotext 가 {c0:?} 를 빠뜨림)"), x, ink.unwrap().x, 1.5),
                    None => labels.fails.push(format!("{what}: PowerPoint 에 첫 글자 {c0:?} 의 잉크가 없음")),
                }
            } else {
                labels.diff(&format!("{what} 시작 x"), first.x0, gx, 1.5);
            }
            labels.diff(&format!("{what} 기준선"), first.y1 - desc * g.s, l.base, 1.5);
        }
        for i in 0..g.legend_labels.len() {
            let k = g.key(i);
            let c = chart::series_color(n, i).0;
            for (s, edge, want) in [("왼쪽", Edge::Left, k.x), ("위", Edge::Top, k.y), ("오른쪽", Edge::Right, k.right()), ("아래", Edge::Bottom, k.bottom())] {
                let what = format!("{id} 범례 표시 {} {s}", i + 1);
                match (edge_of(cx.b, cx.sl, k, edge, c), edge_of(cx.a, cx.sl, k, edge, c)) {
                    (Some(got), _) => labels.diff(&what, got, want, 1.5),
                    (None, Some(_)) => labels.fails.push(format!("{what}: PowerPoint 에서 찾지 못함")),
                    (None, None) => labels.notes.push(format!("{what}: deckc 프리뷰에서도 잴 수 없음(슬라이드 전체 비교가 본다)")),
                }
            }
        }
    }
}

/// tests.md 6 "슬라이드 전체" for two images of the same size: returns (unmatched count, total, largest
/// blob w×h, diff image).
fn whole_slide(a: &Img, b: &Img) -> (usize, usize, (i32, i32), Vec<u8>) {
    let (w, h) = (a.w, a.h);
    let matched = |p: &Img, q: &Img, x: i32, y: i32| {
        let c = p.at(x, y).unwrap();
        for dy in -2..=2 {
            for dx in -2..=2 {
                if q.at(x + dx, y + dy).is_some_and(|d| diff(c, d) <= 48) {
                    return true;
                }
            }
        }
        false
    };
    let mut bad = vec![false; (w * h) as usize];
    for y in 0..h {
        for x in 0..w {
            bad[(y * w + x) as usize] = !matched(a, b, x, y) || !matched(b, a, x, y);
        }
    }
    let count = bad.iter().filter(|v| **v).count();
    // 8-connected blobs
    let mut seen = vec![false; bad.len()];
    let mut largest = (0, 0);
    for start in 0..bad.len() {
        if !bad[start] || seen[start] {
            continue;
        }
        let (mut x0, mut y0, mut x1, mut y1) = (i32::MAX, i32::MAX, 0, 0);
        let mut stack = vec![start];
        seen[start] = true;
        while let Some(i) = stack.pop() {
            let (x, y) = (i as i32 % w, i as i32 / w);
            (x0, y0, x1, y1) = (x0.min(x), y0.min(y), x1.max(x), y1.max(y));
            for dy in -1..=1 {
                for dx in -1..=1 {
                    let (nx, ny) = (x + dx, y + dy);
                    if nx >= 0 && ny >= 0 && nx < w && ny < h {
                        let j = (ny * w + nx) as usize;
                        if bad[j] && !seen[j] {
                            seen[j] = true;
                            stack.push(j);
                        }
                    }
                }
            }
        }
        let (bw, bh) = (x1 - x0 + 1, y1 - y0 + 1);
        if bw.max(bh) > largest.0.max(largest.1) {
            largest = (bw, bh);
        }
    }
    // overlay: PowerPoint image faded, differing pixels red
    let mut out = Vec::with_capacity((w * h * 3) as usize);
    for (i, c) in b.rgb.iter().enumerate() {
        if bad[i] {
            out.extend_from_slice(&[230, 0, 0]);
        } else {
            out.extend(c.iter().map(|v| 160 + (*v as u16 * 95 / 255) as u8));
        }
    }
    (count, (w * h) as usize, largest, out)
}

fn write_png(path: &Path, w: i32, h: i32, rgb: &[u8]) {
    let f = std::fs::File::create(path).unwrap();
    let mut e = png::Encoder::new(std::io::BufWriter::new(f), w as u32, h as u32);
    e.set_color(png::ColorType::Rgb);
    e.set_depth(png::BitDepth::Eight);
    e.write_header().unwrap().write_image_data(rgb).unwrap();
}

/// tests.md 6 "색", in one image.
fn colour_checks(cx: &Ctx, img: &Img, who: &str, bs: &[Block], sec: &mut Section) {
    let sl = cx.sl;
    let size = (img.w as f32 / img.k, img.h as f32 / img.k);
    // where an element paints, 1 pt wider for anti-aliasing: a text box only where its glyphs' ink is
    let painted = |e: &Elem| -> Option<Rect> {
        match &e.kind {
            Kind::Text { .. } => e.placed_text().and_then(|p| p.ink()).map(|r| r.grow(1.0)),
            _ => Some(e.extent().grow(1.0)),
        }
    };
    // what is drawn on top of element k
    let later = |k: usize| -> Vec<Rect> { sl.elems.iter().skip(k + 1).filter_map(painted).collect() };
    // points every 4 pt inside `r` (corner radius `radius`) at least `d` pt from its edge and corner arcs
    let sample = |sec: &mut Section, what: &str, r: Rect, radius: f32, d: f32, want: [u8; 3], excl: &[Rect]| {
        let mut worst = 0;
        let mut at = (0.0, 0.0);
        let mut n = 0;
        for y in steps(r.y, r.bottom(), d) {
            for x in steps(r.x, r.right(), d) {
                let corner = {
                    let (dx, dy) = ((r.x + radius - x).max(x - (r.right() - radius)).max(0.0), (r.y + radius - y).max(y - (r.bottom() - radius)).max(0.0));
                    radius > 0.0 && dx > 0.0 && dy > 0.0 && dx.hypot(dy) > radius - d
                };
                if !corner && !excl.iter().any(|e| contains(e, x, y)) {
                    if let Some(c) = img.at((x * img.k) as i32, (y * img.k) as i32) {
                        if diff(c, want) > worst {
                            (worst, at) = (diff(c, want), (x, y));
                        }
                        n += 1;
                    }
                }
            }
        }
        if n == 0 {
            sec.notes.push(format!("{who} {what}: 다른 요소에 모두 가려 잴 점이 없음"));
        } else {
            sec.count += 1;
            sec.worst = sec.worst.max(worst as f32);
            if worst > 8 {
                sec.fails.push(format!("{who} {what}: 기대 {} 와 채널 차이 {worst} > 8 ({n}점 중 가장 큰 곳 {:.0},{:.0})", hex(Hex(want)), at.0, at.1));
            }
        }
    };
    // points on a stroke's centre line, skipping those under a later element: every channel within 24
    let stroke = |sec: &mut Section, what: &str, pts: Vec<(f32, f32)>, want: Hex, over: &[Rect]| {
        let seen: Vec<[u8; 3]> = pts.iter().filter(|(x, y)| !over.iter().any(|r| contains(r, *x, *y))).filter_map(|(x, y)| img.at((x * img.k) as i32, (y * img.k) as i32)).collect();
        if seen.is_empty() {
            sec.notes.push(format!("{who} {what}: 다른 요소에 모두 가려 잴 점이 없음"));
            return;
        }
        let worst = seen.iter().map(|c| diff(*c, want.0)).max().unwrap();
        sec.count += 1;
        if worst > 24 {
            sec.fails.push(format!("{who} {what}: 기대 {} 와 채널 차이 {worst} > 24", hex(want)));
        }
    };
    let bgc = sl.node.background.unwrap_or(Hex([255, 255, 255])).0;
    let all: Vec<Rect> = sl.elems.iter().filter_map(painted).collect();
    sample(sec, &format!("slide {} 배경", cx.slide), Rect::new(0.0, 0.0, size.0, size.1), 0.0, 2.0, bgc, &all);
    for (k, e) in sl.elems.iter().enumerate() {
        match &e.kind {
            Kind::Box => {
                let n = e.node;
                let bwid = n.border.map_or(0.0, |b| b.width);
                if let Some(f) = n.fill {
                    let d = 2f32.max(bwid);
                    let radius = n.radius.unwrap_or(0.0).min(e.frame.w / 2.0).min(e.frame.h / 2.0);
                    sample(sec, &format!("slide {} {} 채우기", cx.slide, e.id), e.frame, radius, d, f.0, &later(k));
                }
                if let Some(b) = n.border {
                    let f = e.frame;
                    let radius = n.radius.unwrap_or(0.0).min(f.w / 2.0).min(f.h / 2.0);
                    stroke(sec, &format!("slide {} {} 테두리", cx.slide, e.id), edge_points(f, radius), b.color, &later(k));
                }
            }
            Kind::Line { horizontal, stroke: st } => {
                let f = e.frame;
                let len = if *horizontal { f.w } else { f.h };
                let pts = steps(0.0, len, 2.0).into_iter().map(|t| if *horizontal { (f.x + t, f.y + f.h / 2.0) } else { (f.x + f.w / 2.0, f.y + t) }).collect();
                stroke(sec, &format!("slide {} {} 선", cx.slide, e.id), pts, st.color, &later(k));
            }
            Kind::Table { geom, .. } => {
                let d = 2f32.max(geom.border.width);
                for (r, row) in geom.cells.iter().enumerate() {
                    for (c, cell) in row.iter().enumerate() {
                        let Some(f) = cell.fill else { continue };
                        let (_, rect) = e.placed_cell(r, c).unwrap();
                        let text: Vec<Rect> = bs.iter().filter(|b| b.elem == k && b.id.ends_with(&format!(" r{}c{}", r + 1, c + 1))).filter_map(|b| b.ink.map(|r| r.grow(1.0))).collect();
                        let excl: Vec<Rect> = later(k).into_iter().chain(text).collect();
                        sample(sec, &format!("slide {} {} r{}c{} 채우기", cx.slide, e.id, r + 1, c + 1), rect, 0.0, d, f.0, &excl);
                    }
                }
            }
            _ => {}
        }
    }
    // text colour per run
    for (i, b) in bs.iter().enumerate() {
        let excl = others(sl, bs, i);
        let mut rects: Vec<(usize, Rect)> = Vec::new();
        for (li, l) in b.placed.laid.lines.iter().enumerate() {
            let (lx, bl) = (b.placed.line_x(li), b.placed.baseline(li));
            for (gi, g) in l.glyphs.iter().enumerate() {
                if let Some(r) = glyph_ink(cx.fonts, g, lx, bl) {
                    rects.push((l.glyph_runs[gi], r));
                }
            }
        }
        for (ri, run) in b.block.runs.iter().enumerate() {
            let mine: Vec<Rect> = rects.iter().filter(|(r, _)| *r == ri).map(|(_, r)| *r).collect();
            if mine.is_empty() {
                continue;
            }
            let other: Vec<Rect> = rects.iter().filter(|(r, _)| b.block.runs[*r].color != run.color).map(|(_, r)| r.grow(1.0)).collect();
            let mut best: Option<([u8; 3], i32)> = None;
            for r in &mine {
                let (x0, y0, x1, y1) = img.range(*r);
                for py in y0..y1 {
                    for px in x0..x1 {
                        let (fx, fy) = img.centre(px, py);
                        if other.iter().chain(excl.iter()).any(|q| contains(q, fx, fy)) {
                            continue;
                        }
                        let c = img.at(px, py).unwrap();
                        let d = diff(c, bg_at(sl, fx, fy));
                        if d > 64 && best.is_none_or(|(_, bd)| d > bd) {
                            best = Some((c, d));
                        }
                    }
                }
            }
            let what = format!("{who} slide {} {} run {} 글자색", cx.slide, b.id, ri + 1);
            match best {
                Some((c, _)) => {
                    let d = diff(c, run.color.0);
                    sec.count += 1;
                    if d > 24 {
                        sec.fails.push(format!("{what}: 기대 {} 와 채널 차이 {d} > 24", hex(run.color)));
                    }
                }
                None => sec.notes.push(format!("{what}: 잴 수 있는 잉크 화소가 없음")),
            }
        }
    }
}

fn edge_points(f: Rect, radius: f32) -> Vec<(f32, f32)> {
    let mut v = Vec::new();
    let mut t = radius.max(2.0);
    while t <= f.w - radius.max(2.0) {
        v.push((f.x + t, f.y));
        v.push((f.x + t, f.bottom()));
        t += 4.0;
    }
    let mut t = radius.max(2.0);
    while t <= f.h - radius.max(2.0) {
        v.push((f.x, f.y + t));
        v.push((f.right(), f.y + t));
        t += 4.0;
    }
    v
}

fn ppt_png(dir: &Path, n: usize, pages: usize) -> PathBuf {
    let width = pages.to_string().len();
    for w in [width, 1, 2, 3] {
        let p = dir.join(format!("p-{n:0w$}.png"));
        if p.exists() {
            return p;
        }
    }
    panic!("no PowerPoint image for slide {n} in {}", dir.display());
}

fn main() {
    let a: Vec<String> = std::env::args().collect();
    if a.len() != 7 {
        eprintln!("usage: deckc-compare <deck.json> <deckc-png-dir> <ppt-png-dir> <ppt.xhtml> <out-dir> <name>");
        std::process::exit(2);
    }
    let (deck_path, a_dir, b_dir, xhtml, out_dir, name) = (&a[1], Path::new(&a[2]), Path::new(&a[3]), &a[4], Path::new(&a[5]), &a[6]);
    let mut input = check::read(deck_path).unwrap_or_else(|d| panic!("{deck_path}: input errors {d:?}"));
    let slides = layout::layout(&input.deck, &mut input.fonts, &input.images, &input.base, &mut layout::Cache::default());
    let pages = words(&std::fs::read_to_string(xhtml).unwrap());
    assert_eq!(pages.len(), slides.len(), "PowerPoint PDF has {} pages, deck has {} slides", pages.len(), slides.len());
    let mut sec_lines = Section::new("줄바꿈 (글자 있는 줄 수·줄 글자·단어·줄 잉크 끝, 1.0pt)");
    let mut sec_ink = Section::new("글자 잉크 (덩어리 네 변, 1.0pt)");
    let mut sec_table = Section::new("표 (행·칸 선 위치, 1.0pt)");
    let mut sec_image = Section::new("이미지 (그림 사각형 변 1.0pt, 내용 8pt 칸 평균색 채널 차이 8)");
    let mut sec_marks = Section::new("차트 막대·선 (막대 변, 꺾은선 점, 1.0pt)");
    let mut sec_labels = Section::new("차트 글자·범례 (시작 x·기준선, 범례 표시 상자, 1.5pt)");
    let mut sec_whole = Section::new("슬라이드 전체 (맞지 않는 화소 0.1% 이하, 덩어리 6×6px 안)");
    let mut sec_colour = Section::new("색 (채우기 8, 선·테두리·글자 24)");
    std::fs::create_dir_all(out_dir).unwrap();
    for (si, sl) in slides.iter().enumerate() {
        let n = si + 1;
        let img_a = Img::load(&a_dir.join(format!("slide-{n}.png")));
        let img_b = Img::load(&ppt_png(b_dir, n, slides.len()));
        let bs = blocks(sl);
        let ws = &pages[si];
        let mut used = HashSet::new();
        let cx = Ctx { sl, a: &img_a, b: &img_b, fonts: &input.fonts, slide: n };
        text_checks(&cx, &bs, ws, &mut sec_lines, &mut sec_ink, &mut used);
        table_checks(&cx, &mut sec_table);
        image_checks(&cx, &mut sec_image);
        chart_checks(&cx, ws, &mut used, &mut sec_marks, &mut sec_labels);
        colour_checks(&cx, &img_a, "deckc", &bs, &mut sec_colour);
        colour_checks(&cx, &img_b, "PowerPoint", &bs, &mut sec_colour);
        if (img_a.w, img_a.h) != (img_b.w, img_b.h) {
            sec_whole.count += 1;
            sec_whole.fails.push(format!("slide {n}: 그림 크기가 다르다(deckc {}×{}, 비교 대상 {}×{})", img_a.w, img_a.h, img_b.w, img_b.h));
            continue;
        }
        let (bad, total, largest, overlay) = whole_slide(&img_a, &img_b);
        write_png(&out_dir.join(format!("{name}-diff-{n}.png")), img_b.w, img_b.h, &overlay);
        let ratio = bad as f32 / total as f32 * 100.0;
        sec_whole.count += 1;
        sec_whole.worst = sec_whole.worst.max(ratio);
        sec_whole.rows.push(format!("| {n} | {bad} | {ratio:.3}% | {}×{} | `{name}-diff-{n}.png` |", largest.0, largest.1));
        if ratio > 0.1 || largest.0 > 6 || largest.1 > 6 {
            sec_whole.fails.push(format!("slide {n}: 맞지 않는 화소 {bad}개({ratio:.3}%), 가장 큰 덩어리 {}×{}px", largest.0, largest.1));
        }
    }
    let secs = [&sec_lines, &sec_ink, &sec_table, &sec_image, &sec_marks, &sec_labels, &sec_whole, &sec_colour];
    let pass = secs.iter().all(|s| s.fails.is_empty());
    let mut md = String::new();
    writeln!(md, "# {name}: deckc 프리뷰 vs PowerPoint\n").unwrap();
    writeln!(md, "덱 `{deck_path}`, deckc 그림 `{}`, PowerPoint 그림 `{}`, 단어 `{xhtml}`. 조건은 명세 tests.md 6절.\n", a_dir.display(), b_dir.display()).unwrap();
    writeln!(md, "**결과: {}**\n", if pass { "통과" } else { "실패" }).unwrap();
    writeln!(md, "| 항목 | 잰 수 | 가장 큰 차이 | 실패 |\n|---|---|---|---|").unwrap();
    for s in &secs {
        writeln!(md, "| {} | {} | {:.2} | {} |", s.title, s.count, s.worst, s.fails.len()).unwrap();
    }
    for s in &secs {
        writeln!(md, "\n## {}\n", s.title).unwrap();
        if !s.rows.is_empty() {
            writeln!(md, "| 슬라이드 | 맞지 않는 화소 | 비율 | 가장 큰 덩어리 | 그림 |\n|---|---|---|---|---|").unwrap();
            for r in &s.rows {
                writeln!(md, "{r}").unwrap();
            }
            writeln!(md).unwrap();
        }
        for f in &s.fails {
            writeln!(md, "- 실패: {f}").unwrap();
        }
        for f in &s.notes {
            writeln!(md, "- 참고: {f}").unwrap();
        }
        if s.fails.is_empty() && s.notes.is_empty() && s.rows.is_empty() {
            writeln!(md, "모두 조건 안.").unwrap();
        }
    }
    let path = out_dir.join(format!("{name}.md"));
    std::fs::write(&path, md).unwrap();
    println!("{}: {}", path.display(), if pass { "통과" } else { "실패" });
    std::process::exit(if pass { 0 } else { 1 });
}
