//! The text model (spec/text.md): measurement string, shaping, line breaking, word-broken lines,
//! line positions, intrinsic widths and ink. Lint, layout, `.pptx` and preview all use this.

use crate::fonts::Fonts;
use crate::ir::Hex;
use crate::report::Rect;
use cosmic_text::{Attrs, Buffer, Family, FeatureTag, FontFeatures, LayoutGlyph, Metrics, Shaping, Weight, Wrap};
use std::collections::BTreeSet;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Align {
    Left,
    Center,
    Right,
}

impl Align {
    pub fn parse(s: &str) -> Align {
        match s {
            "center" => Align::Center,
            "right" => Align::Right,
            _ => Align::Left,
        }
    }
}

/// One run of a text block after values are resolved (spec/ir.md 4).
#[derive(Clone, Debug)]
pub struct TRun {
    pub text: String,
    pub weight: i64,
    pub color: Hex,
}

/// A text block: a text box, a table cell, or one chart label.
#[derive(Clone, Debug)]
pub struct Block {
    pub font: String,
    pub size: f32,
    /// exact line pitch `P` (an integer number of points)
    pub line: f32,
    pub align: Align,
    pub runs: Vec<TRun>,
}

#[derive(Clone, Debug)]
pub struct Line {
    /// paragraph index (read by the PowerPoint comparison tests to find each glyph's characters)
    #[cfg_attr(not(test), allow(dead_code))]
    pub para: usize,
    pub glyphs: Vec<LayoutGlyph>,
    /// source run of each glyph
    pub glyph_runs: Vec<usize>,
    /// line width `lw` (text.md 4)
    pub lw: f32,
    /// line text (text.md 4)
    pub text: String,
    /// word-broken line: (word, word width)
    pub broken: Option<(String, f32)>,
    /// ink relative to (line start x, baseline): left, top, right, bottom
    pub ink: Option<[f32; 4]>,
    /// `A_i`: highest ink above the baseline over this line's glyphs (text.md 7)
    pub ascent: Option<f32>,
}

#[derive(Clone, Debug)]
pub struct Laid {
    pub lines: Vec<Line>,
    pub pitch: f32,
}

fn is_hangul(c: char) -> bool {
    matches!(c, '\u{AC00}'..='\u{D7A3}' | '\u{1100}'..='\u{11FF}' | '\u{3130}'..='\u{318F}')
}

/// The measurement string (text.md 2) of chars owned by runs: WORD JOINER between a Hangul
/// character and a non-space neighbour; the joiner takes the run of the character before it.
/// Returns the string and the run owning each byte.
pub fn measurement(chars: &[(char, usize)]) -> (String, Vec<usize>) {
    let mut s = String::new();
    let mut owner = Vec::new();
    let mut prev: Option<(char, usize)> = None;
    for &(c, r) in chars {
        if let Some((p, pr)) = prev {
            if (is_hangul(p) || is_hangul(c)) && !p.is_whitespace() && !c.is_whitespace() {
                s.push('\u{2060}');
                owner.extend(std::iter::repeat_n(pr, '\u{2060}'.len_utf8()));
            }
        }
        s.push(c);
        owner.extend(std::iter::repeat_n(r, c.len_utf8()));
        prev = Some((c, r));
    }
    (s, owner)
}

/// Paragraphs (text.md 1): run characters split at U+000A, each char tagged with its run.
pub fn paragraphs(runs: &[TRun]) -> Vec<Vec<(char, usize)>> {
    let mut out = vec![Vec::new()];
    for (ri, r) in runs.iter().enumerate() {
        for c in r.text.chars() {
            if c == '\n' {
                out.push(Vec::new());
            } else {
                out.last_mut().unwrap().push((c, ri));
            }
        }
    }
    out
}

fn features() -> FontFeatures {
    let mut f = FontFeatures::new();
    f.disable(FeatureTag::KERNING);
    f.disable(FeatureTag::new(b"calt"));
    f.disable(FeatureTag::new(b"clig"));
    f
}

