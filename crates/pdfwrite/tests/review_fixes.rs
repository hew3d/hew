//! Regression tests for review findings on embedded-mode text.
//!
//! - Zero-width joiner and non-joiner (U+200D, U+200C) reach the shaper, so
//!   they join or break Arabic letters and Latin ligatures as HarfBuzz and
//!   the preview do. They copy as nothing.
//! - A Symbol or ZapfDingbats piece of several characters in a right-to-left
//!   run is drawn in visual order, mirrored where Unicode mirrors it.
//! - `plan` reads each font's `cmap` once, not once per character.
//!
//! The expected glyph ids were recorded with hb-shape 15.0.0 on the bundled
//! fonts; when `hb-shape` is on the path the tests also check them live.

mod support;

use std::process::Command;
use std::time::{Duration, Instant};

use pdfwrite::{
    Align, Face, FontRef, Item, PageSpec, PdfSpec, ShapedPiece, build, plan, shape_pieces,
};
use support::pdf::Pdf;

fn pdf_font_dir() -> std::path::PathBuf {
    std::path::PathBuf::from(
        std::env::var_os("CARGO_MANIFEST_DIR").expect("run the tests through cargo"),
    )
    .join("../../app/src/assets/pdf-fonts")
}
const SANS: &str = "noto-sans/NotoSans-Regular.ttf";
const ARABIC: &str = "noto-sans-arabic/NotoSansArabic-Regular.ttf";

fn fonts_owned() -> Vec<Vec<u8>> {
    [SANS, ARABIC]
        .iter()
        .map(|r| std::fs::read(pdf_font_dir().join(r)).unwrap())
        .collect()
}

fn fonts() -> Vec<FontRef> {
    vec![
        FontRef {
            face: Face::Sans,
            bold: false,
            blob: 0,
        },
        FontRef {
            face: Face::Arabic,
            bold: false,
            blob: 1,
        },
    ]
}

fn pieces(text: &str) -> Vec<ShapedPiece> {
    let owned = fonts_owned();
    let blobs: Vec<&[u8]> = owned.iter().map(|v| v.as_slice()).collect();
    shape_pieces(text, false, &fonts(), &blobs).unwrap()
}

/// (glyph id, advance, cluster) per glyph, from `hb-shape`, or `None` when
/// it is not installed.
fn hb_shape(font: &str, text: &str, rtl: bool) -> Option<Vec<(u16, i32, usize)>> {
    let mut cmd = Command::new("hb-shape");
    cmd.arg("--no-glyph-names")
        .arg(pdf_font_dir().join(font))
        .arg(text);
    if rtl {
        cmd.args(["--direction=rtl", "--script=Arab", "--language=ar"]);
    }
    let out = cmd.output().ok().filter(|o| o.status.success())?;
    let s = String::from_utf8(out.stdout).ok()?;
    let s = s.trim().trim_start_matches('[').trim_end_matches(']');
    // Each glyph: gid=cluster[@x,y]+advance
    Some(
        s.split('|')
            .map(|g| {
                let (gid, rest) = g.split_once('=').unwrap();
                let (cluster, adv) = rest.split_once('+').unwrap();
                let cluster = cluster.split('@').next().unwrap();
                (
                    gid.parse().unwrap(),
                    adv.parse().unwrap(),
                    cluster.parse().unwrap(),
                )
            })
            .collect(),
    )
}

fn glyphs(p: &ShapedPiece) -> Vec<(u16, i32, usize)> {
    p.gids
        .iter()
        .zip(&p.advances)
        .zip(&p.clusters)
        .map(|((&g, &a), &c)| (g, a, c))
        .collect()
}

/// Check one piece against the recorded HarfBuzz output, and against a live
/// `hb-shape` when there is one.
fn check(p: &ShapedPiece, font: &str, recorded: &[(u16, i32, usize)]) {
    assert_eq!(glyphs(p), recorded, "piece {:?}", p.text);
    match hb_shape(font, &p.text, p.rtl) {
        Some(live) => assert_eq!(glyphs(p), live, "live hb-shape, piece {:?}", p.text),
        None => eprintln!(
            "hb-shape not found: checked {:?} against recorded rows only",
            p.text
        ),
    }
}

// ------------------------------------------------------------- joiners

