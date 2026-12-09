//! PNG previews with tiny-skia (spec/preview.md, spec/chart.md 9).

use crate::chart::{self, Geometry, Legend};
use crate::check::Images;
use crate::ir::Deck;
use crate::fonts::Fonts;
use crate::ir::Hex;
use crate::layout::{Elem, Kind, SlideLayout};
use crate::text::{self, Block, Laid};
use cosmic_text::{SwashCache, SwashContent};
use tiny_skia::{
    Color, FillRule, FilterQuality, LineCap, LineJoin, Mask, Paint, PathBuilder, Pattern, Pixmap, SpreadMode, Stroke, Transform,
};

pub const SCALE: f32 = 2.0;

fn ts() -> Transform {
    Transform::from_scale(SCALE, SCALE)
}

fn paint(c: Hex) -> Paint<'static> {
    let mut p = Paint::default();
    p.set_color_rgba8(c.0[0], c.0[1], c.0[2], 255);
    p.anti_alias = true;
    p
}

fn stroke_path(pm: &mut Pixmap, pb: PathBuilder, w: f32, c: Hex, cap: LineCap, join: LineJoin, mask: Option<&Mask>) {
    if let Some(path) = pb.finish() {
        let st = Stroke { width: w, line_cap: cap, line_join: join, ..Default::default() };
        pm.stroke_path(&path, &paint(c), &st, ts(), mask);
    }
}

fn segment(pm: &mut Pixmap, a: (f32, f32), b: (f32, f32), w: f32, c: Hex, mask: Option<&Mask>) {
    if w <= 0.0 {
        return;
    }
    let mut pb = PathBuilder::new();
    pb.move_to(a.0, a.1);
    pb.line_to(b.0, b.1);
    stroke_path(pm, pb, w, c, LineCap::Butt, LineJoin::Miter, mask);
}

fn fill_rect(pm: &mut Pixmap, r: crate::report::Rect, c: Hex, mask: Option<&Mask>) {
    if let Some(r) = tiny_skia::Rect::from_xywh(r.x, r.y, r.w, r.h) {
        pm.fill_rect(r, &paint(c), ts(), mask);
    }
}

/// Glyphs of a laid block whose line i starts at `line_x(i)` with baseline `base(i)` (preview.md 4).
fn draw_lines(pm: &mut Pixmap, fonts: &mut Fonts, cache: &mut SwashCache, b: &Block, laid: &Laid, line_x: impl Fn(usize) -> f32, base: impl Fn(usize) -> f32, clip: Option<&Mask>) {
    let (pw, ph) = (pm.width() as i32, pm.height() as i32);
    for (i, l) in laid.lines.iter().enumerate() {
        let (x, y) = (line_x(i), base(i));
        for (k, g) in l.glyphs.iter().enumerate() {
            let color = b.runs[l.glyph_runs[k]].color.0;
            let pg = g.physical((x * SCALE, y * SCALE), SCALE);
            let Some(img) = cache.get_image(&mut fonts.system, pg.cache_key).as_ref() else { continue };
            let p = img.placement;
            let (ox, oy) = (pg.x + p.left, pg.y - p.top);
            let data = pm.data_mut();
            for row in 0..p.height as i32 {
                for col in 0..p.width as i32 {
                    let (px, py) = (ox + col, oy + row);
                    if px < 0 || py < 0 || px >= pw || py >= ph {
                        continue;
                    }
                    if let Some(m) = clip {
                        if m.data()[(py * pw + px) as usize] == 0 {
                            continue;
                        }
                    }
                    let idx = (row * p.width as i32 + col) as usize;
                    let a = match img.content {
                        SwashContent::Mask => img.data[idx],
                        _ => img.data[idx * 4 + 3],
                    } as f32
                        / 255.0;
                    if a == 0.0 {
                        continue;
                    }
                    let o = ((py * pw + px) * 4) as usize;
                    for c in 0..3 {
                        let d = data[o + c] as f32;
                        data[o + c] = (color[c] as f32 * a + d * (1.0 - a)).round().clamp(0.0, 255.0) as u8;
                    }
                    data[o + 3] = 255;
                }
            }
        }
    }
}

fn draw_placed(pm: &mut Pixmap, fonts: &mut Fonts, cache: &mut SwashCache, b: &Block, p: &text::Placed, clip: Option<&Mask>) {
    draw_lines(pm, fonts, cache, b, p.laid, |i| p.line_x(i), |i| p.baseline(i), clip);
}

