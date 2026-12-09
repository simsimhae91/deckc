//! Lint rules on a laid-out deck (spec/lint.md, spec/chart.md 7).

use crate::chart::{self, Geometry, Legend};
use crate::fonts::Fonts;
use crate::ir::Size;
use crate::layout::{EPS, Elem, Kind, SlideLayout};
use crate::report::{Diag, Kind as DKind, Rect, Severity, one_line, pt, r2};
use crate::text::{self, Block, Laid};
use serde_json::{Value, json};
use std::collections::HashSet;

fn rule_order(rule: &str) -> i64 {
    match rule {
        "glyph-missing" => 1,
        "text-overflow-y" => 2,
        "text-overflow-x" => 3,
        "table-overflow-y" => 4,
        "chart-plot-too-small" => 5,
        "chart-value-range" => 6,
        "chart-label-overflow" => 7,
        "chart-legend-overflow" => 8,
        "out-of-bounds" => 9,
        "outside-parent" => 10,
        "overlap" => 11,
        "text-ink-outside" => 12,
        _ => 13,
    }
}

struct Out {
    items: Vec<(Vec<i64>, Diag)>,
}

/// Where a diagnostic belongs: slide, element, element order and optional cell.
struct Target<'a> {
    slide: usize,
    order: usize,
    elem: &'a Elem<'a>,
    cell: Option<(usize, usize)>,
    frame: Rect,
}

impl Out {
    fn push(&mut self, t: &Target, rule: &'static str, severity: Severity, message: String, mut details: Value, sub: Vec<i64>) {
        let mut key = vec![t.slide as i64, t.order as i64];
        match t.cell {
            None => key.extend([0, 0]),
            Some((r, c)) => key.extend([r as i64 + 1, c as i64 + 1]),
        }
        key.push(rule_order(rule));
        key.extend(sub);
        let mut path = t.elem.ptr.clone();
        if let Some((r, c)) = t.cell {
            path = format!("{path}/rows/{r}/cells/{c}");
            if let Value::Object(m) = &mut details {
                m.insert("cell".into(), json!({"row": r + 1, "column": c + 1}));
            }
        }
        let d = Diag {
            rule,
            kind: DKind::Lint,
            severity,
            slide: Some(t.slide + 1),
            element: Some(t.elem.id.clone()),
            path: Some(path),
            frame: Some(t.frame),
            message: message,
            details,
        };
        self.items.push((key, d));
    }
}

fn sides_json(o: [f32; 4]) -> Value {
    json!({"top": r2(o[0]), "right": r2(o[1]), "bottom": r2(o[2]), "left": r2(o[3])})
}

/// `{sides}` and `{maxOutside}` (spec/lint.md 6): sides with outside > 0.01 in top, right, bottom, left order.
fn sides_text(o: [f32; 4]) -> (String, f32) {
    let names = ["top", "right", "bottom", "left"];
    let mut parts = Vec::new();
    let mut max = 0.0f32;
    for i in 0..4 {
        if o[i] > EPS {
            parts.push(format!("{} {}pt", names[i], pt(o[i])));
            max = max.max(o[i]);
        }
    }
    (parts.join(", "), max)
}

/// Amount by which `e` extends past `bound` per side (top, right, bottom, left).
fn outside(e: &Rect, bound: &Rect) -> [f32; 4] {
    [bound.y - e.y, e.right() - bound.right(), e.bottom() - bound.bottom(), bound.x - e.x]
}

fn codepoint(c: char) -> String {
    format!("U+{:04X}", c as u32)
}

