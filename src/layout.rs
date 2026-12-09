//! Layout (spec/layout.md): the node tree → taffy → frames, then the drawn elements with their
//! text, table, image and chart geometry, in drawing order.

use crate::chart::{self, Geometry};
use crate::check::Images;
use crate::fonts::Fonts;
use crate::ir::{Deck, Hex, Node, NumOrStr, Stroke};
use crate::report::Rect;
use crate::text::{self, Block, Laid};
use crate::values;
use std::collections::HashMap;
use std::path::PathBuf;
use taffy::prelude::*;
use taffy::style_helpers::{FromFr, FromLength, FromPercent, TaffyAuto};

pub const EPS: f32 = 0.01;

/// A table's geometry at its frame width (spec/layout.md 3.3).
pub struct TableGeom {
    pub col_w: Vec<f32>,
    pub row_h: Vec<f32>,
    /// [top, right, bottom, left]
    pub pad: [f32; 4],
    /// per row, per column: block, laid lines at the cell text width, fill
    pub cells: Vec<Vec<CellGeom>>,
    pub border: Stroke,
    pub height: f32,
}

pub struct CellGeom {
    pub block: Block,
    pub laid: Laid,
    /// wrap width `W` = column width − left and right padding
    pub w: f32,
    pub fill: Option<Hex>,
}

pub enum Kind {
    Box,
    Text { block: Block, laid: Laid },
    Line { horizontal: bool, stroke: Stroke },
    Image { path: PathBuf, rect: Rect, crop: [f32; 4] },
    Table { geom: TableGeom, box_h: f32 },
    Chart { geom: Option<Geometry> },
}

pub struct Elem<'a> {
    pub node: &'a Node,
    pub id: String,
    /// JSON Pointer of the node
    pub ptr: String,
    /// child indices from the slide (for the ancestor relation)
    pub path: Vec<usize>,
    pub frame: Rect,
    pub kind: Kind,
}

impl Elem<'_> {
    /// True when `self` is an ancestor of `o` (spec/layout.md 5).
    pub fn is_ancestor_of(&self, o: &Elem) -> bool {
        self.path.len() < o.path.len() && o.path.starts_with(&self.path)
    }

    /// The text block placed in its frame (text elements).
    pub fn placed_text(&self) -> Option<text::Placed<'_>> {
        match &self.kind {
            Kind::Text { block, laid } => Some(text::Placed { laid, bx: self.frame.x, by: self.frame.y, w: self.frame.w, align: block.align }),
            _ => None,
        }
    }

    /// Cell (r, c) of a table placed at its text origin.
    pub fn placed_cell(&self, r: usize, c: usize) -> Option<(text::Placed<'_>, Rect)> {
        let Kind::Table { geom, .. } = &self.kind else { return None };
        let x: f32 = self.frame.x + geom.col_w[..c].iter().sum::<f32>();
        let y: f32 = self.frame.y + geom.row_h[..r].iter().sum::<f32>();
        let cell = &geom.cells[r][c];
        let rect = Rect::new(x, y, geom.col_w[c], geom.row_h[r]);
        Some((text::Placed { laid: &cell.laid, bx: x + geom.pad[3], by: y + geom.pad[0], w: cell.w, align: cell.block.align }, rect))
    }

    /// The extent (spec/layout.md 5).
    pub fn extent(&self) -> Rect {
        let f = self.frame;
        match &self.kind {
            Kind::Box => match self.node.border {
                Some(b) => f.grow(b.width / 2.0),
                None => f,
            },
            Kind::Text { .. } => match self.placed_text().and_then(|p| p.ink()) {
                Some(ink) => f.union(&ink),
                None => f,
            },
            Kind::Line { horizontal, stroke } => {
                let sw = stroke.width;
                if *horizontal {
                    Rect::new(f.x, f.y + f.h / 2.0 - sw / 2.0, f.w, sw)
                } else {
                    Rect::new(f.x + f.w / 2.0 - sw / 2.0, f.y, sw, f.h)
                }
            }
            Kind::Image { rect, .. } => *rect,
            Kind::Table { geom, .. } => {
                let mut e = if geom.border.width > 0.0 { f.grow(geom.border.width / 2.0) } else { f };
                for r in 0..geom.row_h.len() {
                    for c in 0..geom.col_w.len() {
                        if let Some(ink) = self.placed_cell(r, c).and_then(|(p, _)| p.ink()) {
                            e = e.union(&ink);
                        }
                    }
                }
                e
            }
            Kind::Chart { .. } => f,
        }
    }
}

pub struct SlideLayout<'a> {
    pub index: usize,
    pub node: &'a Node,
    pub elems: Vec<Elem<'a>>,
}

fn dim<T: FromLength + FromPercent + TaffyAuto>(v: &Option<NumOrStr>) -> T {
    match v {
        Some(NumOrStr::Num(x)) => length(*x),
        Some(NumOrStr::Str(s)) if s.ends_with('%') => percent(s.trim_end_matches('%').parse::<f32>().unwrap_or(0.0) / 100.0),
        _ => auto(),
    }
}

