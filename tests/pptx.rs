//! `.pptx` structure, schema validation, native objects and chart data (spec/tests.md 5).

mod common;

use common::*;
use serde_json::Value;
use std::collections::{BTreeMap, HashMap};
use std::io::Read;
use std::path::Path;
use std::process::Command;

const REL: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const PML: &str = "application/vnd.openxmlformats-officedocument.presentationml";
const NS_P: &str = "http://schemas.openxmlformats.org/presentationml/2006/main";
const NS_A: &str = "http://schemas.openxmlformats.org/drawingml/2006/main";
const NS_C: &str = "http://schemas.openxmlformats.org/drawingml/2006/chart";
const NS_PR: &str = "http://schemas.openxmlformats.org/package/2006/relationships";
const NS_S: &str = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";

/// Zip entries in archive order.
fn unzip(bytes: &[u8]) -> Vec<(String, Vec<u8>)> {
    let mut z = zip::ZipArchive::new(std::io::Cursor::new(bytes)).unwrap();
    (0..z.len())
        .map(|i| {
            let mut f = z.by_index(i).unwrap();
            let mut b = Vec::new();
            f.read_to_end(&mut b).unwrap();
            (f.name().unwrap().to_string(), b)
        })
        .collect()
}

/// A drawn element computed from the deck JSON (layout.md 4: depth-first pre-order; a box
/// is drawn only with a fill or border).
struct Drawn {
    id: String,
    kind: String,
    node: Value,
}

fn drawn(slide: &Value, n: usize) -> Vec<Drawn> {
    fn walk(v: &Value, path: &mut Vec<usize>, n: usize, out: &mut Vec<Drawn>) {
        for (i, c) in v["children"].as_array().into_iter().flatten().enumerate() {
            path.push(i);
            let kind = c["type"].as_str().unwrap().to_string();
            let is_drawn = kind != "box" || c.get("fill").is_some() || c.get("border").is_some();
            if is_drawn {
                let id = c["id"].as_str().map(str::to_string).unwrap_or_else(|| format!("s{n}/{}", path.iter().map(|x| x.to_string()).collect::<Vec<_>>().join("/")));
                out.push(Drawn { id, kind, node: c.clone() });
            }
            walk(c, path, n, out);
            path.pop();
        }
    }
    let mut out = Vec::new();
    walk(slide, &mut vec![], n, &mut out);
    out
}

/// Text of a text node or table cell as paragraphs of run pieces (ooxml.md 4.2).
fn paragraphs_of(v: &Value) -> Vec<String> {
    let full: String = match v {
        Value::String(s) => s.clone(),
        _ => match v.get("text") {
            Some(t) => t.as_str().unwrap().to_string(),
            None => v["runs"].as_array().unwrap().iter().map(|r| r["text"].as_str().unwrap()).collect(),
        },
    };
    full.split('\n').map(str::to_string).collect()
}

fn xml_paragraphs(parent: roxmltree::Node) -> Vec<String> {
    parent
        .children()
        .filter(|c| c.has_tag_name((NS_A, "p")))
        .map(|p| p.descendants().filter(|t| t.has_tag_name((NS_A, "t"))).map(|t| t.text().unwrap_or("")).collect())
        .collect()
}

/// Undo the ST_Xstring escape `_xHHHH_` (what Excel shows).
fn unescape_x(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = String::new();
    let mut i = 0;
    while i < s.len() {
        if b[i] == b'_' && i + 7 <= b.len() && b[i + 1] == b'x' && b[i + 2..i + 6].iter().all(u8::is_ascii_hexdigit) && b[i + 6] == b'_' {
            let code = u32::from_str_radix(&s[i + 2..i + 6], 16).unwrap();
            out.push(char::from_u32(code).unwrap());
            i += 7;
        } else {
            let c = s[i..].chars().next().unwrap();
            out.push(c);
            i += c.len_utf8();
        }
    }
    out
}

struct Built {
    deck: Value,
    parts: Vec<(String, Vec<u8>)>,
    map: HashMap<String, Vec<u8>>,
}

impl Built {
    fn xml(&self, name: &str) -> String {
        String::from_utf8(self.map.get(name).unwrap_or_else(|| panic!("no part {name}")).clone()).unwrap()
    }
}

fn build(fixture: &str) -> Built {
    let w = Work::new();
    let deck = w.deck(fixture);
    let o = w.run(&["build", &deck, "--out", "out.pptx"]);
    assert_eq!(o.status.code(), Some(0), "{}", String::from_utf8_lossy(&o.stderr));
    let bytes = std::fs::read(w.dir().join("out.pptx")).unwrap();
    let parts = unzip(&bytes);
    let map = parts.iter().cloned().collect();
    Built { deck: read_json(&root().join("tests/fixtures").join(fixture)), parts, map }
}

