//! Charts (spec/chart.md): value axis, inner layout, label positions, chart lint conditions.
//! The XML and embedded workbook are in `ooxml.rs`; drawing is in `preview.rs`.

use crate::fonts::Fonts;
use crate::ir::{Deck, Hex, Node};
use crate::report::Rect;
use crate::text;
use crate::values;

/// The value axis after spec/chart.md 3.1, in units of 0.0001.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Axis {
    pub min: i64,
    pub max: i64,
    pub unit: i64,
}

impl Axis {
    pub fn n(&self) -> i64 {
        (self.max - self.min) / self.unit
    }
    pub fn minf(&self) -> f64 {
        self.min as f64 / 10000.0
    }
    pub fn maxf(&self) -> f64 {
        self.max as f64 / 10000.0
    }
    /// Tick i value as an integer of 0.0001.
    pub fn tick(&self, i: i64) -> i64 {
        self.min + i * self.unit
    }
}

fn q(v: f64) -> i64 {
    (v * 10000.0).round() as i64
}

/// Candidate major units m × 10^j (m ∈ {1, 2, 2.5, 5}, j ≥ 1) in units of 0.0001, ascending.
fn candidates() -> impl Iterator<Item = i64> {
    let mut out = Vec::new();
    let mut p: i64 = 10;
    while p <= 1_000_000_000_000_000_000 / 10 {
        for m in [10, 20, 25, 50] {
            out.push(p * m / 10);
        }
        p *= 10;
    }
    out.into_iter()
}

/// spec/chart.md 3.1. Err = the condition name of the first failed step.
pub fn axis(n: &Node) -> Result<Axis, &'static str> {
    let va = n.value_axis.clone().unwrap_or_default();
    for v in [va.min, va.max, va.major_unit].into_iter().flatten() {
        if (v * 10000.0 - q(v) as f64).abs() > 1e-6 {
            return Err("too-many-decimals");
        }
    }
    let mut mu = va.major_unit.map(q);
    if let Some(u) = mu {
        if u < 1 {
            return Err("major-too-small");
        }
    }
    let mmin = va.min.map(q).unwrap_or(0);
    if mmin < 0 {
        return Err("min-negative");
    }
    let mut mmax = va.max.map(q);
    if let Some(m) = mmax {
        if m <= mmin {
            return Err("max-not-above-min");
        }
    }
    match mmax {
        None => {
            let v = n.series.iter().flatten().flat_map(|s| s.values.iter().copied()).fold(f64::NEG_INFINITY, f64::max);
            let rq = if v <= mmin as f64 / 10000.0 { 10000 } else { 1.max((v * 10000.0 - 1e-6).ceil() as i64 - mmin) };
            let u = *mu.get_or_insert_with(|| candidates().find(|u| rq <= 5 * u).unwrap());
            let cnt = 1.max((rq + u - 1) / u);
            mmax = Some(mmin + cnt * u);
        }
        Some(m) => {
            if mu.is_none() {
                let d = m - mmin;
                mu = Some(candidates().take_while(|u| *u <= d).find(|u| d % u == 0 && d / u <= 10).ok_or("major-unit-needed")?);
            }
        }
    }
    let (mmax, mu) = (mmax.unwrap(), mu.unwrap());
    if mmax > 9_999_999_990_000 {
        return Err("max-too-large");
    }
    if (mmax - mmin) % mu != 0 {
        return Err("major-not-dividing");
    }
    if (mmax - mmin) / mu > 20 {
        return Err("too-many-ticks");
    }
    Ok(Axis { min: mmin, max: mmax, unit: mu })
}

/// Tick label and `c:min`/`c:max`/`c:majorUnit` text of an integer of 0.0001 (spec/chart.md 3.2).
pub fn fmt_q(m: i64) -> String {
    let neg = m < 0;
    let a = m.unsigned_abs();
    let (i, f) = (a / 10000, a % 10000);
    let mut s = if f == 0 { i.to_string() } else { format!("{i}.{:04}", f).trim_end_matches('0').to_string() };
    if neg {
        s.insert(0, '-');
    }
    s
}

/// Fractions in the chart XML: `{:.6}`, trailing zeros and a bare point removed, `-0` → `0`.
pub fn fmt_frac(v: f64) -> String {
    let s = format!("{v:.6}");
    let s = if s.contains('.') { s.trim_end_matches('0').trim_end_matches('.').to_string() } else { s };
    if s == "-0" { "0".into() } else { s }
}