/// Shapes one measured string with per-byte run owners. `wrap` = Some(W) wraps at W.
fn shape(fonts: &mut Fonts, b: &Block, text: &str, owner: &[usize], wrap: Option<f32>) -> Buffer {
    let fs = &mut fonts.system;
    let mut buf = Buffer::new(fs, Metrics::new(b.size, b.line));
    match wrap {
        Some(w) => {
            buf.set_wrap(Wrap::WordOrGlyph);
            buf.set_size(Some(w), None);
        }
        None => {
            buf.set_wrap(Wrap::None);
            buf.set_size(None, None);
        }
    }
    let feats = features();
    let attrs = |ri: usize| {
        let wgt = b.runs.get(ri).map_or(400, |r| r.weight);
        Attrs::new()
            .family(Family::Name(&b.font))
            .weight(if wgt == 700 { Weight::BOLD } else { Weight::NORMAL })
            .font_features(feats.clone())
            .metadata(ri)
    };
    let mut spans: Vec<(&str, Attrs)> = Vec::new();
    let mut start = 0;
    let bytes = text.len();
    while start < bytes {
        let r = owner[start];
        let mut end = start;
        while end < bytes && owner[end] == r {
            end += 1;
        }
        // keep char boundaries: owners are per byte and equal within a char
        spans.push((&text[start..end], attrs(r)));
        start = end;
    }
    buf.set_rich_text(spans, &attrs(0), Shaping::Advanced, None);
    buf.shape_until_scroll(fs, false);
    buf
}

fn is_ws_glyph(text: &str, g: &LayoutGlyph) -> bool {
    text[g.start..g.end].chars().all(char::is_whitespace)
}

/// Line width `lw` (text.md 4).
fn line_width(text: &str, glyphs: &[LayoutGlyph]) -> f32 {
    glyphs.iter().filter(|g| !is_ws_glyph(text, g)).map(|g| g.x + g.w).fold(0.0f32, f32::max)
}

/// Width of a measured string shaped on one line (`Wrap::None`).
fn width_nowrap(fonts: &mut Fonts, b: &Block, text: &str, owner: &[usize]) -> f32 {
    if text.is_empty() {
        return 0.0;
    }
    let buf = shape(fonts, b, text, owner, None);
    buf.layout_runs().map(|r| line_width(r.text, r.glyphs)).fold(0.0, f32::max)
}

/// Break opportunities (byte offsets) of a measured string (UAX #14).
fn opportunities(text: &str) -> BTreeSet<usize> {
    unicode_linebreak::linebreaks(text).map(|(i, _)| i).collect()
}

/// Glyph ink box in font units scaled, relative to the glyph origin: (xMin, -yMax, xMax, -yMin).
fn glyph_box(fonts: &Fonts, g: &LayoutGlyph) -> Option<[f32; 4]> {
    let data = fonts.bytes.get(&g.font_id)?;
    let face = ttf_parser::Face::parse(data, 0).ok()?;
    let bb = face.glyph_bounding_box(ttf_parser::GlyphId(g.glyph_id))?;
    let s = g.font_size / face.units_per_em() as f32;
    Some([bb.x_min as f32 * s, -(bb.y_max as f32) * s, bb.x_max as f32 * s, -(bb.y_min as f32) * s])
}