fn track<T: FromLength + FromFr + TaffyAuto>(v: &NumOrStr) -> T {
    match v {
        NumOrStr::Num(x) => length(*x),
        NumOrStr::Str(s) if s.ends_with("fr") => fr(s.trim_end_matches("fr").parse::<f32>().unwrap_or(1.0)),
        _ => auto(),
    }
}

fn align_items(s: Option<&str>) -> AlignItems {
    match s {
        Some("start") => AlignItems::START,
        Some("center") => AlignItems::CENTER,
        Some("end") => AlignItems::END,
        _ => AlignItems::STRETCH,
    }
}

fn placement(g: &Option<crate::ir::GridLine>) -> taffy::Line<GridPlacement> {
    match g {
        Some(gl) => match (gl.start, gl.span) {
            (Some(s), None) => line(s as i16),
            (None, Some(n)) => span(n as u16),
            (Some(s), Some(n)) => taffy::Line { start: line(s as i16), end: span(n as u16) },
            (None, None) => auto(),
        },
        None => auto(),
    }
}

/// taffy `Style` of a node (spec/layout.md 2).
fn style(n: &Node, slide: Option<(f32, f32)>) -> Style {
    let mut s = Style::default();
    s.display = if n.display.as_deref() == Some("grid") { Display::Grid } else { Display::Flex };
    s.flex_direction = if n.direction.as_deref() == Some("row") { FlexDirection::Row } else { FlexDirection::Column };
    s.flex_wrap = if n.wrap { FlexWrap::Wrap } else { FlexWrap::NoWrap };
    let (gr, gc) = match &n.gap {
        Some(crate::ir::Gap::All(v)) => (*v, *v),
        Some(crate::ir::Gap::Axes { row, column }) => (row.unwrap_or(0.0), column.unwrap_or(0.0)),
        None => (0.0, 0.0),
    };
    s.gap = Size { width: length(gc), height: length(gr) };
    if let Some(p) = &n.padding {
        let [t, r, b, l] = p.sides();
        s.padding = taffy::Rect { top: length(t), right: length(r), bottom: length(b), left: length(l) };
    }
    if let Some(m) = &n.margin {
        let [t, r, b, l] = m.sides();
        s.margin = taffy::Rect { top: length(t), right: length(r), bottom: length(b), left: length(l) };
    }
    s.justify_content = match n.justify.as_deref() {
        Some("center") => JustifyContent::CENTER,
        Some("end") => JustifyContent::END,
        Some("space-between") => JustifyContent::SPACE_BETWEEN,
        Some("space-around") => JustifyContent::SPACE_AROUND,
        Some("space-evenly") => JustifyContent::SPACE_EVENLY,
        _ => JustifyContent::START,
    };
    s.align_items = align_items(n.align.as_deref());
    s.align_self = n.align_self.as_deref().map(|a| align_items(Some(a)));
    if !n.is_table() {
        if let Some(t) = Node::tracks(&n.columns) {
            s.grid_template_columns = t.iter().map(track).collect();
        }
        if let Some(t) = Node::tracks(&n.rows) {
            s.grid_template_rows = t.iter().map(track).collect();
        }
    }
    // an absolute child gets no grid placement, so its containing block is the parent's padding box
    // (layout.md 2) and not a grid area
    if n.position.as_deref() != Some("absolute") {
        s.grid_column = placement(&n.column);
        s.grid_row = placement(&n.row);
    }
    s.size = Size { width: dim(&n.width), height: dim(&n.height) };
    s.min_size = Size { width: dim(&n.min_width), height: dim(&n.min_height) };
    s.max_size = Size { width: dim(&n.max_width), height: dim(&n.max_height) };
    s.flex_grow = n.grow.unwrap_or(0.0);
    s.flex_shrink = n.shrink.unwrap_or(1.0);
    s.flex_basis = dim(&n.basis);
    // taffy's default is Static, which neither applies `inset` nor holds absolute children
    s.position = if n.position.as_deref() == Some("absolute") { Position::Absolute } else { Position::Relative };
    if let Some(i) = &n.inset {
        let side = |v: Option<f32>| v.map_or(auto(), length);
        s.inset = taffy::Rect { top: side(i.top), right: side(i.right), bottom: side(i.bottom), left: side(i.left) };
    }
    if n.kind() == "line" {
        // a horizontal line is stroke.width tall unless `height` is given, a vertical one as wide
        let sw = n.stroke.map_or(1.0, |st| st.width);
        if n.orientation.as_deref() == Some("vertical") {
            if n.width.is_none() {
                s.size.width = length(sw);
            }
        } else if n.height.is_none() {
            s.size.height = length(sw);
        }
    }
    if let Some((w, h)) = slide {
        s.size = Size { width: length(w), height: length(h) };
    }
    s
}

/// What a leaf needs to measure itself.
enum Ctx {
    Text(Block),
    Table { blocks: Vec<Vec<Block>>, ratios: Vec<f32>, pad: [f32; 4], min_h: Vec<f32> },
    Image { pw: f32, ph: f32 },
    Line { horizontal: bool, sw: f32 },
    Chart,
}

/// Wrap width from taffy's known width and available space (spec/layout.md 3).
enum Wrap {
    Width(f32),
    Min,
    Max,
}