#[test]
fn zwnj_keeps_arabic_letters_apart() {
    let p = pieces("\u{628}\u{200C}\u{627}");
    assert_eq!(p.len(), 1);
    assert_eq!(p[0].face, "arabic");
    assert_eq!(p[0].text, "\u{628}\u{200C}\u{627}");
    // Isolated alef (8), the hidden joiner (3, no advance), isolated beh.
    check(
        &p[0],
        ARABIC,
        &[(8, 238, 2), (3, 0, 1), (316, 0, 0), (14, 993, 0)],
    );
}

#[test]
fn zwj_gives_the_joining_form() {
    let p = pieces("\u{628}\u{200D}");
    assert_eq!(p.len(), 1);
    // Initial beh (19), not isolated (14).
    check(&p[0], ARABIC, &[(3, 0, 0), (316, 0, 0), (19, 269, 0)]);
}

#[test]
fn zwnj_breaks_a_latin_ligature() {
    let p = pieces("f\u{200C}i");
    assert_eq!(p.len(), 1);
    check(&p[0], SANS, &[(73, 344, 0), (3, 0, 1), (76, 258, 2)]);
}

#[test]
fn zwnj_between_scripts_stays_with_the_run_before_it() {
    let p = pieces("ab\u{200C}\u{627}");
    assert_eq!(p.len(), 2);
    assert_eq!((p[0].face, p[0].text.as_str()), ("sans", "ab\u{200C}"));
    check(&p[0], SANS, &[(68, 561, 0), (69, 615, 1), (3, 0, 2)]);
    assert_eq!((p[1].face, p[1].text.as_str()), ("arabic", "\u{627}"));
    check(&p[1], ARABIC, &[(8, 238, 0)]);
}

#[test]
fn a_lone_joiner_draws_nothing() {
    assert!(pieces("\u{200C}").is_empty());
    assert!(pieces("\u{200D}\u{200C}").is_empty());
}

fn text_item(y: f64, s: &str) -> Item {
    Item::Text {
        x: 10.0,
        y,
        size_mm: 3.0,
        bold: false,
        text: s.to_string(),
        gray: 0.0,
        align: Align::Left,
        rotate_deg: 0.0,
        builtin: false,
    }
}

fn build_pdf(lines: &[&str]) -> Pdf {
    let owned = fonts_owned();
    let blobs: Vec<&[u8]> = owned.iter().map(|v| v.as_slice()).collect();
    let spec = PdfSpec {
        title: String::new(),
        pages: vec![PageSpec {
            w_mm: 210.0,
            h_mm: 297.0,
            items: lines
                .iter()
                .enumerate()
                .map(|(i, s)| text_item(20.0 + 10.0 * i as f64, s))
                .collect(),
        }],
        fonts: fonts(),
    };
    Pdf::parse(&build(&spec, &blobs).unwrap()).unwrap()
}

#[test]
fn joiners_copy_as_nothing() {
    let pdf = build_pdf(&["\u{628}\u{200C}\u{627}", "\u{628}\u{200D}", "f\u{200C}i"]);
    let fonts = pdf.type0_fonts().unwrap();
    assert!(!fonts.is_empty());
    let mut all = String::new();
    for f in &fonts {
        for t in f.to_unicode.values() {
            assert!(
                !t.contains(['\u{200C}', '\u{200D}']),
                "ToUnicode {t:?} copies a joiner"
            );
            all.push_str(t);
        }
    }
    for ch in ['\u{628}', '\u{627}', 'f', 'i'] {
        assert!(all.contains(ch), "{ch:?} copies");
    }
}

// --------------------------------------------- Symbol and Dingbats in RTL

/// The strings each `Tj` of the page writes in font `res`, in stream order.
fn tj_strings(pdf: &Pdf, res: &str) -> Vec<Vec<u8>> {
    let (_, page) = pdf.pages()[0];
    let content = pdf.page_content(page).unwrap();
    let marker = format!("/{res} ");
    let s = String::from_utf8_lossy(&content).into_owned();
    let mut out = Vec::new();
    let mut rest = s.as_str();
    while let Some(i) = rest.find(&marker) {
        rest = &rest[i + marker.len()..];
        let open = rest.find('(').unwrap();
        let mut bytes = Vec::new();
        let mut it = rest[open + 1..].chars();
        while let Some(c) = it.next() {
            match c {
                ')' => break,
                '\\' => {
                    let o: String = it.by_ref().take(3).collect();
                    bytes.push(u8::from_str_radix(&o, 8).unwrap());
                }
                c => bytes.push(c as u8),
            }
        }
        out.push(bytes);
    }
    out
}

