//! Marks as paths (decision 14, design answers 4): a shaped glyph that
//! carries no text (every non-carrier glyph of a cluster) is not written in
//! the text object. After the item's `ET` it is one filled path, in font
//! units, read from `glyf` through `loca` of the font the caller passed.
//!
//! - `mark_outlines_have_the_glyf_header_bounds`: for every glyph id that
//!   occurs as a non-carrier in the Arabic fixtures, in both weights, the
//!   min and max of the points the reader returns equal the bounding box in
//!   that glyph's `glyf` header.
//! - `an_unreadable_mark_glyph_falls_back_to_a_text_glyph`: a font whose mark
//!   glyph cannot be read still builds, and that mark is a text glyph with a
//!   CID and no ToUnicode entry, while every other mark is still a path.
//!
//! The raster oracle for the same decision is `mark_raster.rs`.

mod support;

use std::collections::BTreeSet;

use pdfwrite::{Align, Face, FontRef, Item, PageSpec, PdfSpec, build};
use support::pdf::{Pdf, content_items, glyf_range, glyph_header_bbox, glyph_is_empty};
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
    (0..4)
        .map(|i| FontRef {
            face: if i < 2 { Face::Sans } else { Face::Arabic },
            bold: i % 2 == 1,
            blob: i,
        })
        .collect()
}

