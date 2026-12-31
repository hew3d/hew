//! CID specs for embedded text (decision 16 as ruled in design answers 1):
//! one CID per distinct (subset glyph, text) pair, a Flate `/CIDToGIDMap`
//! stream, `/W` and ToUnicode keyed by CID.
//!
//! The rule under test, per embedded font (face and weight):
//!
//! - A cluster is the glyphs of one shaped piece sharing a cluster value.
//!   Its text is the piece's characters from its start to the next
//!   cluster's start. Ignorable characters are not in a piece.
//! - The carrier is the first glyph in emitted order with a nonzero
//!   advance (the first glyph when all advances are zero). It carries the
//!   whole cluster text. Every other glyph of the cluster has no text.
//! - CID 0 is glyph 0, has no ToUnicode entry and is never written. From
//!   CID 1, one CID per distinct (subset glyph, text-or-none), numbered in
//!   order of first use.
//! - `/CIDToGIDMap` is a Flate stream (2 bytes per CID, big-endian), `/W`
//!   is the glyph's nominal `hmtx` advance per CID, and ToUnicode holds an
//!   entry only for a CID with text.
//!
//! Decision 14 (design answers 4) takes the other glyphs of a cluster out of
//! the text altogether: a non-carrier glyph is a mark, drawn as one filled
//! path after the item's `ET` (see `support::pdf::content_items`). It has no
//! CID, is not in the subset, `/W` or ToUnicode, and the text object holds
//! carriers only. So every CID from 1 up has a ToUnicode entry.
//!
//! These specs fail until the writer does that. The helpers up to
//! `hmtx_advance` are copied from `embedded_fonts.rs`, which stays as it is.

mod support;

use std::collections::{BTreeMap, BTreeSet};

use pdfwrite::{Align, Face, FontRef, Item, PageSpec, PdfSpec, build, shape_pieces};
use support::pdf::{Pdf, Type0Font, Val};
use support::pdf::{content_items, glyph_is_empty};
use support::shape::{self, ShapeRow, carrier_flags};

fn pdf_font_dir() -> std::path::PathBuf {
    std::path::PathBuf::from(
        std::env::var_os("CARGO_MANIFEST_DIR").expect("run the tests through cargo"),
    )
    .join("../../app/src/assets/pdf-fonts")
}

fn fonts_owned() -> Vec<Vec<u8>> {
    [
        "noto-sans/NotoSans-Regular.ttf",
        "noto-sans/NotoSans-Bold.ttf",
        "noto-sans-arabic/NotoSansArabic-Regular.ttf",
        "noto-sans-arabic/NotoSansArabic-Bold.ttf",
    ]
    .iter()
    .map(|r| std::fs::read(pdf_font_dir().join(r)).unwrap())
    .collect()
}

fn all_fonts() -> Vec<FontRef> {
    vec![
        FontRef {
            face: Face::Sans,
            bold: false,
            blob: 0,
        },
        FontRef {
            face: Face::Sans,
            bold: true,
            blob: 1,
        },
        FontRef {
            face: Face::Arabic,
            bold: false,
            blob: 2,
        },
        FontRef {
            face: Face::Arabic,
            bold: true,
            blob: 3,
        },
    ]
}

fn blob_of(face: &str, weight: &str) -> usize {
    match (face, weight) {
        ("sans", "regular") => 0,
        ("sans", "bold") => 1,
        ("arabic", "regular") => 2,
        _ => 3,
    }
}

/// Rows grouped by (source, weight), in file order.
fn groups(rows: &[ShapeRow]) -> Vec<(String, bool, Vec<ShapeRow>)> {
    let mut out: Vec<(String, bool, Vec<ShapeRow>)> = Vec::new();
    for r in rows {
        let bold = r.weight == "bold";
        match out.last_mut() {
            Some((s, b, v)) if *s == r.source && *b == bold && r.piece == v.len() => {
                v.push(r.clone())
            }
            _ => out.push((r.source.clone(), bold, vec![r.clone()])),
        }
    }
    out
}

fn text_item(y: f64, s: &str, bold: bool) -> Item {
    Item::Text {
        x: 10.0,
        y,
        size_mm: 3.0,
        bold,
        text: s.to_string(),
        gray: 0.0,
        align: Align::Left,
        rotate_deg: 0.0,
        builtin: false,
    }
}

// ------------------------------------------------------------- shaping

/// Fixture strings whose piece assignment the generator decides by Unicode
/// block where decision 6 decides by script. A lone U+0651 (shadda) is
/// Inherited with no face-mapped neighbor, so its context is `sans`, which
/// lacks it: Uncovered, glyph 0 of `sans` (decision 13, and the lead's spec
/// `rule3_inherited_marks_follow_the_same_rule`). The generator puts every
/// U+0600..U+06FF character on the Arabic face. Reported to the lead.
const BLOCK_RULE_STRINGS: [&str; 1] = ["\u{651}"];

fn by_block_rule(source: &str) -> bool {
    BLOCK_RULE_STRINGS.contains(&source)
}

// ------------------------------------------------- reading the content

#[derive(Debug, Clone, PartialEq)]
enum Tok {
    Num(f64),
    Name(String),
    Str(Vec<u8>),
    Open,
    Close,
    Op(String),
}