/// glyph-missing for one text block (spec/text.md 8). `runs_given` = the source used `runs`.
fn glyph_missing(out: &mut Out, fonts: &Fonts, t: &Target, b: &Block, runs_given: bool, seen: &mut HashSet<(char, String, i64)>, chart_part: Option<(i64, &str, usize)>) {
    for (ri, r) in b.runs.iter().enumerate() {
        for (pi, c) in r.text.chars().enumerate() {
            if c == '\n' || c == '\u{2060}' || fonts.has_glyph(&b.font, r.weight, c) {
                continue;
            }
            if !seen.insert((c, b.font.clone(), r.weight)) {
                continue;
            }
            let mut d = json!({"char": c.to_string(), "codepoint": codepoint(c), "font": b.font, "weight": r.weight, "position": pi + 1});
            let mut sub = vec![0, 0, 0, (pi + 1) as i64, c as i64];
            if runs_given {
                d["run"] = json!(ri + 1);
                sub[2] = (ri + 1) as i64;
            }
            if let Some((order, part, idx)) = chart_part {
                d["chartPart"] = json!(part);
                d["index"] = json!(idx);
                sub[0] = order;
                sub[1] = idx as i64;
            }
            let msg = format!("font \"{}\" weight {} has no glyph for {} \"{}\"", b.font, r.weight, codepoint(c), one_line(&c.to_string()));
            out.push(t, "glyph-missing", Severity::Error, msg, d, sub);
        }
    }
}

/// Line rules of a text box or cell: text-overflow-x, text-ink-outside, text-tight-line.
/// `frame` is the box frame or cell rectangle, `d` the distance from its top to the text top.
fn text_rules(out: &mut Out, t: &Target, b: &Block, laid: &Laid, placed: &text::Placed, w: f32, frame: Rect, d: f32) {
    for (i, l) in laid.lines.iter().enumerate() {
        let (word, ww) = match &l.broken {
            Some((wd, ww)) => (Some(wd.clone()), Some(*ww)),
            None => (None, None),
        };
        let hit = l.broken.is_some() || l.lw - w > EPS || w < 0.0;
        if hit {
            let over = ww.unwrap_or(l.lw) - w;
            let det = json!({"line": i + 1, "text": l.text, "lineWidth": r2(l.lw), "wrapWidth": r2(w), "word": word, "wordWidth": ww.map(r2), "overflow": r2(over)});
            let msg = match &word {
                Some(wd) => format!("word \"{}\" is {}pt wide but the wrap width is {}pt ({}pt over)", one_line(wd), pt(ww.unwrap()), pt(w), pt(over)),
                None => format!("line {} is {}pt wide but the wrap width is {}pt ({}pt over)", i + 1, pt(l.lw), pt(w), pt(over)),
            };
            out.push(t, "text-overflow-x", Severity::Error, msg, det, vec![i as i64 + 1]);
        }
    }
    if let Some(ink) = placed.ink() {
        let o = outside(&ink, &frame);
        if o.iter().any(|v| *v > EPS) {
            let (sides, max) = sides_text(o);
            let mlh = if o[0] > EPS { json!(text::min_line_height_top(laid, d)) } else { Value::Null };
            let det = json!({"ink": ink.to_json(), "outside": sides_json(o), "maxOutside": r2(max), "size": b.size, "lineHeight": b.line as i64, "minLineHeightTop": mlh});
            out.push(t, "text-ink-outside", Severity::Warning, format!("ink extends past the box by {}pt ({sides})", pt(max)), det, vec![]);
        }
    }
    if w >= 1.0 {
        for (i, l) in laid.lines.iter().enumerate() {
            let slack = w - l.lw;
            if (0.0..0.5).contains(&slack) {
                let det = json!({"line": i + 1, "text": l.text, "lineWidth": r2(l.lw), "wrapWidth": r2(w), "slack": r2(slack)});
                out.push(t, "text-tight-line", Severity::Warning, format!("line {} leaves {}pt of the wrap width", i + 1, pt(slack)), det, vec![i as i64 + 1]);
            }
        }
    }
}