fn wrap(known: Option<f32>, avail: AvailableSpace) -> Wrap {
    match (known, avail) {
        (Some(w), _) => Wrap::Width(w),
        (None, AvailableSpace::Definite(a)) => Wrap::Width(a),
        (None, AvailableSpace::MinContent) => Wrap::Min,
        (None, AvailableSpace::MaxContent) => Wrap::Max,
    }
}

/// Measurement caches shared by all slides of a deck.
#[derive(Default)]
pub struct Cache {
    lays: HashMap<(String, u32), Laid>,
    intr: HashMap<String, (f32, f32)>,
}

fn key(b: &Block) -> String {
    format!("{:?}", b)
}

impl Cache {
    pub fn lay(&mut self, fonts: &mut Fonts, b: &Block, w: Option<f32>) -> Laid {
        let k = (key(b), w.map_or(u32::MAX, f32::to_bits));
        if let Some(l) = self.lays.get(&k) {
            return l.clone();
        }
        let l = text::lay(fonts, b, w);
        self.lays.insert(k, l.clone());
        l
    }
    pub fn intrinsic(&mut self, fonts: &mut Fonts, b: &Block) -> (f32, f32) {
        let k = key(b);
        if let Some(v) = self.intr.get(&k) {
            return *v;
        }
        let v = text::intrinsic(fonts, b);
        self.intr.insert(k, v);
        v
    }
}

fn text_measure(cache: &mut Cache, fonts: &mut Fonts, b: &Block, known: Size<Option<f32>>, avail: Size<AvailableSpace>) -> Size<f32> {
    let (min, max) = cache.intrinsic(fonts, b);
    let w = match wrap(known.width, avail.width) {
        Wrap::Width(w) => Some(w),
        Wrap::Min => Some(min),
        Wrap::Max => None,
    };
    let laid = cache.lay(fonts, b, w);
    let width = known.width.unwrap_or(match w {
        Some(w) => w.min(max),
        None => max,
    });
    let height = known.height.unwrap_or(laid.lines.len() as f32 * b.line);
    Size { width, height }
}

/// Column widths, row heights and laid cells of a table at width `w`.
fn table_at(cache: &mut Cache, fonts: &mut Fonts, blocks: &[Vec<Block>], ratios: &[f32], pad: [f32; 4], min_h: &[f32], w: f32) -> (Vec<f32>, Vec<f32>, Vec<Vec<(Laid, f32)>>) {
    let total: f32 = ratios.iter().sum();
    let col_w: Vec<f32> = ratios.iter().map(|c| w * c / total).collect();
    let mut row_h = Vec::new();
    let mut laid = Vec::new();
    for (r, row) in blocks.iter().enumerate() {
        let mut h = min_h[r];
        let mut lr = Vec::new();
        for (c, b) in row.iter().enumerate() {
            let tw = col_w[c] - pad[1] - pad[3];
            let l = cache.lay(fonts, b, Some(tw));
            h = h.max(pad[0] + l.lines.len() as f32 * b.line + pad[2]);
            lr.push((l, tw));
        }
        row_h.push(h);
        laid.push(lr);
    }
    (col_w, row_h, laid)
}

fn table_measure(cache: &mut Cache, fonts: &mut Fonts, ctx: (&[Vec<Block>], &[f32], [f32; 4], &[f32]), known: Size<Option<f32>>, avail: Size<AvailableSpace>) -> Size<f32> {
    let (blocks, ratios, pad, min_h) = ctx;
    let total: f32 = ratios.iter().sum();
    let mut by_col = |pick: fn((f32, f32)) -> f32| -> f32 {
        let mut best = 0.0f32;
        for (j, cj) in ratios.iter().enumerate() {
            let mut m = 0.0f32;
            for row in blocks {
                m = m.max(pick(cache.intrinsic(fonts, &row[j])));
            }
            best = best.max((m + pad[1] + pad[3]) * total / cj);
        }
        best
    };
    let w = match wrap(known.width, avail.width) {
        Wrap::Width(w) => w,
        Wrap::Min => by_col(|v| v.0),
        Wrap::Max => by_col(|v| v.1),
    };
    let (_, row_h, _) = table_at(cache, fonts, blocks, ratios, pad, min_h, w);
    Size { width: w, height: row_h.iter().sum() }
}

fn padding(n: &Node) -> [f32; 4] {
    n.cell_padding.as_ref().map_or([3.6, 7.2, 3.6, 7.2], |e| e.sides())
}

fn table_blocks(deck: &Deck, n: &Node) -> Vec<Vec<Block>> {
    n.table_rows().iter().enumerate().map(|(r, row)| row.cells.iter().map(|c| values::cell_block(deck, n, r, c)).collect()).collect()
}

/// Lays out every slide of a valid deck.
pub fn layout<'a>(deck: &'a Deck, fonts: &mut Fonts, images: &Images, base: &std::path::Path, cache: &mut Cache) -> Vec<SlideLayout<'a>> {
    let size = crate::ir::slide_size(deck);
    let mut out = Vec::new();
    for (si, slide) in deck.slides.iter().enumerate() {
        out.push(layout_slide(deck, fonts, images, base, cache, si, slide, size));
    }
    out
}

