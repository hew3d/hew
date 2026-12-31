//! Work package F0 of docs/design/pdf-fonts.md: proof that the test support
//! works, before any embedded-font code exists.
//!
//! - the PDF reader against a PDF Chromium printed (a committed copy, and a
//!   live print when Chromium is installed);
//! - the shaping fixtures parse and agree with themselves;
//! - the render harness measures what `fixtures/render/control.tsv` records.

mod support;

use support::{
    oracle,
    pdf::{PathOp, Pdf, content_items},
    render, shape,
};

const CHROMIUM_SAMPLE: &str = "tests/fixtures/chromium/sample.pdf";

fn sample_bytes() -> Vec<u8> {
    std::fs::read(
        std::path::PathBuf::from(
            std::env::var_os("CARGO_MANIFEST_DIR").expect("run the tests through cargo"),
        )
        .join(CHROMIUM_SAMPLE),
    )
    .expect("committed Chromium sample")
}

/// What the sample's HTML says: see `tests/fixtures/chromium/README.txt`.
fn check_chromium_pdf(bytes: &[u8]) {
    let pdf = Pdf::parse(bytes).expect("parse");
    let fonts = pdf.type0_fonts().expect("fonts");
    assert_eq!(
        fonts.len(),
        2,
        "{:?}",
        fonts.iter().map(|f| &f.base_font).collect::<Vec<_>>()
    );
    let sans = fonts
        .iter()
        .find(|f| f.base_font.ends_with("NotoSans-Regular"))
        .expect("sans");
    let arab = fonts
        .iter()
        .find(|f| f.base_font.ends_with("NotoSansArabic-Regular"))
        .expect("arabic");
    for f in [sans, arab] {
        assert_eq!(f.encoding, "Identity-H");
        assert_eq!(f.cid_subtype, "CIDFontType2");
        let ff = f.font_file2.as_ref().expect("FontFile2");
        assert_eq!(&ff[..4], &[0, 1, 0, 0], "TrueType sfnt header");
        assert!(!f.widths.is_empty(), "/W is empty");
        // Widths come from /W, with /DW for the rest.
        assert!(f.default_width.is_some());
        // Spot-check against the font's own metrics: space is 260, 'A' 639.
        if f.base_font.ends_with("NotoSans-Regular") {
            let by_char = |c: &str| {
                f.to_unicode
                    .iter()
                    .find(|(_, t)| t.as_str() == c)
                    .map(|(k, _)| *k)
                    .unwrap()
            };
            assert_eq!(f.width(by_char("A")), 639.0);
            assert_eq!(f.width(by_char(" ")), 260.0);
        }
    }
    // The glyphs the page uses, as Chromium records them (ligatures map to
    // the presentation forms U+FB01 and U+FB03).
    let mut sans_chars: Vec<char> = sans.to_unicode.values().flat_map(|s| s.chars()).collect();
    sans_chars.sort();
    assert_eq!(
        sans_chars.into_iter().collect::<String>(),
        " 0123:AMRTVWaelorü\u{fb01}\u{fb03}"
    );
    // Chromium maps Arabic glyphs to presentation forms (U+FB50..U+FEFF) and
    // leaves some marks as U+0000; it does not map them to logical letters.
    // Hew's design (decision 16) maps to logical text instead, so F1's checks
    // must not compare with Chromium here, only prove the reader reads it.
    assert!(arab.to_unicode.len() >= 10, "{:?}", arab.to_unicode);
    assert!(
        arab.to_unicode
            .values()
            .flat_map(|s| s.chars())
            .any(|c| ('\u{fb50}'..='\u{feff}').contains(&c))
    );
    // Page content shows glyph ids with Tj or TJ.
    let pages = pdf.pages();
    assert_eq!(pages.len(), 1);
    let content = pdf.page_content(pages[0].1).expect("content");
    let text = String::from_utf8_lossy(&content);
    assert!(
        text.contains("BT") && (text.contains("Tj") || text.contains("TJ")),
        "{text}"
    );
}