/// Lays a block out. `wrap` is the wrap width `W`; None (max-content) or W < 1 means no wrapping.
pub fn lay(fonts: &mut Fonts, b: &Block, wrap: Option<f32>) -> Laid {
    let wrap = wrap.filter(|w| *w >= 1.0);
    let mut lines = Vec::new();
    for (pi, para) in paragraphs(&b.runs).iter().enumerate() {
        let (text, owner) = measurement(para);
        let buf = shape(fonts, b, &text, &owner, wrap);
        let opps = opportunities(&text);
        let mut plines: Vec<Line> = Vec::new();
        for run in buf.layout_runs() {
            let glyphs: Vec<LayoutGlyph> = run.glyphs.to_vec();
            let glyph_runs = glyphs.iter().map(|g| g.metadata).collect();
            let lw = line_width(run.text, run.glyphs);
            let (st, en) = (glyphs.iter().map(|g| g.start).min().unwrap_or(0), glyphs.iter().map(|g| g.end).max().unwrap_or(0));
            let ltext = run.text[st..en].replace('\u{2060}', "").trim_end_matches(char::is_whitespace).to_string();
            let mut ink: Option<[f32; 4]> = None;
            let mut ascent: Option<f32> = None;
            for g in &glyphs {
                if let Some(bb) = glyph_box(fonts, g) {
                    let ox = g.x + g.font_size * g.x_offset;
                    let oy = g.y - g.font_size * g.y_offset;
                    let r = [ox + bb[0], oy + bb[1], ox + bb[2], oy + bb[3]];
                    ink = Some(match ink {
                        None => r,
                        Some(i) => [i[0].min(r[0]), i[1].min(r[1]), i[2].max(r[2]), i[3].max(r[3])],
                    });
                    let a = -bb[1] - oy;
                    ascent = Some(ascent.map_or(a, |x: f32| x.max(a)));
                }
            }
            plines.push(Line { para: pi, glyphs, glyph_runs, lw, text: ltext, broken: None, ink, ascent });
        }
        if plines.is_empty() {
            plines.push(Line { para: pi, glyphs: vec![], glyph_runs: vec![], lw: 0.0, text: String::new(), broken: None, ink: None, ascent: None });
        }
        // word-broken lines (text.md 4): the next line of the paragraph starts where UAX #14 gives no opportunity
        for i in 0..plines.len().saturating_sub(1) {
            let Some(next) = plines[i + 1].glyphs.iter().map(|g| g.start).min() else { continue };
            if opps.contains(&next) {
                continue;
            }
            let prev = opps.range(..next).next_back().copied().unwrap_or(0);
            let nxt = opps.range(next + 1..).next().copied().unwrap_or(text.len());
            let mut wend = nxt;
            while wend > prev && text[..wend].ends_with(char::is_whitespace) {
                wend = text[..wend].char_indices().next_back().map_or(prev, |(k, _)| k);
            }
            let wtext = &text[prev..wend];
            let ww = width_nowrap(fonts, b, wtext, &owner[prev..wend]);
            plines[i].broken = Some((wtext.replace('\u{2060}', ""), ww));
        }
        lines.extend(plines);
    }
    Laid { lines, pitch: b.line }
}

/// (min-content, max-content) widths (text.md 6).
pub fn intrinsic(fonts: &mut Fonts, b: &Block) -> (f32, f32) {
    let mut m = 0.0f32;
    let mut mw = 0.0f32;
    let mut any = false;
    for para in paragraphs(&b.runs) {
        let (text, owner) = measurement(&para);
        any = true;
        m = m.max(width_nowrap(fonts, b, &text, &owner));
        let opps: Vec<usize> = opportunities(&text).into_iter().collect();
        let mut prev = 0;
        for &o in opps.iter().chain(std::iter::once(&text.len())) {
            if o <= prev {
                continue;
            }
            let mut end = o;
            while end > prev && text[..end].ends_with(char::is_whitespace) {
                end = text[..end].char_indices().next_back().map_or(prev, |(k, _)| k);
            }
            if end > prev {
                mw = mw.max(width_nowrap(fonts, b, &text[prev..end], &owner[prev..end]));
            }
            prev = o;
        }
    }
    if !any {
        return (0.0, 0.0);
    }
    ((mw + 0.5).ceil(), (m + 0.5).ceil())
}

/// A laid-out block placed at (bx, by) with wrap width `w` for alignment.
pub struct Placed<'a> {
    pub laid: &'a Laid,
    pub bx: f32,
    pub by: f32,
    pub w: f32,
    pub align: Align,
}