fn draw_box(pm: &mut Pixmap, e: &Elem) {
    let f = e.frame;
    let n = e.node;
    let r = n.radius.unwrap_or(0.0).min(f.w / 2.0).min(f.h / 2.0);
    let mut pb = PathBuilder::new();
    if r > 0.0 {
        let k = 0.5523 * r;
        let (x0, y0, x1, y1) = (f.x, f.y, f.right(), f.bottom());
        pb.move_to(x0 + r, y0);
        pb.line_to(x1 - r, y0);
        pb.cubic_to(x1 - r + k, y0, x1, y0 + r - k, x1, y0 + r);
        pb.line_to(x1, y1 - r);
        pb.cubic_to(x1, y1 - r + k, x1 - r + k, y1, x1 - r, y1);
        pb.line_to(x0 + r, y1);
        pb.cubic_to(x0 + r - k, y1, x0, y1 - r + k, x0, y1 - r);
        pb.line_to(x0, y0 + r);
        pb.cubic_to(x0, y0 + r - k, x0 + r - k, y0, x0 + r, y0);
        pb.close();
    } else {
        pb.move_to(f.x, f.y);
        pb.line_to(f.right(), f.y);
        pb.line_to(f.right(), f.bottom());
        pb.line_to(f.x, f.bottom());
        pb.close();
    }
    let Some(path) = pb.finish() else { return };
    if let Some(c) = n.fill {
        pm.fill_path(&path, &paint(c), FillRule::Winding, ts(), None);
    }
    if let Some(b) = n.border {
        let st = Stroke { width: b.width, ..Default::default() };
        pm.stroke_path(&path, &paint(b.color), &st, ts(), None);
    }
}

fn draw_image(pm: &mut Pixmap, images: &Images, path: &std::path::Path, rect: crate::report::Rect, crop: [f32; 4]) {
    let img = &images[path];
    let Some(mut src) = Pixmap::new(img.width, img.height) else { return };
    for (d, s) in src.pixels_mut().iter_mut().zip(img.rgba.chunks(4)) {
        *d = tiny_skia::ColorU8::from_rgba(s[0], s[1], s[2], s[3]).premultiply();
    }
    let (pw, ph) = (img.width as f32, img.height as f32);
    let vis_w = pw * (1.0 - crop[0] - crop[2]);
    let vis_h = ph * (1.0 - crop[1] - crop[3]);
    if vis_w <= 0.0 || vis_h <= 0.0 || rect.w <= 0.0 || rect.h <= 0.0 {
        return;
    }
    let (sx, sy) = (rect.w * SCALE / vis_w, rect.h * SCALE / vis_h);
    let tr = Transform::from_row(sx, 0.0, 0.0, sy, rect.x * SCALE - crop[0] * pw * sx, rect.y * SCALE - crop[1] * ph * sy);
    let shader = Pattern::new(src.as_ref(), SpreadMode::Pad, FilterQuality::Bicubic, 1.0, tr);
    let p = Paint { shader, anti_alias: true, ..Default::default() };
    if let Some(r) = tiny_skia::Rect::from_xywh(rect.x * SCALE, rect.y * SCALE, rect.w * SCALE, rect.h * SCALE) {
        pm.fill_rect(r, &p, Transform::identity(), None);
    }
}

fn draw_table(pm: &mut Pixmap, fonts: &mut Fonts, cache: &mut SwashCache, e: &Elem) {
    let Kind::Table { geom, .. } = &e.kind else { return };
    let (rows, cols) = (geom.row_h.len(), geom.col_w.len());
    for r in 0..rows {
        for c in 0..cols {
            if let (Some(fill), Some((_, rect))) = (geom.cells[r][c].fill, e.placed_cell(r, c)) {
                fill_rect(pm, rect, fill, None);
            }
        }
    }
    for r in 0..rows {
        for c in 0..cols {
            let (p, _) = e.placed_cell(r, c).unwrap();
            draw_placed(pm, fonts, cache, &geom.cells[r][c].block, &p, None);
        }
    }
    let b = geom.border;
    if b.width > 0.0 {
        let f = e.frame;
        let (w, h): (f32, f32) = (geom.col_w.iter().sum(), geom.row_h.iter().sum());
        let mut y = f.y;
        for k in 0..=rows {
            segment(pm, (f.x, y), (f.x + w, y), b.width, b.color, None);
            if k < rows {
                y += geom.row_h[k];
            }
        }
        let mut x = f.x;
        for k in 0..=cols {
            segment(pm, (x, f.y), (x, f.y + h), b.width, b.color, None);
            if k < cols {
                x += geom.col_w[k];
            }
        }
    }
}