#[test]
fn reader_on_committed_chromium_pdf() {
    check_chromium_pdf(&sample_bytes());
}

#[test]
fn reader_on_live_chromium_pdf() {
    let Some(chromium) = oracle::require("reader_on_live_chromium_pdf", false) else {
        return;
    };
    let dir = oracle::scratch("live");
    let html = dir.join("t.html");
    let fonts = oracle::fonts_dir().canonicalize().unwrap();
    let src = std::fs::read_to_string(
        std::path::PathBuf::from(
            std::env::var_os("CARGO_MANIFEST_DIR").expect("run the tests through cargo"),
        )
        .join("tests/fixtures/chromium/sample.html"),
    )
    .unwrap();
    std::fs::write(&html, src.replace("@FONTS@", &fonts.display().to_string())).unwrap();
    let pdf = dir.join("t.pdf");
    oracle::print_pdf(&chromium, &html, &pdf);
    check_chromium_pdf(&std::fs::read(&pdf).unwrap());
}

#[test]
fn shaping_fixtures_are_well_formed() {
    let names = shape::names();
    for want in [
        "arabic",
        "builtin",
        "catalog_ar",
        "catalog_de",
        "dates",
        "latin",
        "marks",
    ] {
        assert!(names.iter().any(|n| n == want), "missing fixture {want}");
    }
    for name in names {
        let rows = shape::load(&name);
        assert!(!rows.is_empty(), "{name} is empty");
        for r in &rows {
            let n = r.gids.len();
            if r.face == "symbol" || r.face == "dingbats" {
                assert_eq!(n, 0);
                continue;
            }
            assert!(n > 0, "{name}: {r:?}");
            assert_eq!(r.advances.len(), n, "{name}: {r:?}");
            assert_eq!(r.x_offsets.len(), n);
            assert_eq!(r.y_offsets.len(), n);
            assert_eq!(r.clusters.len(), n);
            assert!(
                r.clusters.iter().all(|&c| (c as usize) < r.text.len()),
                "{name}: {r:?}"
            );
        }
    }
}

#[test]
fn fixtures_cover_the_designs_strings() {
    let has = |name: &str, s: &str| shape::load(name).iter().any(|r| r.source == s);
    assert!(has("latin", render::CONTROL));
    assert!(has("arabic", "قائمة القطع"));
    assert!(has("arabic", "صفحة 3 من 5"));
    assert!(has("arabic", "صفحة 3 من 5 · بلاطة B3"));
    assert!(has("builtin", "→ B4"));
    assert!(has("builtin", "✂ trim"));
    // Both weights of the Latin string.
    let w: Vec<_> = shape::load("latin")
        .iter()
        .map(|r| r.weight.clone())
        .collect();
    assert!(w.contains(&"regular".into()) && w.contains(&"bold".into()));
    // A string that starts with an Arabic mark.
    assert!(
        shape::load("marks")
            .iter()
            .any(|r| r.source.starts_with('\u{064e}'))
    );
    // Kerning shows: AVATAR's advances differ from nominal in the first row.
    let latin = shape::load("latin");
    let r = &latin[0];
    assert_eq!(r.face, "sans");
    assert_eq!(r.advances[..2], [599, 560]);
    // Both catalogs contribute their print strings, and a date each.
    assert!(shape::load("catalog_ar").len() > 40 && shape::load("catalog_de").len() > 40);
    assert!(shape::load("dates").iter().any(|r| r.face == "arabic"));
    assert!(
        shape::load("dates")
            .iter()
            .any(|r| r.source.contains("Dez"))
    );
}

#[test]
fn render_harness_matches_recorded_threshold() {
    let Some(chromium) = oracle::require("render_harness_matches_recorded_threshold", true) else {
        return;
    };
    let rec = render::read_control();
    assert_eq!(rec["string"], render::CONTROL);
    let threshold: f64 = rec["threshold"].parse().unwrap();
    let recorded: f64 = rec["measured"].parse().unwrap();
    assert!(
        (threshold - 2.0 * recorded).abs() < 1e-6,
        "threshold must be twice measured"
    );
    let now = render::measure(&chromium, render::CONTROL);
    eprintln!(
        "control mean pixel error {now:.4} (recorded {recorded:.4}, threshold {threshold:.4})"
    );
    assert!(
        now <= threshold,
        "mean pixel error {now} is over the threshold {threshold}"
    );
}