fn chart_rules(out: &mut Out, fonts: &Fonts, t: &Target, g: &Geometry) {
    let n = t.elem.node;
    // glyph-missing over the chart's labels: value axis → categories → legend
    let mut seen = HashSet::new();
    for (i, l) in g.values.iter().enumerate() {
        glyph_missing(out, fonts, t, &l.block, false, &mut seen, Some((1, "value-label", i + 1)));
    }
    for (i, l) in g.categories.iter().enumerate() {
        glyph_missing(out, fonts, t, &l.block, false, &mut seen, Some((2, "category-label", i + 1)));
    }
    for (i, l) in g.legend_labels.iter().enumerate() {
        glyph_missing(out, fonts, t, &l.block, false, &mut seen, Some((3, "legend", i + 1)));
    }
    let p = g.plot;
    if 20.0 - p.w > EPS || 20.0 - p.h > EPS {
        out.push(t, "chart-plot-too-small", Severity::Error, format!("plot area is {}x{}pt", pt(p.w), pt(p.h)), json!({"plot": p.to_json()}), vec![]);
        return;
    }
    let (min, max) = (g.axis.minf(), g.axis.maxf());
    let cats = n.categories.clone().unwrap_or_default();
    for (si, s) in n.series.iter().flatten().enumerate() {
        for (j, v) in s.values.iter().enumerate() {
            if *v < min - 1e-9 || *v > max + 1e-9 {
                let det = json!({"series": s.name, "seriesIndex": si + 1, "category": cats[j], "categoryIndex": j + 1, "value": v, "min": min, "max": max});
                let msg = format!("value {v} of series \"{}\" at \"{}\" is outside {}..{}", one_line(&s.name), one_line(&cats[j]), chart::fmt_q(g.axis.min), chart::fmt_q(g.axis.max));
                out.push(t, "chart-value-range", Severity::Error, msg, det, vec![si as i64, j as i64]);
            }
        }
    }
    let (asc, desc, s) = (g.asc, g.desc, g.s);
    let label = |out: &mut Out, check: (i64, &str), part: (i64, &str), index: usize, l: &chart::Label, need: f32, limit: f32| {
        let det = json!({"check": check.1, "part": part.1, "index": index, "text": l.text, "need": r2(need), "limit": r2(limit), "rect": l.rect(asc, desc, s).to_json()});
        let msg = if check.1 == "frame" {
            format!("{} \"{}\" extends {}pt outside the chart frame", part.1, one_line(&l.text), pt(need))
        } else {
            format!("{} \"{}\" needs {}pt but has {}pt", part.1, one_line(&l.text), pt(need), pt(limit))
        };
        out.push(t, "chart-label-overflow", Severity::Error, msg, det, vec![check.0, part.0, index as i64]);
    };
    // spacing of value labels
    let n_ticks = g.axis.n() as f32;
    let need = 1.25 * (asc + desc) * s;
    let limit = p.h / n_ticks;
    if need - limit > EPS && g.values.len() > 1 {
        label(out, (1, "spacing"), (1, "value-label"), 2, &g.values[1], need, limit);
    }
    // width of category labels
    let lim = g.cw - (0.47 * s).max(4.7);
    for (j, l) in g.categories.iter().enumerate() {
        if l.w - lim > EPS {
            label(out, (2, "width"), (2, "category-label"), j + 1, l, l.w, lim);
        }
    }
    // labels outside the chart frame
    for (po, pn, i, need) in frame_overflows(g) {
        let l = match po {
            1 => &g.values[i],
            2 => &g.categories[i],
            _ => &g.legend_labels[i],
        };
        label(out, (3, "frame"), (po, pn), i + 1, l, need, 0.0);
    }
    // legend
    if let Some(lb) = g.legend_box {
        let nser = g.legend_labels.len() as f32;
        let (hit, need, limit, pos) = match g.legend {
            Legend::Bottom => {
                let sum: f32 = g.legend_labels.iter().map(|l| l.w).sum();
                (bottom_gap_too_small(g.gap), sum + nser * g.k + 4.05 * (nser + 1.0), lb.w, "bottom")
            }
            _ => (3.29 * s * nser - lb.h > EPS, 3.29 * s * nser, lb.h, "right"),
        };
        if hit {
            let det = json!({"position": pos, "need": r2(need), "limit": r2(limit), "rect": lb.to_json()});
            out.push(t, "chart-legend-overflow", Severity::Error, format!("legend needs {}pt but has {}pt", pt(need), pt(limit)), det, vec![]);
        }
    }
}

