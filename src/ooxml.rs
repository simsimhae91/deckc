//! The `.pptx` package (spec/ooxml.md) and chart parts with their embedded workbooks
//! (spec/chart.md 8). XML is written as text; the same input gives the same bytes.

use crate::chart::{self, Geometry, Legend};
use crate::check::Images;
use crate::ir::Deck;
use crate::ir::Hex;
use crate::layout::{Kind, SlideLayout};
use crate::report::Rect;
use crate::text::{Align, Block};
use std::collections::HashMap;
use std::io::Write;
use std::path::PathBuf;

const REL: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const PML: &str = "application/vnd.openxmlformats-officedocument.presentationml";
const NS_A: &str = "http://schemas.openxmlformats.org/drawingml/2006/main";
const NS_R: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const NS_P: &str = "http://schemas.openxmlformats.org/presentationml/2006/main";
const NS_C: &str = "http://schemas.openxmlformats.org/drawingml/2006/chart";
const HEAD: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n";
const NO_STYLE: &str = "{2D5ABB26-0587-4C30-8999-92F81FD0307C}";

const FIXED_PRES_PROPS: &[u8] = include_bytes!("../ooxml-fixed/presProps.xml");
const FIXED_VIEW_PROPS: &[u8] = include_bytes!("../ooxml-fixed/viewProps.xml");
const FIXED_THEME: &str = include_str!("../ooxml-fixed/theme__theme1.xml");
const FIXED_MASTER: &[u8] = include_bytes!("../ooxml-fixed/slideMasters__slideMaster1.xml");
const FIXED_MASTER_RELS: &[u8] = include_bytes!("../ooxml-fixed/slideMasters___rels__slideMaster1.xml.rels");
const FIXED_LAYOUT: &[u8] = include_bytes!("../ooxml-fixed/slideLayouts__slideLayout1.xml");
const FIXED_LAYOUT_RELS: &[u8] = include_bytes!("../ooxml-fixed/slideLayouts___rels__slideLayout1.xml.rels");
const FIXED_XLSX_TYPES: &[u8] = include_bytes!("../ooxml-fixed/xlsx__[Content_Types].xml");
const FIXED_XLSX_RELS: &[u8] = include_bytes!("../ooxml-fixed/xlsx___rels__.rels");
const FIXED_XLSX_WORKBOOK: &[u8] = include_bytes!("../ooxml-fixed/xlsx__xl__workbook.xml");
const FIXED_XLSX_WORKBOOK_RELS: &[u8] = include_bytes!("../ooxml-fixed/xlsx__xl___rels__workbook.xml.rels");
const FIXED_XLSX_STYLES: &[u8] = include_bytes!("../ooxml-fixed/xlsx__xl__styles.xml");

/// EMU = round(pt × 12700), 0.5 away from zero (spec/ooxml.md 1).
pub fn emu(v: f32) -> i64 {
    (v as f64 * 12700.0).round() as i64
}

fn pct(v: f32) -> i64 {
    (v as f64 * 100000.0).round() as i64
}

/// XML text and attribute escaping (spec/ooxml.md 1).
pub fn esc(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => o.push_str("&amp;"),
            '<' => o.push_str("&lt;"),
            '>' => o.push_str("&gt;"),
            '"' => o.push_str("&quot;"),
            _ => o.push(c),
        }
    }
    o
}

/// `ST_Xstring` escape of `_xHHHH_` then XML escape (spec/chart.md 8.3).
pub fn esc_x(s: &str) -> String {
    let b = s.as_bytes();
    let mut o = String::with_capacity(s.len());
    let mut i = 0;
    while i < s.len() {
        let hit = b[i] == b'_' && i + 7 <= b.len() && b[i + 1] == b'x' && b[i + 2..i + 6].iter().all(u8::is_ascii_hexdigit) && b[i + 6] == b'_';
        if hit {
            o.push_str("_x005F_");
            i += 1;
        } else {
            let c = s[i..].chars().next().unwrap();
            o.push(c);
            i += c.len_utf8();
        }
    }
    esc(&o)
}

fn xfrm(tag: &str, r: Rect) -> String {
    format!("<{tag}><a:off x=\"{}\" y=\"{}\"/><a:ext cx=\"{}\" cy=\"{}\"/></{tag}>", emu(r.x), emu(r.y), emu(r.w), emu(r.h))
}

fn fill(c: Hex) -> String {
    format!("<a:solidFill><a:srgbClr val=\"{}\"/></a:solidFill>", c.upper())
}