impl Placed<'_> {
    pub fn baseline(&self, i: usize) -> f32 {
        self.by + (i as f32 + 0.75) * self.laid.pitch
    }
    /// Line start x (text.md 5).
    pub fn line_x(&self, i: usize) -> f32 {
        let lw = self.laid.lines[i].lw;
        match self.align {
            Align::Left => self.bx,
            Align::Center => self.bx + (self.w - lw) / 2.0,
            Align::Right => self.bx + self.w - lw,
        }
    }
    /// The ink rectangle (text.md 7), None when the block has no ink.
    pub fn ink(&self) -> Option<Rect> {
        let mut acc: Option<[f32; 4]> = None;
        for (i, l) in self.laid.lines.iter().enumerate() {
            if let Some(k) = l.ink {
                let (x, y) = (self.line_x(i), self.baseline(i));
                let r = [x + k[0], y + k[1], x + k[2], y + k[3]];
                acc = Some(match acc {
                    None => r,
                    Some(a) => [a[0].min(r[0]), a[1].min(r[1]), a[2].max(r[2]), a[3].max(r[3])],
                });
            }
        }
        acc.map(|a| Rect::new(a[0], a[1], a[2] - a[0], a[3] - a[1]))
    }
}

/// minLineHeightTop (text.md 7) with `d` = distance from the frame top to the text top.
pub fn min_line_height_top(laid: &Laid, d: f32) -> i64 {
    let mut best = 1i64;
    for (i, l) in laid.lines.iter().enumerate() {
        if let Some(a) = l.ascent {
            let v = ((a - d) / (i as f32 + 0.75)).ceil() as i64;
            best = best.max(v);
        }
    }
    best
}

#[cfg(test)]
mod tests {
    use super::*;

    fn m(s: &str) -> String {
        let chars: Vec<(char, usize)> = s.chars().map(|c| (c, 0)).collect();
        measurement(&chars).0.replace('\u{2060}', "|")
    }

    #[test]
    fn word_joiner_insertion() {
        assert_eq!(m("한글"), "한|글");
        assert_eq!(m("한A"), "한|A");
        assert_eq!(m("A한"), "A|한");
        assert_eq!(m("한1"), "한|1");
        assert_eq!(m("한."), "한|.");
        assert_eq!(m("한 글"), "한 글");
        assert_eq!(m("AB"), "AB");
    }

    #[test]
    fn joiner_takes_previous_run() {
        let chars = vec![('가', 0), ('나', 1)];
        let (s, owner) = measurement(&chars);
        let wj = s.find('\u{2060}').unwrap();
        assert_eq!(owner[wj], 0);
    }

    fn blk(text: &str, size: f32, line: f32) -> Block {
        Block { font: "Pretendard".into(), size, line, align: Align::Left, runs: vec![TRun { text: text.into(), weight: 400, color: Hex([0; 3]) }] }
    }

    fn one_line_width(fonts: &mut Fonts, text: &str) -> f32 {
        let l = lay(fonts, &blk(text, 16.0, 20.0), None);
        assert_eq!(l.lines.len(), 1);
        l.lines[0].lw
    }

    /// text.md 4: a word wider than W is cut and its line is word-broken with that word and width;
    /// a break at an opportunity is not.
    #[test]
    fn word_broken_lines() {
        let mut fonts = crate::text_ppt::test_fonts();
        let word = "Supercalifragilisticexpialidocious";
        let l = lay(&mut fonts, &blk(&format!("{word} works"), 16.0, 20.0), Some(100.0));
        assert!(l.lines.len() > 2);
        let (w, ww) = l.lines[0].broken.clone().expect("first line is word-broken");
        assert_eq!(w, word);
        assert!((ww - one_line_width(&mut fonts, word)).abs() < 1e-3);
        assert!(ww > 100.0);
        assert!(l.lines.last().unwrap().broken.is_none());
        // a Korean 어절 longer than W: the word is the whole 어절 without the joiners
        let eojeol = "가나다라마바사아자차카타파하";
        let l = lay(&mut fonts, &blk(&format!("{eojeol} 끝"), 16.0, 20.0), Some(60.0));
        assert_eq!(l.lines[0].broken.as_ref().map(|b| b.0.as_str()), Some(eojeol));
        // breaks at spaces only: no word-broken line
        let text = "alpha beta gamma delta epsilon zeta";
        let full = one_line_width(&mut fonts, text);
        let l = lay(&mut fonts, &blk(text, 16.0, 20.0), Some(full / 2.0));
        assert!(l.lines.len() >= 2);
        assert!(l.lines.iter().all(|x| x.broken.is_none()), "{:?}", l.lines.iter().map(|x| &x.text).collect::<Vec<_>>());
        // 한글 어절 사이(공백) 줄바꿈도 잘린 줄이 아니다
        let l = lay(&mut fonts, &blk("가나다 라마바 사아자 차카타 파하", 16.0, 20.0), Some(70.0));
        assert!(l.lines.len() >= 2 && l.lines.iter().all(|x| x.broken.is_none()));
    }