fn tokenize(b: &[u8]) -> Vec<Tok> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        let c = b[i];
        match c {
            b' ' | b'\n' | b'\r' | b'\t' => i += 1,
            b'[' => {
                out.push(Tok::Open);
                i += 1;
            }
            b']' => {
                out.push(Tok::Close);
                i += 1;
            }
            b'/' => {
                let s = i + 1;
                i += 1;
                while i < b.len() && !b" \n\r\t[]()<>/".contains(&b[i]) {
                    i += 1;
                }
                out.push(Tok::Name(String::from_utf8_lossy(&b[s..i]).into()));
            }
            b'<' => {
                let s = i + 1;
                while b[i] != b'>' {
                    i += 1;
                }
                let hex: Vec<u8> = b[s..i].to_vec();
                i += 1;
                let bytes = hex
                    .chunks(2)
                    .map(|p| u8::from_str_radix(std::str::from_utf8(p).unwrap(), 16).unwrap())
                    .collect();
                out.push(Tok::Str(bytes));
            }
            b'(' => {
                i += 1;
                let mut v = Vec::new();
                let mut depth = 1;
                while depth > 0 {
                    let ch = b[i];
                    if ch == b'\\' {
                        let n = b[i + 1];
                        if n.is_ascii_digit() {
                            let mut k = 0;
                            let mut val = 0u32;
                            while k < 3 && b[i + 1 + k].is_ascii_digit() {
                                val = val * 8 + (b[i + 1 + k] - b'0') as u32;
                                k += 1;
                            }
                            v.push(val as u8);
                            i += 1 + k;
                        } else {
                            v.push(n);
                            i += 2;
                        }
                        continue;
                    }
                    if ch == b'(' {
                        depth += 1;
                    } else if ch == b')' {
                        depth -= 1;
                        if depth == 0 {
                            i += 1;
                            break;
                        }
                    }
                    v.push(ch);
                    i += 1;
                }
                out.push(Tok::Str(v));
            }
            _ => {
                let s = i;
                while i < b.len() && !b" \n\r\t[]()<>/".contains(&b[i]) {
                    i += 1;
                }
                let w = String::from_utf8_lossy(&b[s..i]).to_string();
                match w.parse::<f64>() {
                    Ok(n) => out.push(Tok::Num(n)),
                    Err(_) => out.push(Tok::Op(w)),
                }
            }
        }
    }
    out
}

/// A glyph as drawn: code (CID or byte), x from the text origin and rise,
/// both in 1/1000 em (all items share one size).
#[derive(Debug, Clone)]
struct Drawn {
    code: u32,
    // Kept for failure output via Debug; no assertion reads them yet.
    #[allow(dead_code)]
    x: f64,
    #[allow(dead_code)]
    rise: f64,
}

/// One piece as drawn: everything shown after one `Tf`, and its advance.
#[derive(Debug, Clone)]
struct DrawnPiece {
    font: String,
    glyphs: Vec<Drawn>,
    /// Pen position at the piece's `Tf`, 1/1000 em from the text origin.
    // Kept for failure output via Debug; no assertion reads it yet.
    #[allow(dead_code)]
    start: f64,
    advance: f64,
}

/// Every text object of a page: its pieces in drawing order.
fn text_objects(pdf: &Pdf, page: &support::pdf::Dict) -> Vec<Vec<DrawnPiece>> {
    let fonts = font_map(pdf, page);
    let content = pdf.page_content(page).unwrap();
    let toks = tokenize(&content);
    let mut objects = Vec::new();
    let mut pieces: Vec<DrawnPiece> = Vec::new();
    let mut stack: Vec<Tok> = Vec::new();
    let (mut size, mut pen, mut start, mut rise) = (1.0, 0.0, 0.0, 0.0);
    let mut current: Option<String> = None;
    let width = |font: &str, code: u32| -> f64 {
        match fonts.get(font) {
            Some(f) => f.width(code),
            None => 0.0, // built-in fonts: their width is not needed here
        }
    };
    let close = |pieces: &mut Vec<DrawnPiece>, pen: f64, start: f64| {
        if let Some(p) = pieces.last_mut() {
            p.advance = pen - start;
        }
    };
    let show = |pieces: &mut Vec<DrawnPiece>, font: &str, s: &[u8], pen: &mut f64, rise: f64| {
        let cid = fonts.contains_key(font);
        let codes: Vec<u32> = if cid {
            s.chunks(2)
                .map(|p| u16::from_be_bytes([p[0], p[1]]) as u32)
                .collect()
        } else {
            s.iter().map(|&b| b as u32).collect()
        };
        for code in codes {
            let x = *pen;
            pieces
                .last_mut()
                .unwrap()
                .glyphs
                .push(Drawn { code, x, rise });
            *pen += width(font, code);
        }
    };
    let mut i = 0;
    while i < toks.len() {
        match &toks[i] {
            Tok::Op(op) => {
                match op.as_str() {
                    "BT" => {
                        pieces = Vec::new();
                        pen = 0.0;
                        rise = 0.0;
                    }
                    "ET" => {
                        close(&mut pieces, pen, start);
                        objects.push(std::mem::take(&mut pieces));
                    }
                    "Tf" => {
                        close(&mut pieces, pen, start);
                        let Tok::Num(s) = stack[stack.len() - 1] else {
                            panic!()
                        };
                        let Tok::Name(n) = &stack[stack.len() - 2] else {
                            panic!()
                        };
                        size = s;
                        current = Some(n.clone());
                        start = pen;
                        pieces.push(DrawnPiece {
                            font: n.clone(),
                            glyphs: Vec::new(),
                            start: pen,
                            advance: 0.0,
                        });
                    }
                    "Ts" => {
                        let Tok::Num(r) = stack[stack.len() - 1] else {
                            panic!()
                        };
                        rise = r / size * 1000.0;
                    }
                    "Tj" => {
                        let Tok::Str(s) = &stack[stack.len() - 1] else {
                            panic!()
                        };
                        let f = current.clone().unwrap();
                        show(&mut pieces, &f, s, &mut pen, rise);
                    }
                    "TJ" => {
                        let open = stack.iter().rposition(|t| *t == Tok::Open).unwrap();
                        let f = current.clone().unwrap();
                        for t in stack[open + 1..stack.len() - 1].iter().cloned() {
                            match t {
                                Tok::Str(s) => show(&mut pieces, &f, &s, &mut pen, rise),
                                Tok::Num(n) => pen -= n,
                                _ => panic!("odd TJ element"),
                            }
                        }
                    }
                    _ => {}
                }
                stack.clear();
            }
            t => stack.push(t.clone()),
        }
        i += 1;
    }
    objects
}