#[test]
fn symbol_characters_in_rtl_draw_in_visual_order() {
    // → ← in a right-to-left run show as ← → from left to right.
    let pdf = build_pdf(&["\u{628} \u{2192}\u{2190} \u{628}"]);
    assert_eq!(tj_strings(&pdf, "F3"), [vec![0xAC, 0xAE]]);
}

#[test]
fn dingbats_in_rtl_draw_in_visual_order() {
    // ✂ ✁ in a right-to-left run show as ✁ ✂.
    let pdf = build_pdf(&["\u{628} \u{2702}\u{2701} \u{62C}"]);
    assert_eq!(tj_strings(&pdf, "F4"), [vec![0x21, 0x22]]);
}

#[test]
fn mirrored_symbols_in_rtl_draw_their_mirror() {
    // Unicode rule L4: ≤ in a right-to-left run shows as ≥, as the preview
    // draws it.
    let pdf = build_pdf(&["\u{628} \u{2264} \u{628}"]);
    assert_eq!(tj_strings(&pdf, "F3"), [vec![0xB3]]);
    // ≤≥ reverses to ≥≤, and each mirrors: ≤≥ from left to right.
    let pdf = build_pdf(&["\u{628} \u{2264}\u{2265} \u{628}"]);
    assert_eq!(tj_strings(&pdf, "F3"), [vec![0xA3, 0xB3]]);
    // Left to right, nothing changes.
    let pdf = build_pdf(&["a \u{2264}\u{2192} a\u{628}"]);
    assert_eq!(tj_strings(&pdf, "F3"), [vec![0xA3, 0xAE]]);
}

// ------------------------------------------------------------- plan speed

#[test]
fn plan_of_a_long_string_is_quick() {
    let owned = fonts_owned();
    let blobs: Vec<&[u8]> = owned.iter().map(|v| v.as_slice()).collect();
    let text: String = "Zażółć gęślą \u{628}\u{627}\u{644} 12 → "
        .chars()
        .cycle()
        .take(20_000)
        .collect();
    let spec = PdfSpec {
        title: String::new(),
        pages: vec![PageSpec {
            w_mm: 210.0,
            h_mm: 297.0,
            items: (0..10).map(|i| text_item(10.0 + i as f64, &text)).collect(),
        }],
        fonts: fonts(),
    };
    let start = Instant::now();
    let p = plan(&spec, &blobs);
    let took = start.elapsed();
    assert!(p.uncovered.is_empty());
    // Generous: a guard against per-character work growing, not a benchmark.
    assert!(took < Duration::from_secs(2), "plan took {took:?}");
}

// ------------------------------------------------------ control characters

fn plain_spec(text: &str, fonts: Vec<FontRef>) -> PdfSpec {
    PdfSpec {
        title: String::new(),
        pages: vec![PageSpec {
            w_mm: 210.0,
            h_mm: 297.0,
            items: vec![text_item(20.0, text)],
        }],
        fonts,
    }
}

fn content_of(bytes: &[u8]) -> String {
    let pdf = Pdf::parse(bytes).unwrap();
    let (_, page) = pdf.pages()[0];
    String::from_utf8_lossy(&pdf.page_content(page).unwrap()).into_owned()
}

#[test]
fn a_tab_prints_as_a_space_without_fonts() {
    let spec = plain_spec("Table\tLeg", Vec::new());
    let c = content_of(&build(&spec, &[]).unwrap());
    assert!(c.contains("/F1 ") && c.contains("(Table Leg) Tj"), "{c}");
    let p = plan(&spec, &[]);
    assert!(p.faces.is_empty(), "{:?}", p.faces);
    assert!(p.uncovered.is_empty(), "{:?}", p.uncovered);
}

