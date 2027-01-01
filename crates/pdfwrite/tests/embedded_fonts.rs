//! Embedded-mode text against the HarfBuzz fixtures (work package F1 of
//! docs/design/pdf-fonts.md, decisions 12 to 17).
//!
//! - Shaping: every fixture piece (text, face, direction, glyph ids,
//!   advances, offsets, clusters) equals what the writer shapes, before
//!   subsetting.
//! - Placement: in the written PDF, every glyph of a piece sits where the
//!   fixture's advances and offsets put it (`/W` plus `TJ` and `Ts`), and
//!   `/W` holds the original glyph's nominal advance.
//! - CIDs and ToUnicode (decision 16): each CID draws one glyph through the
//!   `/CIDToGIDMap` stream, CID 0 is never written, and in each fixture
//!   cluster the first glyph with an advance carries the cluster's whole
//!   logical text while the other glyphs carry none. Exact for every
//!   fixture file, Arabic included. `cid_specs.rs` checks the numbering.
//! - Structure: Type0 / CIDFontType2 / FontFile2, `%PDF-1.4`, a sound xref,
//!   determinism, the built-in "HEW" mark, and no panic on bad fonts.
//!
//! The fixtures' `clusters` column holds character indices into the piece
//! (hb-shape's default), not byte offsets.

mod support;

use std::collections::BTreeMap;

use pdfwrite::{Align, Face, FontRef, Item, PageSpec, PdfError, PdfSpec, build, shape_pieces};
use support::pdf::{Pdf, Type0Font, Val};
use support::pdf::{content_items, glyph_is_empty, sfnt_table};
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

#[test]
fn a_lone_mark_follows_decision_6_not_the_fixture() {
    let owned = fonts_owned();
    let blobs: Vec<&[u8]> = owned.iter().map(|v| v.as_slice()).collect();
    let p = shape_pieces("\u{651}", false, &all_fonts(), &blobs).unwrap();
    assert_eq!(p.len(), 1);
    assert_eq!((p[0].face, p[0].gids.as_slice()), ("sans", &[0u16][..]));
}

#[test]
fn shaping_matches_every_fixture_piece() {
    let owned = fonts_owned();
    let blobs: Vec<&[u8]> = owned.iter().map(|v| v.as_slice()).collect();
    let fonts = all_fonts();
    let mut mismatches = Vec::new();
    let mut checked = 0;
    for name in shape::names() {
        for (source, bold, rows) in groups(&shape::load(&name)) {
            if by_block_rule(&source) {
                continue;
            }
            let got = shape_pieces(&source, bold, &fonts, &blobs).unwrap();
            let want: Vec<String> = rows
                .iter()
                .map(|r| {
                    format!(
                        "{:?} {} {} g{:?} a{:?} x{:?} y{:?} c{:?}",
                        r.text,
                        r.face,
                        r.direction,
                        r.gids,
                        r.advances,
                        r.x_offsets,
                        r.y_offsets,
                        r.clusters
                    )
                })
                .collect();
            let have: Vec<String> = got
                .iter()
                .map(|p| {
                    format!(
                        "{:?} {} {} g{:?} a{:?} x{:?} y{:?} c{:?}",
                        p.text,
                        p.face,
                        if p.rtl { "rtl" } else { "ltr" },
                        p.gids.iter().map(|&g| g as u32).collect::<Vec<_>>(),
                        p.advances,
                        p.x_offsets,
                        p.y_offsets,
                        p.clusters.iter().map(|&c| c as u32).collect::<Vec<_>>()
                    )
                })
                .collect();
            checked += 1;
            if want != have {
                mismatches.push(format!(
                    "{name} {source:?} bold={bold}\n  want {want:#?}\n  have {have:#?}"
                ));
            }
        }
    }
    assert!(checked > 100, "only {checked} fixture strings");
    assert!(
        mismatches.is_empty(),
        "{} of {checked} strings differ from HarfBuzz:\n{}",
        mismatches.len(),
        mismatches.join("\n")
    );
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
    x: f64,
    rise: f64,
}