/// Media and chart numbering of a deck: images by first use of their path, charts in order.
fn media_and_charts(deck: &Value) -> (Vec<(String, String)>, usize) {
    let mut media: Vec<(String, String)> = Vec::new();
    let mut charts = 0;
    for (i, s) in deck["slides"].as_array().unwrap().iter().enumerate() {
        for d in drawn(s, i + 1) {
            if d.kind == "image" {
                let src = d.node["src"].as_str().unwrap().to_string();
                if !media.iter().any(|m| m.0 == src) {
                    let ext = if src.to_lowercase().ends_with(".png") { "png" } else { "jpg" };
                    media.push((src, ext.to_string()));
                }
            }
            if d.kind == "chart" {
                charts += 1;
            }
        }
    }
    (media, charts)
}

fn expected_names(deck: &Value) -> Vec<String> {
    let ns = deck["slides"].as_array().unwrap().len();
    let (media, charts) = media_and_charts(deck);
    let mut v: Vec<String> = [
        "[Content_Types].xml",
        "_rels/.rels",
        "docProps/core.xml",
        "docProps/app.xml",
        "ppt/presentation.xml",
        "ppt/_rels/presentation.xml.rels",
        "ppt/presProps.xml",
        "ppt/viewProps.xml",
        "ppt/tableStyles.xml",
        "ppt/theme/theme1.xml",
        "ppt/slideMasters/slideMaster1.xml",
        "ppt/slideMasters/_rels/slideMaster1.xml.rels",
        "ppt/slideLayouts/slideLayout1.xml",
        "ppt/slideLayouts/_rels/slideLayout1.xml.rels",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    for i in 1..=ns {
        v.push(format!("ppt/slides/slide{i}.xml"));
        v.push(format!("ppt/slides/_rels/slide{i}.xml.rels"));
    }
    for (k, (_, ext)) in media.iter().enumerate() {
        v.push(format!("ppt/media/image{}.{ext}", k + 1));
    }
    for m in 1..=charts {
        v.push(format!("ppt/charts/chart{m}.xml"));
        v.push(format!("ppt/charts/_rels/chart{m}.xml.rels"));
        v.push(format!("ppt/embeddings/Microsoft_Excel_Worksheet{m}.xlsx"));
    }
    v
}

/// (source part, Id, Type, Target) of every relationship (ooxml.md 3–4, chart.md 8.2).
fn expected_rels(deck: &Value) -> Vec<(String, String, String, String)> {
    let mut v: Vec<(String, String, String, String)> = Vec::new();
    let mut add = |src: &str, id: &str, ty: String, target: String| v.push((src.into(), id.into(), ty, target));
    add("_rels/.rels", "rId1", format!("{REL}/officeDocument"), "ppt/presentation.xml".into());
    add("_rels/.rels", "rId2", "http://schemas.openxmlformats.org/package/2006/relationships/metadata/core-properties".into(), "docProps/core.xml".into());
    add("_rels/.rels", "rId3", format!("{REL}/extended-properties"), "docProps/app.xml".into());
    let p = "ppt/_rels/presentation.xml.rels";
    add(p, "rId1", format!("{REL}/slideMaster"), "slideMasters/slideMaster1.xml".into());
    add(p, "rId2", format!("{REL}/theme"), "theme/theme1.xml".into());
    add(p, "rId3", format!("{REL}/presProps"), "presProps.xml".into());
    add(p, "rId4", format!("{REL}/viewProps"), "viewProps.xml".into());
    add(p, "rId5", format!("{REL}/tableStyles"), "tableStyles.xml".into());
    let slides = deck["slides"].as_array().unwrap();
    for i in 1..=slides.len() {
        add(p, &format!("rId{}", 10 + i), format!("{REL}/slide"), format!("slides/slide{i}.xml"));
    }
    add("ppt/slideMasters/_rels/slideMaster1.xml.rels", "rId1", format!("{REL}/slideLayout"), "../slideLayouts/slideLayout1.xml".into());
    add("ppt/slideMasters/_rels/slideMaster1.xml.rels", "rId2", format!("{REL}/theme"), "../theme/theme1.xml".into());
    add("ppt/slideLayouts/_rels/slideLayout1.xml.rels", "rId1", format!("{REL}/slideMaster"), "../slideMasters/slideMaster1.xml".into());
    let (media, _) = media_and_charts(deck);
    let mut m = 0;
    for (i, s) in slides.iter().enumerate() {
        let src = format!("ppt/slides/_rels/slide{}.xml.rels", i + 1);
        add(&src, "rId1", format!("{REL}/slideLayout"), "../slideLayouts/slideLayout1.xml".into());
        let mut r = 1;
        for d in drawn(s, i + 1) {
            if d.kind == "image" {
                r += 1;
                let k = media.iter().position(|x| x.0 == d.node["src"].as_str().unwrap()).unwrap();
                add(&src, &format!("rId{r}"), format!("{REL}/image"), format!("../media/image{}.{}", k + 1, media[k].1));
            } else if d.kind == "chart" {
                r += 1;
                m += 1;
                add(&src, &format!("rId{r}"), format!("{REL}/chart"), format!("../charts/chart{m}.xml"));
            }
        }
    }
    for k in 1..=m {
        add(&format!("ppt/charts/_rels/chart{k}.xml.rels"), "rId1", format!("{REL}/package"), format!("../embeddings/Microsoft_Excel_Worksheet{k}.xlsx"));
    }
    v
}

fn actual_rels(parts: &[(String, Vec<u8>)]) -> Vec<(String, String, String, String)> {
    let mut v = Vec::new();
    for (name, data) in parts.iter().filter(|p| p.0.ends_with(".rels")) {
        let text = std::str::from_utf8(data).unwrap();
        let doc = roxmltree::Document::parse(text).unwrap();
        for r in doc.root_element().children().filter(|c| c.has_tag_name((NS_PR, "Relationship"))) {
            assert!(r.attribute("TargetMode").is_none(), "{name}: TargetMode");
            v.push((name.clone(), r.attribute("Id").unwrap().into(), r.attribute("Type").unwrap().into(), r.attribute("Target").unwrap().into()));
        }
    }
    v
}

/// Resolve a relationship target against its source part (OPC part name rules).
fn resolve(rels_part: &str, target: &str) -> String {
    let dir = Path::new(rels_part).parent().unwrap().parent().unwrap_or(Path::new(""));
    let mut out: Vec<String> = dir.components().map(|c| c.as_os_str().to_string_lossy().to_string()).collect();
    for seg in target.split('/') {
        match seg {
            ".." => {
                out.pop();
            }
            "." | "" => {}
            s => out.push(s.to_string()),
        }
    }
    out.join("/")
}

fn check_package(b: &Built) {
    let names: Vec<String> = b.parts.iter().map(|p| p.0.clone()).collect();
    assert_eq!(names, expected_names(&b.deck), "zip entry names and order");
    // every XML part parses
    for (name, data) in &b.parts {
        if name.ends_with(".xml") || name.ends_with(".rels") {
            let text = std::str::from_utf8(data).unwrap_or_else(|_| panic!("{name}: not UTF-8"));
            roxmltree::Document::parse(text).unwrap_or_else(|e| panic!("{name}: {e}"));
        }
    }
    // content types
    let ct = b.xml("[Content_Types].xml");
    let doc = roxmltree::Document::parse(&ct).unwrap();
    let mut defaults = Vec::new();
    let mut overrides = Vec::new();
    for c in doc.root_element().children().filter(|c| c.is_element()) {
        match c.tag_name().name() {
            "Default" => defaults.push((c.attribute("Extension").unwrap().to_string(), c.attribute("ContentType").unwrap().to_string())),
            "Override" => overrides.push((c.attribute("PartName").unwrap().to_string(), c.attribute("ContentType").unwrap().to_string())),
            other => panic!("unexpected {other}"),
        }
    }
    let d = |e: &str, t: &str| (e.to_string(), t.to_string());
    assert_eq!(
        defaults,
        vec![
            d("rels", "application/vnd.openxmlformats-package.relationships+xml"),
            d("xml", "application/xml"),
            d("png", "image/png"),
            d("jpg", "image/jpeg"),
            d("xlsx", "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet"),
        ]
    );
    let mut want = vec![
        d("/ppt/presentation.xml", &format!("{PML}.presentation.main+xml")),
        d("/ppt/slideMasters/slideMaster1.xml", &format!("{PML}.slideMaster+xml")),
        d("/ppt/slideLayouts/slideLayout1.xml", &format!("{PML}.slideLayout+xml")),
        d("/ppt/theme/theme1.xml", "application/vnd.openxmlformats-officedocument.theme+xml"),
        d("/ppt/presProps.xml", &format!("{PML}.presProps+xml")),
        d("/ppt/viewProps.xml", &format!("{PML}.viewProps+xml")),
        d("/ppt/tableStyles.xml", &format!("{PML}.tableStyles+xml")),
        d("/docProps/core.xml", "application/vnd.openxmlformats-package.core-properties+xml"),
        d("/docProps/app.xml", "application/vnd.openxmlformats-officedocument.extended-properties+xml"),
    ];
    let ns = b.deck["slides"].as_array().unwrap().len();
    for i in 1..=ns {
        want.push(d(&format!("/ppt/slides/slide{i}.xml"), &format!("{PML}.slide+xml")));
    }
    let (_, charts) = media_and_charts(&b.deck);
    for m in 1..=charts {
        want.push(d(&format!("/ppt/charts/chart{m}.xml"), "application/vnd.openxmlformats-officedocument.drawingml.chart+xml"));
    }
    assert_eq!(overrides, want);
    // every part has a content type
    for n in &names {
        if n == "[Content_Types].xml" {
            continue;
        }
        let ext = n.rsplit('.').next().unwrap();
        let has = overrides.iter().any(|o| o.0 == format!("/{n}")) || defaults.iter().any(|x| x.0 == ext);
        assert!(has, "{n}: no content type");
    }
    // relationships
    let got = actual_rels(&b.parts);
    let mut want = expected_rels(&b.deck);
    let mut got_sorted = got.clone();
    got_sorted.sort();
    want.sort();
    assert_eq!(got_sorted, want, "relationships");
    for (src, id, _, target) in &got {
        let part = resolve(src, target);
        assert!(b.map.contains_key(&part), "{src} {id}: target {part} is not in the package");
    }
}

/// XSD validation of every XML part with `xmllint` (spec/tests.md 5). The table says which
/// schema each part uses; a part not in the table fails the test.
fn xsd_for(part: &str) -> Option<&'static str> {
    let n = part;
    Some(if n == "[Content_Types].xml" {
        "opc/opc-contentTypes.xsd"
    } else if n.ends_with(".rels") {
        "opc/opc-relationships.xsd"
    } else if n == "docProps/core.xml" {
        "opc/opc-coreProperties.xsd"
    } else if n == "docProps/app.xml" {
        "transitional/shared-documentPropertiesExtended.xsd"
    } else if n == "ppt/presentation.xml" || n == "ppt/presProps.xml" || n == "ppt/viewProps.xml" || n.starts_with("ppt/slides/slide") || n.starts_with("ppt/slideMasters/slideMaster") || n.starts_with("ppt/slideLayouts/slideLayout") {
        "transitional/pml.xsd"
    } else if n == "ppt/theme/theme1.xml" || n == "ppt/tableStyles.xml" {
        "transitional/dml-main.xsd"
    } else if n.starts_with("ppt/charts/chart") {
        "transitional/dml-chart.xsd"
    } else if n == "xl/workbook.xml" || n == "xl/styles.xml" || n == "xl/worksheets/sheet1.xml" {
        "transitional/sml.xsd"
    } else {
        return None;
    })
}

