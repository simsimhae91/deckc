//! The deck IR as Rust types (spec/ir.md). Documents reach these types only after they pass
//! `deck.schema.json`, so the types are permissive and the schema is the shape contract.

use serde::{Deserialize, Deserializer};
use serde_json::Value;
use std::collections::BTreeMap;

/// Integers accept any JSON number JSON Schema sees as that integer (`10`, `10.0`, `1e1`).
fn de_int<'de, D: Deserializer<'de>>(d: D) -> Result<i64, D::Error> {
    let v = f64::deserialize(d)?;
    if v.fract() != 0.0 || !v.is_finite() {
        return Err(serde::de::Error::custom(format!("{v} is not an integer")));
    }
    Ok(v as i64)
}

fn de_opt_int<'de, D: Deserializer<'de>>(d: D) -> Result<Option<i64>, D::Error> {
    de_int(d).map(Some)
}

#[derive(Deserialize, Debug, Default)]
#[serde(rename_all = "camelCase")]
pub struct Deck {
    /// read so a version that is not a whole number fails the conversion (ir.md 6.1); the schema
    /// fixes its value, so nothing else uses it
    #[allow(dead_code)]
    #[serde(deserialize_with = "de_int")]
    pub version: i64,
    pub size: Option<Size>,
    pub fonts: Vec<FontDecl>,
    #[serde(default)]
    pub text_styles: BTreeMap<String, TextStyle>,
    pub slides: Vec<Node>,
}

#[derive(Deserialize, Debug, Clone, Copy)]
pub struct Size {
    pub width: f32,
    pub height: f32,
}

#[derive(Deserialize, Debug, Clone)]
pub struct FontDecl {
    pub family: String,
    #[serde(deserialize_with = "de_int")]
    pub weight: i64,
    /// None: the copy built into deckc (`fonts::builtin`)
    pub file: Option<String>,
}

#[derive(Deserialize, Debug, Clone, Default)]
#[serde(rename_all = "camelCase")]
pub struct TextStyle {
    pub font: Option<String>,
    pub size: Option<f32>,
    #[serde(default, deserialize_with = "de_opt_int")]
    pub weight: Option<i64>,
    pub color: Option<String>,
    #[serde(default, deserialize_with = "de_opt_int")]
    pub line_height: Option<i64>,
    pub align: Option<String>,
}

#[derive(Deserialize, Debug, Clone)]
pub struct Run {
    pub text: String,
    #[serde(default, deserialize_with = "de_opt_int")]
    pub weight: Option<i64>,
    pub color: Option<String>,
}

#[derive(Deserialize, Debug, Clone, Copy)]
pub struct Stroke {
    pub width: f32,
    pub color: Hex,
}

/// `#RRGGBB` read as a colour.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Hex(pub [u8; 3]);

impl<'de> Deserialize<'de> for Hex {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Hex, D::Error> {
        let s = String::deserialize(d)?;
        parse_color(&s).ok_or_else(|| serde::de::Error::custom(format!("bad colour {s}")))
    }
}

pub fn parse_color(s: &str) -> Option<Hex> {
    let b = s.strip_prefix('#')?;
    if b.len() != 6 {
        return None;
    }
    let p = |i: usize| u8::from_str_radix(&b[i..i + 2], 16).ok();
    Some(Hex([p(0)?, p(2)?, p(4)?]))
}

impl Hex {
    /// `RRGGBB` upper case, as `srgbClr val` (spec/ooxml.md 1).
    pub fn upper(&self) -> String {
        format!("{:02X}{:02X}{:02X}", self.0[0], self.0[1], self.0[2])
    }
}

#[derive(Deserialize, Debug, Clone)]
#[serde(untagged)]
pub enum NumOrStr {
    Num(f32),
    Str(String),
}

#[derive(Deserialize, Debug, Clone)]
#[serde(untagged)]
pub enum Edges {
    All(f32),
    Sides { top: Option<f32>, right: Option<f32>, bottom: Option<f32>, left: Option<f32> },
}

impl Edges {
    /// (top, right, bottom, left); missing sides are 0.
    pub fn sides(&self) -> [f32; 4] {
        match self {
            Edges::All(v) => [*v; 4],
            Edges::Sides { top, right, bottom, left } => {
                [top.unwrap_or(0.0), right.unwrap_or(0.0), bottom.unwrap_or(0.0), left.unwrap_or(0.0)]
            }
        }
    }
}

#[derive(Deserialize, Debug, Clone)]
#[serde(untagged)]
pub enum Gap {
    All(f32),
    Axes { row: Option<f32>, column: Option<f32> },
}

#[derive(Deserialize, Debug, Clone, Copy)]
pub struct GridLine {
    #[serde(default, deserialize_with = "de_opt_int")]
    pub start: Option<i64>,
    #[serde(default, deserialize_with = "de_opt_int")]
    pub span: Option<i64>,
}

#[derive(Deserialize, Debug, Clone, Default)]
pub struct Inset {
    pub top: Option<f32>,
    pub right: Option<f32>,
    pub bottom: Option<f32>,
    pub left: Option<f32>,
}

#[derive(Deserialize, Debug, Clone)]
#[serde(untagged)]
pub enum Cell {
    Plain(String),
    Rich(RichCell),
}

#[derive(Deserialize, Debug, Clone)]
pub struct RichCell {
    pub text: Option<String>,
    pub runs: Option<Vec<Run>>,
    pub fill: Option<Hex>,
    #[serde(default, deserialize_with = "de_opt_int")]
    pub weight: Option<i64>,
    pub color: Option<String>,
    pub align: Option<String>,
}

#[derive(Deserialize, Debug, Clone)]
#[serde(rename_all = "camelCase")]
pub struct TableRow {
    pub cells: Vec<Cell>,
    pub min_height: Option<f32>,
    pub fill: Option<Hex>,
}