#[allow(clippy::too_many_arguments)]
fn layout_slide<'a>(
    deck: &'a Deck,
    fonts: &mut Fonts,
    images: &Images,
    base: &std::path::Path,
    cache: &mut Cache,
    si: usize,
    slide: &'a Node,
    size: crate::ir::Size,
) -> SlideLayout<'a> {
    let mut tree: TaffyTree<Ctx> = TaffyTree::new();
    tree.disable_rounding();
    // (taffy id, node, child path, pointer) in depth-first pre-order
    let mut order: Vec<(NodeId, &'a Node, Vec<usize>, String)> = Vec::new();

    #[allow(clippy::too_many_arguments)]
    fn build<'a>(
        tree: &mut TaffyTree<Ctx>,
        deck: &Deck,
        images: &Images,
        base: &std::path::Path,
        n: &'a Node,
        path: Vec<usize>,
        ptr: String,
        order: &mut Vec<(NodeId, &'a Node, Vec<usize>, String)>,
    ) -> NodeId {
        let mut st = style(n, None);
        let slot = order.len();
        order.push((NodeId::from(0u64), n, path.clone(), ptr.clone()));
        let id = match n.kind() {
            "box" => {
                let kids: Vec<NodeId> = n
                    .children
                    .iter()
                    .enumerate()
                    .map(|(i, c)| {
                        let mut p = path.clone();
                        p.push(i);
                        build(tree, deck, images, base, c, p, format!("{ptr}/children/{i}"), order)
                    })
                    .collect();
                tree.new_with_children(st, &kids).unwrap()
            }
            "text" => tree.new_leaf_with_context(st, Ctx::Text(values::text_block(deck, n))).unwrap(),
            "table" => {
                let ctx = Ctx::Table {
                    blocks: table_blocks(deck, n),
                    ratios: n.table_columns(),
                    pad: padding(n),
                    min_h: n.table_rows().iter().map(|r| r.min_height.unwrap_or(0.0)).collect(),
                };
                tree.new_leaf_with_context(st, ctx).unwrap()
            }
            "image" => {
                let img = &images[&crate::check::normalize(base, n.src.as_deref().unwrap_or(""))];
                let (pw, ph) = (img.width as f32, img.height as f32);
                st.aspect_ratio = Some(pw / ph);
                tree.new_leaf_with_context(st, Ctx::Image { pw, ph }).unwrap()
            }
            "line" => {
                let horizontal = n.orientation.as_deref() != Some("vertical");
                let sw = n.stroke.map_or(1.0, |s| s.width);
                tree.new_leaf_with_context(st, Ctx::Line { horizontal, sw }).unwrap()
            }
            _ => tree.new_leaf_with_context(st, Ctx::Chart).unwrap(),
        };
        order[slot].0 = id;
        id
    }

    let mut kids = Vec::new();
    for (i, c) in slide.children.iter().enumerate() {
        kids.push(build(&mut tree, deck, images, base, c, vec![i], format!("/slides/{si}/children/{i}"), &mut order));
    }
    let root = tree.new_with_children(style(slide, Some((size.width, size.height))), &kids).unwrap();
    tree.compute_layout_with_measure(root, Size { width: AvailableSpace::Definite(size.width), height: AvailableSpace::Definite(size.height) }, |inputs, _id, ctx, st| {
        taffy::compute_leaf_layout(inputs, st, |_, _| 0.0, |known, avail| match ctx {
            Some(Ctx::Text(b)) => text_measure(cache, fonts, b, known, avail),
            Some(Ctx::Table { blocks, ratios, pad, min_h }) => table_measure(cache, fonts, (blocks, ratios, *pad, min_h), known, avail),
            Some(Ctx::Image { pw, ph }) => {
                let r = *pw / *ph;
                match (known.width, known.height) {
                    (Some(w), Some(h)) => Size { width: w, height: h },
                    (Some(w), None) => Size { width: w, height: w / r },
                    (None, Some(h)) => Size { width: h * r, height: h },
                    (None, None) => Size { width: *pw * 0.75, height: *ph * 0.75 },
                }
            }
            Some(Ctx::Line { horizontal, sw }) => {
                let d = if *horizontal { Size { width: 0.0, height: *sw } } else { Size { width: *sw, height: 0.0 } };
                Size { width: known.width.unwrap_or(d.width), height: known.height.unwrap_or(d.height) }
            }
            Some(Ctx::Chart) | None => Size { width: known.width.unwrap_or(0.0), height: known.height.unwrap_or(0.0) },
        })
    })
    .unwrap();

    fn abs(tree: &TaffyTree<Ctx>, n: NodeId) -> (f32, f32) {
        let l = tree.layout(n).unwrap();
        match tree.parent(n) {
            Some(p) => {
                let (px, py) = abs(tree, p);
                (px + l.location.x, py + l.location.y)
            }
            None => (l.location.x, l.location.y),
        }
    }

    let mut elems = Vec::new();
    for (tid, n, path, ptr) in order {
        let drawn = match n.kind() {
            "box" => n.fill.is_some() || n.border.is_some(),
            _ => true,
        };
        if !drawn {
            continue;
        }
        let (x, y) = abs(&tree, tid);
        let l = tree.layout(tid).unwrap();
        let frame0 = Rect::new(x, y, l.size.width, l.size.height);
        let id = n.id.clone().unwrap_or_else(|| crate::ir::auto_id(si + 1, &path));
        let (frame, kind) = match n.kind() {
            "box" => (frame0, Kind::Box),
            "text" => {
                let block = values::text_block(deck, n);
                let laid = cache.lay(fonts, &block, Some(frame0.w));
                (frame0, Kind::Text { block, laid })
            }
            "line" => (frame0, Kind::Line { horizontal: n.orientation.as_deref() != Some("vertical"), stroke: n.stroke.unwrap() }),
            "image" => {
                let path = crate::check::normalize(base, n.src.as_deref().unwrap_or(""));
                let img = &images[&path];
                let (rect, crop) = fit_image(n.fit.as_deref() == Some("cover"), (img.width, img.height), frame0);
                (frame0, Kind::Image { path, rect, crop })
            }
            "table" => {
                let blocks = table_blocks(deck, n);
                let pad = padding(n);
                let min_h: Vec<f32> = n.table_rows().iter().map(|r| r.min_height.unwrap_or(0.0)).collect();
                let (col_w, row_h, laid) = table_at(cache, fonts, &blocks, &n.table_columns(), pad, &min_h, frame0.w);
                let rows = n.table_rows();
                let hr = n.header_rows.unwrap_or(0) as usize;
                let cells = blocks
                    .into_iter()
                    .zip(laid)
                    .enumerate()
                    .map(|(r, (brow, lrow))| {
                        brow.into_iter()
                            .zip(lrow)
                            .enumerate()
                            .map(|(c, (block, (laid, w)))| {
                                let cell_fill = match &rows[r].cells[c] {
                                    crate::ir::Cell::Rich(rc) => rc.fill,
                                    _ => None,
                                };
                                let fill = cell_fill.or(rows[r].fill).or(if r < hr { n.header_fill } else { None });
                                CellGeom { block, laid, w, fill }
                            })
                            .collect()
                    })
                    .collect();
                let height: f32 = row_h.iter().sum();
                let border = n.border.unwrap_or(Stroke { width: 1.0, color: Hex([0xD1, 0xD5, 0xDB]) });
                let geom = TableGeom { col_w, row_h, pad, cells, border, height };
                (Rect::new(frame0.x, frame0.y, frame0.w, height), Kind::Table { geom, box_h: frame0.h })
            }
            _ => {
                let geom = chart::axis(n).ok().map(|a| chart::geometry(fonts, deck, n, frame0, a));
                (frame0, Kind::Chart { geom })
            }
        };
        elems.push(Elem { node: n, id, ptr, path, frame, kind });
    }
    SlideLayout { index: si, node: slide, elems }
}