pub const PALETTE: [[u8; 3]; 12] = [
    [0x4F, 0x46, 0xE5],
    [0xF5, 0x9E, 0x0B],
    [0x05, 0x96, 0x69],
    [0xDC, 0x26, 0x26],
    [0x25, 0x63, 0xEB],
    [0x7C, 0x3A, 0xED],
    [0xDB, 0x27, 0x77],
    [0x08, 0x91, 0xB2],
    [0x65, 0xA3, 0x0D],
    [0xEA, 0x58, 0x0C],
    [0x47, 0x55, 0x69],
    [0x93, 0x33, 0xEA],
];

pub fn series_color(n: &Node, i: usize) -> Hex {
    n.series.as_ref().and_then(|s| s[i].color).unwrap_or(Hex(PALETTE[i % 12]))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Legend {
    Bottom,
    Right,
    None,
}

/// A measured one-line label.
#[derive(Clone, Debug)]
pub struct Label {
    pub text: String,
    /// advance width `tw` (= `lw`)
    pub w: f32,
    /// line start x and baseline y
    pub x: f32,
    pub base: f32,
    pub laid: text::Laid,
    pub block: text::Block,
}

impl Label {
    /// The label rectangle (spec/chart.md 6.6).
    pub fn rect(&self, asc: f32, desc: f32, s: f32) -> Rect {
        Rect::new(self.x, self.base - asc * s, self.w, (asc + desc) * s)
    }
}

/// Everything about one chart's inside (spec/chart.md 4–6).
pub struct Geometry {
    pub frame: Rect,
    pub bar: bool,
    pub s: f32,
    pub asc: f32,
    pub desc: f32,
    pub axis: Axis,
    pub legend: Legend,
    pub legend_box: Option<Rect>,
    pub plot: Rect,
    pub cw: f32,
    pub values: Vec<Label>,
    pub categories: Vec<Label>,
    pub legend_labels: Vec<Label>,
    /// bottom legend gap G
    pub gap: f32,
    pub k: f32,
    pub label_color: Hex,
    pub line_width: f32,
}

pub const P: f32 = 4.0;

impl Geometry {
    pub fn y(&self, v: f64) -> f32 {
        let (min, max) = (self.axis.minf(), self.axis.maxf());
        (self.plot.y as f64 + self.plot.h as f64 * (1.0 - (v - min) / (max - min))) as f32
    }
    /// Legend key rectangle of series i: bar square or line (x, y, w, h=line width) centred on yc.
    pub fn key(&self, i: usize) -> Rect {
        let l = &self.legend_labels[i];
        let yc = l.base - 0.30 * self.s;
        if self.bar {
            let side = 0.55 * self.s;
            Rect::new(l.x - 0.79 * self.s, yc - side / 2.0, side, side)
        } else {
            Rect::new(l.x - 22.1, yc - self.line_width / 2.0, 21.0, self.line_width)
        }
    }
}

fn measure_label(fonts: &mut Fonts, deck: &Deck, n: &Node, s: &str) -> Label {
    let block = values::label_block(deck, n, s);
    let laid = text::lay(fonts, &block, None);
    let w = laid.lines.iter().map(|l| l.lw).fold(0.0, f32::max);
    Label { text: s.to_string(), w, x: 0.0, base: 0.0, laid, block }
}

/// The chart inside for a valid chart node with frame `f` (spec/chart.md 5–6).
pub fn geometry(fonts: &mut Fonts, deck: &Deck, n: &Node, f: Rect, axis: Axis) -> Geometry {
    let font = values::chart_font(deck, n).unwrap_or_default();
    let (asc, desc) = fonts.asc_desc(&font, 400);
    geometry_with(fonts, deck, n, f, axis, asc, desc)
}

/// [`geometry`] with the font's ascender and descender (em units) given.
pub fn geometry_with(fonts: &mut Fonts, deck: &Deck, n: &Node, f: Rect, axis: Axis, asc: f32, desc: f32) -> Geometry {
    let s = values::chart_size(n);
    let bar = n.chart_type.as_deref() == Some("bar");
    let legend = match n.legend.as_deref() {
        Some("right") => Legend::Right,
        Some("none") => Legend::None,
        _ => Legend::Bottom,
    };
    let (k, a) = if bar { (1.07 * s, 1.07 * s + 1.2) } else { (24.0, 25.1) };
    let cats = n.categories.clone().unwrap_or_default();
    let series = n.series.clone().unwrap_or_default();
    let mut values: Vec<Label> = (0..=axis.n()).map(|i| measure_label(fonts, deck, n, &fmt_q(axis.tick(i)))).collect();
    let mut categories: Vec<Label> = cats.iter().map(|c| measure_label(fonts, deck, n, c)).collect();
    let mut legend_labels: Vec<Label> = if legend == Legend::None { vec![] } else { series.iter().map(|se| measure_label(fonts, deck, n, &se.name)).collect() };
    let tmax = legend_labels.iter().map(|l| l.w).fold(0.0f32, f32::max);
    let w_r = tmax + k + 3.0 + 2.0 * P;
    // 5.2 plot
    let px = f.x + P + values.iter().map(|l| l.w).fold(0.0f32, f32::max) + 0.91 * s;
    let py = f.y + P + 0.6f32.max(asc - 0.3) * s;
    let right = f.x + f.w - P - if legend == Legend::Right { w_r + P } else { 0.0 };
    let bottom = f.y + f.h - P - if legend == Legend::Bottom { 2.0 * s + P } else { 0.0 } - 2.1 * s;
    let plot = Rect::new(px, py, right - px, bottom - py);
    let ncat = cats.len().max(1) as f32;
    let cw = plot.w / ncat;
    // 5.1 legend box
    let legend_box = match legend {
        Legend::Bottom => Some(Rect::new(f.x + P, f.y + f.h - P - 2.0 * s, f.w - 2.0 * P, 2.0 * s)),
        Legend::Right => Some(Rect::new(f.x + f.w - P - w_r, plot.y, w_r, plot.h)),
        Legend::None => None,
    };
    let mut g = Geometry {
        frame: f,
        bar,
        s,
        asc,
        desc,
        axis,
        legend,
        legend_box,
        plot,
        cw,
        values: vec![],
        categories: vec![],
        legend_labels: vec![],
        gap: 0.0,
        k,
        label_color: values::chart_color(n),
        line_width: n.line_width.unwrap_or(2.25),
    };
    // 6.2 value labels
    for (i, l) in values.iter_mut().enumerate() {
        l.x = plot.x - 0.91 * s - l.w;
        l.base = g.y(axis.tick(i as i64) as f64 / 10000.0) + 0.30 * s;
    }
    // 6.3 category labels
    for (j, l) in categories.iter_mut().enumerate() {
        let cx = plot.x + (j as f32 + 0.5) * cw;
        l.x = cx - l.w / 2.0;
        l.base = plot.y + plot.h + 1.75 * s;
    }
    // 6.4 / 6.5 legend
    if let Some(lb) = legend_box {
        let nser = legend_labels.len() as f32;
        match legend {
            Legend::Bottom => {
                let sum: f32 = legend_labels.iter().map(|l| l.w).sum();
                let gap = (lb.w - sum - nser * k) / (nser + 1.0);
                g.gap = gap;
                let mut acc = 0.0;
                let yc = lb.y + lb.h / 2.0;
                for (i, l) in legend_labels.iter_mut().enumerate() {
                    let e = lb.x + (i as f32 + 1.0) * gap + acc;
                    l.x = e + a;
                    l.base = yc + 0.30 * s;
                    acc += l.w + k;
                }
            }
            Legend::Right => {
                let col = lb.x + (lb.w - tmax - k - 3.0) / 2.0;
                for (i, l) in legend_labels.iter_mut().enumerate() {
                    let yc = lb.y + (i as f32 + 0.5) * lb.h / nser;
                    l.x = col + a;
                    l.base = yc + 0.30 * s;
                }
            }
            Legend::None => {}
        }
    }
    g.values = values;
    g.categories = categories;
    g.legend_labels = legend_labels;
    g
}

/// Bar rectangles (series i, category j, rect) and line points (spec/chart.md 5.3). Values are
/// clamped to [min − range, max + range] first so every coordinate is finite (chart.md 9).
pub fn clamp(g: &Geometry, v: f64) -> f64 {
    let (min, max) = (g.axis.minf(), g.axis.maxf());
    let r = max - min;
    v.clamp(min - r, max + r)
}

pub fn bars(g: &Geometry, n: &Node) -> Vec<(usize, usize, Rect)> {
    let series = n.series.clone().unwrap_or_default();
    let sn = series.len() as f32;
    let gw = n.gap_width.unwrap_or(80) as f32 / 100.0;
    let bw = g.cw / (sn + gw);
    let y0 = g.y(g.axis.minf());
    let mut out = Vec::new();
    for (i, se) in series.iter().enumerate() {
        for (j, v) in se.values.iter().enumerate() {
            let x = g.plot.x + j as f32 * g.cw + gw * bw / 2.0 + i as f32 * bw;
            let yv = g.y(clamp(g, *v));
            let (top, bot) = (yv.min(y0), yv.max(y0));
            out.push((i, j, Rect::new(x, top, bw, bot - top)));
        }
    }
    out
}

pub fn points(g: &Geometry, n: &Node, i: usize) -> Vec<(f32, f32)> {
    let se = &n.series.as_ref().unwrap()[i];
    se.values.iter().enumerate().map(|(j, v)| (g.plot.x + (j as f32 + 0.5) * g.cw, g.y(clamp(g, *v)))).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ir::{Series, ValueAxis};

    fn chart(values: Vec<f64>, va: ValueAxis) -> Node {
        Node { kind: Some("chart".into()), series: Some(vec![Series { name: "a".into(), values, color: None }]), value_axis: Some(va), ..Default::default() }
    }

    fn close(a: f32, b: f32, what: &str) {
        assert!((a - b).abs() < 1e-3, "{what}: {a} vs {b}");
    }

    /// chart.md 5 (legend box, plot, bars, points) and 6 (value, category and legend label
    /// positions), written out from the spec for bar/line charts with each legend position.
    #[test]
    fn inner_layout_and_labels() {
        let mut fonts = crate::text_ppt::test_fonts();
        let (asc, desc) = (0.9f32, 0.25f32);
        for (ty, legend) in [("bar", "bottom"), ("bar", "right"), ("line", "right"), ("line", "bottom"), ("bar", "none")] {
            let v = serde_json::json!({"version": 1, "fonts": [{"family": "Pretendard", "weight": 400, "file": "r.otf"}], "slides": [{"children": [{
                "type": "chart", "chartType": ty, "legend": legend, "font": "Pretendard", "labelSize": 12, "width": 400, "height": 250,
                "categories": ["1분기", "2분기", "3분기"], "series": [{"name": "매출", "values": [12, 47, 33]}, {"name": "Revenue (USD)", "values": [5, 20, 41]}]
            }]}]});
            let deck = crate::ir::from_value(&v).unwrap();
            let n = &deck.slides[0].children[0];
            let f = Rect::new(100.0, 50.0, 400.0, 250.0);
            let g = geometry_with(&mut fonts, &deck, n, f, axis(n).unwrap(), asc, desc);
            let s = 12.0f32;
            let what = format!("{ty}/{legend}");
            let (k, a) = if ty == "bar" { (1.07 * s, 1.07 * s + 1.2) } else { (24.0, 25.1) };
            let t: Vec<f32> = g.legend_labels.iter().map(|l| l.w).collect();
            let tmax = t.iter().copied().fold(0.0, f32::max);
            let w_r = tmax + k + 3.0 + 2.0 * P;
            // 5.2
            let px = f.x + P + g.values.iter().map(|l| l.w).fold(0.0, f32::max) + 0.91 * s;
            let py = f.y + P + 0.6f32.max(asc - 0.3) * s;
            let right = f.x + f.w - P - if legend == "right" { w_r + P } else { 0.0 };
            let bottom = f.y + f.h - P - if legend == "bottom" { 2.0 * s + P } else { 0.0 } - 2.1 * s;
            close(g.plot.x, px, &what);
            close(g.plot.y, py, &what);
            close(g.plot.right(), right, &what);
            close(g.plot.bottom(), bottom, &what);
            let cw = (right - px) / 3.0;
            close(g.cw, cw, &what);
            // 5.1
            match legend {
                "bottom" => assert_eq!(g.legend_box, Some(Rect::new(f.x + P, f.y + f.h - P - 2.0 * s, f.w - 2.0 * P, 2.0 * s))),
                "right" => assert_eq!(g.legend_box, Some(Rect::new(f.x + f.w - P - w_r, g.plot.y, w_r, g.plot.h))),
                _ => assert!(g.legend_box.is_none() && g.legend_labels.is_empty()),
            }
            // 6.2 value labels: ticks 0, 10, ... 50
            let y = |v: f32| py + (bottom - py) * (1.0 - v / 50.0);
            assert_eq!(g.values.iter().map(|l| l.text.as_str()).collect::<Vec<_>>(), ["0", "10", "20", "30", "40", "50"]);
            for (i, l) in g.values.iter().enumerate() {
                close(l.x, px - 0.91 * s - l.w, &what);
                close(l.base, y(i as f32 * 10.0) + 0.30 * s, &what);
            }
            // 6.3 category labels
            for (j, l) in g.categories.iter().enumerate() {
                close(l.x, px + (j as f32 + 0.5) * cw - l.w / 2.0, &what);
                close(l.base, bottom + 1.75 * s, &what);
            }
            // 6.4 / 6.5 legend labels
            if let Some(lb) = g.legend_box {
                if legend == "bottom" {
                    let gap = (lb.w - t.iter().sum::<f32>() - 2.0 * k) / 3.0;
                    close(g.gap, gap, &what);
                    close(g.legend_labels[0].x, lb.x + gap + a, &what);
                    close(g.legend_labels[1].x, lb.x + 2.0 * gap + t[0] + k + a, &what);
                    for l in &g.legend_labels {
                        close(l.base, lb.y + lb.h / 2.0 + 0.30 * s, &what);
                    }
                } else {
                    let col = lb.x + (lb.w - tmax - k - 3.0) / 2.0;
                    for (i, l) in g.legend_labels.iter().enumerate() {
                        close(l.x, col + a, &what);
                        close(l.base, lb.y + (i as f32 + 0.5) * lb.h / 2.0 + 0.30 * s, &what);
                    }
                }
            }
            // 5.3 bars and points
            let vals = [[12.0f32, 47.0, 33.0], [5.0, 20.0, 41.0]];
            if ty == "bar" {
                let bw = cw / (2.0 + 0.8);
                for (i, j, r) in bars(&g, n) {
                    close(r.x, px + j as f32 * cw + 0.8 * bw / 2.0 + i as f32 * bw, &what);
                    close(r.w, bw, &what);
                    close(r.y, y(vals[i][j]), &what);
                    close(r.bottom(), bottom, &what);
                }
            } else {
                for i in 0..2 {
                    for (j, (x, yy)) in points(&g, n, i).into_iter().enumerate() {
                        close(x, px + (j as f32 + 0.5) * cw, &what);
                        close(yy, y(vals[i][j]), &what);
                    }
                }
            }
        }
    }

    #[test]
    fn default_axes() {
        let a = axis(&chart(vec![12.0, 47.0, 33.0], ValueAxis::default())).unwrap();
        assert_eq!((fmt_q(a.min), fmt_q(a.max), fmt_q(a.unit)), ("0".into(), "50".into(), "10".into()));
        let a = axis(&chart(vec![1e-12], ValueAxis::default())).unwrap();
        assert_eq!((a.max, a.unit), (10, 10));
        assert_eq!(fmt_q(a.max), "0.001");
        // Rq = 10000: the smallest candidate with Rq <= 5u is 2000 (the formula of chart.md 3.1
        // step 5; its worked example says 2500, which skips the candidate 2000)
        let a = axis(&chart(vec![0.0], ValueAxis::default())).unwrap();
        assert_eq!((fmt_q(a.max), fmt_q(a.unit), a.n()), ("1".into(), "0.2".into(), 5));
        let a = axis(&chart(vec![1234.0, 980.0], ValueAxis::default())).unwrap();
        assert_eq!((fmt_q(a.max), fmt_q(a.unit)), ("1250".into(), "250".into()));
    }

    #[test]
    fn axis_conditions() {
        let va = |min, max, mu| ValueAxis { min, max, major_unit: mu };
        assert_eq!(axis(&chart(vec![1.0], va(Some(0.00001), None, None))), Err("too-many-decimals"));
        assert_eq!(axis(&chart(vec![1.0], va(None, None, Some(0.00004)))), Err("too-many-decimals"));
        assert_eq!(axis(&chart(vec![1.0], va(None, None, Some(0.0)))), Err("major-too-small"));
        assert_eq!(axis(&chart(vec![1.0], va(Some(-1.0), None, None))), Err("min-negative"));
        assert_eq!(axis(&chart(vec![1.0], va(Some(5.0), Some(5.0), None))), Err("max-not-above-min"));
        assert_eq!(axis(&chart(vec![1.0], va(None, Some(0.0007), None))), Err("major-unit-needed"));
        assert_eq!(axis(&chart(vec![1.0], va(None, Some(1e12), Some(1e11)))), Err("max-too-large"));
        assert_eq!(axis(&chart(vec![1.0], va(None, Some(10.0), Some(3.0)))), Err("major-not-dividing"));
        assert_eq!(axis(&chart(vec![1.0], va(None, Some(21.0), Some(1.0)))), Err("too-many-ticks"));
        assert_eq!(axis(&chart(vec![1.0], va(None, Some(100.0), None))), Ok(Axis { min: 0, max: 1_000_000, unit: 100_000 }));
    }

    #[test]
    fn number_text() {
        assert_eq!(fmt_q(120_000_000), "12000");
        assert_eq!(fmt_q(5000), "0.5");
        assert_eq!(fmt_q(22500), "2.25");
        assert_eq!(fmt_q(10), "0.001");
        assert_eq!(fmt_frac(0.1234564), "0.123456");
        assert_eq!(fmt_frac(0.5), "0.5");
        assert_eq!(fmt_frac(1.0), "1");
        assert_eq!(fmt_frac(-0.0000001), "0");
    }
}