/// One piece as drawn: everything shown after one `Tf`, and its advance.
#[derive(Debug, Clone)]
struct DrawnPiece {
    font: String,
    glyphs: Vec<Drawn>,
    /// Pen position at the piece's `Tf`, 1/1000 em from the text origin.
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

/// Build one PDF holding every (source, weight) of a fixture file, one item
/// each, all on one page, with all four fonts.
fn build_fixture_pdf(name: &str) -> (Vec<(String, bool, Vec<ShapeRow>)>, Pdf) {
    let owned = fonts_owned();
    let blobs: Vec<&[u8]> = owned.iter().map(|v| v.as_slice()).collect();
    let gs = groups(&shape::load(name));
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
    let bytes = build(&spec, &blobs).unwrap();
    (gs, Pdf::parse(&bytes).unwrap())
}

// ------------------------------------------------------------ placement

#[test]
fn glyphs_sit_where_the_fixtures_put_them() {
    // Carriers are text glyphs where the fixtures put them (decision 14
    // keeps them as they are). Every other glyph is a mark: not in the text
    // object, no `Ts`, and drawn as one path block after the item's `ET`
    // whose translate is the fixture's pen position plus x offset, and y
    // offset, in font units.
    let owned = fonts_owned();
    let mut marks_checked = 0;
    let mut items_skipped = 0;
    for name in shape::names() {
        let (gs, pdf) = build_fixture_pdf(&name);
        let pages = pdf.pages();
        let fonts = font_map(&pdf, pages[0].1);
        let objects = text_objects(&pdf, pages[0].1);
        let items = content_items(&pdf.page_content(pages[0].1).unwrap());
        assert_eq!(objects.len(), gs.len(), "{name}: one text object per item");
        assert_eq!(items.len(), gs.len(), "{name}: one content item per item");
        // Each CID draws one original glyph; a glyph may have several CIDs.
        let mut gid_of: BTreeMap<(String, u32), u32> = BTreeMap::new();
        for (((source, _bold, rows), drawn), item) in gs.iter().zip(&objects).zip(&items) {
            if by_block_rule(source) {
                continue;
            }
            assert_eq!(rows.len(), drawn.len(), "{name} {source:?}: pieces");
            // Expected mark translates, in emitted order, and whether the
            // pen is known (a built-in piece's width is not read here).
            let mut want_marks: Vec<(f64, f64)> = Vec::new();
            let mut item_pen = 0.0;
            let mut pen_known = true;
            for (row, piece) in rows.iter().zip(drawn) {
                let ctx = format!("{name} {source:?} piece {} {:?}", row.piece, row.text);
                if row.face == "symbol" || row.face == "dingbats" {
                    assert!(!fonts.contains_key(&piece.font), "{ctx}: built-in font");
                    assert_eq!(piece.glyphs.len(), row.text.chars().count(), "{ctx}");
                    pen_known = false;
                    continue;
                }
                let font = fonts
                    .get(&piece.font)
                    .unwrap_or_else(|| panic!("{ctx}: Type0"));
                assert!(
                    font.base_font.contains(if row.face == "arabic" {
                        "NotoSansArabic"
                    } else {
                        "NotoSans-"
                    }),
                    "{ctx}: {}",
                    font.base_font
                );
                let blob = &owned[blob_of(&row.face, &row.weight)];
                let flags = carrier_flags(row);
                let carriers: Vec<usize> = (0..flags.len()).filter(|&i| flags[i]).collect();
                assert_eq!(
                    piece.glyphs.len(),
                    carriers.len(),
                    "{ctx}: the text object holds the carriers only"
                );
                let start = piece.start;
                // The pen before each glyph, over all glyphs, marks included.
                let mut pens = Vec::with_capacity(row.gids.len());
                let mut pen = 0.0;
                for &advance in &row.advances[..row.gids.len()] {
                    pens.push(pen);
                    pen += advance as f64;
                }
                for (pk, g) in piece.glyphs.iter().enumerate() {
                    let k = carriers[pk];
                    let want_x = pens[k] + row.x_offsets[k] as f64;
                    assert!(
                        (g.x - start - want_x).abs() < 0.01,
                        "{ctx}: glyph {k} x {} want {want_x}",
                        g.x - start
                    );
                    assert!(
                        (g.rise - row.y_offsets[k] as f64).abs() < 0.05,
                        "{ctx}: glyph {k} rise {} want {}",
                        g.rise,
                        row.y_offsets[k]
                    );
                    // /W holds the original glyph's nominal advance.
                    assert_eq!(
                        font.width(g.code),
                        hmtx_advance(blob, row.gids[k]) as f64,
                        "{ctx}: /W of glyph {k}"
                    );
                    assert_ne!(g.code, 0, "{ctx}: glyph {k} written as CID 0");
                    assert!(font.gid(g.code).is_some(), "{ctx}: CID past the map");
                    let key = (font.base_font.clone(), g.code);
                    let gid = row.gids[k];
                    assert_eq!(*gid_of.entry(key).or_insert(gid), gid, "{ctx}: CID reused");
                }
                // A mark moves the pen by its advance through a `TJ`
                // adjustment, so the piece still advances by the full sum.
                let sum: i32 = row.advances.iter().sum();
                assert!(
                    (piece.advance - sum as f64).abs() < 0.01,
                    "{ctx}: advance {} want {sum}",
                    piece.advance
                );
                for k in 0..row.gids.len() {
                    if !flags[k] && !glyph_is_empty(blob, row.gids[k]) {
                        want_marks.push((
                            item_pen + pens[k] + row.x_offsets[k] as f64,
                            row.y_offsets[k] as f64,
                        ));
                    }
                }
                item_pen += sum as f64;
            }
            let ctx = format!("{name} {source:?}");
            assert_eq!(
                item.marks().len(),
                want_marks.len(),
                "{ctx}: one path block per non-carrier glyph"
            );
            if let Some(b) = &item.block {
                // text matrix times size over units-per-em (1000)
                let want = item.expected_block_cm(1000.0);
                for (a, w) in b.cm.iter().zip(want) {
                    assert!(
                        (a - w).abs() < 0.001,
                        "{ctx}: outer cm {:?} want {want:?}",
                        b.cm
                    );
                }
                assert!(b.stray.is_empty(), "{ctx}: stray {:?}", b.stray);
            }
            if !pen_known {
                items_skipped += 1;
                continue;
            }
            for (k, (m, (wx, wy))) in item.marks().iter().zip(&want_marks).enumerate() {
                assert!(m.is_translation(), "{ctx}: mark {k} cm {:?}", m.cm);
                assert!(m.stray.is_empty(), "{ctx}: mark {k} stray {:?}", m.stray);
                let (x, y) = m.translate();
                assert!(
                    (x - wx).abs() < 0.01 && (y - wy).abs() < 0.01,
                    "{ctx}: mark {k} at ({x}, {y}) want ({wx}, {wy})"
                );
                marks_checked += 1;
            }
        }
    }
    assert!(marks_checked > 100, "marks checked: {marks_checked}");
    assert!(
        items_skipped <= 8,
        "items with built-in pieces: {items_skipped}"
    );
}

// ------------------------------------------------------------ ToUnicode

/// For each fixture cluster: its carrier (the first glyph in emitted order
/// with a nonzero advance, else its first glyph) has the cluster's logical
/// text in ToUnicode, and every other glyph has no entry. Returns
/// (clusters, mismatches).
fn to_unicode_check(gs: &[(String, bool, Vec<ShapeRow>)], pdf: &Pdf) -> (usize, Vec<String>) {
    let pages = pdf.pages();
    let fonts = font_map(pdf, pages[0].1);
    let objects = text_objects(pdf, pages[0].1);
    let mut total = 0;
    let mut bad = Vec::new();
    for ((source, _, rows), drawn) in gs.iter().zip(&objects) {
        if by_block_rule(source) {
            continue;
        }
        for (row, piece) in rows.iter().zip(drawn) {
            let Some(font) = fonts.get(&piece.font) else {
                continue;
            };
            let flags = carrier_flags(row);
            let carriers = flags.iter().filter(|&&f| f).count();
            if piece.glyphs.len() != carriers {
                bad.push(format!(
                    "{source:?}: {} glyphs in the text object, want the {carriers} carriers",
                    piece.glyphs.len()
                ));
                continue;
            }
            let chars: Vec<char> = row.text.chars().collect();
            let mut starts: Vec<u32> = row.clusters.clone();
            starts.sort_unstable();
            starts.dedup();
            for (k, &c) in starts.iter().enumerate() {
                let end = starts.get(k + 1).map_or(chars.len(), |&e| e as usize);
                let want: String = chars[c as usize..end].iter().collect();
                let idx: Vec<usize> = (0..row.clusters.len())
                    .filter(|&i| row.clusters[i] == c)
                    .collect();
                let carrier = idx
                    .iter()
                    .copied()
                    .find(|&i| row.advances[i] != 0)
                    .unwrap_or(idx[0]);
                total += 1;
                // The text object holds the carriers only, in emitted order,
                // so a shaped glyph index maps to its position among them.
                // Marks are paths and have no glyph there.
                for &i in &idx {
                    if i != carrier {
                        continue;
                    }
                    let pos = (0..i).filter(|&j| flags[j]).count();
                    let got = font.to_unicode.get(&piece.glyphs[pos].code);
                    if got != Some(&want) {
                        bad.push(format!(
                            "{source:?} cluster {want:?}: glyph {i} (carrier {carrier}) -> {got:?}"
                        ));
                    }
                }
            }
        }
    }
    (total, bad)
}

#[test]
fn to_unicode_matches_fixture_clusters_for_latin_greek_cyrillic() {
    for name in ["latin", "builtin", "catalog_de"] {
        let (gs, pdf) = build_fixture_pdf(name);
        let (total, bad) = to_unicode_check(&gs, &pdf);
        assert!(total > 0);
        assert!(bad.is_empty(), "{name}: {bad:#?}");
    }
}

#[test]
fn to_unicode_matches_fixture_clusters_for_arabic() {
    // Noto Sans Arabic draws dotted letters as a dotless body plus a dot
    // glyph, and the bodies are shared between letters. With one CID per
    // (glyph, text) pair this is exact, both for each file built as one
    // page and for each string on a page of its own.
    let owned = fonts_owned();
    let blobs: Vec<&[u8]> = owned.iter().map(|v| v.as_slice()).collect();
    let mut strings = 0;
    for name in ["arabic", "marks", "dates", "catalog_ar"] {
        let (gs, pdf) = build_fixture_pdf(name);
        let (total, bad) = to_unicode_check(&gs, &pdf);
        assert!(total > 0);
        assert!(bad.is_empty(), "{name} as one page: {bad:#?}");
        for group in gs {
            let spec = PdfSpec {
                title: String::new(),
                pages: vec![PageSpec {
                    w_mm: 210.0,
                    h_mm: 297.0,
                    items: vec![text_item(20.0, &group.0, group.1)],
                }],
                fonts: all_fonts(),
            };
            let pdf = Pdf::parse(&build(&spec, &blobs).unwrap()).unwrap();
            let (_, bad) = to_unicode_check(std::slice::from_ref(&group), &pdf);
            assert!(bad.is_empty(), "{name} {:?} alone: {bad:#?}", group.0);
            strings += usize::from(!by_block_rule(&group.0));
        }
    }
    // 112 strings less the lone shadda in both weights (see `BLOCK_RULE_STRINGS`).
    assert_eq!(strings, 110, "every Arabic fixture string");
}

// ------------------------------------------------------------ structure

fn embedded_sample() -> (PdfSpec, Vec<Vec<u8>>) {
    let items = vec![
        text_item(20.0, "قائمة القطع", true),
        text_item(30.0, "صفحة 3 من 5 · بلاطة B3", false),
        text_item(40.0, "Zażółć ⅜ Привет", false),
        Item::Text {
            x: 200.0,
            y: 50.0,
            size_mm: 2.4,
            bold: true,
            text: "HEW".into(),
            gray: 0.5,
            align: Align::Right,
            rotate_deg: 0.0,
            builtin: true,
        },
        Item::Text {
            x: 100.0,
            y: 100.0,
            size_mm: 2.0,
            bold: false,
            text: "✂ قص".into(),
            gray: 0.0,
            align: Align::Center,
            rotate_deg: 90.0,
            builtin: false,
        },
    ];
    let spec = PdfSpec {
        title: "قائمة — Müller".into(),
        pages: vec![
            PageSpec {
                w_mm: 210.0,
                h_mm: 297.0,
                items,
            },
            PageSpec {
                w_mm: 210.0,
                h_mm: 297.0,
                items: vec![text_item(20.0, "Plain text", false)],
            },
        ],
        fonts: all_fonts(),
    };
    (spec, fonts_owned())
}

#[test]
fn embedded_structure_is_well_formed_and_deterministic() {
    let (spec, owned) = embedded_sample();
    let blobs: Vec<&[u8]> = owned.iter().map(|v| v.as_slice()).collect();
    let a = build(&spec, &blobs).unwrap();
    let b = build(&spec, &blobs).unwrap();
    assert_eq!(a, b, "deterministic");
    assert!(a.starts_with(b"%PDF-1.4\n"));
    let pdf = Pdf::parse(&a).unwrap();
    // xref offsets land on their objects.
    let tail = String::from_utf8_lossy(&a[a.len() - 64..]).to_string();
    let xref_at: usize = tail
        .rsplit("startxref\n")
        .next()
        .unwrap()
        .trim_end_matches("\n%%EOF\n")
        .trim()
        .parse()
        .unwrap();
    let table = String::from_utf8_lossy(&a[xref_at..]).to_string();
    let mut n = 0;
    for (i, line) in table.lines().skip(2).enumerate() {
        if line.starts_with("trailer") {
            break;
        }
        if i == 0 {
            continue;
        }
        let off: usize = line[..10].parse().unwrap();
        assert!(
            a[off..].starts_with(format!("{i} 0 obj").as_bytes()),
            "object {i}"
        );
        n = i;
    }
    // Font objects come after every page object (decision 15).
    let fonts = pdf.type0_fonts().unwrap();
    let mut names: Vec<&str> = fonts.iter().map(|f| &f.base_font[7..]).collect();
    names.sort_unstable();
    assert_eq!(names.len(), 3, "{names:?}");
    assert_eq!(
        names,
        [
            "NotoSans-Regular",
            "NotoSansArabic-Bold",
            "NotoSansArabic-Regular"
        ]
    );
    let last_page = pdf.pages().iter().map(|(n, _)| *n).max().unwrap();
    for f in &fonts {
        assert!(f.obj > last_page);
        assert!(f.obj as usize <= n);
        assert_eq!(f.encoding, "Identity-H");
        assert_eq!(f.cid_subtype, "CIDFontType2");
        assert!(
            !f.cid_to_gid_identity,
            "a /CIDToGIDMap stream, not /Identity"
        );
        assert_eq!(
            f.cid_to_gid.as_ref().map(|m| m[0]),
            Some(0),
            "CID 0 is glyph 0"
        );
        let ff = f.font_file2.as_ref().expect("FontFile2");
        assert_eq!(&ff[..4], &[0, 1, 0, 0]);
        assert!(ff.len() < 40_000, "subset is small: {}", ff.len());
        assert!(!f.to_unicode.is_empty());
        let tag = &f.base_font[..7];
        assert!(tag.ends_with('+') && tag[..6].chars().all(|c| c.is_ascii_uppercase()));
    }
    // Both pages list the embedded fonts beside the four built-ins.
    for (_, page) in pdf.pages() {
        let map = font_map(&pdf, page);
        assert_eq!(map.len(), 3);
        let res = pdf.get(page, "Resources").and_then(Val::as_dict).unwrap();
        let fd = pdf.get(res, "Font").and_then(Val::as_dict).unwrap();
        for k in ["F1", "F2", "F3", "F4"] {
            assert!(fd.contains_key(k));
        }
    }
    // The HEW mark stays Helvetica-Bold; the scissors stay ZapfDingbats.
    let content = pdf.page_content(pdf.pages()[0].1).unwrap();
    let content = String::from_utf8_lossy(&content);
    assert!(content.contains("/F2 6.8031 Tf (HEW) Tj"), "{content}");
    assert!(content.contains("/F4 5.6693 Tf (\") Tj"), "{content}");
    // Plain Latin on page 2 is Noto Sans too: the mode is per document.
    let objects = text_objects(&pdf, pdf.pages()[1].1);
    let map = font_map(&pdf, pdf.pages()[1].1);
    assert!(objects[0].iter().all(|p| map.contains_key(&p.font)));
    // Title: UTF-16BE with a byte-order mark (decision 17).
    let info = pdf
        .objs
        .values()
        .filter_map(|o| o.val.as_dict())
        .find(|d| d.contains_key("Producer"))
        .unwrap();
    let Some(Val::Str(t)) = info.get("Title") else {
        panic!()
    };
    assert_eq!(&t[..2], &[0xFE, 0xFF]);
    let units: Vec<u16> = t[2..]
        .chunks(2)
        .map(|p| u16::from_be_bytes([p[0], p[1]]))
        .collect();
    assert_eq!(String::from_utf16(&units).unwrap(), "قائمة — Müller");
}

#[test]
fn alignment_uses_the_shaped_width() {
    let owned = fonts_owned();
    let blobs: Vec<&[u8]> = owned.iter().map(|v| v.as_slice()).collect();
    let row = &shape::load("latin")[0];
    let width_units: i32 = row.advances.iter().sum();
    let make = |align| PdfSpec {
        title: String::new(),
        pages: vec![PageSpec {
            w_mm: 210.0,
            h_mm: 297.0,
            items: vec![Item::Text {
                x: 100.0,
                y: 50.0,
                size_mm: 4.0,
                bold: false,
                text: row.source.clone(),
                gray: 0.0,
                align,
                rotate_deg: 0.0,
                builtin: false,
            }],
        }],
        fonts: all_fonts(),
    };
    let td_x = |align| {
        let pdf = Pdf::parse(&build(&make(align), &blobs).unwrap()).unwrap();
        let c = pdf.page_content(pdf.pages()[0].1).unwrap();
        let c = String::from_utf8_lossy(&c).to_string();
        let toks: Vec<&str> = c.split_whitespace().collect();
        let td = toks.iter().position(|t| *t == "Td").unwrap();
        toks[td - 2].parse::<f64>().unwrap()
    };
    let width_pt = width_units as f64 / 1000.0 * 4.0 * 72.0 / 25.4;
    let left = td_x(Align::Left);
    assert!((left - td_x(Align::Center) - width_pt / 2.0).abs() < 1e-3);
    assert!((left - td_x(Align::Right) - width_pt).abs() < 1e-3);
}

#[test]
fn uncovered_characters_are_glyph_zero_of_sans_with_their_text() {
    // Han belongs to the Japanese face; no font for it is handed in here.
    let owned = fonts_owned();
    let blobs: Vec<&[u8]> = owned.iter().map(|v| v.as_slice()).collect();
    let pieces = shape_pieces("图 ok", false, &all_fonts(), &blobs).unwrap();
    assert_eq!(pieces.len(), 1);
    assert_eq!(pieces[0].face, "sans");
    assert_eq!(pieces[0].gids[0], 0);
    let spec = PdfSpec {
        title: String::new(),
        pages: vec![PageSpec {
            w_mm: 210.0,
            h_mm: 297.0,
            items: vec![text_item(20.0, "图 ok", false)],
        }],
        fonts: all_fonts(),
    };
    let pdf = Pdf::parse(&build(&spec, &blobs).unwrap()).unwrap();
    let fonts = pdf.type0_fonts().unwrap();
    assert_eq!(fonts.len(), 1);
    let f = &fonts[0];
    assert!(!f.to_unicode.contains_key(&0), "CID 0 has no text");
    let cid = f
        .to_unicode
        .iter()
        .find(|(_, t)| t.as_str() == "图")
        .map(|(&c, _)| c)
        .expect("a CID copying as 图");
    assert_eq!(f.gid(cid), Some(0), "drawn with glyph 0");
}

#[test]
fn ignorable_characters_draw_nothing() {
    let owned = fonts_owned();
    let blobs: Vec<&[u8]> = owned.iter().map(|v| v.as_slice()).collect();
    let with = shape_pieces("A\u{200E}B\u{200B}", false, &all_fonts(), &blobs).unwrap();
    let without = shape_pieces("AB", false, &all_fonts(), &blobs).unwrap();
    assert_eq!(with[0].gids, without[0].gids);
    // A string of only ignorables draws nothing and writes no font.
    let spec = PdfSpec {
        title: String::new(),
        pages: vec![PageSpec {
            w_mm: 210.0,
            h_mm: 297.0,
            items: vec![text_item(20.0, "\u{200F}\u{200E}", false)],
        }],
        fonts: all_fonts(),
    };
    let pdf = Pdf::parse(&build(&spec, &blobs).unwrap()).unwrap();
    assert!(pdf.type0_fonts().unwrap().is_empty());
}

#[test]
fn a_missing_weight_falls_back_to_the_other_one() {
    let owned = fonts_owned();
    let blobs: Vec<&[u8]> = owned.iter().map(|v| v.as_slice()).collect();
    let regular_only = [FontRef {
        face: Face::Sans,
        bold: false,
        blob: 0,
    }];
    let p = shape_pieces("Hew", true, &regular_only, &blobs).unwrap();
    let q = shape_pieces("Hew", false, &all_fonts(), &blobs).unwrap();
    assert_eq!(p, q);
}

#[test]
fn bad_fonts_are_errors_not_panics() {
    let owned = fonts_owned();
    let truncated = &owned[0][..2000];
    let garbage = vec![0xAB; 5000];
    let header_only = [0u8, 1, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0];
    for bad in [truncated, &garbage[..], &header_only[..], &[][..]] {
        let blobs: Vec<&[u8]> = vec![bad];
        let fonts = [FontRef {
            face: Face::Sans,
            bold: false,
            blob: 0,
        }];
        let spec = PdfSpec {
            title: String::new(),
            pages: vec![PageSpec {
                w_mm: 210.0,
                h_mm: 297.0,
                items: vec![text_item(20.0, "Zażółć", false)],
            }],
            fonts: fonts.to_vec(),
        };
        assert_eq!(build(&spec, &blobs), Err(PdfError::BadFont(0)));
        // step_for reads the cmap itself: no glyph, no panic.
        for ch in ['A', 'ا', '3', '→'] {
            let _ = pdfwrite::step_for(ch, Face::Sans, &fonts, &blobs);
        }
    }
    // A missing blob is the same error images give.
    let spec = PdfSpec {
        title: String::new(),
        pages: vec![PageSpec {
            w_mm: 210.0,
            h_mm: 297.0,
            items: vec![],
        }],
        fonts: vec![FontRef {
            face: Face::Arabic,
            bold: true,
            blob: 7,
        }],
    };
    assert_eq!(build(&spec, &[]), Err(PdfError::MissingBlob(7)));
}

/// Decision 14 reads outlines from `glyf` and `loca` of the caller's font, so
/// damage there must never panic, whatever the build then says: either a
/// readable PDF (a mark that cannot be read is a text glyph) or `BadFont`.
#[test]
fn truncated_and_garbage_glyf_and_loca_never_panic() {
    let owned = fonts_owned();
    let strings = [
        "قائمة القطع",
        "لا يُمكِنُ الله",
        "\u{64E}\u{651} \u{627}",
        "e\u{301} A\u{308} Zażółć",
    ];
    let mut variants: Vec<(String, usize, Vec<u8>)> = Vec::new();
    for (b, font) in owned.iter().enumerate() {
        let (glyf, glyf_len) = sfnt_table(font, b"glyf").unwrap();
        let (loca, loca_len) = sfnt_table(font, b"loca").unwrap();
        let fill = |from: usize, len: usize, v: u8| {
            let mut f = font.clone();
            f[from..from + len].fill(v);
            f
        };
        let mut reversed = font.clone();
        let longs = loca_len / 4;
        for i in 0..longs / 2 {
            let (x, y) = (loca + 4 * i, loca + 4 * (longs - 1 - i));
            for k in 0..4 {
                reversed.swap(x + k, y + k);
            }
        }
        let mut huge = font.clone();
        for i in 0..longs {
            huge[loca + 4 * i..loca + 4 * i + 4].copy_from_slice(&0xFFFF_FFF0u32.to_be_bytes());
        }
        variants.extend([
            (
                "glyf cut in half".into(),
                b,
                font[..glyf + glyf_len / 2].to_vec(),
            ),
            ("glyf cut to one byte".into(), b, font[..glyf + 1].to_vec()),
            ("font cut at glyf".into(), b, font[..glyf].to_vec()),
            (
                "font cut inside loca".into(),
                b,
                font[..loca + loca_len / 2].to_vec(),
            ),
            ("glyf all 0xAB".into(), b, fill(glyf, glyf_len, 0xAB)),
            ("glyf all 0xFF".into(), b, fill(glyf, glyf_len, 0xFF)),
            ("glyf all zero".into(), b, fill(glyf, glyf_len, 0)),
            ("loca all 0xAB".into(), b, fill(loca, loca_len, 0xAB)),
            ("loca all zero".into(), b, fill(loca, loca_len, 0)),
            ("loca reversed".into(), b, reversed),
            ("loca past the end".into(), b, huge),
        ]);
        // Every glyph entry's first bytes garbage: contour counts and
        // bounding boxes that the data cannot back.
        let mut heads = font.clone();
        let mut at = glyf;
        while at + 12 < glyf + glyf_len {
            heads[at..at + 10].fill(0x7F);
            at += 64;
        }
        variants.push(("glyph headers garbage".into(), b, heads));
    }
    for (what, b, bad) in &variants {
        let mut blobs: Vec<&[u8]> = owned.iter().map(|v| v.as_slice()).collect();
        blobs[*b] = bad;
        let items: Vec<Item> = strings
            .iter()
            .enumerate()
            .flat_map(|(i, s)| {
                [
                    text_item(20.0 + 10.0 * i as f64, s, false),
                    text_item(25.0 + 10.0 * i as f64, s, true),
                ]
            })
            .collect();
        let spec = PdfSpec {
            title: String::new(),
            pages: vec![PageSpec {
                w_mm: 210.0,
                h_mm: 297.0,
                items,
            }],
            fonts: all_fonts(),
        };
        match build(&spec, &blobs) {
            Ok(bytes) => {
                Pdf::parse(&bytes).unwrap_or_else(|e| panic!("{what} (blob {b}): {e}"));
            }
            Err(PdfError::BadFont(_)) => {}
            Err(e) => panic!("{what} (blob {b}): {e:?}"),
        }
    }
}

#[test]
fn random_strings_never_panic() {
    // A small deterministic sweep; F6 adds the property test proper.
    let owned = fonts_owned();
    let blobs: Vec<&[u8]> = owned.iter().map(|v| v.as_slice()).collect();
    let pools: [&[u32]; 6] = [
        &[0x20, 0x41, 0x7A, 0x33, 0xB7, 0x2192, 0x2702, 0x215C],
        &[0x627, 0x644, 0x628, 0x64E, 0x651, 0x660, 0x640, 0x60C],
        &[0x200E, 0x200F, 0x61C, 0x200D, 0xFEFF, 0x202E, 0x2067],
        &[0x301, 0x5D0, 0x65E5, 0x1F600, 0x28, 0x29, 0x5B],
        &[0x41F, 0x3B1, 0x142, 0x130, 0x2032, 0x2212, 0xA7CE],
        &[0x9, 0xA, 0x0, 0xFFFD, 0x10FFFF, 0xE000],
    ];
    let mut seed: u64 = 0x9E37_79B9_7F4A_7C15;
    let mut next = || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed
    };
    let mut items = Vec::new();
    for i in 0..400 {
        let len = (next() % 24) as usize;
        let s: String = (0..len)
            .filter_map(|_| {
                let pool = pools[(next() % pools.len() as u64) as usize];
                char::from_u32(pool[(next() % pool.len() as u64) as usize])
            })
            .collect();
        items.push(Item::Text {
            x: 10.0,
            y: 10.0 + (i % 50) as f64,
            size_mm: 3.0,
            bold: i % 2 == 0,
            text: s,
            gray: 0.0,
            align: [Align::Left, Align::Center, Align::Right][i % 3],
            rotate_deg: if i % 7 == 0 { 90.0 } else { 0.0 },
            builtin: false,
        });
    }
    let spec = PdfSpec {
        title: "random".into(),
        pages: vec![PageSpec {
            w_mm: 210.0,
            h_mm: 297.0,
            items,
        }],
        fonts: all_fonts(),
    };
    let bytes = build(&spec, &blobs).unwrap();
    Pdf::parse(&bytes).unwrap();
}
