//! Which font draws a character (docs/design/pdf-fonts.md decisions 3 and 6
//! to 9), and a small bounds-checked reader for the few TrueType tables the
//! writer needs outside the shaper (`cmap`, `head`, `hhea`, `OS/2`, `name`).
//!
//! Every read here is checked: a short or malformed font answers "no glyph"
//! or "no value", never a panic.

use unicode_script::{Script as UScript, UnicodeScript};

/// An embedded face family. Each is used in a Regular and a Bold weight.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Face {
    /// Noto Sans: Latin, Greek and Cyrillic, plus the Common characters.
    Sans,
    /// Noto Sans Arabic.
    Arabic,
    /// An installed Japanese font, supplied by the host.
    Japanese,
}

impl Face {
    /// Every face, in the order the writer numbers their fonts.
    pub const ALL: [Face; 3] = [Face::Sans, Face::Arabic, Face::Japanese];

    /// The face's name in the `build_pdf` JSON spec.
    pub fn name(self) -> &'static str {
        match self {
            Face::Sans => "sans",
            Face::Arabic => "arabic",
            Face::Japanese => "japanese",
        }
    }

    /// The face a JSON name stands for.
    pub fn from_name(name: &str) -> Option<Face> {
        Face::ALL.into_iter().find(|f| f.name() == name)
    }
}

/// How one character is drawn in embedded mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    /// Shaped from this embedded face.
    Face(Face),
    /// The standard-14 Symbol font (arrows, ≈ ≤ ≥ and the primes).
    Symbol,
    /// The standard-14 ZapfDingbats font (scissors).
    Dingbats,
    /// A default-ignorable character: takes part in bidi, draws nothing.
    Ignored,
    /// No bundled font draws it.
    Uncovered,
}

/// A font file handed to the writer: `blob` indexes `build`'s `blobs`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FontRef {
    pub face: Face,
    pub bold: bool,
    pub blob: usize,
}

/// One row per face: the scripts it serves (decision 3) and, for shaping,
/// the OpenType script tag and language to set (`None`: let the shaper
/// guess from the text). Adding a script is a row here and two files.
pub(crate) struct FaceRow {
    pub face: Face,
    pub scripts: &'static [UScript],
    pub shaping: Option<(&'static [u8; 4], &'static str)>,
}

pub(crate) const FACE_TABLE: &[FaceRow] = &[
    FaceRow {
        face: Face::Sans,
        scripts: &[UScript::Latin, UScript::Greek, UScript::Cyrillic],
        shaping: None,
    },
    FaceRow {
        face: Face::Arabic,
        scripts: &[UScript::Arabic],
        shaping: Some((b"Arab", "ar")),
    },
    // Chinese text takes these forms too: no locale reaches the writer
    // (docs/design/japanese-pdf-font.md D3, D4).
    FaceRow {
        face: Face::Japanese,
        scripts: &[UScript::Han, UScript::Hiragana, UScript::Katakana],
        shaping: Some((b"Kana", "ja")),
    },
];

pub(crate) fn face_row(face: Face) -> Option<&'static FaceRow> {
    FACE_TABLE.iter().find(|r| r.face == face)
}

/// The face the table maps a character's script to, if any.
pub(crate) fn script_face(ch: char) -> Option<Face> {
    let s = ch.script();
    FACE_TABLE
        .iter()
        .find(|r| r.scripts.contains(&s))
        .map(|r| r.face)
}

fn is_common_or_inherited(ch: char) -> bool {
    matches!(ch.script(), UScript::Common | UScript::Inherited)
}

/// The East Asian set (docs/design/japanese-pdf-font.md D3): the enclosed,
/// CJK symbol, kana, compatibility and full-width blocks. The Japanese face
/// is tried last for any of their characters that nothing else draws,
/// whatever its script, with or without Han or kana beside it.
pub(crate) fn is_east_asian(ch: char) -> bool {
    matches!(
        ch,
        '\u{2460}'..='\u{24FF}'
            | '\u{3000}'..='\u{30FF}'
            | '\u{3200}'..='\u{33FF}'
            | '\u{FE30}'..='\u{FE4F}'
            | '\u{FF00}'..='\u{FFEF}'
    )
}