#[derive(Deserialize, Debug, Clone)]
pub struct Series {
    pub name: String,
    pub values: Vec<f64>,
    pub color: Option<Hex>,
}

#[derive(Deserialize, Debug, Clone, Default)]
#[serde(rename_all = "camelCase")]
pub struct ValueAxis {
    pub min: Option<f64>,
    pub max: Option<f64>,
    pub major_unit: Option<f64>,
}

/// A slide or a node. One struct holds the properties of every node type; the schema decides
/// which may appear for which `type`. `columns` and `rows` mean grid tracks on containers and
/// column ratios / table rows on tables, so they stay JSON values and are read by `type`.
#[derive(Deserialize, Debug, Clone, Default)]
#[serde(rename_all = "camelCase")]
pub struct Node {
    #[serde(rename = "type")]
    pub kind: Option<String>,
    pub id: Option<String>,
    // item properties
    pub width: Option<NumOrStr>,
    pub height: Option<NumOrStr>,
    pub min_width: Option<NumOrStr>,
    pub min_height: Option<NumOrStr>,
    pub max_width: Option<NumOrStr>,
    pub max_height: Option<NumOrStr>,
    pub grow: Option<f32>,
    pub shrink: Option<f32>,
    pub basis: Option<NumOrStr>,
    pub align_self: Option<String>,
    pub margin: Option<Edges>,
    pub column: Option<GridLine>,
    pub row: Option<GridLine>,
    pub position: Option<String>,
    pub inset: Option<Inset>,
    #[serde(default)]
    pub allow_overlap: bool,
    // container properties
    pub display: Option<String>,
    pub direction: Option<String>,
    #[serde(default)]
    pub wrap: bool,
    pub gap: Option<Gap>,
    pub padding: Option<Edges>,
    pub justify: Option<String>,
    pub align: Option<String>,
    pub columns: Option<Value>,
    pub rows: Option<Value>,
    #[serde(default)]
    pub children: Vec<Node>,
    // slide
    pub background: Option<Hex>,
    // box
    pub fill: Option<Hex>,
    pub radius: Option<f32>,
    pub border: Option<Stroke>,
    // text
    pub style: Option<String>,
    pub text: Option<String>,
    pub runs: Option<Vec<Run>>,
    pub font: Option<String>,
    pub size: Option<f32>,
    #[serde(default, deserialize_with = "de_opt_int")]
    pub weight: Option<i64>,
    pub color: Option<String>,
    #[serde(default, deserialize_with = "de_opt_int")]
    pub line_height: Option<i64>,
    // line
    pub orientation: Option<String>,
    pub stroke: Option<Stroke>,
    // image
    pub src: Option<String>,
    pub fit: Option<String>,
    pub alt: Option<String>,
    // table
    #[serde(default, deserialize_with = "de_opt_int")]
    pub header_rows: Option<i64>,
    pub header_fill: Option<Hex>,
    #[serde(default, deserialize_with = "de_opt_int")]
    pub header_weight: Option<i64>,
    pub text_style: Option<String>,
    pub cell_padding: Option<Edges>,
    // chart
    pub chart_type: Option<String>,
    pub categories: Option<Vec<String>>,
    pub series: Option<Vec<Series>>,
    pub value_axis: Option<ValueAxis>,
    pub legend: Option<String>,
    pub label_size: Option<f32>,
    pub label_color: Option<String>,
    #[serde(default, deserialize_with = "de_opt_int")]
    pub gap_width: Option<i64>,
    pub line_width: Option<f32>,
}

impl Node {
    pub fn kind(&self) -> &str {
        self.kind.as_deref().unwrap_or("slide")
    }
    pub fn is_table(&self) -> bool {
        self.kind() == "table"
    }
    /// Table column ratios.
    pub fn table_columns(&self) -> Vec<f32> {
        self.columns.as_ref().and_then(|v| v.as_array()).map(|a| a.iter().map(|x| x.as_f64().unwrap_or(1.0) as f32).collect()).unwrap_or_default()
    }
    /// Table rows.
    pub fn table_rows(&self) -> Vec<TableRow> {
        self.rows.as_ref().and_then(|v| serde_json::from_value(v.clone()).ok()).unwrap_or_default()
    }
    /// Grid tracks of a container (`columns` or `rows`).
    pub fn tracks(v: &Option<Value>) -> Option<Vec<NumOrStr>> {
        v.as_ref().and_then(|v| serde_json::from_value(v.clone()).ok())
    }
}

/// Every table row parses: called once after the schema check so later code can rely on it.
pub fn check_tables(n: &Node) -> Result<(), String> {
    if n.is_table() {
        let rows = n.rows.clone().unwrap_or(Value::Null);
        serde_json::from_value::<Vec<TableRow>>(rows).map_err(|e| e.to_string())?;
    }
    for c in &n.children {
        check_tables(c)?;
    }
    Ok(())
}

pub fn from_value(v: &Value) -> Result<Deck, String> {
    let d: Deck = serde_json::from_value(v.clone()).map_err(|e| e.to_string())?;
    for s in &d.slides {
        check_tables(s)?;
    }
    Ok(d)
}

/// Default slide size (spec/ir.md 1).
pub fn slide_size(d: &Deck) -> Size {
    d.size.unwrap_or(Size { width: 960.0, height: 540.0 })
}

/// Auto id of a node without `id`: `s{slide}/{i}/{j}…` (spec/ir.md 3.1); `s{slide}` for a slide.
pub fn auto_id(slide: usize, path: &[usize]) -> String {
    let mut s = format!("s{slide}");
    for i in path {
        s.push_str(&format!("/{i}"));
    }
    s
}