fn blob_of(face: &str, weight: &str) -> usize {
    match (face, weight) {
        ("sans", "regular") => 0,
        ("sans", "bold") => 1,
        ("arabic", "regular") => 2,
        _ => 3,
    }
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

fn spec_of(items: Vec<Item>) -> PdfSpec {
    PdfSpec {
        title: "marks".into(),
        pages: vec![PageSpec {
            w_mm: 210.0,
            h_mm: 297.0,
            items,
        }],
        fonts: all_fonts(),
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

/// A lone U+0651 is Uncovered glyph 0 of the Sans face, not a mark.
fn by_block_rule(source: &str) -> bool {
    source == "\u{651}"
}

#[test]
fn mark_outlines_have_the_glyf_header_bounds() {
    let owned = fonts_owned();
    let blobs: Vec<&[u8]> = owned.iter().map(|v| v.as_slice()).collect();
    let mut checked: BTreeSet<(usize, u32)> = BTreeSet::new();
    let mut bad = Vec::new();
    let mut marks = 0;
    for name in ["arabic", "marks", "dates", "catalog_ar"] {
        let gs: Vec<_> = groups(&shape::load(name))
            .into_iter()
            .filter(|(s, _, _)| !by_block_rule(s))
            .collect();
        let items: Vec<Item> = gs
            .iter()
            .enumerate()
            .map(|(i, (s, b, _))| text_item(10.0 + i as f64 * 0.5, s, *b))
            .collect();
        let pdf = Pdf::parse(&build(&spec_of(items), &blobs).unwrap()).unwrap();
        let pages = pdf.pages();
        let content = content_items(&pdf.page_content(pages[0].1).unwrap());
        assert_eq!(content.len(), gs.len(), "{name}: one item per string");
        for ((source, _bold, rows), item) in gs.iter().zip(&content) {
            // Non-carrier glyphs with an outline, in emitted order.
            let mut want: Vec<(usize, u32)> = Vec::new();
            for row in rows {
                if row.face != "sans" && row.face != "arabic" {
                    continue;
                }
                let b = blob_of(&row.face, &row.weight);
                let flags = carrier_flags(row);
                for k in 0..flags.len() {
                    if !flags[k] && !glyph_is_empty(&owned[b], row.gids[k]) {
                        want.push((b, row.gids[k]));
                    }
                }
            }
            if item.marks().len() != want.len() {
                bad.push(format!(
                    "{name} {source:?}: {} path blocks, want {}",
                    item.marks().len(),
                    want.len()
                ));
                continue;
            }
            for (m, &(b, gid)) in item.marks().iter().zip(&want) {
                marks += 1;
                checked.insert((b, gid));
                let hdr = glyph_header_bbox(&owned[b], gid).expect("a header");
                let Some((lo, hi)) = m.bounds() else {
                    bad.push(format!("{name} {source:?}: gid {gid} has no points"));
                    continue;
                };
                let got = [lo[0], lo[1], hi[0], hi[1]];
                if got
                    .iter()
                    .zip(hdr)
                    .any(|(g, h)| (g - h as f64).abs() > 0.011)
                {
                    bad.push(format!(
                        "{name} {source:?}: blob {b} gid {gid} points span {got:?}, glyf header {hdr:?}"
                    ));
                }
                if m.fill != "f" {
                    bad.push(format!(
                        "{name}: gid {gid} filled with {:?}, want f",
                        m.fill
                    ));
                }
            }
        }
    }
    assert!(bad.is_empty(), "{} problems:\n{}", bad.len(), {
        let mut v = bad.clone();
        v.truncate(30);
        v.join("\n")
    });
    assert!(marks > 100, "marks checked: {marks}");
    for b in [2, 3] {
        assert!(
            checked.iter().any(|&(bb, _)| bb == b),
            "no mark glyph of blob {b} checked: both weights are required"
        );
    }
}

#[test]
fn an_unreadable_mark_glyph_falls_back_to_a_text_glyph() {
    let owned = fonts_owned();
    let source = "قائمة القطع";
    let rows: Vec<ShapeRow> = shape::load("arabic")
        .into_iter()
        .filter(|r| r.source == source && r.weight == "regular")
        .collect();
    assert_eq!(rows.len(), 1, "one Arabic piece");
    let row = &rows[0];
    let blob = &owned[blob_of("arabic", "regular")];
    let flags = carrier_flags(row);
    let carrier_gids: BTreeSet<u32> = (0..flags.len())
        .filter(|&k| flags[k])
        .map(|k| row.gids[k])
        .collect();
    let marks: Vec<u32> = (0..flags.len())
        .filter(|&k| !flags[k] && !glyph_is_empty(blob, row.gids[k]))
        .map(|k| row.gids[k])
        .collect();
    // A mark glyph that is never a carrier here, so its CID is text-less.
    let victim = *marks
        .iter()
        .find(|g| !carrier_gids.contains(g))
        .expect("a mark glyph that is not also a carrier");
    let occurrences = marks.iter().filter(|&&g| g == victim).count();
    assert!(marks.len() > occurrences, "another mark stays a path");

    let run = |font2: &[u8]| -> (usize, usize) {
        let mut blobs: Vec<&[u8]> = owned.iter().map(|v| v.as_slice()).collect();
        blobs[2] = font2;
        let bytes = build(&spec_of(vec![text_item(20.0, source, false)]), &blobs)
            .expect("a font with one unreadable glyph still builds");
        let pdf = Pdf::parse(&bytes).unwrap();
        let pages = pdf.pages();
        let items = content_items(&pdf.page_content(pages[0].1).unwrap());
        assert_eq!(items.len(), 1);
        (
            items[0].marks().len(),
            pdf.textless_cids(pages[0].1, &items[0]),
        )
    };

    // The same font, readable: every mark is a path, no text-less CID.
    assert_eq!(run(blob), (marks.len(), 0), "readable font");

    // The victim's entry: numberOfContours 32767 with no data to back it.
    let (a, b) = glyf_range(blob, victim).expect("a glyf entry");
    assert!(b - a >= 10);
    let mut corrupt = blob.clone();
    corrupt[a] = 0x7F;
    corrupt[a + 1] = 0xFF;
    assert_eq!(
        run(&corrupt),
        (marks.len() - occurrences, occurrences),
        "gid {victim} unreadable: its {occurrences} marks are text glyphs without ToUnicode, the rest paths"
    );
}