#[test]
fn line_breaks_become_spaces_and_other_controls_go() {
    for (input, want) in [
        ("a\u{0001}b", "(ab) Tj"),
        ("a\u{007F}\u{009F}b", "(ab) Tj"),
        (
            "a\nb\rc\u{000B}d\u{000C}e\u{0085}f\u{2028}g\u{2029}h",
            "(a b c d e f g h) Tj",
        ),
        ("a\t\tb", "(a  b) Tj"),
    ] {
        let spec = plain_spec(input, Vec::new());
        let c = content_of(&build(&spec, &[]).unwrap());
        assert!(c.contains(want), "{input:?}: {c}");
        let p = plan(&spec, &[]);
        assert!(p.faces.is_empty() && p.uncovered.is_empty(), "{input:?}");
    }
}

#[test]
fn a_control_character_never_needs_a_font_or_counts_as_uncovered() {
    let owned = fonts_owned();
    let blobs: Vec<&[u8]> = owned.iter().map(|v| v.as_slice()).collect();
    // With fonts named, a tab is not uncovered either.
    let p = plan(&plain_spec("Table\tLeg\u{0007}", fonts()), &blobs);
    assert!(p.faces.is_empty() && p.uncovered.is_empty(), "{p:?}");
    // In embedded mode the tab is a space too.
    let spec = plain_spec("Zażółć\tgęślą", fonts());
    let with = build(&spec, &blobs).unwrap();
    let without = build(&plain_spec("Zażółć gęślą", fonts()), &blobs).unwrap();
    assert_eq!(with, without);
}

#[test]
fn an_uncovered_item_keeps_its_original_text() {
    let owned = fonts_owned();
    let blobs: Vec<&[u8]> = owned.iter().map(|v| v.as_slice()).collect();
    for (fonts, blobs) in [(Vec::new(), &[][..]), (fonts(), &blobs[..])] {
        let p = plan(&plain_spec("Leg\t\u{56FE}", fonts), blobs);
        assert_eq!(p.uncovered.len(), 1);
        assert_eq!(p.uncovered[0].text, "Leg\t\u{56FE}");
    }
}

// ------------------------------------------------- default-ignorable text

const IGNORABLES: [char; 7] = [
    '\u{200B}', '\u{200C}', '\u{200D}', '\u{200E}', '\u{200F}', '\u{061C}', '\u{FEFF}',
];

#[test]
fn a_zero_width_space_keeps_a_helvetica_document() {
    let spec = plain_spec("Lot 4\u{200B}", Vec::new());
    let p = plan(&spec, &[]);
    assert!(p.faces.is_empty(), "{:?}", p.faces);
    assert!(p.uncovered.is_empty(), "{:?}", p.uncovered);
    let c = content_of(&build(&spec, &[]).unwrap());
    assert!(c.contains("/F1 ") && c.contains("(Lot 4) Tj"), "{c}");
}

#[test]
fn ignorables_never_need_a_font_or_count_as_uncovered() {
    let owned = fonts_owned();
    let blobs: Vec<&[u8]> = owned.iter().map(|v| v.as_slice()).collect();
    for ch in IGNORABLES {
        let s = format!("a{ch}b");
        assert!(!pdfwrite::string_needs_font(&s), "U+{:04X}", ch as u32);
        let p = plan(&plain_spec(&s, Vec::new()), &[]);
        assert!(
            p.faces.is_empty() && p.uncovered.is_empty(),
            "U+{:04X}",
            ch as u32
        );
        let p = plan(&plain_spec(&s, fonts()), &blobs);
        assert!(
            p.faces.is_empty() && p.uncovered.is_empty(),
            "U+{:04X}",
            ch as u32
        );
        let c = content_of(&build(&plain_spec(&s, Vec::new()), &[]).unwrap());
        assert!(c.contains("(ab) Tj"), "U+{:04X}: {c}", ch as u32);
    }
}

#[test]
fn an_ignorable_only_string_is_not_uncovered_and_writes_nothing() {
    let owned = fonts_owned();
    let blobs: Vec<&[u8]> = owned.iter().map(|v| v.as_slice()).collect();
    let all: String = IGNORABLES.iter().collect();
    for s in ["\u{200E}", all.as_str()] {
        let spec = plain_spec(s, Vec::new());
        let p = plan(&spec, &[]);
        assert!(p.faces.is_empty() && p.uncovered.is_empty(), "{s:?}");
        let p = plan(&plain_spec(s, fonts()), &blobs);
        assert!(p.uncovered.is_empty(), "{s:?} with fonts");
        let c = content_of(&build(&spec, &[]).unwrap());
        assert!(!c.contains("Tj"), "{s:?}: {c}");
    }
}