fn is_binary(part: &str) -> bool {
    part.starts_with("ppt/media/") || part.starts_with("ppt/embeddings/")
}

/// The one XSD error the spec itself prescribes: chart.md 8.3 writes `xml:space="preserve"` on every
/// `<t>` of `sheet1.xml` (Excel keeps leading and trailing spaces only with it), and the Transitional
/// sml.xsd does not declare that attribute on the simple-typed `<t>`. The sheet is validated as written;
/// each of its xmllint errors must be exactly that one, on a `<t>`, and there must be one per `<t>`.
/// Older libxml2 (Ubuntu 24.04) prints the message without the leading `element t: `.
const T_SPACE: &str = "Schemas validity error : Element '{http://schemas.openxmlformats.org/spreadsheetml/2006/main}t', attribute '{http://www.w3.org/XML/1998/namespace}space': The attribute '{http://www.w3.org/XML/1998/namespace}space' is not allowed.";

fn validate(dir: &Path, parts: &[(String, Vec<u8>)]) {
    let xsd = root().join("tests/ecma376");
    let mut by: BTreeMap<&str, Vec<String>> = BTreeMap::new();
    let mut sheets: Vec<(String, usize)> = Vec::new();
    for (i, (name, data)) in parts.iter().enumerate() {
        if is_binary(name) {
            continue;
        }
        let schema = xsd_for(name).unwrap_or_else(|| panic!("no schema for part {name}"));
        let text = String::from_utf8(data.clone()).unwrap();
        let f = dir.join(format!("{i}-{}", name.replace('/', "_")));
        std::fs::write(&f, &text).unwrap();
        let f = f.to_string_lossy().to_string();
        if name == "xl/worksheets/sheet1.xml" {
            let doc = roxmltree::Document::parse(&text).unwrap();
            let ts = doc.descendants().filter(|n| n.has_tag_name((NS_S, "t"))).count();
            sheets.push((f, ts));
        } else {
            by.entry(schema).or_default().push(f);
        }
    }
    let xmllint = |schema: &str, files: &[String]| {
        Command::new("xmllint").env("XML_CATALOG_FILES", xsd.join("catalog.xml")).args(["--nonet", "--noout", "--schema"]).arg(xsd.join(schema)).args(files).output().expect("xmllint")
    };
    for (schema, files) in by {
        let o = xmllint(schema, &files);
        assert!(o.status.success(), "{schema}:\n{}", String::from_utf8_lossy(&o.stderr));
    }
    for (f, ts) in sheets {
        let o = xmllint("transitional/sml.xsd", std::slice::from_ref(&f));
        let err = String::from_utf8_lossy(&o.stderr);
        let errors: Vec<&str> = err.lines().filter(|l| *l != format!("{f} fails to validate")).collect();
        assert_eq!(errors.len(), ts, "one xml:space error per <t> in {f}:\n{err}");
        for e in errors {
            let (_, msg) = e.split_once(".xml:").and_then(|(_, r)| r.split_once(": ")).unwrap_or_else(|| panic!("{e}"));
            let msg = msg.strip_prefix("element t: ").unwrap_or(msg);
            assert_eq!(msg, T_SPACE, "an XSD error other than the prescribed xml:space in {f}:\n{err}");
        }
    }
}