/// Decision 6, bullet 1.
pub(crate) fn is_ignorable(ch: char) -> bool {
    // U+00AD stays off: it is WinAnsi-encodable and today's bytes keep it.
    matches!(
        ch,
        '\u{034F}'
            | '\u{061C}'
            | '\u{180B}'..='\u{180F}'
            | '\u{200B}'..='\u{200F}'
            | '\u{202A}'..='\u{202E}'
            | '\u{2060}'..='\u{206F}'
            | '\u{FE00}'..='\u{FE0F}'
            | '\u{FEFF}'
    )
}

/// Decision 6 with the glyph test abstracted: `has(face, ch)` answers
/// whether `face` is loaded and has a glyph for `ch`.
pub(crate) fn step_with(ch: char, context_face: Face, has: &dyn Fn(Face, char) -> bool) -> Step {
    if is_ignorable(ch) {
        return Step::Ignored;
    }
    if let Some(face) = script_face(ch) {
        return if has(face, ch) {
            Step::Face(face)
        } else if is_east_asian(ch) && has(Face::Japanese, ch) {
            Step::Face(Face::Japanese)
        } else {
            Step::Uncovered
        };
    }
    if is_common_or_inherited(ch) {
        if has(context_face, ch) {
            return Step::Face(context_face);
        }
        if has(Face::Sans, ch) {
            return Step::Face(Face::Sans);
        }
    }
    if crate::symbol_glyph(ch).is_some() {
        Step::Symbol
    } else if crate::dingbat_glyph(ch).is_some() {
        Step::Dingbats
    } else if is_east_asian(ch) && has(Face::Japanese, ch) {
        Step::Face(Face::Japanese)
    } else {
        Step::Uncovered
    }
}

/// Which font draws `ch` (decision 6). `fonts[i].blob` indexes `blobs`; a
/// face counts as present when some `FontRef` names it and its font maps
/// `ch` to a glyph.
pub fn step_for(ch: char, context_face: Face, fonts: &[FontRef], blobs: &[&[u8]]) -> Step {
    FaceCmaps::new(fonts, blobs).step(ch, context_face)
}

/// The `cmap` of every font a document names, read once, for asking
/// `step_for`'s question about many characters.
pub(crate) struct FaceCmaps<'a> {
    cmaps: Vec<(Face, Cmap<'a>)>,
}

impl<'a> FaceCmaps<'a> {
    pub(crate) fn new(fonts: &[FontRef], blobs: &[&'a [u8]]) -> Self {
        let cmaps = fonts
            .iter()
            .filter_map(|f| Some((f.face, Cmap::parse(blobs.get(f.blob)?)?)))
            .collect();
        FaceCmaps { cmaps }
    }

    /// `step_for` for one character.
    pub(crate) fn step(&self, ch: char, context_face: Face) -> Step {
        let has = |face: Face, c: char| {
            self.cmaps
                .iter()
                .any(|(f, cm)| *f == face && cm.lookup(c as u32).is_some())
        };
        step_with(ch, context_face, &has)
    }
}

/// Decision 7: the context face of every character, in logical order. The
/// nearest earlier character whose script maps to a face gives it, else the
/// nearest later one, else `sans`.
pub fn resolve_context_faces(text: &str) -> Vec<Face> {
    let own: Vec<Option<Face>> = text.chars().map(script_face).collect();
    // Characters before the first mapped one take the nearest later face,
    // which is the first mapped one.
    let first = own.iter().flatten().next().copied().unwrap_or(Face::Sans);
    let mut last: Option<Face> = None;
    own.iter()
        .map(|f| {
            if f.is_some() {
                last = *f;
            }
            last.unwrap_or(first)
        })
        .collect()
}

/// Decision 8: a character today's built-in path writes without a
/// stand-in or `?` (WinAnsi, Symbol or ZapfDingbats).
pub fn builtin_encodable(ch: char) -> bool {
    crate::winansi(ch).is_some()
        || crate::symbol_glyph(ch).is_some()
        || crate::dingbat_glyph(ch).is_some()
}

/// Decision 9: the string has a character that is not built-in encodable
/// and that some face in the table could draw by script (Common and
/// Inherited count as `sans`). Default-ignorable characters are skipped.
pub fn string_needs_font(text: &str) -> bool {
    text.chars().any(|ch| {
        !is_ignorable(ch)
            && !builtin_encodable(ch)
            && (script_face(ch).is_some() || is_common_or_inherited(ch))
    })
}

// ------------------------------------------------------------ sfnt reading

pub(crate) fn rd16(d: &[u8], o: usize) -> Option<u16> {
    let b = d.get(o..o.checked_add(2)?)?;
    Some(u16::from_be_bytes([b[0], b[1]]))
}

pub(crate) fn rd32(d: &[u8], o: usize) -> Option<u32> {
    let b = d.get(o..o.checked_add(4)?)?;
    Some(u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
}

fn rdi16(d: &[u8], o: usize) -> Option<i16> {
    rd16(d, o).map(|v| v as i16)
}

/// The bytes of table `tag` in a single-font sfnt.
pub(crate) fn table<'a>(font: &'a [u8], tag: &[u8; 4]) -> Option<&'a [u8]> {
    let n = rd16(font, 4)? as usize;
    for i in 0..n {
        let r = 12 + i * 16;
        if font.get(r..r + 4)? == tag {
            let off = rd32(font, r + 8)? as usize;
            let len = rd32(font, r + 12)? as usize;
            return font.get(off..off.checked_add(len)?);
        }
    }
    None
}

