//! Text values of a block (spec/ir.md 4): node → style → `default` style → built-in.

use crate::ir::{Cell, Deck, Hex, Node, Run, TextStyle, parse_color};
use crate::text::{Align, Block, TRun};

/// One layer of the value chain.
#[derive(Default, Clone)]
pub struct Layer {
    pub font: Option<String>,
    pub size: Option<f32>,
    pub weight: Option<i64>,
    pub color: Option<String>,
    pub line_height: Option<i64>,
    pub align: Option<String>,
}

impl From<&TextStyle> for Layer {
    fn from(s: &TextStyle) -> Layer {
        Layer { font: s.font.clone(), size: s.size, weight: s.weight, color: s.color.clone(), line_height: s.line_height, align: s.align.clone() }
    }
}

impl From<&Node> for Layer {
    fn from(n: &Node) -> Layer {
        Layer { font: n.font.clone(), size: n.size, weight: n.weight, color: n.color.clone(), line_height: n.line_height, align: n.align.clone() }
    }
}

/// Resolved values; `font`/`size` may be missing (`style-incomplete`).
#[derive(Clone, Debug)]
pub struct Vals {
    pub font: Option<String>,
    pub size: Option<f32>,
    pub weight: i64,
    pub color: Hex,
    pub line: i64,
    pub align: Align,
}

/// Built-in line height: size × 1.2 rounded to an integer, 0.5 up.
pub fn default_line(size: f32) -> i64 {
    (size as f64 * 1.2 + 0.5).floor() as i64
}

/// The chain for a node with an optional style name. Unknown style names are skipped here;
/// the input check reports them (`style-unknown`) before any block is built.
pub fn chain(deck: &Deck, node: Layer, style: Option<&str>) -> Vec<Layer> {
    let mut c = vec![node];
    if let Some(s) = style.and_then(|n| deck.text_styles.get(n)) {
        c.push(s.into());
    }
    if let Some(d) = deck.text_styles.get("default") {
        c.push(d.into());
    }
    c
}

pub fn resolve(chain: &[Layer]) -> Vals {
    let font = chain.iter().find_map(|l| l.font.clone());
    let size = chain.iter().find_map(|l| l.size);
    let weight = chain.iter().find_map(|l| l.weight).unwrap_or(400);
    let color = chain.iter().find_map(|l| l.color.as_deref().and_then(parse_color)).unwrap_or(Hex([0, 0, 0]));
    let line = chain.iter().find_map(|l| l.line_height).or_else(|| size.map(default_line)).unwrap_or(1);
    let align = chain.iter().find_map(|l| l.align.as_deref().map(Align::parse)).unwrap_or(Align::Left);
    Vals { font, size, weight, color, line, align }
}

/// Values of a text node.
pub fn text_node(deck: &Deck, n: &Node) -> Vals {
    resolve(&chain(deck, n.into(), n.style.as_deref()))
}

/// Values of table cell (row r, column c): cell weight/colour/align, then header weight, then the table.
pub fn table_cell(deck: &Deck, t: &Node, r: usize, cell: &Cell) -> Vals {
    let mut v = resolve(&chain(deck, t.into(), t.text_style.as_deref()));
    let header = (r as i64) < t.header_rows.unwrap_or(0);
    if header {
        v.weight = t.header_weight.unwrap_or(700);
    }
    if let Cell::Rich(rc) = cell {
        if let Some(w) = rc.weight {
            v.weight = w;
        }
        if let Some(c) = rc.color.as_deref().and_then(parse_color) {
            v.color = c;
        }
        if let Some(a) = &rc.align {
            v.align = Align::parse(a);
        }
    }
    v
}

/// Font of a chart: `chart.font` → `textStyles.default.font`.
pub fn chart_font(deck: &Deck, n: &Node) -> Option<String> {
    n.font.clone().or_else(|| deck.text_styles.get("default").and_then(|d| d.font.clone()))
}

pub fn chart_size(n: &Node) -> f32 {
    n.label_size.unwrap_or(10.0)
}

pub fn chart_color(n: &Node) -> Hex {
    n.label_color.as_deref().and_then(parse_color).unwrap_or(Hex([0x4B, 0x55, 0x63]))
}

/// The runs of a text node or a cell: `text` is one run; run weight/colour come first.
pub fn runs(text: &Option<String>, runs: &Option<Vec<Run>>, v: &Vals) -> Vec<TRun> {
    match (text, runs) {
        (Some(t), _) => vec![TRun { text: t.clone(), weight: v.weight, color: v.color }],
        (None, Some(rs)) => rs
            .iter()
            .map(|r| TRun { text: r.text.clone(), weight: r.weight.unwrap_or(v.weight), color: r.color.as_deref().and_then(parse_color).unwrap_or(v.color) })
            .collect(),
        (None, None) => vec![TRun { text: String::new(), weight: v.weight, color: v.color }],
    }
}

pub fn cell_text(cell: &Cell) -> (Option<String>, Option<Vec<Run>>) {
    match cell {
        Cell::Plain(s) => (Some(s.clone()), None),
        Cell::Rich(rc) => (rc.text.clone(), rc.runs.clone()),
    }
}

/// The block of a text node (valid input: font and size are set).
pub fn text_block(deck: &Deck, n: &Node) -> Block {
    let v = text_node(deck, n);
    Block {
        font: v.font.clone().unwrap_or_default(),
        size: v.size.unwrap_or(10.0),
        line: v.line as f32,
        align: v.align,
        runs: runs(&n.text, &n.runs, &v),
    }
}

pub fn cell_block(deck: &Deck, t: &Node, r: usize, cell: &Cell) -> Block {
    let v = table_cell(deck, t, r, cell);
    let (text, rs) = cell_text(cell);
    Block { font: v.font.clone().unwrap_or_default(), size: v.size.unwrap_or(10.0), line: v.line as f32, align: v.align, runs: runs(&text, &rs, &v) }
}

/// A one-line chart label block (spec/chart.md 4).
pub fn label_block(deck: &Deck, n: &Node, text: &str) -> Block {
    let s = chart_size(n);
    Block {
        font: chart_font(deck, n).unwrap_or_default(),
        size: s,
        line: default_line(s) as f32,
        align: Align::Left,
        runs: vec![TRun { text: text.to_string(), weight: 400, color: chart_color(n) }],
    }
}