fn check_xsd(b: &Built) {
    let t = tempfile::tempdir().unwrap();
    validate(t.path(), &b.parts);
    for (name, data) in &b.parts {
        if name.ends_with(".xlsx") {
            let inner = unzip(data);
            let names: Vec<&str> = inner.iter().map(|p| p.0.as_str()).collect();
            assert_eq!(names, ["[Content_Types].xml", "_rels/.rels", "xl/workbook.xml", "xl/_rels/workbook.xml.rels", "xl/worksheets/sheet1.xml", "xl/styles.xml"]);
            let d = t.path().join(name.replace('/', "_"));
            std::fs::create_dir(&d).unwrap();
            validate(&d, &inner);
        }
    }
}

/// Native objects per slide (spec/tests.md 5).
fn check_native(b: &Built) {
    for (i, s) in b.deck["slides"].as_array().unwrap().iter().enumerate() {
        let xml = b.xml(&format!("ppt/slides/slide{}.xml", i + 1));
        let doc = roxmltree::Document::parse(&xml).unwrap();
        let tree = doc.descendants().find(|n| n.has_tag_name((NS_P, "spTree"))).unwrap();
        let kids: Vec<roxmltree::Node> = tree.children().filter(|c| c.is_element()).collect();
        assert!(kids[0].has_tag_name((NS_P, "nvGrpSpPr")) && kids[1].has_tag_name((NS_P, "grpSpPr")), "slide {}: group head", i + 1);
        let want = drawn(s, i + 1);
        let objs = &kids[2..];
        assert_eq!(objs.len(), want.len(), "slide {}: element count", i + 1);
        for (k, (o, d)) in objs.iter().zip(&want).enumerate() {
            let c_nv = o.descendants().find(|n| n.has_tag_name((NS_P, "cNvPr"))).unwrap();
            assert_eq!(c_nv.attribute("name"), Some(d.id.as_str()), "slide {} element {k}", i + 1);
            assert_eq!(c_nv.attribute("id"), Some((k + 2).to_string().as_str()));
            let tag = o.tag_name().name();
            match d.kind.as_str() {
                "text" => {
                    assert_eq!(tag, "sp");
                    let body = o.children().find(|n| n.has_tag_name((NS_P, "txBody"))).expect("txBody");
                    assert_eq!(xml_paragraphs(body), paragraphs_of(&d.node), "{}", d.id);
                }
                "box" => {
                    assert_eq!(tag, "sp");
                    let g = o.descendants().find(|n| n.has_tag_name((NS_A, "prstGeom"))).unwrap();
                    let want = if d.node.get("radius").and_then(Value::as_f64).unwrap_or(0.0) > 0.0 { "roundRect" } else { "rect" };
                    assert_eq!(g.attribute("prst"), Some(want), "{}", d.id);
                    assert!(o.children().all(|n| !n.has_tag_name((NS_P, "txBody"))));
                }
                "line" => assert_eq!(tag, "cxnSp", "{}", d.id),
                "image" => assert_eq!(tag, "pic", "{}", d.id),
                "table" => {
                    assert_eq!(tag, "graphicFrame");
                    let tbl = o.descendants().find(|n| n.has_tag_name((NS_A, "tbl"))).expect("a:tbl");
                    let rows: Vec<roxmltree::Node> = tbl.children().filter(|n| n.has_tag_name((NS_A, "tr"))).collect();
                    let in_rows = d.node["rows"].as_array().unwrap();
                    assert_eq!(rows.len(), in_rows.len(), "{}", d.id);
                    let cols = tbl.descendants().filter(|n| n.has_tag_name((NS_A, "gridCol"))).count();
                    assert_eq!(cols, d.node["columns"].as_array().unwrap().len());
                    for (tr, ir) in rows.iter().zip(in_rows) {
                        let cells: Vec<roxmltree::Node> = tr.children().filter(|n| n.has_tag_name((NS_A, "tc"))).collect();
                        let in_cells = ir["cells"].as_array().unwrap();
                        assert_eq!(cells.len(), in_cells.len());
                        for (tc, ic) in cells.iter().zip(in_cells) {
                            let body = tc.children().find(|n| n.has_tag_name((NS_A, "txBody"))).unwrap();
                            assert_eq!(xml_paragraphs(body), paragraphs_of(ic), "{}", d.id);
                        }
                    }
                }
                "chart" => {
                    assert_eq!(tag, "graphicFrame");
                    assert!(o.descendants().any(|n| n.has_tag_name((NS_C, "chart"))), "{}", d.id);
                }
                k => panic!("unknown kind {k}"),
            }
            if d.kind != "image" {
                assert_ne!(tag, "pic");
            }
        }
    }
}

