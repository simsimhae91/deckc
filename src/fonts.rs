//! Deck fonts: file checks (spec/ir.md 2) and the font system used for measuring and drawing
//! (spec/text.md 3). Only the faces the deck declares are loaded (from its files, or the copies
//! built into deckc); system fonts never are.

use cosmic_text::{FontSystem, fontdb};
use std::collections::HashMap;
use std::sync::Arc;

/// Faces compiled into the binary, used by a font declaration without `file`: (family, weight,
/// bytes). Pretendard 1.3.9, SIL Open Font License 1.1 (fonts/OFL.txt).
pub static BUILTIN: [(&str, i64, &[u8]); 2] = [
    ("Pretendard", 400, include_bytes!("../fonts/Pretendard-Regular.otf")),
    ("Pretendard", 700, include_bytes!("../fonts/Pretendard-Bold.otf")),
];

pub fn builtin(family: &str, weight: i64) -> Option<&'static [u8]> {
    BUILTIN.iter().find(|(f, w, _)| *f == family && *w == weight).map(|(_, _, b)| *b)
}

/// Why a font file cannot be used (spec/ir.md 2, `font-unreadable`).
pub fn unreadable_reason(data: &Result<Vec<u8>, std::io::Error>) -> Option<String> {
    let data = match data {
        Err(e) => return Some(format!("cannot read file: {e}")),
        Ok(d) => d,
    };
    let Ok(face) = ttf_parser::Face::parse(data, 0) else {
        return Some("not a font ttf-parser can parse".into());
    };
    if face.tables().name.is_none() {
        return Some("no name table".into());
    }
    if face.tables().os2.is_none() {
        return Some("no OS/2 table".into());
    }
    None
}

/// Distinct name ID 1 strings of platform 3 records that decode as UTF-16BE, in table order.
pub fn family_names(data: &[u8]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let Ok(face) = ttf_parser::Face::parse(data, 0) else { return out };
    for n in face.names() {
        if n.name_id != 1 || n.platform_id != ttf_parser::PlatformId::Windows {
            continue;
        }
        if n.name.len() % 2 != 0 {
            continue;
        }
        let units: Vec<u16> = n.name.chunks(2).map(|c| u16::from_be_bytes([c[0], c[1]])).collect();
        if let Ok(s) = String::from_utf16(&units) {
            if !out.contains(&s) {
                out.push(s);
            }
        }
    }
    out
}

/// OS/2 fsSelection: (bold bit 5, italic bit 0).
pub fn style_bits(data: &[u8]) -> (bool, bool) {
    match ttf_parser::Face::parse(data, 0) {
        Ok(f) => (f.is_bold(), f.is_italic()),
        Err(_) => (false, false),
    }
}

/// One declared face that loaded.
pub struct Face {
    pub data: Arc<Vec<u8>>,
}

/// The fonts of one deck.
pub struct Fonts {
    pub system: FontSystem,
    /// (family, weight) → face, for faces that passed the input checks
    pub faces: HashMap<(String, i64), Face>,
    /// fontdb id → file bytes (for outlines, cmap and metrics of fallback glyphs too)
    pub bytes: HashMap<fontdb::ID, Arc<Vec<u8>>>,
}

impl Fonts {
    /// Loads the given (family, weight, bytes) faces into a fresh font database.
    pub fn new(list: Vec<(String, i64, Vec<u8>)>) -> Fonts {
        let mut db = fontdb::Database::new();
        let mut faces = HashMap::new();
        let mut bytes = HashMap::new();
        for (family, weight, data) in list {
            let data = Arc::new(data);
            let ids = db.load_font_source(fontdb::Source::Binary(data.clone()));
            for id in &ids {
                bytes.insert(*id, data.clone());
            }
            if !ids.is_empty() {
                faces.insert((family, weight), Face { data: data.clone() });
            }
        }
        let system = FontSystem::new_with_locale_and_db("ko-KR".into(), db);
        Fonts { system, faces, bytes }
    }

    pub fn face(&self, family: &str, weight: i64) -> Option<&Face> {
        self.faces.get(&(family.to_string(), weight))
    }

    /// True when the declared face has a cmap entry for `c` (spec/text.md 8).
    pub fn has_glyph(&self, family: &str, weight: i64, c: char) -> bool {
        match self.face(family, weight).and_then(|f| ttf_parser::Face::parse(&f.data, 0).ok()) {
            Some(face) => face.glyph_index(c).is_some(),
            None => false,
        }
    }

    /// hhea ascender and -descender over unitsPerEm (spec/chart.md 4).
    pub fn asc_desc(&self, family: &str, weight: i64) -> (f32, f32) {
        match self.face(family, weight).and_then(|f| ttf_parser::Face::parse(&f.data, 0).ok()) {
            Some(face) => {
                let u = face.units_per_em() as f32;
                let h = face.tables().hhea;
                (h.ascender as f32 / u, -(h.descender as f32) / u)
            }
            None => (0.8, 0.2),
        }
    }
}