/// Resource name → Type0 font for a page.
fn font_map(pdf: &Pdf, page: &support::pdf::Dict) -> BTreeMap<String, Type0Font> {
    let all = pdf.type0_fonts().unwrap();
    let res = pdf.get(page, "Resources").and_then(Val::as_dict).unwrap();
    let fonts = pdf.get(res, "Font").and_then(Val::as_dict).unwrap();
    let mut out = BTreeMap::new();
    for (name, v) in fonts {
        if let Some(f) = v.as_ref().and_then(|r| all.iter().find(|f| f.obj == r)) {
            out.insert(name.clone(), f.clone());
        }
    }
    out
}

/// Nominal advance of glyph `gid` from a font's `hmtx`.
fn hmtx_advance(font: &[u8], gid: u32) -> u32 {
    let u16at = |o: usize| u16::from_be_bytes([font[o], font[o + 1]]) as usize;
    let u32at =
        |o: usize| u32::from_be_bytes([font[o], font[o + 1], font[o + 2], font[o + 3]]) as usize;
    let table = |tag: &[u8]| {
        (0..u16at(4))
            .map(|i| 12 + i * 16)
            .find(|&r| &font[r..r + 4] == tag)
            .map(|r| u32at(r + 8))
            .unwrap()
    };
    let n = u16at(table(b"hhea") + 34);
    let i = (gid as usize).min(n - 1);
    u16at(table(b"hmtx") + i * 4) as u32
}

// Build one PDF holding every (source, weight) of a fixture file, one item

// ----------------------------------------------------- the font program

fn table(font: &[u8], tag: &[u8]) -> (usize, usize) {
    let u16at = |o: usize| u16::from_be_bytes([font[o], font[o + 1]]) as usize;
    let u32at =
        |o: usize| u32::from_be_bytes([font[o], font[o + 1], font[o + 2], font[o + 3]]) as usize;
    (0..u16at(4))
        .map(|i| 12 + i * 16)
        .find(|&r| &font[r..r + 4] == tag)
        .map(|r| (u32at(r + 8), u32at(r + 12)))
        .unwrap_or_else(|| panic!("no {} table", String::from_utf8_lossy(tag)))
}

/// The `glyf` bytes of a glyph, or `None` when `gid` is past `loca`.
fn glyph_data(font: &[u8], gid: usize) -> Option<&[u8]> {
    let (head, _) = table(font, b"head");
    let (loca, loca_len) = table(font, b"loca");
    let (glyf, _) = table(font, b"glyf");
    let long = u16::from_be_bytes([font[head + 50], font[head + 51]]) != 0;
    let (entry, count) = if long {
        (4, loca_len / 4)
    } else {
        (2, loca_len / 2)
    };
    if gid + 1 >= count {
        return None;
    }
    let at = |i: usize| -> usize {
        let o = loca + i * entry;
        if long {
            u32::from_be_bytes([font[o], font[o + 1], font[o + 2], font[o + 3]]) as usize
        } else {
            2 * u16::from_be_bytes([font[o], font[o + 1]]) as usize
        }
    };
    Some(&font[glyf + at(gid)..glyf + at(gid + 1)])
}

/// Whether subset glyph `sgid` of `subset` is the original glyph `gid` of
/// `orig`: same advance, same outline bytes for a simple glyph, and for a
/// composite (whose component ids are renumbered) the same bounding box. Returns the reason when not.
fn same_glyph(orig: &[u8], gid: u32, subset: &[u8], sgid: u32) -> Result<(), String> {
    let (ha, hb) = (hmtx_advance(orig, gid), hmtx_advance(subset, sgid));
    if ha != hb {
        return Err(format!("advance {hb} want {ha}"));
    }
    let want = glyph_data(orig, gid as usize).ok_or("original glyph out of range")?;
    let got = glyph_data(subset, sgid as usize).ok_or("subset glyph out of range")?;
    // The subsetter may pad a glyph to a 4-byte boundary.
    if got.len() < want.len() || got.len() - want.len() > 3 {
        return Err(format!("outline {} bytes want {}", got.len(), want.len()));
    }
    let composite = want.len() >= 10 && (want[0] & 0x80) != 0;
    let n = if composite { 10 } else { want.len() };
    if want[..n] != got[..n] {
        return Err("outline bytes differ".into());
    }
    Ok(())
}

// ------------------------------------------------------------ the rule

/// One cluster of a shaped piece: glyph indices in emitted order, the
/// carrier among them, and the cluster's text.
struct Cluster {
    glyphs: Vec<usize>,
    carrier: usize,
    text: String,
}