/// Chart XML and embedded sheet data equal the input (spec/tests.md 5).
fn check_chart_data(b: &Built) {
    let mut m = 0;
    for (i, s) in b.deck["slides"].as_array().unwrap().iter().enumerate() {
        for d in drawn(s, i + 1).into_iter().filter(|d| d.kind == "chart") {
            m += 1;
            let cats: Vec<String> = d.node["categories"].as_array().unwrap().iter().map(|c| c.as_str().unwrap().to_string()).collect();
            let series = d.node["series"].as_array().unwrap();
            let xml = b.xml(&format!("ppt/charts/chart{m}.xml"));
            let doc = roxmltree::Document::parse(&xml).unwrap();
            let sers: Vec<roxmltree::Node> = doc.descendants().filter(|n| n.has_tag_name((NS_C, "ser"))).collect();
            assert_eq!(sers.len(), series.len(), "chart {m}");
            for (ser, input) in sers.iter().zip(series) {
                let tx = ser.children().find(|n| n.has_tag_name((NS_C, "tx"))).unwrap();
                let name = tx.descendants().find(|n| n.has_tag_name((NS_C, "v"))).unwrap().text().unwrap_or("");
                assert_eq!(unescape_x(name), input["name"].as_str().unwrap(), "chart {m} series name");
                let cat = ser.children().find(|n| n.has_tag_name((NS_C, "cat"))).unwrap();
                let got_cats: Vec<String> = cat.descendants().filter(|n| n.has_tag_name((NS_C, "v"))).map(|v| unescape_x(v.text().unwrap_or(""))).collect();
                assert_eq!(got_cats, cats, "chart {m} categories");
                let val = ser.children().find(|n| n.has_tag_name((NS_C, "val"))).unwrap();
                let nums: Vec<f64> = val.descendants().filter(|n| n.has_tag_name((NS_C, "v"))).map(|v| v.text().unwrap().parse().unwrap()).collect();
                let want: Vec<f64> = input["values"].as_array().unwrap().iter().map(|v| v.as_f64().unwrap()).collect();
                assert_eq!(nums, want, "chart {m} values");
            }
            // embedded sheet
            let wb = unzip(&b.map[&format!("ppt/embeddings/Microsoft_Excel_Worksheet{m}.xlsx")]);
            let sheet = String::from_utf8(wb.iter().find(|p| p.0 == "xl/worksheets/sheet1.xml").unwrap().1.clone()).unwrap();
            let doc = roxmltree::Document::parse(&sheet).unwrap();
            let mut cells: HashMap<String, String> = HashMap::new();
            for c in doc.descendants().filter(|n| n.has_tag_name((NS_S, "c"))) {
                let r = c.attribute("r").unwrap().to_string();
                let v = c.descendants().find(|n| n.has_tag_name((NS_S, "t")) || n.has_tag_name((NS_S, "v"))).and_then(|n| n.text()).unwrap_or("");
                cells.insert(r, unescape_x(v));
            }
            for (k, se) in series.iter().enumerate() {
                let col = (b'B' + k as u8) as char;
                assert_eq!(cells[&format!("{col}1")], se["name"].as_str().unwrap(), "sheet {m} {col}1");
                for (j, v) in se["values"].as_array().unwrap().iter().enumerate() {
                    assert_eq!(cells[&format!("{col}{}", j + 2)].parse::<f64>().unwrap(), v.as_f64().unwrap(), "sheet {m} {col}{}", j + 2);
                }
            }
            for (j, c) in cats.iter().enumerate() {
                assert_eq!(&cells[&format!("A{}", j + 2)], c, "sheet {m} A{}", j + 2);
            }
            assert!(!cells.contains_key("A1"));
        }
    }
}