/// Prints the number; run with `--ignored --nocapture` to (re)measure.
#[test]
#[ignore]
fn measure_control() {
    let chromium = oracle::find_chromium().expect("chromium");
    let runs: Vec<f64> = (0..3)
        .map(|_| render::measure(&chromium, render::CONTROL))
        .collect();
    println!("MEASURED {runs:?}");
}

/// The reader of the mark block (decision 14): a synthetic content stream in
/// the contract's shape, with an item that has no block, an item that has
/// two marks, an image after an item, and a rotated item.
#[test]
fn mark_block_reader_reads_the_contract() {
    let content = b"BT 0 g 10 20 Td /F1 8 Tf [<0001> -50 <0002>] TJ ET\n\
BT 0.5 g 30 40 Td /F1 8 Tf <0003> Tj ET\n\
q 0.5 g 0.008 0 0 0.008 30 40 cm\n\
q 1 0 0 1 120 -48 cm 10 0 m 20 0 l 30 10 40 20 50 30 c h f Q\n\
q 1 0 0 1 -5 0 cm 0 0 m 7.25 -3.5 l h f Q\n\
Q\n\
BT 0 g 1 0 0 1 5 6 Tm /F2 10 Tf <0004> Tj ET\n\
q 100 0 0 100 10 10 cm /Im0 Do Q\n\
BT 0 g 0 -1 1 0 7 8 Tm /F2 10 Tf <0004> Tj ET\n\
q 0 g 0.01 0 0 0.01 7 8 cm q 1 0 0 1 3 4 cm 0 0 m 1 1 l f Q Q\n";
    let items = content_items(content);
    assert_eq!(items.len(), 4);
    assert!(items[0].block.is_none());
    assert_eq!(items[0].shown.len(), 2);
    let b = items[1].block.as_ref().expect("a block");
    assert_eq!(b.gray, 0.5);
    assert_eq!(b.cm, [0.008, 0.0, 0.0, 0.008, 30.0, 40.0]);
    assert_eq!(
        items[1].expected_block_cm(1000.0),
        [0.008, 0.0, 0.0, 0.008, 30.0, 40.0]
    );
    assert_eq!(b.marks.len(), 2);
    assert_eq!(b.marks[0].translate(), (120.0, -48.0));
    assert!(b.marks[0].is_translation());
    assert_eq!(b.marks[0].fill, "f");
    assert_eq!(b.marks[0].ops[0], PathOp::Move(10.0, 0.0));
    assert_eq!(
        b.marks[0].ops[2],
        PathOp::Curve([30.0, 10.0, 40.0, 20.0, 50.0, 30.0])
    );
    assert_eq!(b.marks[0].ops[3], PathOp::Close);
    assert_eq!(b.marks[0].bounds(), Some(([10.0, 0.0], [50.0, 30.0])));
    assert_eq!(b.marks[1].translate(), (-5.0, 0.0));
    assert_eq!(b.marks[1].bounds(), Some(([0.0, -3.5], [7.25, 0.0])));
    assert!(b.stray.is_empty() && b.marks.iter().all(|m| m.stray.is_empty()));
    // an image after an item is not a mark block
    assert!(items[2].block.is_none());
    assert_eq!(items[2].text_matrix, [1.0, 0.0, 0.0, 1.0, 5.0, 6.0]);
    assert_eq!(items[3].text_matrix, [0.0, -1.0, 1.0, 0.0, 7.0, 8.0]);
    let r = items[3]
        .block
        .as_ref()
        .expect("a block after a rotated item");
    assert_eq!(
        items[3].expected_block_cm(1000.0),
        [0.0, -0.01, 0.01, 0.0, 7.0, 8.0]
    );
    assert_eq!(r.marks.len(), 1);
}