/// The clusters of a piece in ascending (logical) order.
fn clusters_of(text: &str, clusters: &[u32], advances: &[i32]) -> Vec<Cluster> {
    let chars: Vec<char> = text.chars().collect();
    let mut starts: Vec<u32> = clusters.to_vec();
    starts.sort_unstable();
    starts.dedup();
    starts
        .iter()
        .enumerate()
        .map(|(k, &c)| {
            let end = starts.get(k + 1).map_or(chars.len(), |&e| e as usize);
            let glyphs: Vec<usize> = (0..clusters.len()).filter(|&i| clusters[i] == c).collect();
            let carrier = glyphs
                .iter()
                .copied()
                .find(|&i| advances[i] != 0)
                .unwrap_or(glyphs[0]);
            Cluster {
                glyphs,
                carrier,
                text: chars[c as usize..end].iter().collect(),
            }
        })
        .collect()
}

fn is_ignorable(c: char) -> bool {
    matches!(c, '\u{034F}' | '\u{061C}' | '\u{180B}'..='\u{180F}' | '\u{200B}'..='\u{200F}'
        | '\u{202A}'..='\u{202E}' | '\u{2060}'..='\u{206F}' | '\u{FE00}'..='\u{FE0F}' | '\u{FEFF}')
}

fn sorted_chars(s: &str) -> Vec<char> {
    let mut v: Vec<char> = s.chars().collect();
    v.sort_unstable();
    v
}

/// What `check_page` found.
#[derive(Default)]
struct Report {
    strings: usize,
    clusters: usize,
    bad: Vec<String>,
}

/// Check one built page whose items are the fixture groups `gs`, in order:
/// the CID map, `/W`, the carrier rule, one CID per pair and numbering in
/// order of first use. `skip_block_rule` leaves out the one fixture string
/// the generator assigns by block (see `BLOCK_RULE_STRINGS`).
fn check_page(
    pdf: &Pdf,
    gs: &[(String, bool, Vec<ShapeRow>)],
    owned: &[Vec<u8>],
    label: &str,
) -> Report {
    let pages = pdf.pages();
    let fonts = font_map(pdf, pages[0].1);
    let objects = text_objects(pdf, pages[0].1);
    let items = content_items(&pdf.page_content(pages[0].1).unwrap());
    let mut r = Report::default();
    if items.len() != objects.len() {
        r.bad.push(format!(
            "{label}: {} content items for {} text objects",
            items.len(),
            objects.len()
        ));
        return r;
    }
    if objects.len() != gs.len() {
        r.bad.push(format!(
            "{label}: {} text objects for {} items",
            objects.len(),
            gs.len()
        ));
        return r;
    }
    // per font: CID -> (original gid, text or none), and the reverse
    let mut by_cid: BTreeMap<(String, u32), (u32, Option<String>)> = BTreeMap::new();
    let mut by_pair: BTreeMap<(String, u32, Option<String>), u32> = BTreeMap::new();
    let mut next_new: BTreeMap<String, u32> = BTreeMap::new();
    for (((source, _bold, rows), drawn), item) in gs.iter().zip(&objects).zip(&items) {
        if by_block_rule(source) {
            continue;
        }
        r.strings += 1;
        // Decision 14: one path block per non-carrier glyph that has an
        // outline, none for the others, and nothing else after the item.
        let mut want_marks = 0;
        for row in rows {
            if row.face == "symbol" || row.face == "dingbats" {
                continue;
            }
            let blob = &owned[blob_of(&row.face, &row.weight)];
            let flags = carrier_flags(row);
            want_marks += (0..flags.len())
                .filter(|&k| !flags[k] && !glyph_is_empty(blob, row.gids[k]))
                .count();
        }
        if item.marks().len() != want_marks {
            r.bad.push(format!(
                "{label} {source:?}: {} path blocks, want {want_marks} (one per non-carrier glyph)",
                item.marks().len()
            ));
        }
        if let Some(b) = &item.block
            && (!b.stray.is_empty() || b.marks.iter().any(|m| !m.stray.is_empty()))
        {
            r.bad.push(format!(
                "{label} {source:?}: stray operators in the mark block"
            ));
        }
        if rows.len() != drawn.len() {
            r.bad
                .push(format!("{label} {source:?}: {} pieces", drawn.len()));
            continue;
        }
        let mut all_text = String::new();
        for (row, piece) in rows.iter().zip(drawn) {
            let ctx = format!("{label} {source:?} piece {}", row.piece);
            let Some(font) = fonts.get(&piece.font) else {
                all_text.push_str(&row.text); // symbol or dingbats, built in
                continue;
            };
            if font.cid_to_gid.is_none() || font.cid_to_gid_identity {
                r.bad.push(format!("{ctx}: /CIDToGIDMap is not a stream"));
                continue;
            }
            let flags = carrier_flags(row);
            // The text object holds the carriers only, in emitted order.
            let carriers: Vec<usize> = (0..flags.len()).filter(|&i| flags[i]).collect();
            let pos_of = |gi: usize| carriers.iter().position(|&c| c == gi).unwrap();
            if piece.glyphs.len() != carriers.len() {
                r.bad.push(format!(
                    "{ctx}: {} glyphs in the text object, want the {} carriers",
                    piece.glyphs.len(),
                    carriers.len()
                ));
                continue;
            }
            let blob = &owned[blob_of(&row.face, &row.weight)];
            let mut text_of: Vec<Option<String>> = vec![None; row.gids.len()];
            let cs = clusters_of(&row.text, &row.clusters, &row.advances);
            let mut joined = String::new();
            for c in &cs {
                r.clusters += 1;
                for &i in &c.glyphs {
                    text_of[i] = (i == c.carrier).then(|| c.text.clone());
                }
                joined.push_str(&c.text);
            }
            if joined != row.text {
                r.bad
                    .push(format!("{ctx}: fixture clusters give {joined:?}"));
            }
            let mut carried = String::new();
            for c in &cs {
                // carrier texts in logical cluster order
                carried.push_str(
                    &font
                        .to_unicode
                        .get(&piece.glyphs[pos_of(c.carrier)].code)
                        .cloned()
                        .unwrap_or_default(),
                );
            }
            if carried != row.text {
                r.bad.push(format!(
                    "{ctx}: carrier texts {carried:?} want {:?}",
                    row.text
                ));
            }
            all_text.push_str(&carried);
            for (pk, g) in piece.glyphs.iter().enumerate() {
                let k = carriers[pk];
                let want_text = &text_of[k];
                let got_text = font.to_unicode.get(&g.code).cloned();
                if got_text.is_none() {
                    r.bad.push(format!(
                        "{ctx}: glyph {k} (gid {}) is a text-less CID {} in the text object",
                        row.gids[k], g.code
                    ));
                }
                if &got_text != want_text {
                    r.bad.push(format!(
                        "{ctx}: glyph {k} (gid {}) text {got_text:?} want {want_text:?}",
                        row.gids[k]
                    ));
                }
                if g.code == 0 {
                    r.bad.push(format!("{ctx}: glyph {k} written as CID 0"));
                }
                match font.gid(g.code) {
                    None => r.bad.push(format!("{ctx}: CID {} past the map", g.code)),
                    Some(sg) => {
                        let subset = font.font_file2.as_deref().unwrap_or(&[]);
                        if let Err(e) = same_glyph(blob, row.gids[k], subset, sg) {
                            r.bad.push(format!(
                                "{ctx}: CID {} -> subset glyph {sg} is not gid {}: {e}",
                                g.code, row.gids[k]
                            ));
                        }
                    }
                }
                match font.widths.get(&g.code) {
                    Some(&w) if w == hmtx_advance(blob, row.gids[k]) as f64 => {}
                    w => r.bad.push(format!(
                        "{ctx}: /W of CID {} is {w:?}, hmtx advance {}",
                        g.code,
                        hmtx_advance(blob, row.gids[k])
                    )),
                }
                let pair = (row.gids[k], want_text.clone());
                let key = (font.base_font.clone(), g.code);
                match by_cid.get(&key) {
                    None => {
                        by_cid.insert(key.clone(), pair.clone());
                        // numbered in order of first use: 1, 2, 3, ...
                        let want = next_new.entry(font.base_font.clone()).or_insert(1);
                        if g.code != *want {
                            r.bad.push(format!(
                                "{ctx}: new CID {} where first-use order wants {want}",
                                g.code
                            ));
                        }
                        *want = g.code.max(*want) + 1;
                    }
                    Some(p) if *p != pair => r.bad.push(format!(
                        "{ctx}: CID {} used for {p:?} and for {pair:?}",
                        g.code
                    )),
                    Some(_) => {}
                }
                let pk = (font.base_font.clone(), pair.0, pair.1);
                if *by_pair.entry(pk.clone()).or_insert(g.code) != g.code {
                    r.bad.push(format!(
                        "{ctx}: pair {:?} has two CIDs ({} and {})",
                        (pk.1, &pk.2),
                        by_pair[&pk],
                        g.code
                    ));
                }
            }
        }
        let want: String = source.chars().filter(|&c| !is_ignorable(c)).collect();
        if sorted_chars(&all_text) != sorted_chars(&want) {
            r.bad
                .push(format!("{label} {source:?}: copies back as {all_text:?}"));
        }
    }
    r
}