#[test]
fn showcase_package() {
    let b = build("showcase.json");
    check_package(&b);
    check_native(&b);
    check_chart_data(&b);
    check_xsd(&b);
}

#[test]
fn ppt_text_package() {
    let b = build("ppt-text.json");
    check_package(&b);
    check_native(&b);
    check_chart_data(&b);
    check_xsd(&b);
    // the name-check chart keeps leading/trailing spaces and the literal _x0041_
    let names = b.deck["slides"][2]["children"][3].clone();
    assert_eq!(names["categories"][0], " 앞뒤 공백 ");
    assert_eq!(names["series"][0]["name"], "_x0041_");
    assert!(b.xml("ppt/charts/chart4.xml").contains("<c:v>_x005F_x0041_</c:v>"));
    assert!(b.xml("ppt/charts/chart4.xml").contains("<c:v> 앞뒤 공백 </c:v>"));
}

/// Same input, same bytes: `build` and `preview` twice.
#[test]
fn deterministic_output() {
    let w = Work::new();
    let deck = w.deck("showcase.json");
    for out in ["a.pptx", "b.pptx"] {
        assert!(w.run(&["build", &deck, "--out", out]).status.success());
    }
    assert_eq!(std::fs::read(w.dir().join("a.pptx")).unwrap(), std::fs::read(w.dir().join("b.pptx")).unwrap());
    for out in ["pa", "pb"] {
        assert!(w.run(&["preview", &deck, "--out-dir", out]).status.success());
    }
    for n in 1..=7 {
        let a = std::fs::read(w.dir().join(format!("pa/slide-{n}.png"))).unwrap();
        let b = std::fs::read(w.dir().join(format!("pb/slide-{n}.png"))).unwrap();
        assert!(a == b, "slide-{n}.png differs");
    }
}