/// Drawn rectangle and crop fractions (l, t, r, b) of an image in frame `f` (spec/layout.md 3.2).
pub fn fit_image(cover: bool, px: (u32, u32), f: Rect) -> (Rect, [f32; 4]) {
    if f.w <= EPS || f.h <= EPS {
        return (f, [0.0; 4]);
    }
    let ia = px.0 as f32 / px.1 as f32;
    let ba = f.w / f.h;
    if !cover {
        if ia > ba {
            let dh = f.w / ia;
            (Rect::new(f.x, f.y + (f.h - dh) / 2.0, f.w, dh), [0.0; 4])
        } else {
            let dw = f.h * ia;
            (Rect::new(f.x + (f.w - dw) / 2.0, f.y, dw, f.h), [0.0; 4])
        }
    } else if ia > ba {
        let cut = (1.0 - ba / ia) / 2.0;
        (f, [cut, 0.0, cut, 0.0])
    } else {
        let cut = (1.0 - ia / ba) / 2.0;
        (f, [0.0, cut, 0.0, cut])
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    /// Frames of every drawn element of a one-slide deck whose slide holds `parent`.
    fn frames(parent: Value) -> HashMap<String, [f32; 4]> {
        let v = json!({"version": 1, "fonts": [{"family": "Pretendard", "weight": 400, "file": "x.otf"}], "slides": [{"children": [parent]}]});
        let deck = crate::ir::from_value(&v).unwrap();
        let mut fonts = Fonts::new(vec![]);
        let slides = layout(&deck, &mut fonts, &Images::new(), std::path::Path::new("."), &mut Cache::default());
        slides[0].elems.iter().map(|e| (e.id.clone(), [e.frame.x, e.frame.y, e.frame.w, e.frame.h])).collect()
    }

    fn merge(mut a: Value, b: &Value) -> Value {
        for (k, v) in b.as_object().unwrap() {
            a[k] = v.clone();
        }
        a
    }

    /// A 400×200 parent box with `props` and children `a`, `b`, `c` (50×20 unless `kids` overrides).
    fn case(props: Value, kids: &[Value]) -> HashMap<String, [f32; 4]> {
        let children: Vec<Value> = ["a", "b", "c"]
            .iter()
            .zip(kids)
            .map(|(id, k)| merge(json!({"type": "box", "id": id, "fill": "#000000", "width": 50, "height": 20}), k))
            .collect();
        frames(merge(json!({"type": "box", "id": "p", "fill": "#FFFFFF", "width": 400, "height": 200, "children": children}), &props))
    }

    fn check(name: &str, got: &HashMap<String, [f32; 4]>, want: &[(&str, [f32; 4])]) {
        for (id, w) in want {
            let g = got[*id];
            assert!(g.iter().zip(w).all(|(a, b)| (a - b).abs() <= 0.01), "{name}: {id} is {g:?}, expected {w:?}");
        }
    }

    const FONTS: &str = r#"[{"family": "Pretendard", "weight": 400, "file": "r.otf"}, {"family": "Pretendard", "weight": 700, "file": "b.otf"}]"#;

    /// The table element of a one-slide deck whose slide holds `parent` (a table, or a box around one).
    fn with_table(parent: Value, f: impl Fn(&Elem, &mut Fonts)) {
        let v = json!({"version": 1, "fonts": serde_json::from_str::<Value>(FONTS).unwrap(), "slides": [{"children": [parent]}]});
        let deck = crate::ir::from_value(&v).unwrap();
        let mut fonts = crate::text_ppt::test_fonts();
        let slides = layout(&deck, &mut fonts, &Images::new(), std::path::Path::new("."), &mut Cache::default());
        let e = slides[0].elems.iter().find(|e| matches!(e.kind, Kind::Table { .. })).unwrap();
        f(e, &mut fonts);
    }

    fn table(extra: Value) -> Value {
        merge(
            json!({"type": "table", "id": "t", "font": "Pretendard", "size": 12, "lineHeight": 16, "columns": [1, 2, 1], "rows": [
                {"cells": ["짧은 칸", "이 칸은 줄이 여러 번 바뀌도록 아주 길게 쓴 글입니다 so that it wraps more than once", "x"]},
                {"cells": ["a", "b", "c"], "minHeight": 40},
                {"cells": ["Supercalifragilistic", "보통", "1,284억"]}
            ]}),
            &extra,
        )
    }

    /// layout.md 3.3: column widths in ratio, row height = max(minHeight, padT + lines × lineHeight + padB)
    /// with lines wrapped at column width − padding, table height = sum of rows; and the min/max-content
    /// widths of a table with no width.
    #[test]
    fn table_rows_and_columns() {
        with_table(table(json!({"width": 400})), |e, fonts| {
            let Kind::Table { geom, .. } = &e.kind else { unreachable!() };
            assert_eq!(geom.col_w, [100.0, 200.0, 100.0]);
            assert_eq!(geom.pad, [3.6, 7.2, 3.6, 7.2]);
            let mut total = 0.0;
            for (r, row) in geom.cells.iter().enumerate() {
                let mut want = if r == 1 { 40.0f32 } else { 0.0 };
                for (j, c) in row.iter().enumerate() {
                    assert!((c.w - (geom.col_w[j] - 14.4)).abs() < 1e-4);
                    let lines = text::lay(fonts, &c.block, Some(c.w)).lines.len();
                    assert_eq!(c.laid.lines.len(), lines);
                    want = want.max(3.6 + lines as f32 * 16.0 + 3.6);
                }
                assert!((geom.row_h[r] - want).abs() < 1e-4, "row {r}: {} vs {want}", geom.row_h[r]);
                total += want;
            }
            assert!(geom.cells[0][1].laid.lines.len() >= 3, "the long cell wraps");
            assert_eq!(geom.row_h[1], 40.0);
            assert!((e.frame.h - total).abs() < 1e-3 && (geom.height - total).abs() < 1e-3);
        });
        // intrinsic widths: (width_j + padL + padR) × C / c_j, largest over columns
        let content = |fonts: &mut Fonts, e: &Elem, min: bool| {
            let Kind::Table { geom, .. } = &e.kind else { unreachable!() };
            let ratios = [1.0f32, 2.0, 1.0];
            (0..3)
                .map(|j| {
                    let w = geom.cells.iter().map(|row| { let (a, b) = text::intrinsic(fonts, &row[j].block); if min { a } else { b } }).fold(0.0, f32::max);
                    (w + 14.4) * 4.0 / ratios[j]
                })
                .fold(0.0, f32::max)
        };
        with_table(json!({"type": "box", "direction": "row", "align": "start", "width": 2000, "children": [table(json!({}))]}), |e, fonts| {
            let want = content(fonts, e, false);
            assert!((e.frame.w - want).abs() < 0.01, "max-content {} vs {want}", e.frame.w);
        });
        with_table(json!({"type": "box", "direction": "row", "align": "start", "width": 20, "children": [table(json!({}))]}), |e, fonts| {
            let want = content(fonts, e, true);
            assert!((e.frame.w - want).abs() < 0.01, "min-content {} vs {want}", e.frame.w);
        });
    }

    /// layout.md 2: each row of the property table, one property changed, frames computed by hand.
    #[test]
    fn layout_properties() {
        let two = [json!({}), json!({})];
        // display / direction (default flex column)
        check("default column", &case(json!({}), &two), &[("p", [0.0, 0.0, 400.0, 200.0]), ("a", [0.0, 0.0, 50.0, 20.0]), ("b", [0.0, 20.0, 50.0, 20.0])]);
        check("direction row", &case(json!({"direction": "row"}), &two), &[("a", [0.0, 0.0, 50.0, 20.0]), ("b", [50.0, 0.0, 50.0, 20.0])]);
        check("display grid", &case(json!({"display": "grid", "columns": [100, 100]}), &two), &[("a", [0.0, 0.0, 50.0, 20.0]), ("b", [100.0, 0.0, 50.0, 20.0])]);
        // wrap
        let wide = [json!({"width": 300}), json!({"width": 300})];
        check("no wrap shrinks", &case(json!({"direction": "row"}), &wide), &[("a", [0.0, 0.0, 200.0, 20.0]), ("b", [200.0, 0.0, 200.0, 20.0])]);
        // two flex lines share the 200 pt height (align-content is not mapped: CSS default, stretch)
        check("wrap", &case(json!({"direction": "row", "wrap": true, "align": "start"}), &wide), &[("a", [0.0, 0.0, 300.0, 20.0]), ("b", [0.0, 100.0, 300.0, 20.0])]);
        // gap
        check("gap number", &case(json!({"gap": 10}), &two), &[("b", [0.0, 30.0, 50.0, 20.0])]);
        let three = [json!({}), json!({}), json!({})];
        check("gap row/column", &case(json!({"display": "grid", "columns": [100, 100], "rows": [20, 20], "gap": {"row": 10, "column": 6}}), &three), &[("b", [106.0, 0.0, 50.0, 20.0]), ("c", [0.0, 30.0, 50.0, 20.0])]);
        // padding / margin
        check("padding number", &case(json!({"padding": 8}), &two), &[("a", [8.0, 8.0, 50.0, 20.0]), ("b", [8.0, 28.0, 50.0, 20.0])]);
        check("padding object", &case(json!({"padding": {"left": 5, "top": 7}}), &two), &[("a", [5.0, 7.0, 50.0, 20.0])]);
        check("margin number", &case(json!({}), &[json!({"margin": 4}), json!({})]), &[("a", [4.0, 4.0, 50.0, 20.0]), ("b", [0.0, 28.0, 50.0, 20.0])]);
        check("margin object", &case(json!({}), &[json!({"margin": {"top": 3}}), json!({})]), &[("a", [0.0, 3.0, 50.0, 20.0]), ("b", [0.0, 23.0, 50.0, 20.0])]);
        // justify (main axis: column, 160 pt free)
        for (j, ya, yb) in [("start", 0.0, 20.0), ("center", 80.0, 100.0), ("end", 160.0, 180.0), ("space-between", 0.0, 180.0), ("space-around", 40.0, 140.0), ("space-evenly", 160.0 / 3.0, 20.0 + 320.0 / 3.0)] {
            check(j, &case(json!({"justify": j}), &two), &[("a", [0.0, ya, 50.0, 20.0]), ("b", [0.0, yb, 50.0, 20.0])]);
        }
        // align (cross axis) and the stretch default for a child with no width
        for (al, x) in [("start", 0.0), ("center", 175.0), ("end", 350.0)] {
            check(al, &case(json!({"align": al}), &two), &[("a", [x, 0.0, 50.0, 20.0])]);
        }
        let auto_w = [json!({"width": null}), json!({})];
        check("stretch default", &case(json!({}), &auto_w), &[("a", [0.0, 0.0, 400.0, 20.0])]);
        check("align start keeps content width", &case(json!({"align": "start"}), &auto_w), &[("a", [0.0, 0.0, 0.0, 20.0])]);
        // alignSelf
        check("alignSelf", &case(json!({"align": "start"}), &[json!({"alignSelf": "end"}), json!({})]), &[("a", [350.0, 0.0, 50.0, 20.0]), ("b", [0.0, 20.0, 50.0, 20.0])]);
        // tracks: length, fr, auto
        check("columns", &case(json!({"display": "grid", "columns": [100, "1fr", "auto"]}), &three), &[("a", [0.0, 0.0, 50.0, 20.0]), ("b", [100.0, 0.0, 50.0, 20.0]), ("c", [350.0, 0.0, 50.0, 20.0])]);
        check("fr ratio", &case(json!({"display": "grid", "columns": ["1fr", "3fr"]}), &[json!({"width": null}), json!({"width": null})]), &[("a", [0.0, 0.0, 100.0, 20.0]), ("b", [100.0, 0.0, 300.0, 20.0])]);
        check("rows", &case(json!({"display": "grid", "rows": [30, "1fr"]}), &two), &[("a", [0.0, 0.0, 50.0, 20.0]), ("b", [0.0, 30.0, 50.0, 20.0])]);
        // grid placement
        let g3 = json!({"display": "grid", "columns": [100, 100, 100], "rows": [30, 30]});
        check("column start", &case(g3.clone(), &[json!({"column": {"start": 2}})]), &[("a", [100.0, 0.0, 50.0, 20.0])]);
        check("column span", &case(g3.clone(), &[json!({"column": {"span": 2}, "width": null})]), &[("a", [0.0, 0.0, 200.0, 20.0])]);
        check("column start+span", &case(g3.clone(), &[json!({"column": {"start": 2, "span": 2}, "width": null})]), &[("a", [100.0, 0.0, 200.0, 20.0])]);
        check("row start", &case(g3.clone(), &[json!({"row": {"start": 2}})]), &[("a", [0.0, 30.0, 50.0, 20.0])]);
        // sizes: number, percent (flex child: padding box inside; grid child: its track; absolute: padding box), min/max, basis
        check("percent in flow", &case(json!({"padding": 10}), &[json!({"width": "50%"})]), &[("a", [10.0, 10.0, 190.0, 20.0])]);
        check("percent in grid track", &case(json!({"display": "grid", "columns": [100, 300]}), &[json!({"width": "50%"})]), &[("a", [0.0, 0.0, 50.0, 20.0])]);
        check("percent absolute", &case(json!({"padding": 10}), &[json!({"width": "50%", "position": "absolute", "inset": {"left": 0, "top": 0}})]), &[("a", [0.0, 0.0, 200.0, 20.0])]);
        check("height percent", &case(json!({}), &[json!({"height": "25%"})]), &[("a", [0.0, 0.0, 50.0, 50.0])]);
        check("minWidth", &case(json!({}), &[json!({"minWidth": 120})]), &[("a", [0.0, 0.0, 120.0, 20.0])]);
        check("maxWidth", &case(json!({}), &[json!({"maxWidth": 30})]), &[("a", [0.0, 0.0, 30.0, 20.0])]);
        check("minHeight", &case(json!({}), &[json!({"minHeight": 44})]), &[("a", [0.0, 0.0, 50.0, 44.0])]);
        check("maxHeight", &case(json!({}), &[json!({"maxHeight": 12})]), &[("a", [0.0, 0.0, 50.0, 12.0])]);
        check("basis", &case(json!({"direction": "row"}), &[json!({"width": null, "basis": 100}), json!({})]), &[("a", [0.0, 0.0, 100.0, 20.0]), ("b", [100.0, 0.0, 50.0, 20.0])]);
        // grow / shrink
        check("grow", &case(json!({"direction": "row"}), &[json!({"width": null, "grow": 1}), json!({})]), &[("a", [0.0, 0.0, 350.0, 20.0]), ("b", [350.0, 0.0, 50.0, 20.0])]);
        check("shrink 0", &case(json!({"direction": "row"}), &[json!({"width": 300, "shrink": 0}), json!({"width": 300})]), &[("a", [0.0, 0.0, 300.0, 20.0]), ("b", [300.0, 0.0, 100.0, 20.0])]);
        // position / inset
        check("absolute", &case(json!({"padding": 10}), &[json!({"position": "absolute", "inset": {"left": 30, "top": 40}}), json!({})]), &[("a", [30.0, 40.0, 50.0, 20.0]), ("b", [10.0, 10.0, 50.0, 20.0])]);
        // an absolute child of a grid: placement is not given to taffy, so it is sized and placed against
        // the parent's padding box like any absolute child (not against a grid area)
        check("absolute in grid", &case(json!({"display": "grid", "padding": 10, "columns": [20, 80], "rows": [20, 80]}), &[json!({"width": "50%", "height": "50%", "position": "absolute", "inset": {"left": 0, "top": 0}, "column": {"start": 2}, "row": {"start": 2}})]), &[("a", [0.0, 0.0, 200.0, 100.0])]);
        check("inset right/bottom", &case(json!({}), &[json!({"position": "absolute", "inset": {"right": 10, "bottom": 20}})]), &[("a", [340.0, 160.0, 50.0, 20.0])]);
        check("relative inset", &case(json!({}), &[json!({"position": "relative", "inset": {"left": 7, "top": 3}}), json!({})]), &[("a", [7.0, 3.0, 50.0, 20.0]), ("b", [0.0, 20.0, 50.0, 20.0])]);
    }

    #[test]
    fn image_fit() {
        let f = Rect::new(0.0, 0.0, 200.0, 100.0);
        // wide image, contain: full width, centred vertically
        let (r, c) = fit_image(false, (400, 100), f);
        assert_eq!((r.x, r.y, r.w, r.h, c), (0.0, 25.0, 200.0, 50.0, [0.0; 4]));
        // tall image, contain: full height, centred horizontally
        let (r, _) = fit_image(false, (100, 200), f);
        assert_eq!((r.x, r.y, r.w, r.h), (75.0, 0.0, 50.0, 100.0));
        // wide image, cover: crop left and right
        let (r, c) = fit_image(true, (400, 100), f);
        assert_eq!((r, c), (f, [0.25, 0.0, 0.25, 0.0]));
        // tall image, cover: crop top and bottom
        let (r, c) = fit_image(true, (100, 200), f);
        assert_eq!((r, c), (f, [0.0, 0.375, 0.0, 0.375]));
        // zero-size frame: drawn rect = frame, no crop
        let z = Rect::new(5.0, 5.0, 0.0, 10.0);
        assert_eq!(fit_image(true, (10, 10), z), (z, [0.0; 4]));
    }
}