fn page_of(gs: &[(String, bool, Vec<ShapeRow>)], name: &str) -> (Pdf, Vec<Vec<u8>>) {
    let owned = fonts_owned();
    let blobs: Vec<&[u8]> = owned.iter().map(|v| v.as_slice()).collect();
    let items: Vec<Item> = gs
        .iter()
        .enumerate()
        .map(|(i, (s, b, _))| text_item(10.0 + i as f64 * 0.5, s, *b))
        .collect();
    let spec = PdfSpec {
        title: name.into(),
        pages: vec![PageSpec {
            w_mm: 210.0,
            h_mm: 297.0,
            items,
        }],
        fonts: all_fonts(),
    };
    let pdf = Pdf::parse(&build(&spec, &blobs).unwrap()).unwrap();
    (pdf, owned)
}

fn report(name: &str) -> Report {
    let gs = groups(&shape::load(name));
    let (pdf, owned) = page_of(&gs, name);
    check_page(&pdf, &gs, &owned, name)
}

fn assert_exact(r: &Report, what: &str) {
    assert!(
        r.bad.is_empty(),
        "{what}: {} problems in {} strings, {} clusters:\n{}",
        r.bad.len(),
        r.strings,
        r.clusters,
        r.bad
            .iter()
            .take(40)
            .cloned()
            .collect::<Vec<_>>()
            .join("\n")
    );
}

// ------------------------------------------------------------- specs

#[test]
fn the_fixture_rows_themselves_cover_their_strings() {
    // Sanity of the oracle: the pieces of a fixture string hold exactly its
    // characters, less the ignorable ones.
    for name in shape::names() {
        for (source, _, rows) in groups(&shape::load(&name)) {
            if by_block_rule(&source) {
                continue;
            }
            let have: String = rows.iter().map(|r| r.text.as_str()).collect();
            let want: String = source.chars().filter(|&c| !is_ignorable(c)).collect();
            assert_eq!(
                sorted_chars(&have),
                sorted_chars(&want),
                "{name} {source:?}"
            );
        }
    }
}