fn draw_chart(pm: &mut Pixmap, fonts: &mut Fonts, cache: &mut SwashCache, e: &Elem, g: &Geometry) {
    let n = e.node;
    let mut mask = Mask::new(pm.width(), pm.height()).expect("canvas size");
    let f = g.frame;
    if let Some(r) = tiny_skia::Rect::from_xywh(f.x, f.y, f.w, f.h) {
        mask.fill_path(&PathBuilder::from_rect(r), FillRule::Winding, false, ts());
    }
    let m = Some(&mask);
    let p = g.plot;
    let label = |pm: &mut Pixmap, fonts: &mut Fonts, cache: &mut SwashCache, l: &chart::Label, clip: Option<&Mask>| {
        draw_lines(pm, fonts, cache, &l.block, &l.laid, |_| l.x, |_| l.base, clip);
    };
    if p.w > 0.0 && p.h > 0.0 {
        // 1. gridlines
        for i in 1..=g.axis.n() {
            let y = g.y(g.axis.tick(i) as f64 / 10000.0);
            segment(pm, (p.x, y), (p.right(), y), 0.75, Hex([0xE5, 0xE7, 0xEB]), m);
        }
        // 2. bars or lines, clipped to the plot area as well
        let mut plot_mask = Mask::new(pm.width(), pm.height()).expect("canvas size");
        let both = f.x.max(p.x);
        let top = f.y.max(p.y);
        let right = f.right().min(p.right());
        let bottom = f.bottom().min(p.bottom());
        if let Some(r) = tiny_skia::Rect::from_ltrb(both, top, right, bottom) {
            plot_mask.fill_path(&PathBuilder::from_rect(r), FillRule::Winding, false, ts());
        }
        let pm_mask = Some(&plot_mask);
        if g.bar {
            for (i, _, r) in chart::bars(g, n) {
                fill_rect(pm, r, chart::series_color(n, i), pm_mask);
            }
        } else {
            for i in 0..n.series.as_ref().map_or(0, Vec::len) {
                let pts = chart::points(g, n, i);
                if pts.is_empty() {
                    continue;
                }
                let mut pb = PathBuilder::new();
                pb.move_to(pts[0].0, pts[0].1);
                for (x, y) in &pts[1..] {
                    pb.line_to(*x, *y);
                }
                stroke_path(pm, pb, g.line_width, chart::series_color(n, i), LineCap::Round, LineJoin::Round, pm_mask);
            }
        }
        // 3. category axis line
        let y0 = g.y(g.axis.minf());
        segment(pm, (p.x, y0), (p.right(), y0), 0.75, Hex([0x9C, 0xA3, 0xAF]), m);
        // 4. axis labels
        for l in g.values.iter().chain(g.categories.iter()) {
            label(pm, fonts, cache, l, m);
        }
    }
    // 5. legend keys and labels
    if g.legend != Legend::None {
        for (i, l) in g.legend_labels.iter().enumerate() {
            let k = g.key(i);
            let color = chart::series_color(n, i);
            if g.bar {
                fill_rect(pm, k, color, m);
            } else {
                let yc = k.y + k.h / 2.0;
                segment(pm, (k.x, yc), (k.right(), yc), g.line_width, color, m);
            }
            label(pm, fonts, cache, l, m);
        }
    }
}