    /// text.md 4: W < 1 does not wrap: one line per paragraph.
    #[test]
    fn no_wrap_below_one_point() {
        let mut fonts = crate::text_ppt::test_fonts();
        let b = blk("a long first paragraph that would wrap\nsecond", 16.0, 20.0);
        for w in [Some(0.5), Some(0.0), None] {
            let l = lay(&mut fonts, &b, w);
            assert_eq!(l.lines.len(), 2, "{w:?}");
            assert!(l.lines.iter().all(|x| x.broken.is_none()));
        }
        assert_eq!(lay(&mut fonts, &b, Some(1.0)).lines.len() > 2, true);
    }

    /// text.md 6: max-content = ceil(largest paragraph width + 0.5), min-content = ceil(largest
    /// word width + 0.5); words are split at break opportunities without trailing spaces.
    #[test]
    fn intrinsic_widths() {
        let mut fonts = crate::text_ppt::test_fonts();
        let b = blk("aa bbbbbbbb\ncc 가나다라", 16.0, 20.0);
        let (min, max) = intrinsic(&mut fonts, &b);
        let para = one_line_width(&mut fonts, "aa bbbbbbbb").max(one_line_width(&mut fonts, "cc 가나다라"));
        assert_eq!(max, (para + 0.5).ceil());
        let word = ["aa", "bbbbbbbb", "cc", "가나다라"].iter().map(|w| one_line_width(&mut fonts, w)).fold(0.0, f32::max);
        assert_eq!(min, (word + 0.5).ceil());
        // an empty text is one empty line (lw 0): ceil(0 + 0.5)
        assert_eq!(intrinsic(&mut fonts, &blk("", 16.0, 20.0)), (1.0, 1.0));
    }

    /// text.md 7: minLineHeightTop is the smallest whole pitch whose ink stays under the frame top,
    /// for a box (d = 0) whose first line is empty, and for a cell with top padding d.
    #[test]
    fn min_line_height_top_formula() {
        let mut fonts = crate::text_ppt::test_fonts();
        let ink_top = |fonts: &mut Fonts, text: &str, p: f32, d: f32| {
            let l = lay(fonts, &blk(text, 40.0, p), Some(500.0));
            let placed = Placed { laid: &l, bx: 0.0, by: d, w: 500.0, align: Align::Left };
            placed.ink().unwrap().y
        };
        for (text, d) in [("\n가Hg", 0.0), ("가나 Hg", 0.0), ("Ég 정렬", 6.0)] {
            let l = lay(&mut fonts, &blk(text, 40.0, 10.0), Some(500.0));
            let m = min_line_height_top(&l, d);
            // the formula, written out
            let want = l.lines.iter().enumerate().filter_map(|(i, x)| x.ascent.map(|a| ((a - d) / (i as f32 + 0.75)).ceil() as i64)).fold(1, i64::max);
            assert_eq!(m, want, "{text:?}");
            assert!(m > 1);
            assert!(ink_top(&mut fonts, text, m as f32, d) >= -1e-3, "{text:?} at {m}");
            assert!(ink_top(&mut fonts, text, (m - 1) as f32, d) < 0.0, "{text:?} at {}", m - 1);
        }
    }

    #[test]
    fn paragraphs_split_at_newline() {
        let runs = vec![TRun { text: "a\n".into(), weight: 400, color: Hex([0; 3]) }, TRun { text: "\nb".into(), weight: 700, color: Hex([0; 3]) }];
        let p = paragraphs(&runs);
        assert_eq!(p.len(), 3);
        assert_eq!(p[0], vec![('a', 0)]);
        assert!(p[1].is_empty());
        assert_eq!(p[2], vec![('b', 1)]);
    }
}