// --------------------------------------------------- joiner attachment speed

#[test]
fn many_joiners_lay_out_in_linear_time() {
    let owned = fonts_owned();
    let blobs: Vec<&[u8]> = owned.iter().map(|v| v.as_slice()).collect();
    let zwj: String = std::iter::repeat_n('\u{200D}', 200_000).collect();
    let arabic: String = "\u{628}\u{200C}".repeat(40_000);
    let start = Instant::now();
    assert!(
        shape_pieces(&zwj, false, &fonts(), &blobs)
            .unwrap()
            .is_empty()
    );
    let p = shape_pieces(&arabic, false, &fonts(), &blobs).unwrap();
    assert_eq!(p.len(), 1);
    assert_eq!(p[0].text.chars().count(), 80_000);
    let took = start.elapsed();
    // Generous: linear attachment takes well under a second; quadratic
    // took about fifteen at these lengths.
    assert!(took < Duration::from_secs(3), "took {took:?}");
}

// ------------------------------------------------ invisible format characters

#[test]
fn isolates_and_variation_selectors_need_no_font_and_vanish() {
    for (input, want) in [
        ("Lot\u{2068}4\u{2069}", "(Lot4) Tj"),
        ("a\u{FE0F}", "(a) Tj"),
        ("a\u{202A}b\u{202C}", "(ab) Tj"),
        ("a\u{2060}b\u{034F}c\u{180B}d", "(abcd) Tj"),
    ] {
        let spec = plain_spec(input, Vec::new());
        let p = plan(&spec, &[]);
        assert!(p.faces.is_empty(), "{input:?}: {:?}", p.faces);
        assert!(p.uncovered.is_empty(), "{input:?}: {:?}", p.uncovered);
        let c = content_of(&build(&spec, &[]).unwrap());
        assert!(c.contains("/F1 ") && c.contains(want), "{input:?}: {c}");
    }
}

#[test]
fn ignorable_ranges_hold_at_both_ends_and_neighbors_stay_visible() {
    let ignored: Vec<char> = [
        (0x034F, 0x034F),
        (0x061C, 0x061C),
        (0x180B, 0x180F),
        (0x200B, 0x200F),
        (0x202A, 0x202E),
        (0x2060, 0x206F),
        (0xFE00, 0xFE0F),
        (0xFEFF, 0xFEFF),
    ]
    .iter()
    .flat_map(|&(a, b)| (a..=b).map(|c| char::from_u32(c).unwrap()))
    .collect();
    for ch in &ignored {
        let p = plan(&plain_spec(&format!("a{ch}b"), Vec::new()), &[]);
        assert!(
            p.faces.is_empty() && p.uncovered.is_empty(),
            "U+{:04X}",
            *ch as u32
        );
    }
    // One step outside each range is a real character: it needs a font.
    for c in [
        0x034E, 0x0350, 0x061B, 0x061D, 0x180A, 0x1810, 0x2010, 0x202F, 0x2070, 0xFDFF, 0xFE10,
    ] {
        let ch = char::from_u32(c).unwrap();
        let p = plan(&plain_spec(&format!("a{ch}b"), Vec::new()), &[]);
        assert!(
            !p.faces.is_empty() || !p.uncovered.is_empty(),
            "U+{c:04X} must stay visible"
        );
    }
}

#[test]
fn a_string_of_only_embedding_marks_is_never_uncovered() {
    let p = plan(&plain_spec("\u{202A}\u{202C}", Vec::new()), &[]);
    assert!(p.faces.is_empty() && p.uncovered.is_empty(), "{p:?}");
}

#[test]
fn a_soft_hyphen_keeps_its_bytes() {
    let c = content_of(&build(&plain_spec("Lot\u{00AD}4", Vec::new()), &[]).unwrap());
    let plain = content_of(&build(&plain_spec("Lot4", Vec::new()), &[]).unwrap());
    assert!(!c.contains("(Lot4) Tj"), "{c}");
    assert!(plain.contains("(Lot4) Tj"));
    let p = plan(&plain_spec("Lot\u{00AD}4", Vec::new()), &[]);
    assert!(p.faces.is_empty() && p.uncovered.is_empty(), "{p:?}");
}