/// Renders one slide to PNG bytes.
pub fn render(deck: &Deck, fonts: &mut Fonts, images: &Images, sl: &SlideLayout, cache: &mut SwashCache) -> Vec<u8> {
    let size = crate::ir::slide_size(deck);
    let (w, h) = ((size.width * SCALE).ceil() as u32, (size.height * SCALE).ceil() as u32);
    let mut pm = Pixmap::new(w.max(1), h.max(1)).expect("canvas size");
    let bg = sl.node.background.unwrap_or(Hex([255, 255, 255]));
    pm.fill(Color::from_rgba8(bg.0[0], bg.0[1], bg.0[2], 255));
    for e in &sl.elems {
        match &e.kind {
            Kind::Box => draw_box(&mut pm, e),
            Kind::Line { horizontal, stroke } => {
                let f = e.frame;
                let (a, b) = if *horizontal { ((f.x, f.y + f.h / 2.0), (f.right(), f.y + f.h / 2.0)) } else { ((f.x + f.w / 2.0, f.y), (f.x + f.w / 2.0, f.bottom())) };
                segment(&mut pm, a, b, stroke.width, stroke.color, None);
            }
            Kind::Text { block, .. } => {
                let p = e.placed_text().unwrap();
                draw_placed(&mut pm, fonts, cache, block, &p, None);
            }
            Kind::Image { path, rect, crop } => draw_image(&mut pm, images, path, *rect, *crop),
            Kind::Table { .. } => draw_table(&mut pm, fonts, cache, e),
            Kind::Chart { geom: Some(g) } => draw_chart(&mut pm, fonts, cache, e, g),
            Kind::Chart { geom: None } => {}
        }
    }
    pm.encode_png().expect("png encode")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Pixels a block's glyphs cover, drawn alone on a transparent slide: their bounding box in px.
    fn glyph_px(fonts: &mut Fonts, cache: &mut SwashCache, b: &Block, p: &text::Placed, size: (u32, u32)) -> Option<[i32; 4]> {
        let mut pm = Pixmap::new(size.0, size.1).unwrap();
        draw_placed(&mut pm, fonts, cache, b, p, None);
        let mut bb: Option<[i32; 4]> = None;
        for (i, px) in pm.pixels().iter().enumerate() {
            if px.alpha() > 0 {
                let (x, y) = ((i as u32 % size.0) as i32, (i as u32 / size.0) as i32);
                bb = Some(bb.map_or([x, y, x + 1, y + 1], |b| [b[0].min(x), b[1].min(y), b[2].max(x + 1), b[3].max(y + 1)]));
            }
        }
        bb
    }

    /// The glyph pixels lie inside the ink rectangle (text.md 7) widened by 1 px (preview.md 4).
    fn inside(id: &str, px: Option<[i32; 4]>, ink: Option<crate::report::Rect>, fails: &mut Vec<String>) {
        let (Some(px), Some(ink)) = (px, ink) else {
            if px.is_some() != ink.is_some() {
                fails.push(format!("{id}: pixels {px:?}, ink {ink:?}"));
            }
            return;
        };
        let k = SCALE;
        let lim = [(ink.x * k).floor() as i32 - 1, (ink.y * k).floor() as i32 - 1, (ink.right() * k).ceil() as i32 + 1, (ink.bottom() * k).ceil() as i32 + 1];
        if px[0] < lim[0] || px[1] < lim[1] || px[2] > lim[2] || px[3] > lim[3] {
            fails.push(format!("{id}: glyph pixels {px:?} outside {lim:?}"));
        }
    }

    #[test]
    fn glyph_pixels_stay_in_the_ink_rectangle() {
        let mut fonts = crate::text_ppt::test_fonts();
        let mut cache = SwashCache::new();
        let mut fails = Vec::new();
        let mut n = 0;
        // probe.pptx slide 3 boxes
        for bx in crate::text_ppt::fixture("probe-text.json")["boxes"].as_array().unwrap() {
            let b = crate::text_ppt::block_of(bx);
            let g = |k: &str| bx[k].as_f64().unwrap() as f32;
            let laid = text::lay(&mut fonts, &b, Some(g("w")));
            let p = text::Placed { laid: &laid, bx: g("x"), by: g("y"), w: g("w"), align: b.align };
            inside(bx["id"].as_str().unwrap(), glyph_px(&mut fonts, &mut cache, &b, &p, (1920, 1080)), p.ink(), &mut fails);
            n += 1;
        }
        // every text box of the showcase
        let (_dir, mut input) = crate::text_ppt::fixture_input("showcase.json");
        let slides = crate::layout::layout(&input.deck, &mut input.fonts, &input.images, &input.base, &mut crate::layout::Cache::default());
        for sl in &slides {
            for e in &sl.elems {
                if let (Some(p), Kind::Text { block, .. }) = (e.placed_text(), &e.kind) {
                    inside(&e.id, glyph_px(&mut input.fonts, &mut cache, block, &p, (1920, 1080)), p.ink(), &mut fails);
                    n += 1;
                }
            }
        }
        assert!(n > 40, "{n} boxes");
        assert!(fails.is_empty(), "{}", fails.join("\n"));
    }
}