fn png_size(p: &Path) -> (u32, u32) {
    let d = std::fs::read(p).unwrap();
    (u32::from_be_bytes(d[16..20].try_into().unwrap()), u32::from_be_bytes(d[20..24].try_into().unwrap()))
}

#[test]
fn preview_sizes() {
    let w = Work::new();
    let deck = w.deck("showcase.json");
    let o = w.run(&["preview", &deck, "--out-dir", "png"]);
    assert!(o.status.success());
    assert_eq!(String::from_utf8_lossy(&o.stdout), "wrote 7 PNG files to png\n");
    for n in 1..=7 {
        assert_eq!(png_size(&w.dir().join(format!("png/slide-{n}.png"))), (1920, 1080));
    }
    assert!(!w.dir().join("png/slide-8.png").exists());
    let odd = w.write("odd.json", r#"{"version":1,"fonts":[{"family":"Pretendard","weight":400,"file":"fonts/Pretendard-Regular.otf"}],"size":{"width":1000.25,"height":600},"slides":[{}]}"#);
    assert!(w.run(&["preview", &odd, "--out-dir", "odd"]).status.success());
    assert_eq!(png_size(&w.dir().join("odd/slide-1.png")), (2001, 1200));
}

/// The showcase has six or more default-size slides, every node kind, both fits, a header row,
/// bar and line charts with every legend position, no lint errors, and no placeholder text or
/// single-colour images (spec/tests.md 5).
#[test]
fn showcase_content() {
    let deck = read_json(&root().join("tests/fixtures/showcase.json"));
    assert!(deck.get("size").is_none());
    let slides = deck["slides"].as_array().unwrap();
    assert!(slides.len() >= 6);
    let mut kinds = std::collections::BTreeSet::new();
    let mut fits = std::collections::BTreeSet::new();
    let mut legends = std::collections::BTreeSet::new();
    let mut chart_types = std::collections::BTreeSet::new();
    let mut header = false;
    let mut text = String::new();
    fn all(v: &Value, f: &mut dyn FnMut(&Value)) {
        for c in v["children"].as_array().into_iter().flatten() {
            f(c);
            all(c, f);
        }
    }
    for s in slides {
        all(s, &mut |n| {
            let k = n["type"].as_str().unwrap();
            kinds.insert(k.to_string());
            if k == "image" {
                fits.insert(n.get("fit").and_then(Value::as_str).unwrap_or("contain").to_string());
            }
            if k == "chart" {
                legends.insert(n.get("legend").and_then(Value::as_str).unwrap_or("bottom").to_string());
                chart_types.insert(n["chartType"].as_str().unwrap().to_string());
            }
            if k == "table" && n.get("headerRows").and_then(Value::as_u64).unwrap_or(0) > 0 {
                header = true;
            }
            text.push_str(&serde_json::to_string(n).unwrap());
        });
    }
    assert_eq!(kinds.into_iter().collect::<Vec<_>>(), ["box", "chart", "image", "line", "table", "text"]);
    assert_eq!(fits.into_iter().collect::<Vec<_>>(), ["contain", "cover"]);
    assert_eq!(legends.into_iter().collect::<Vec<_>>(), ["bottom", "none", "right"]);
    assert_eq!(chart_types.into_iter().collect::<Vec<_>>(), ["bar", "line"]);
    assert!(header);
    assert!(text.chars().any(|c| ('가'..='힣').contains(&c)) && text.chars().any(|c| c.is_ascii_alphabetic()) && text.chars().any(|c| c.is_ascii_digit()));
    for word in ["Lorem", "lorem", "ipsum", "예시", "TODO", "텍스트를 입력하세요", "placeholder", "샘플", "XXX"] {
        assert!(!text.contains(word), "placeholder text {word:?}");
    }
    // no single-colour image: decode each image used and count distinct colours
    let w = Work::new();
    let deck_name = w.deck("showcase.json");
    let (code, r) = w.lint_json(&deck_name);
    assert_eq!(code, 0, "{}", pretty(&r));
    assert_eq!(r["errors"], 0);
    let o = w.run(&["build", &deck_name, "--out", "s.pptx"]);
    assert!(o.status.success());
    let parts = unzip(&std::fs::read(w.dir().join("s.pptx")).unwrap());
    let mut images = 0;
    for (name, data) in parts.iter().filter(|p| p.0.starts_with("ppt/media/")) {
        images += 1;
        assert!(distinct_colours(name, data) > 16, "{name} looks like a single-colour placeholder");
    }
    assert!(images >= 2);
}

/// Number of distinct RGB colours in an image (decoded with the same crates deckc uses).
fn distinct_colours(name: &str, data: &[u8]) -> usize {
    let rgb: Vec<[u8; 3]> = if name.ends_with(".png") {
        let mut r = png::Decoder::new(std::io::Cursor::new(data));
        r.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
        let mut r = r.read_info().unwrap();
        let mut buf = vec![0; r.output_buffer_size().unwrap()];
        let info = r.next_frame(&mut buf).unwrap();
        let ch = info.color_type.samples();
        buf[..info.buffer_size()].chunks(ch).map(|p| if ch >= 3 { [p[0], p[1], p[2]] } else { [p[0]; 3] }).collect()
    } else {
        let px = jpeg_decoder::Decoder::new(data).decode().unwrap();
        px.chunks(3).map(|p| [p[0], p[1], p[2]]).collect()
    };
    rgb.into_iter().collect::<std::collections::BTreeSet<_>>().len()
}

/// The validator is not a no-op: a slide with an unknown element fails, and a part with no
/// schema in the table fails.
#[test]
fn xsd_check_rejects_bad_parts() {
    let b = build("showcase.json");
    let mut parts = b.parts.clone();
    let slide = parts.iter_mut().find(|p| p.0 == "ppt/slides/slide1.xml").unwrap();
    let text = String::from_utf8(slide.1.clone()).unwrap().replacen("<p:cSld>", "<p:cSld><p:bogus/>", 1);
    slide.1 = text.into_bytes();
    let t = tempfile::tempdir().unwrap();
    let r = std::panic::catch_unwind(|| validate(t.path(), &parts));
    assert!(r.is_err(), "broken slide passed XSD");
    let mut parts = b.parts.clone();
    parts.push(("ppt/extra.xml".into(), b"<x/>".to_vec()));
    let t = tempfile::tempdir().unwrap();
    assert!(std::panic::catch_unwind(|| validate(t.path(), &parts)).is_err(), "unknown part passed");
}

/// Files open through the path as written (the file system follows links); the lexically normalized
/// path is only the dedup key (ir.md 1). `link/../speaker.png` reaches `other/speaker.png` (the JPEG)
/// through the link, while its normalized path is the deck folder's `speaker.png` (the PNG). The first
/// spelling's bytes serve both elements with that key, in the `.pptx` and the preview alike.
#[test]
fn image_path_follows_links() {
    let w = Work::new();
    let d = w.dir();
    std::fs::create_dir_all(d.join("other/sub")).unwrap();
    std::fs::copy(root().join("tests/assets/skyline.jpg"), d.join("other/speaker.png")).unwrap();
    std::fs::copy(root().join("tests/assets/speaker.png"), d.join("speaker.png")).unwrap();
    std::os::unix::fs::symlink(d.join("other/sub"), d.join("link")).unwrap();
    let img = |id: &str, src: &str, x: f32| format!(r#"{{"type":"image","id":"{id}","src":"{src}","position":"absolute","inset":{{"left":{x},"top":10}},"width":100,"height":60}}"#);
    let deck = w.write(
        "link.json",
        &format!(
            r#"{{"version":1,"fonts":[{{"family":"Pretendard","weight":400,"file":"fonts/Pretendard-Regular.otf"}}],"slides":[{{"children":[{},{}]}}]}}"#,
            img("a", "link/../speaker.png", 10.0),
            img("b", "speaker.png", 200.0)
        ),
    );
    let o = w.run(&["build", &deck, "--out", "link.pptx"]);
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    let parts = unzip(&std::fs::read(d.join("link.pptx")).unwrap());
    let media: Vec<&(String, Vec<u8>)> = parts.iter().filter(|(n, _)| n.starts_with("ppt/media/")).collect();
    assert_eq!(media.len(), 1, "one part for the shared key");
    assert_eq!(media[0].0, "ppt/media/image1.jpg");
    assert_eq!(media[0].1, std::fs::read(root().join("tests/assets/skyline.jpg")).unwrap());
    // a second spelling with the same key is still opened: `gone/` does not exist, so it is unreadable
    let gone = w.write(
        "gone.json",
        &format!(
            r#"{{"version":1,"fonts":[{{"family":"Pretendard","weight":400,"file":"fonts/Pretendard-Regular.otf"}}],"slides":[{{"children":[{},{}]}}]}}"#,
            img("a", "link/../speaker.png", 10.0),
            img("b", "gone/../speaker.png", 200.0)
        ),
    );
    let (code, report) = w.lint_json(&gone);
    assert_eq!(code, 3);
    let d = &report["diagnostics"];
    assert_eq!(d.as_array().unwrap().len(), 1, "{d}");
    assert_eq!((d[0]["rule"].as_str(), d[0]["path"].as_str()), (Some("image-unreadable"), Some("/slides/0/children/1/src")));
}