/// A Unicode `cmap` subtable (format 4 or 12).
#[derive(Clone, Copy)]
pub(crate) struct Cmap<'a> {
    sub: &'a [u8],
    format: u16,
}

impl<'a> Cmap<'a> {
    pub(crate) fn parse(font: &'a [u8]) -> Option<Cmap<'a>> {
        let cm = table(font, b"cmap")?;
        let n = rd16(cm, 2)? as usize;
        // Rank: full-repertoire format 12 first, then BMP format 4.
        let mut best: Option<(u8, Cmap<'a>)> = None;
        for i in 0..n {
            let r = 4 + i * 8;
            let (Some(pid), Some(eid), Some(off)) = (rd16(cm, r), rd16(cm, r + 2), rd32(cm, r + 4))
            else {
                break;
            };
            let Some(sub) = cm.get(off as usize..) else {
                continue;
            };
            let Some(format) = rd16(sub, 0) else {
                continue;
            };
            let rank = match (pid, eid, format) {
                (3, 10, 12) => 0,
                (0, 4 | 6, 12) => 1,
                (3, 1, 4) => 2,
                (0, 3, 4) => 3,
                (0, _, 4 | 12) => 4,
                _ => continue,
            };
            if best.as_ref().is_none_or(|(b, _)| rank < *b) {
                best = Some((rank, Cmap { sub, format }));
            }
        }
        best.map(|(_, c)| c)
    }

    /// The glyph for a code point; `None` for no glyph (or glyph 0).
    pub(crate) fn lookup(&self, cp: u32) -> Option<u16> {
        let g = match self.format {
            12 => self.lookup12(cp),
            _ => self.lookup4(cp),
        }?;
        (g != 0).then_some(g)
    }

    fn lookup12(&self, cp: u32) -> Option<u16> {
        let d = self.sub;
        let groups = rd32(d, 12)? as usize;
        // Groups are sorted by start code: binary search.
        let (mut lo, mut hi) = (0usize, groups);
        while lo < hi {
            let mid = lo + (hi - lo) / 2;
            let p = 16 + mid.checked_mul(12)?;
            let start = rd32(d, p)?;
            let end = rd32(d, p + 4)?;
            if cp < start {
                hi = mid;
            } else if cp > end {
                lo = mid + 1;
            } else {
                let g = rd32(d, p + 8)?.checked_add(cp - start)?;
                return u16::try_from(g).ok();
            }
        }
        None
    }

    fn lookup4(&self, cp: u32) -> Option<u16> {
        if cp > 0xFFFF {
            return None;
        }
        let c = cp as usize;
        let d = self.sub;
        let segx2 = rd16(d, 6)? as usize;
        let ends = 14;
        let starts = ends + segx2 + 2;
        let deltas = starts + segx2;
        let ranges = deltas + segx2;
        for s in 0..segx2 / 2 {
            let end = rd16(d, ends + 2 * s)? as usize;
            if c > end {
                continue;
            }
            let start = rd16(d, starts + 2 * s)? as usize;
            if c < start {
                return None;
            }
            let delta = rd16(d, deltas + 2 * s)? as usize;
            let ro = rd16(d, ranges + 2 * s)? as usize;
            if ro == 0 {
                return Some(((c + delta) & 0xFFFF) as u16);
            }
            let p = ranges + 2 * s + ro + 2 * (c - start);
            let g = rd16(d, p)? as usize;
            if g == 0 {
                return None;
            }
            return Some(((g + delta) & 0xFFFF) as u16);
        }
        None
    }
}

/// The metrics a `FontDescriptor` needs, in font units.
pub(crate) struct DescriptorMetrics {
    pub units_per_em: u16,
    pub bbox: [i16; 4],
    pub ascent: i16,
    pub descent: i16,
    pub cap_height: i16,
}

pub(crate) fn descriptor_metrics(font: &[u8]) -> Option<DescriptorMetrics> {
    let head = table(font, b"head")?;
    let units_per_em = rd16(head, 18)?;
    if units_per_em == 0 {
        return None;
    }
    let bbox = [
        rdi16(head, 36)?,
        rdi16(head, 38)?,
        rdi16(head, 40)?,
        rdi16(head, 42)?,
    ];
    let hhea = table(font, b"hhea")?;
    let ascent = rdi16(hhea, 4)?;
    let descent = rdi16(hhea, 6)?;
    let cap_height = table(font, b"OS/2")
        .and_then(|os2| {
            let version = rd16(os2, 0)?;
            if version >= 2 { rdi16(os2, 88) } else { None }
        })
        .unwrap_or(ascent);
    Some(DescriptorMetrics {
        units_per_em,
        bbox,
        ascent,
        descent,
        cap_height,
    })
}

/// The OS/2 `fsType` embedding permission bits.
pub(crate) fn fs_type(font: &[u8]) -> Option<u16> {
    rd16(table(font, b"OS/2")?, 8)
}

/// The range of the font's `wght` variation axis, from `fvar`; `None` when
/// it has none. The ends are ordered, whatever the file says.
pub(crate) fn wght_range(font: &[u8]) -> Option<(f32, f32)> {
    let fvar = table(font, b"fvar")?;
    let axes = rd16(fvar, 4)? as usize;
    let count = rd16(fvar, 8)? as usize;
    let size = rd16(fvar, 10)? as usize;
    let fixed = |o: usize| rd32(fvar, o).map(|v| v as i32 as f32 / 65536.0);
    for i in 0..count {
        let r = axes.checked_add(i.checked_mul(size)?)?;
        if fvar.get(r..r.checked_add(4)?)? != b"wght" {
            continue;
        }
        let (min, max) = (fixed(r + 4)?, fixed(r + 12)?);
        return Some((min.min(max), min.max(max)));
    }
    None
}

/// The PostScript name (`name` id 6), reduced to characters a PDF name
/// may hold without escapes.
pub(crate) fn postscript_name(font: &[u8]) -> Option<String> {
    let name = table(font, b"name")?;
    let count = rd16(name, 2)? as usize;
    let storage = rd16(name, 4)? as usize;
    let mut fallback: Option<String> = None;
    for i in 0..count {
        let r = 6 + i * 12;
        let (pid, eid, nid) = (rd16(name, r)?, rd16(name, r + 2)?, rd16(name, r + 6)?);
        if nid != 6 {
            continue;
        }
        let len = rd16(name, r + 8)? as usize;
        let off = storage.checked_add(rd16(name, r + 10)? as usize)?;
        let Some(bytes) = name.get(off..off.checked_add(len)?) else {
            continue;
        };
        let decoded: String = if pid == 3 || pid == 0 {
            let units: Vec<u16> = bytes
                .as_chunks::<2>()
                .0
                .iter()
                .map(|c| u16::from_be_bytes(*c))
                .collect();
            String::from_utf16_lossy(&units)
        } else if pid == 1 && eid == 0 {
            bytes.iter().map(|&b| b as char).collect()
        } else {
            continue;
        };
        let clean: String = decoded
            .chars()
            .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
            .collect();
        if clean.is_empty() {
            continue;
        }
        if pid == 3 {
            return Some(clean);
        }
        fallback.get_or_insert(clean);
    }
    fallback
}