#[test]
fn every_font_has_a_flate_cid_to_gid_stream_and_no_cid_zero_text() {
    let owned = fonts_owned();
    let blobs: Vec<&[u8]> = owned.iter().map(|v| v.as_slice()).collect();
    let gs = groups(&shape::load("catalog_ar"));
    let items: Vec<Item> = gs
        .iter()
        .enumerate()
        .map(|(i, (s, b, _))| text_item(10.0 + i as f64 * 0.5, s, *b))
        .collect();
    let spec = PdfSpec {
        title: "ar".into(),
        pages: vec![PageSpec {
            w_mm: 210.0,
            h_mm: 297.0,
            items,
        }],
        fonts: all_fonts(),
    };
    let bytes = build(&spec, &blobs).unwrap();
    assert!(bytes.starts_with(b"%PDF-1.4\n"), "the header stays 1.4");
    let pdf = Pdf::parse(&bytes).unwrap();
    let fonts = pdf.type0_fonts().unwrap();
    assert!(!fonts.is_empty());
    for f in &fonts {
        assert!(!f.cid_to_gid_identity, "{}: never /Identity", f.base_font);
        let map = f.cid_to_gid.as_ref().expect("a CIDToGIDMap stream");
        let obj = pdf.obj(f.cid_to_gid_obj.unwrap()).unwrap();
        let filter = obj.val.as_dict().and_then(|d| d.get("Filter"));
        assert_eq!(
            filter.and_then(Val::as_name),
            Some("FlateDecode"),
            "{}: the map is Flate",
            f.base_font
        );
        assert_eq!(map[0], 0, "CID 0 is glyph 0");
        assert!(!f.to_unicode.contains_key(&0), "CID 0 has no ToUnicode");
        let max_cid = *f.to_unicode.keys().max().unwrap_or(&0);
        assert!(map.len() > max_cid as usize, "the map reaches every CID");
        assert!(
            f.widths.keys().all(|&c| (c as usize) < map.len()),
            "/W only names CIDs in the map"
        );
        // Decision 14: marks are paths, not glyphs of the subset, so every
        // CID from 1 up is a carrier and has text.
        let missing: Vec<u32> = (1..map.len() as u32)
            .filter(|c| !f.to_unicode.contains_key(c))
            .collect();
        assert!(
            missing.is_empty(),
            "{}: CIDs with no ToUnicode entry: {missing:?}",
            f.base_font
        );
        // no CID is a duplicate of another pair: every glyph that has text
        // under two CIDs would show here as equal ToUnicode and equal gid
        let mut seen = BTreeSet::new();
        for (&cid, t) in &f.to_unicode {
            assert!(
                seen.insert((map[cid as usize], t.clone())),
                "{}: pair (gid {}, {t:?}) twice",
                f.base_font,
                map[cid as usize]
            );
        }
    }
    for (_, page) in pdf.pages() {
        let map = font_map(&pdf, page);
        for obj in text_objects(&pdf, page) {
            for p in obj.iter().filter(|p| map.contains_key(&p.font)) {
                assert!(p.glyphs.iter().all(|g| g.code != 0), "CID 0 written");
            }
        }
    }
}

#[test]
fn latin_builtin_and_german_catalog_stay_exact() {
    for name in ["latin", "builtin", "catalog_de"] {
        let r = report(name);
        assert!(r.clusters > 0, "{name}");
        assert_exact(&r, name);
    }
}

#[test]
fn each_arabic_fixture_string_alone_copies_back_exactly() {
    let mut strings = 0;
    let mut clusters = 0;
    let mut bad = Vec::new();
    for name in ["arabic", "marks", "dates", "catalog_ar"] {
        for group in groups(&shape::load(name)) {
            let gs = vec![group];
            let (pdf, owned) = page_of(&gs, name);
            let r = check_page(&pdf, &gs, &owned, name);
            strings += r.strings;
            clusters += r.clusters;
            bad.extend(r.bad);
        }
    }
    assert!(
        bad.is_empty(),
        "{} problems in {strings} strings:\n{}",
        bad.len(),
        bad.iter().take(40).cloned().collect::<Vec<_>>().join("\n")
    );
    // 112 Arabic fixture strings less the lone shadda in both weights,
    // which `a_lone_shadda_is_one_cid_on_glyph_zero_of_sans` covers.
    assert_eq!(strings, STRINGS_ALONE, "the strings checked");
    let _ = clusters;
}

/// 112 strings in the four Arabic-bearing files, less the two block-rule
/// rows (a lone shadda, regular and bold).
const STRINGS_ALONE: usize = 110;
/// The Arabic clusters of the whole `catalog_ar` page.
const CATALOG_AR_CLUSTERS: usize = 3166;

#[test]
fn the_whole_arabic_catalog_page_copies_back_exactly() {
    let r = report("catalog_ar");
    assert_exact(&r, "catalog_ar");
    assert_eq!(r.clusters, CATALOG_AR_CLUSTERS, "clusters checked");
}