fn rels(list: &[(String, String, String)]) -> String {
    let mut s = format!("{HEAD}<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">");
    for (id, ty, target) in list {
        s.push_str(&format!("<Relationship Id=\"{id}\" Type=\"{ty}\" Target=\"{}\"/>", esc(target)));
    }
    s.push_str("</Relationships>");
    s
}

/// Paragraphs of a block (spec/ooxml.md 4.2).
pub fn paragraphs(b: &Block) -> String {
    let algn = match b.align {
        Align::Left => "l",
        Align::Center => "ctr",
        Align::Right => "r",
    };
    // paragraphs as (pieces of (run, text), run of the end mark)
    let mut paras: Vec<(Vec<(usize, String)>, usize)> = vec![(Vec::new(), 0)];
    for (ri, r) in b.runs.iter().enumerate() {
        for (k, piece) in r.text.split('\n').enumerate() {
            if k > 0 {
                paras.last_mut().unwrap().1 = ri;
                paras.push((Vec::new(), ri));
            }
            if !piece.is_empty() {
                paras.last_mut().unwrap().0.push((ri, piece.to_string()));
            }
        }
    }
    paras.last_mut().unwrap().1 = b.runs.len().saturating_sub(1);
    let rpr = |ri: usize| -> (String, String) {
        let r = &b.runs[ri];
        let attrs = format!("lang=\"ko-KR\" altLang=\"en-US\" sz=\"{}\" b=\"{}\" kern=\"0\" dirty=\"0\"", (b.size * 100.0).round() as i64, if r.weight == 700 { 1 } else { 0 });
        let f = esc(&b.font);
        let kids = format!("{}<a:latin typeface=\"{f}\"/><a:ea typeface=\"{f}\"/><a:cs typeface=\"{f}\"/>", fill(r.color));
        (attrs, kids)
    };
    let mut s = String::new();
    for (pieces, end) in paras {
        s.push_str(&format!(
            "<a:p><a:pPr algn=\"{algn}\"><a:lnSpc><a:spcPts val=\"{}\"/></a:lnSpc><a:spcBef><a:spcPts val=\"0\"/></a:spcBef><a:spcAft><a:spcPts val=\"0\"/></a:spcAft></a:pPr>",
            (b.line * 100.0).round() as i64
        ));
        for (ri, t) in pieces {
            let (a, k) = rpr(ri);
            s.push_str(&format!("<a:r><a:rPr {a}>{k}</a:rPr><a:t>{}</a:t></a:r>", esc(t.as_str())));
        }
        let (a, k) = rpr(end);
        s.push_str(&format!("<a:endParaRPr {a}>{k}</a:endParaRPr></a:p>"));
    }
    s
}

struct Media {
    /// normalized path → (k, ext)
    index: HashMap<PathBuf, (usize, &'static str)>,
    order: Vec<PathBuf>,
}

fn slide_xml(images: &Images, sl: &SlideLayout, media: &mut Media, chart_no: &mut usize, charts: &mut Vec<(usize, String, Vec<u8>)>) -> (String, String) {
    let mut rel = vec![("rId1".to_string(), format!("{REL}/slideLayout"), "../slideLayouts/slideLayout1.xml".to_string())];
    let bg = sl.node.background.unwrap_or(Hex([255, 255, 255]));
    let mut s = format!(
        "{HEAD}<p:sld xmlns:a=\"{NS_A}\" xmlns:r=\"{NS_R}\" xmlns:p=\"{NS_P}\"><p:cSld><p:bg><p:bgPr>{}<a:effectLst/></p:bgPr></p:bg><p:spTree><p:nvGrpSpPr><p:cNvPr id=\"1\" name=\"\"/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr><a:xfrm><a:off x=\"0\" y=\"0\"/><a:ext cx=\"0\" cy=\"0\"/><a:chOff x=\"0\" y=\"0\"/><a:chExt cx=\"0\" cy=\"0\"/></a:xfrm></p:grpSpPr>",
        fill(bg)
    );
    for (k, e) in sl.elems.iter().enumerate() {
        let cid = k + 2;
        let name = esc(&e.id);
        let f = e.frame;
        match &e.kind {
            Kind::Text { block, .. } => {
                s.push_str(&format!(
                    "<p:sp><p:nvSpPr><p:cNvPr id=\"{cid}\" name=\"{name}\"/><p:cNvSpPr txBox=\"1\"/><p:nvPr/></p:nvSpPr><p:spPr>{}<a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom><a:noFill/></p:spPr><p:txBody><a:bodyPr wrap=\"square\" lIns=\"0\" tIns=\"0\" rIns=\"0\" bIns=\"0\" rtlCol=\"0\" anchor=\"t\"><a:noAutofit/></a:bodyPr><a:lstStyle/>{}</p:txBody></p:sp>",
                    xfrm("a:xfrm", f),
                    paragraphs(block)
                ));
            }
            Kind::Box => {
                let n = e.node;
                let radius = n.radius.unwrap_or(0.0);
                let geom = if radius > 0.0 {
                    let m = f.w.min(f.h);
                    let adj = if m > 0.0 { 50000.min((radius as f64 / m as f64 * 100000.0).round() as i64) } else { 50000 };
                    format!("<a:prstGeom prst=\"roundRect\"><a:avLst><a:gd name=\"adj\" fmla=\"val {adj}\"/></a:avLst></a:prstGeom>")
                } else {
                    "<a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom>".to_string()
                };
                let fl = n.fill.map_or("<a:noFill/>".to_string(), fill);
                let ln = match n.border {
                    Some(b) => format!("<a:ln w=\"{}\">{}</a:ln>", emu(b.width), fill(b.color)),
                    None => "<a:ln><a:noFill/></a:ln>".to_string(),
                };
                s.push_str(&format!("<p:sp><p:nvSpPr><p:cNvPr id=\"{cid}\" name=\"{name}\"/><p:cNvSpPr/><p:nvPr/></p:nvSpPr><p:spPr>{}{geom}{fl}{ln}</p:spPr></p:sp>", xfrm("a:xfrm", f)));
            }
            Kind::Line { horizontal, stroke } => {
                let r = if *horizontal { Rect::new(f.x, f.y + f.h / 2.0, f.w, 0.0) } else { Rect::new(f.x + f.w / 2.0, f.y, 0.0, f.h) };
                s.push_str(&format!(
                    "<p:cxnSp><p:nvCxnSpPr><p:cNvPr id=\"{cid}\" name=\"{name}\"/><p:cNvCxnSpPr/><p:nvPr/></p:nvCxnSpPr><p:spPr>{}<a:prstGeom prst=\"line\"><a:avLst/></a:prstGeom><a:ln w=\"{}\" cap=\"flat\">{}</a:ln></p:spPr></p:cxnSp>",
                    xfrm("a:xfrm", r),
                    emu(stroke.width),
                    fill(stroke.color)
                ));
            }
            Kind::Image { path, rect, crop } => {
                let img = &images[path];
                let next = media.order.len() + 1;
                let (mk, ext) = *media.index.entry(path.clone()).or_insert_with(|| (next, img.format.ext()));
                if mk == next {
                    media.order.push(path.clone());
                }
                let rid = format!("rId{}", rel.len() + 1);
                rel.push((rid.clone(), format!("{REL}/image"), format!("../media/image{mk}.{ext}")));
                let descr = e.node.alt.as_ref().map_or(String::new(), |a| format!(" descr=\"{}\"", esc(a)));
                s.push_str(&format!(
                    "<p:pic><p:nvPicPr><p:cNvPr id=\"{cid}\" name=\"{name}\"{descr}/><p:cNvPicPr><a:picLocks noChangeAspect=\"1\"/></p:cNvPicPr><p:nvPr/></p:nvPicPr><p:blipFill><a:blip r:embed=\"{rid}\"/><a:srcRect l=\"{}\" t=\"{}\" r=\"{}\" b=\"{}\"/><a:stretch><a:fillRect/></a:stretch></p:blipFill><p:spPr>{}<a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom></p:spPr></p:pic>",
                    pct(crop[0]),
                    pct(crop[1]),
                    pct(crop[2]),
                    pct(crop[3]),
                    xfrm("a:xfrm", *rect)
                ));
            }
            Kind::Table { geom, .. } => {
                let hr = e.node.header_rows.unwrap_or(0);
                s.push_str(&format!(
                    "<p:graphicFrame><p:nvGraphicFramePr><p:cNvPr id=\"{cid}\" name=\"{name}\"/><p:cNvGraphicFramePr><a:graphicFrameLocks noGrp=\"1\"/></p:cNvGraphicFramePr><p:nvPr/></p:nvGraphicFramePr>{}<a:graphic><a:graphicData uri=\"http://schemas.openxmlformats.org/drawingml/2006/table\"><a:tbl><a:tblPr firstRow=\"{}\" bandRow=\"0\"><a:tableStyleId>{NO_STYLE}</a:tableStyleId></a:tblPr><a:tblGrid>",
                    xfrm("p:xfrm", f),
                    if hr > 0 { 1 } else { 0 }
                ));
                for w in &geom.col_w {
                    s.push_str(&format!("<a:gridCol w=\"{}\"/>", emu(*w)));
                }
                s.push_str("</a:tblGrid>");
                let bw = geom.border.width;
                let line = |tag: &str| {
                    if bw > 0.0 {
                        format!("<a:{tag} w=\"{}\" cap=\"flat\" cmpd=\"sng\" algn=\"ctr\">{}<a:prstDash val=\"solid\"/></a:{tag}>", emu(bw), fill(geom.border.color))
                    } else {
                        format!("<a:{tag} w=\"0\"><a:noFill/></a:{tag}>")
                    }
                };
                let lines: String = ["lnL", "lnR", "lnT", "lnB"].iter().map(|t| line(t)).collect();
                let [pt, pr, pb, pl] = geom.pad;
                for (r, h) in geom.row_h.iter().enumerate() {
                    s.push_str(&format!("<a:tr h=\"{}\">", emu(*h)));
                    for cell in &geom.cells[r] {
                        let fl = cell.fill.map_or("<a:noFill/>".to_string(), fill);
                        s.push_str(&format!(
                            "<a:tc><a:txBody><a:bodyPr/><a:lstStyle/>{}</a:txBody><a:tcPr marL=\"{}\" marR=\"{}\" marT=\"{}\" marB=\"{}\" anchor=\"t\">{lines}{fl}</a:tcPr></a:tc>",
                            paragraphs(&cell.block),
                            emu(pl),
                            emu(pr),
                            emu(pt),
                            emu(pb)
                        ));
                    }
                    s.push_str("</a:tr>");
                }
                s.push_str("</a:tbl></a:graphicData></a:graphic></p:graphicFrame>");
            }
            Kind::Chart { geom } => {
                *chart_no += 1;
                let m = *chart_no;
                let rid = format!("rId{}", rel.len() + 1);
                rel.push((rid.clone(), format!("{REL}/chart"), format!("../charts/chart{m}.xml")));
                let g = geom.as_ref().expect("charts of a valid deck have an axis");
                charts.push((m, chart_xml(e.node, g), xlsx(e.node)));
                s.push_str(&format!(
                    "<p:graphicFrame><p:nvGraphicFramePr><p:cNvPr id=\"{cid}\" name=\"{name}\"/><p:cNvGraphicFramePr/><p:nvPr/></p:nvGraphicFramePr>{}<a:graphic><a:graphicData uri=\"http://schemas.openxmlformats.org/drawingml/2006/chart\"><c:chart xmlns:c=\"{NS_C}\" r:id=\"{rid}\"/></a:graphicData></a:graphic></p:graphicFrame>",
                    xfrm("p:xfrm", f)
                ));
            }
        }
    }
    s.push_str("</p:spTree></p:cSld><p:clrMapOvr><a:masterClrMapping/></p:clrMapOvr></p:sld>");
    (s, rels(&rel))
}

fn col(i: usize) -> char {
    (b'B' + i as u8) as char
}

fn txpr(g: &Geometry, font: &str) -> String {
    let f = esc(font);
    format!(
        "<c:txPr><a:bodyPr/><a:lstStyle/><a:p><a:pPr><a:defRPr sz=\"{}\" b=\"0\" kern=\"0\">{}<a:latin typeface=\"{f}\"/><a:ea typeface=\"{f}\"/><a:cs typeface=\"{f}\"/></a:defRPr></a:pPr><a:endParaRPr lang=\"ko-KR\"/></a:p></c:txPr>",
        (g.s * 100.0).round() as i64,
        fill(g.label_color)
    )
}

/// `ppt/charts/chart{m}.xml` (spec/chart.md 8.1).
fn chart_xml(n: &crate::ir::Node, g: &Geometry) -> String {
    let font = g.values.first().map(|l| l.block.font.clone()).unwrap_or_default();
    let tx = txpr(g, &font);
    let fr = |v: f32| chart::fmt_frac(v as f64);
    let f = g.frame;
    let p = g.plot;
    let cats = n.categories.clone().unwrap_or_default();
    let series = n.series.clone().unwrap_or_default();
    let nc = cats.len();
    let mut s = format!(
        "{HEAD}<c:chartSpace xmlns:c=\"{NS_C}\" xmlns:a=\"{NS_A}\" xmlns:r=\"{NS_R}\"><c:date1904 val=\"0\"/><c:lang val=\"ko-KR\"/><c:roundedCorners val=\"0\"/><c:chart><c:autoTitleDeleted val=\"1\"/><c:plotArea><c:layout><c:manualLayout><c:layoutTarget val=\"inner\"/><c:xMode val=\"edge\"/><c:yMode val=\"edge\"/><c:x val=\"{}\"/><c:y val=\"{}\"/><c:w val=\"{}\"/><c:h val=\"{}\"/></c:manualLayout></c:layout>",
        fr((p.x - f.x) / f.w),
        fr((p.y - f.y) / f.h),
        fr(p.w / f.w),
        fr(p.h / f.h)
    );
    let ser_common = |i: usize, name: &str| {
        let c = col(i);
        format!("<c:idx val=\"{i}\"/><c:order val=\"{i}\"/><c:tx><c:strRef><c:f>Sheet1!${c}$1</c:f><c:strCache><c:ptCount val=\"1\"/><c:pt idx=\"0\"><c:v>{}</c:v></c:pt></c:strCache></c:strRef></c:tx>", esc_x(name))
    };
    let cat = || {
        let mut c = format!("<c:cat><c:strRef><c:f>Sheet1!$A$2:$A${}</c:f><c:strCache><c:ptCount val=\"{nc}\"/>", nc + 1);
        for (j, name) in cats.iter().enumerate() {
            c.push_str(&format!("<c:pt idx=\"{j}\"><c:v>{}</c:v></c:pt>", esc_x(name)));
        }
        c.push_str("</c:strCache></c:strRef></c:cat>");
        c
    };
    let val = |i: usize, values: &[f64]| {
        let c = col(i);
        let mut v = format!("<c:val><c:numRef><c:f>Sheet1!${c}$2:${c}${}</c:f><c:numCache><c:formatCode>General</c:formatCode><c:ptCount val=\"{nc}\"/>", nc + 1);
        for (j, x) in values.iter().enumerate() {
            v.push_str(&format!("<c:pt idx=\"{j}\"><c:v>{x}</c:v></c:pt>"));
        }
        v.push_str("</c:numCache></c:numRef></c:val>");
        v
    };
    if g.bar {
        s.push_str("<c:barChart><c:barDir val=\"col\"/><c:grouping val=\"clustered\"/><c:varyColors val=\"0\"/>");
        for (i, se) in series.iter().enumerate() {
            let color = chart::series_color(n, i).upper();
            s.push_str(&format!(
                "<c:ser>{}<c:spPr><a:solidFill><a:srgbClr val=\"{color}\"/></a:solidFill><a:ln><a:noFill/></a:ln></c:spPr><c:invertIfNegative val=\"0\"/>{}{}</c:ser>",
                ser_common(i, &se.name),
                cat(),
                val(i, &se.values)
            ));
        }
        s.push_str(&format!("<c:gapWidth val=\"{}\"/><c:overlap val=\"0\"/><c:axId val=\"111\"/><c:axId val=\"222\"/></c:barChart>", n.gap_width.unwrap_or(80)));
    } else {
        s.push_str("<c:lineChart><c:grouping val=\"standard\"/><c:varyColors val=\"0\"/>");
        for (i, se) in series.iter().enumerate() {
            let color = chart::series_color(n, i).upper();
            s.push_str(&format!(
                "<c:ser>{}<c:spPr><a:ln w=\"{}\" cap=\"rnd\"><a:solidFill><a:srgbClr val=\"{color}\"/></a:solidFill><a:round/></a:ln></c:spPr><c:marker><c:symbol val=\"none\"/></c:marker>{}{}<c:smooth val=\"0\"/></c:ser>",
                ser_common(i, &se.name),
                emu(g.line_width),
                cat(),
                val(i, &se.values)
            ));
        }
        s.push_str("<c:marker val=\"1\"/><c:axId val=\"111\"/><c:axId val=\"222\"/></c:lineChart>");
    }
    s.push_str(&format!(
        "<c:catAx><c:axId val=\"111\"/><c:scaling><c:orientation val=\"minMax\"/></c:scaling><c:delete val=\"0\"/><c:axPos val=\"b\"/><c:numFmt formatCode=\"General\" sourceLinked=\"1\"/><c:majorTickMark val=\"none\"/><c:minorTickMark val=\"none\"/><c:tickLblPos val=\"nextTo\"/><c:spPr><a:ln w=\"9525\"><a:solidFill><a:srgbClr val=\"9CA3AF\"/></a:solidFill></a:ln></c:spPr>{tx}<c:crossAx val=\"222\"/><c:crosses val=\"autoZero\"/><c:auto val=\"1\"/><c:lblAlgn val=\"ctr\"/><c:lblOffset val=\"100\"/><c:noMultiLvlLbl val=\"0\"/></c:catAx>"
    ));
    s.push_str(&format!(
        "<c:valAx><c:axId val=\"222\"/><c:scaling><c:orientation val=\"minMax\"/><c:max val=\"{}\"/><c:min val=\"{}\"/></c:scaling><c:delete val=\"0\"/><c:axPos val=\"l\"/><c:majorGridlines><c:spPr><a:ln w=\"9525\"><a:solidFill><a:srgbClr val=\"E5E7EB\"/></a:solidFill></a:ln></c:spPr></c:majorGridlines><c:numFmt formatCode=\"General\" sourceLinked=\"0\"/><c:majorTickMark val=\"none\"/><c:minorTickMark val=\"none\"/><c:tickLblPos val=\"nextTo\"/><c:spPr><a:ln><a:noFill/></a:ln></c:spPr>{tx}<c:crossAx val=\"111\"/><c:crosses val=\"autoZero\"/><c:crossBetween val=\"between\"/><c:majorUnit val=\"{}\"/></c:valAx>",
        chart::fmt_q(g.axis.max),
        chart::fmt_q(g.axis.min),
        chart::fmt_q(g.axis.unit)
    ));
    s.push_str("<c:spPr><a:noFill/><a:ln><a:noFill/></a:ln></c:spPr></c:plotArea>");
    if let Some(lb) = g.legend_box {
        let pos = if g.legend == Legend::Right { "r" } else { "b" };
        s.push_str(&format!(
            "<c:legend><c:legendPos val=\"{pos}\"/><c:layout><c:manualLayout><c:xMode val=\"edge\"/><c:yMode val=\"edge\"/><c:x val=\"{}\"/><c:y val=\"{}\"/><c:w val=\"{}\"/><c:h val=\"{}\"/></c:manualLayout></c:layout><c:overlay val=\"0\"/>{tx}</c:legend>",
            fr((lb.x - f.x) / f.w),
            fr((lb.y - f.y) / f.h),
            fr(lb.w / f.w),
            fr(lb.h / f.h)
        ));
    }
    s.push_str(&format!("<c:plotVisOnly val=\"1\"/><c:dispBlanksAs val=\"gap\"/></c:chart><c:spPr><a:noFill/><a:ln><a:noFill/></a:ln></c:spPr>{tx}<c:externalData r:id=\"rId1\"><c:autoUpdate val=\"0\"/></c:externalData></c:chartSpace>"));
    s
}

fn zip_opts() -> zip::write::SimpleFileOptions {
    zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated).last_modified_time(zip::DateTime::default())
}

fn zip_all(parts: &[(String, Vec<u8>)]) -> Vec<u8> {
    let mut buf = std::io::Cursor::new(Vec::new());
    {
        let mut z = zip::ZipWriter::new(&mut buf);
        for (name, data) in parts {
            z.start_file(name.as_str(), zip_opts()).expect("zip entry");
            z.write_all(data).expect("zip write");
        }
        z.finish().expect("zip finish");
    }
    buf.into_inner()
}

/// The embedded workbook of a chart (spec/chart.md 8.3).
fn xlsx(n: &crate::ir::Node) -> Vec<u8> {
    let cats = n.categories.clone().unwrap_or_default();
    let series = n.series.clone().unwrap_or_default();
    let mut sheet = format!("{HEAD}<worksheet xmlns=\"http://schemas.openxmlformats.org/spreadsheetml/2006/main\"><sheetData><row r=\"1\">");
    for (i, se) in series.iter().enumerate() {
        sheet.push_str(&format!("<c r=\"{}1\" t=\"inlineStr\"><is><t xml:space=\"preserve\">{}</t></is></c>", col(i), esc_x(&se.name)));
    }
    sheet.push_str("</row>");
    for (j, c) in cats.iter().enumerate() {
        let r = j + 2;
        sheet.push_str(&format!("<row r=\"{r}\"><c r=\"A{r}\" t=\"inlineStr\"><is><t xml:space=\"preserve\">{}</t></is></c>", esc_x(c)));
        for (i, se) in series.iter().enumerate() {
            sheet.push_str(&format!("<c r=\"{}{r}\"><v>{}</v></c>", col(i), se.values[j]));
        }
        sheet.push_str("</row>");
    }
    sheet.push_str("</sheetData></worksheet>");
    zip_all(&[
        ("[Content_Types].xml".into(), FIXED_XLSX_TYPES.to_vec()),
        ("_rels/.rels".into(), FIXED_XLSX_RELS.to_vec()),
        ("xl/workbook.xml".into(), FIXED_XLSX_WORKBOOK.to_vec()),
        ("xl/_rels/workbook.xml.rels".into(), FIXED_XLSX_WORKBOOK_RELS.to_vec()),
        ("xl/worksheets/sheet1.xml".into(), sheet.into_bytes()),
        ("xl/styles.xml".into(), FIXED_XLSX_STYLES.to_vec()),
    ])
}

/// The whole `.pptx` as bytes.
pub fn build(deck: &Deck, images: &Images, slides: &[SlideLayout]) -> Vec<u8> {
    let size = crate::ir::slide_size(deck);
    let ns = slides.len();
    let mut media = Media { index: HashMap::new(), order: Vec::new() };
    let mut chart_no = 0usize;
    let mut charts = Vec::new();
    let mut slide_parts = Vec::new();
    for sl in slides {
        slide_parts.push(slide_xml(images, sl, &mut media, &mut chart_no, &mut charts));
    }
    let mut parts: Vec<(String, Vec<u8>)> = Vec::new();
    // 3.1 content types
    let mut ct = format!(
        "{HEAD}<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\"><Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/><Default Extension=\"xml\" ContentType=\"application/xml\"/><Default Extension=\"png\" ContentType=\"image/png\"/><Default Extension=\"jpg\" ContentType=\"image/jpeg\"/><Default Extension=\"xlsx\" ContentType=\"application/vnd.openxmlformats-officedocument.spreadsheetml.sheet\"/>"
    );
    for (part, ty) in [
        ("/ppt/presentation.xml", format!("{PML}.presentation.main+xml")),
        ("/ppt/slideMasters/slideMaster1.xml", format!("{PML}.slideMaster+xml")),
        ("/ppt/slideLayouts/slideLayout1.xml", format!("{PML}.slideLayout+xml")),
        ("/ppt/theme/theme1.xml", "application/vnd.openxmlformats-officedocument.theme+xml".into()),
        ("/ppt/presProps.xml", format!("{PML}.presProps+xml")),
        ("/ppt/viewProps.xml", format!("{PML}.viewProps+xml")),
        ("/ppt/tableStyles.xml", format!("{PML}.tableStyles+xml")),
        ("/docProps/core.xml", "application/vnd.openxmlformats-package.core-properties+xml".into()),
        ("/docProps/app.xml", "application/vnd.openxmlformats-officedocument.extended-properties+xml".into()),
    ] {
        ct.push_str(&format!("<Override PartName=\"{part}\" ContentType=\"{ty}\"/>"));
    }
    for i in 1..=ns {
        ct.push_str(&format!("<Override PartName=\"/ppt/slides/slide{i}.xml\" ContentType=\"{PML}.slide+xml\"/>"));
    }
    for m in 1..=chart_no {
        ct.push_str(&format!("<Override PartName=\"/ppt/charts/chart{m}.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.drawingml.chart+xml\"/>"));
    }
    ct.push_str("</Types>");
    parts.push(("[Content_Types].xml".into(), ct.into_bytes()));
    parts.push((
        "_rels/.rels".into(),
        rels(&[
            ("rId1".into(), format!("{REL}/officeDocument"), "ppt/presentation.xml".into()),
            ("rId2".into(), "http://schemas.openxmlformats.org/package/2006/relationships/metadata/core-properties".into(), "docProps/core.xml".into()),
            ("rId3".into(), format!("{REL}/extended-properties"), "docProps/app.xml".into()),
        ])
        .into_bytes(),
    ));
    parts.push((
        "docProps/core.xml".into(),
        format!("{HEAD}<cp:coreProperties xmlns:cp=\"http://schemas.openxmlformats.org/package/2006/metadata/core-properties\" xmlns:dc=\"http://purl.org/dc/elements/1.1/\" xmlns:dcterms=\"http://purl.org/dc/terms/\" xmlns:xsi=\"http://www.w3.org/2001/XMLSchema-instance\"><dc:creator>deckc</dc:creator></cp:coreProperties>").into_bytes(),
    ));
    parts.push((
        "docProps/app.xml".into(),
        format!("{HEAD}<Properties xmlns=\"http://schemas.openxmlformats.org/officeDocument/2006/extended-properties\"><Application>deckc</Application><Slides>{ns}</Slides></Properties>").into_bytes(),
    ));
    let mut pres = format!(
        "{HEAD}<p:presentation xmlns:a=\"{NS_A}\" xmlns:r=\"{NS_R}\" xmlns:p=\"{NS_P}\" saveSubsetFonts=\"1\"><p:sldMasterIdLst><p:sldMasterId id=\"2147483648\" r:id=\"rId1\"/></p:sldMasterIdLst><p:sldIdLst>"
    );
    for i in 1..=ns {
        pres.push_str(&format!("<p:sldId id=\"{}\" r:id=\"rId{}\"/>", 255 + i, 10 + i));
    }
    pres.push_str(&format!(
        "</p:sldIdLst><p:sldSz cx=\"{}\" cy=\"{}\"/><p:notesSz cx=\"6858000\" cy=\"9144000\"/><p:defaultTextStyle><a:defPPr><a:defRPr lang=\"ko-KR\"/></a:defPPr></p:defaultTextStyle></p:presentation>",
        emu(size.width),
        emu(size.height)
    ));
    parts.push(("ppt/presentation.xml".into(), pres.into_bytes()));
    let mut prels = vec![
        ("rId1".to_string(), format!("{REL}/slideMaster"), "slideMasters/slideMaster1.xml".to_string()),
        ("rId2".into(), format!("{REL}/theme"), "theme/theme1.xml".into()),
        ("rId3".into(), format!("{REL}/presProps"), "presProps.xml".into()),
        ("rId4".into(), format!("{REL}/viewProps"), "viewProps.xml".into()),
        ("rId5".into(), format!("{REL}/tableStyles"), "tableStyles.xml".into()),
    ];
    for i in 1..=ns {
        prels.push((format!("rId{}", 10 + i), format!("{REL}/slide"), format!("slides/slide{i}.xml")));
    }
    parts.push(("ppt/_rels/presentation.xml.rels".into(), rels(&prels).into_bytes()));
    parts.push(("ppt/presProps.xml".into(), FIXED_PRES_PROPS.to_vec()));
    parts.push(("ppt/viewProps.xml".into(), FIXED_VIEW_PROPS.to_vec()));
    parts.push(("ppt/tableStyles.xml".into(), format!("{HEAD}<a:tblStyleLst xmlns:a=\"{NS_A}\" def=\"{NO_STYLE}\"/>").into_bytes()));
    let theme_font = deck.fonts.first().map(|f| esc(&f.family)).unwrap_or_default();
    parts.push(("ppt/theme/theme1.xml".into(), FIXED_THEME.replace("{THEME_FONT}", &theme_font).into_bytes()));
    parts.push(("ppt/slideMasters/slideMaster1.xml".into(), FIXED_MASTER.to_vec()));
    parts.push(("ppt/slideMasters/_rels/slideMaster1.xml.rels".into(), FIXED_MASTER_RELS.to_vec()));
    parts.push(("ppt/slideLayouts/slideLayout1.xml".into(), FIXED_LAYOUT.to_vec()));
    parts.push(("ppt/slideLayouts/_rels/slideLayout1.xml.rels".into(), FIXED_LAYOUT_RELS.to_vec()));
    for (i, (xml, r)) in slide_parts.into_iter().enumerate() {
        parts.push((format!("ppt/slides/slide{}.xml", i + 1), xml.into_bytes()));
        parts.push((format!("ppt/slides/_rels/slide{}.xml.rels", i + 1), r.into_bytes()));
    }
    for (k, path) in media.order.iter().enumerate() {
        let img = &images[path];
        parts.push((format!("ppt/media/image{}.{}", k + 1, img.format.ext()), img.bytes.clone()));
    }
    for (m, xml, wb) in charts {
        parts.push((format!("ppt/charts/chart{m}.xml"), xml.into_bytes()));
        parts.push((
            format!("ppt/charts/_rels/chart{m}.xml.rels"),
            rels(&[("rId1".into(), format!("{REL}/package"), format!("../embeddings/Microsoft_Excel_Worksheet{m}.xlsx"))]).into_bytes(),
        ));
        parts.push((format!("ppt/embeddings/Microsoft_Excel_Worksheet{m}.xlsx"), wb));
    }
    zip_all(&parts)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn emu_rounding() {
        assert_eq!(emu(1.0), 12700);
        assert_eq!(emu(0.5), 6350);
        // 0.125 pt and 0.375 pt are exact in f32 and give x.5 EMU: rounded away from zero
        assert_eq!(emu(0.125), 1588);
        assert_eq!(emu(0.375), 4763);
        assert_eq!(emu(-0.125), -1588);
        // just under and over the .5 boundary
        assert_eq!(emu(0.124_99), 1587);
        assert_eq!(emu(0.125_01), 1588);
    }

    #[test]
    fn xstring_escape() {
        assert_eq!(esc_x("_x0041_"), "_x005F_x0041_");
        assert_eq!(esc_x("a_x12_b"), "a_x12_b");
        assert_eq!(esc_x("<&>\""), "&lt;&amp;&gt;&quot;");
        assert_eq!(esc_x(" 공백 "), " 공백 ");
    }
}