/// Chart labels whose rectangle (chart.md 6.6) leaves the chart frame: (part order, part,
/// index from 0, largest outside amount), in value → category → legend order.
fn frame_overflows(g: &Geometry) -> Vec<(i64, &'static str, usize, f32)> {
    let mut v = Vec::new();
    let parts: [(i64, &'static str, &Vec<chart::Label>); 3] = [(1, "value-label", &g.values), (2, "category-label", &g.categories), (3, "legend-label", &g.legend_labels)];
    for (po, pn, ls) in parts {
        for (i, l) in ls.iter().enumerate() {
            let o = outside(&l.rect(g.asc, g.desc, g.s), &g.frame);
            let m = o.iter().copied().fold(f32::MIN, f32::max);
            if m > EPS {
                v.push((po, pn, i, m));
            }
        }
    }
    v
}

/// chart.md 7: a bottom legend whose gap `G` is narrower than the checked 4.05pt.
fn bottom_gap_too_small(gap: f32) -> bool {
    4.05 - gap > EPS
}

/// Lints every slide; diagnostics come back in the order of spec/lint.md 5.
pub fn lint(slides: &[SlideLayout], fonts: &Fonts, size: Size) -> Vec<Diag> {
    let mut out = Out { items: Vec::new() };
    let slide_rect = Rect::new(0.0, 0.0, size.width, size.height);
    for sl in slides {
        let exts: Vec<Rect> = sl.elems.iter().map(Elem::extent).collect();
        for (k, e) in sl.elems.iter().enumerate() {
            let t = Target { slide: sl.index, order: k, elem: e, cell: None, frame: e.frame };
            match &e.kind {
                Kind::Text { block, laid } => {
                    let mut seen = HashSet::new();
                    glyph_missing(&mut out, fonts, &t, block, e.node.runs.is_some(), &mut seen, None);
                    let content = laid.lines.len() as f32 * block.line;
                    if content - e.frame.h > EPS {
                        let det = json!({"lines": laid.lines.len(), "lineHeight": block.line as i64, "contentHeight": r2(content), "overflow": r2(content - e.frame.h)});
                        let msg = format!("{} lines need {}pt but the box is {}pt tall ({}pt over)", laid.lines.len(), pt(content), pt(e.frame.h), pt(content - e.frame.h));
                        out.push(&t, "text-overflow-y", Severity::Error, msg, det, vec![]);
                    }
                    let placed = e.placed_text().unwrap();
                    text_rules(&mut out, &t, block, laid, &placed, e.frame.w, e.frame, 0.0);
                }
                Kind::Table { geom, box_h } => {
                    if geom.height - box_h > EPS {
                        let det = json!({"tableHeight": r2(geom.height), "boxHeight": r2(*box_h), "overflow": r2(geom.height - box_h)});
                        let msg = format!("rows need {}pt but the box is {}pt tall ({}pt over)", pt(geom.height), pt(*box_h), pt(geom.height - box_h));
                        out.push(&t, "table-overflow-y", Severity::Error, msg, det, vec![]);
                    }
                    let rows = e.node.table_rows();
                    for r in 0..geom.row_h.len() {
                        for c in 0..geom.col_w.len() {
                            let (placed, rect) = e.placed_cell(r, c).unwrap();
                            let ct = Target { slide: sl.index, order: k, elem: e, cell: Some((r, c)), frame: rect };
                            let cell = &geom.cells[r][c];
                            let runs_given = matches!(&rows[r].cells[c], crate::ir::Cell::Rich(rc) if rc.runs.is_some());
                            let mut seen = HashSet::new();
                            glyph_missing(&mut out, fonts, &ct, &cell.block, runs_given, &mut seen, None);
                            text_rules(&mut out, &ct, &cell.block, &cell.laid, &placed, cell.w, rect, geom.pad[0]);
                        }
                    }
                }
                Kind::Chart { geom: Some(g) } => chart_rules(&mut out, fonts, &t, g),
                _ => {}
            }
            // bounds
            let ext = exts[k];
            let o = outside(&ext, &slide_rect);
            if o.iter().any(|v| *v > EPS) {
                let (sides, max) = sides_text(o);
                let det = json!({"extent": ext.to_json(), "outside": sides_json(o), "maxOutside": r2(max)});
                out.push(&t, "out-of-bounds", Severity::Error, format!("extends past the slide by {}pt ({sides})", pt(max)), det, vec![]);
            }
            if let Some(p) = sl.elems[..k].iter().rev().find(|a| a.is_ancestor_of(e) && matches!(a.kind, Kind::Box)) {
                let o = outside(&ext, &p.frame);
                if o.iter().any(|v| *v > EPS) {
                    let (sides, max) = sides_text(o);
                    let det = json!({"parent": p.id, "parentFrame": p.frame.to_json(), "extent": ext.to_json(), "outside": sides_json(o), "maxOutside": r2(max)});
                    out.push(&t, "outside-parent", Severity::Error, format!("extends past \"{}\" by {}pt ({sides})", p.id, pt(max)), det, vec![]);
                }
            }
            if !e.node.allow_overlap {
                for (j, b) in sl.elems.iter().enumerate().skip(k + 1) {
                    if b.node.allow_overlap || e.is_ancestor_of(b) || b.is_ancestor_of(e) {
                        continue;
                    }
                    let (a, bb) = (ext, exts[j]);
                    let x0 = a.x.max(bb.x);
                    let y0 = a.y.max(bb.y);
                    let iw = a.right().min(bb.right()) - x0;
                    let ih = a.bottom().min(bb.bottom()) - y0;
                    if iw > EPS && ih > EPS {
                        let inter = Rect::new(x0, y0, iw, ih);
                        let det = json!({"other": b.id, "otherExtent": bb.to_json(), "extent": a.to_json(), "intersection": inter.to_json()});
                        out.push(&t, "overlap", Severity::Error, format!("overlaps \"{}\" by {}x{}pt", b.id, pt(iw), pt(ih)), det, vec![j as i64]);
                    }
                }
            }
        }
    }
    out.items.sort_by(|a, b| a.0.cmp(&b.0));
    out.items.into_iter().map(|(_, d)| d).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ir::{Deck, FontDecl, Node, Series};

    fn fonts() -> Fonts {
        let home = std::env::var("HOME").unwrap();
        let data = std::fs::read(format!("{home}/Library/Fonts/Pretendard-Regular.otf")).expect("Pretendard-Regular.otf in ~/Library/Fonts");
        Fonts::new(vec![("Pretendard".into(), 400, data)])
    }

    fn deck() -> Deck {
        Deck { version: 1, fonts: vec![FontDecl { family: "Pretendard".into(), weight: 400, file: String::new() }], ..Default::default() }
    }

    fn chart(size: f32) -> Node {
        Node {
            kind: Some("chart".into()),
            chart_type: Some("bar".into()),
            font: Some("Pretendard".into()),
            label_size: Some(size),
            legend: Some("none".into()),
            categories: Some(vec!["1분기".into(), "2분기".into()]),
            series: Some(vec![Series { name: "매출".into(), values: vec![3.0, 5.0], color: None }]),
            ..Default::default()
        }
    }

    /// spec/tests.md 4: a font with descender 0.662 puts category labels below the chart frame
    /// (`frame` check); the measured fonts (0.241, 0.288) do not.
    #[test]
    fn deep_descender_leaves_the_frame() {
        let mut f = fonts();
        let n = chart(14.0);
        let frame = Rect::new(0.0, 0.0, 400.0, 240.0);
        let axis = chart::axis(&n).unwrap();
        let g = chart::geometry_with(&mut f, &deck(), &n, frame, axis, 0.9, 0.662);
        let hits = frame_overflows(&g);
        assert_eq!(hits.iter().map(|h| (h.1, h.2)).collect::<Vec<_>>(), vec![("category-label", 0), ("category-label", 1)]);
        // bottom = fy + fh − P − 2.1s + 1.75s + desc·s = 240 − 4 + 0.312 × 14
        assert!((hits[0].3 - (0.312 * 14.0 - 4.0)).abs() < 0.01, "{}", hits[0].3);
        let g = chart::geometry_with(&mut f, &deck(), &n, frame, axis, 0.9, 0.288);
        assert!(frame_overflows(&g).is_empty());
    }

    /// The bottom-legend gap limit with ε (lint.md 1): 4.03 fails; 4.049 and 4.051 pass because
    /// 4.05 − 4.049 = 0.001 is within ε.
    #[test]
    fn bottom_legend_gap_limit() {
        assert!(bottom_gap_too_small(4.03));
        assert!(bottom_gap_too_small(4.0399));
        assert!(!bottom_gap_too_small(4.049));
        assert!(!bottom_gap_too_small(4.051));
    }
}