#[test]
fn a_lone_shadda_is_one_cid_on_glyph_zero_of_sans() {
    let owned = fonts_owned();
    let blobs: Vec<&[u8]> = owned.iter().map(|v| v.as_slice()).collect();
    for bold in [false, true] {
        let spec = PdfSpec {
            title: String::new(),
            pages: vec![PageSpec {
                w_mm: 210.0,
                h_mm: 297.0,
                items: vec![text_item(20.0, "\u{651}", bold)],
            }],
            fonts: all_fonts(),
        };
        let pdf = Pdf::parse(&build(&spec, &blobs).unwrap()).unwrap();
        let pages = pdf.pages();
        let fonts = font_map(&pdf, pages[0].1);
        let drawn = &text_objects(&pdf, pages[0].1)[0];
        let g = &drawn[0].glyphs;
        assert_eq!(g.len(), 1);
        let f = &fonts[&drawn[0].font];
        assert_ne!(g[0].code, 0, "bold={bold}");
        assert_eq!(f.gid(g[0].code), Some(0));
        assert_eq!(
            f.to_unicode.get(&g[0].code).map(String::as_str),
            Some("\u{651}")
        );
    }
}

/// Draw `strings` as items of one page and return, per item, the drawn
/// glyphs with the font that drew them.
fn draw(strings: &[&str]) -> (Pdf, Vec<Vec<DrawnPiece>>, BTreeMap<String, Type0Font>) {
    let owned = fonts_owned();
    let blobs: Vec<&[u8]> = owned.iter().map(|v| v.as_slice()).collect();
    let spec = PdfSpec {
        title: String::new(),
        pages: vec![PageSpec {
            w_mm: 210.0,
            h_mm: 297.0,
            items: strings
                .iter()
                .enumerate()
                .map(|(i, s)| text_item(20.0 + i as f64 * 10.0, s, false))
                .collect(),
        }],
        fonts: all_fonts(),
    };
    let pdf = Pdf::parse(&build(&spec, &blobs).unwrap()).unwrap();
    let pages = pdf.pages();
    let objects = text_objects(&pdf, pages[0].1);
    let fonts = font_map(&pdf, pages[0].1);
    (pdf, objects, fonts)
}

/// The carrier text of every Type0 glyph of an item, read back, in logical
/// cluster order, per piece, compared with what the shaper says. The text
/// object holds the carriers only (decision 14), so a shaped glyph index
/// maps to a drawn one through the carriers.
fn item_texts(
    s: &str,
    drawn: &[DrawnPiece],
    fonts: &BTreeMap<String, Type0Font>,
) -> (String, Vec<Vec<u32>>) {
    let owned = fonts_owned();
    let blobs: Vec<&[u8]> = owned.iter().map(|v| v.as_slice()).collect();
    let shaped = shape_pieces(s, false, &all_fonts(), &blobs).unwrap();
    let mut all = String::new();
    let mut codes = Vec::new();
    assert_eq!(shaped.len(), drawn.len(), "{s:?}: pieces");
    for (sp, dp) in shaped.iter().zip(drawn) {
        let Some(f) = fonts.get(&dp.font) else {
            all.push_str(&sp.text);
            continue;
        };
        let clusters: Vec<u32> = sp.clusters.iter().map(|&c| c as u32).collect();
        let cs = clusters_of(&sp.text, &clusters, &sp.advances);
        let carriers: Vec<usize> = {
            let mut v: Vec<usize> = cs.iter().map(|c| c.carrier).collect();
            v.sort_unstable();
            v
        };
        assert_eq!(
            dp.glyphs.len(),
            carriers.len(),
            "{s:?}: the text object holds the carriers only"
        );
        for c in &cs {
            let at = carriers.iter().position(|&i| i == c.carrier).unwrap();
            let got = f.to_unicode.get(&dp.glyphs[at].code).cloned();
            assert_eq!(
                got.as_deref(),
                Some(c.text.as_str()),
                "{s:?}: carrier of piece {:?}",
                sp.text
            );
            all.push_str(&c.text);
        }
        codes.push(dp.glyphs.iter().map(|g| g.code).collect());
    }
    (all, codes)
}

#[test]
fn tahqeeq_twice_beside_the_parts_list_heading() {
    // Noto Sans Arabic draws ت ح ق ة and friends from shared bodies plus
    // dot glyphs, so one entry per glyph id cannot copy these back.
    let strings = ["تحقق", "قائمة القطع", "تحقق"];
    let (pdf, objects, fonts) = draw(&strings);
    let mut codes = Vec::new();
    for (s, drawn) in strings.iter().zip(&objects) {
        let (text, c) = item_texts(s, drawn, &fonts);
        assert_eq!(sorted_chars(&text), sorted_chars(s), "{s:?}");
        codes.push(c);
    }
    assert_eq!(codes[0], codes[2], "the same word reuses its CIDs");
    // CIDs come from a map stream and are numbered in order of first use
    for f in fonts.values() {
        assert!(f.cid_to_gid.is_some() && !f.cid_to_gid_identity);
    }
    let mut next: BTreeMap<&str, u32> = BTreeMap::new();
    for drawn in &objects {
        for p in drawn {
            let f = &fonts[&p.font];
            let n = next.entry(f.base_font.as_str()).or_insert(1);
            for g in &p.glyphs {
                assert_ne!(g.code, 0, "CID 0 is never written");
                if g.code >= *n {
                    assert_eq!(g.code, *n, "new CIDs count up from 1");
                    *n += 1;
                }
            }
        }
    }
    // No text-less CID in the content, and one path block per non-carrier
    // glyph of the fixture rows (all marks of these words have outlines).
    let owned = fonts_owned();
    let blobs: Vec<&[u8]> = owned.iter().map(|v| v.as_slice()).collect();
    let fixture = shape::load("arabic");
    let pages = pdf.pages();
    let items = content_items(&pdf.page_content(pages[0].1).unwrap());
    assert_eq!(items.len(), strings.len());
    for ((s, drawn), item) in strings.iter().zip(&objects).zip(&items) {
        for p in drawn {
            let f = &fonts[&p.font];
            for g in &p.glyphs {
                assert!(
                    f.to_unicode.contains_key(&g.code),
                    "{s:?}: text-less CID {} in the content",
                    g.code
                );
            }
        }
        // The shaper's pieces (checked against the fixtures elsewhere);
        // where a fixture row has the string, the fixture must agree.
        let count = |gids: &[u32], clusters: &[u32], advances: &[i32], blob: &[u8]| -> usize {
            let flags = support::shape::carrier_flags_of(clusters, advances);
            (0..flags.len())
                .filter(|&k| !flags[k] && !glyph_is_empty(blob, gids[k]))
                .count()
        };
        let want: usize = shape_pieces(s, false, &all_fonts(), &blobs)
            .unwrap()
            .iter()
            .filter(|p| p.face == "sans" || p.face == "arabic")
            .map(|p| {
                let gids: Vec<u32> = p.gids.iter().map(|&g| g as u32).collect();
                let cl: Vec<u32> = p.clusters.iter().map(|&c| c as u32).collect();
                let blob = &owned[blob_of(p.face, "regular")];
                count(&gids, &cl, &p.advances, blob)
            })
            .sum();
        let from_fixture: Option<usize> = {
            let rows: Vec<&ShapeRow> = fixture
                .iter()
                .filter(|r| r.source == *s && r.weight == "regular")
                .collect();
            (!rows.is_empty()).then(|| {
                rows.iter()
                    .filter(|r| r.face == "sans" || r.face == "arabic")
                    .map(|r| {
                        count(
                            &r.gids,
                            &r.clusters,
                            &r.advances,
                            &owned[blob_of(&r.face, &r.weight)],
                        )
                    })
                    .sum()
            })
        };
        if let Some(f) = from_fixture {
            assert_eq!(f, want, "{s:?}: fixture and shaper agree on the marks");
        }
        assert!(want > 0, "{s:?}: the word has marks");
        assert_eq!(
            item.marks().len(),
            want,
            "{s:?}: path blocks for the fixture's non-carrier glyphs"
        );
    }
    // every carrier text is exactly the logical text of its piece
    for (s, drawn) in strings.iter().zip(&objects) {
        let owned = fonts_owned();
        let blobs: Vec<&[u8]> = owned.iter().map(|v| v.as_slice()).collect();
        let shaped = shape_pieces(s, false, &all_fonts(), &blobs).unwrap();
        for (sp, dp) in shaped.iter().zip(drawn) {
            let f = &fonts[&dp.font];
            let clusters: Vec<u32> = sp.clusters.iter().map(|&c| c as u32).collect();
            // The text object holds the carriers only, in emitted order, so a
            // shaped glyph index maps to its position among the carriers.
            let flags = support::shape::carrier_flags_of(&clusters, &sp.advances);
            let joined: String = clusters_of(&sp.text, &clusters, &sp.advances)
                .iter()
                .map(|c| {
                    let pos = (0..c.carrier).filter(|&j| flags[j]).count();
                    f.to_unicode[&dp.glyphs[pos].code].clone()
                })
                .collect();
            assert_eq!(joined, sp.text, "{s:?}");
        }
    }
}

#[test]
fn uncovered_characters_get_one_cid_each_on_glyph_zero() {
    let strings = ["Part 图纸 A", "图 B"];
    let (_pdf, objects, fonts) = draw(&strings);
    assert_eq!(fonts.len(), 1, "only sans is used");
    let f = fonts.values().next().unwrap();
    let mut seen: BTreeMap<String, u32> = BTreeMap::new();
    let mut order = Vec::new();
    for drawn in &objects {
        for p in drawn {
            for g in &p.glyphs {
                if f.gid(g.code) == Some(0) {
                    assert_ne!(g.code, 0, "an uncovered character is not CID 0");
                    let t = f.to_unicode.get(&g.code).cloned().expect("its character");
                    assert_eq!(*seen.entry(t.clone()).or_insert(g.code), g.code, "{t:?}");
                    order.push(t);
                }
            }
        }
    }
    assert_eq!(order, ["图", "纸", "图"]);
    assert_eq!(seen.len(), 2);
    assert_ne!(seen["图"], seen["纸"], "one CID each");
}

#[test]
fn a_font_never_writes_cid_zero_and_builds_are_deterministic() {
    let owned = fonts_owned();
    let blobs: Vec<&[u8]> = owned.iter().map(|v| v.as_slice()).collect();
    let gs = groups(&shape::load("catalog_ar"));
    let items: Vec<Item> = gs
        .iter()
        .enumerate()
        .map(|(i, (s, b, _))| text_item(10.0 + i as f64 * 0.5, s, *b))
        .chain([
            text_item(280.0, "图纸 تحقق", false),
            text_item(285.0, "\u{651}", true),
        ])
        .collect();
    let spec = PdfSpec {
        title: "det".into(),
        pages: vec![PageSpec {
            w_mm: 210.0,
            h_mm: 297.0,
            items,
        }],
        fonts: all_fonts(),
    };
    let a = build(&spec, &blobs).unwrap();
    assert_eq!(a, build(&spec, &blobs).unwrap(), "two builds are equal");
    let pdf = Pdf::parse(&a).unwrap();
    let pages = pdf.pages();
    let fonts = font_map(&pdf, pages[0].1);
    for obj in text_objects(&pdf, pages[0].1) {
        for p in obj {
            if fonts.contains_key(&p.font) {
                assert!(p.glyphs.iter().all(|g| g.code != 0), "CID 0 written");
            }
        }
    }
}
