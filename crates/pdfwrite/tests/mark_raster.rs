//! Raster oracle for marks drawn as paths (decision 14, design answers 4).
//!
//! Every Arabic fixture string in both weights, the leading-mark string and
//! one item rotated 90 degrees are built twice:
//!
//! - as the writer builds them, with each mark a filled path after the
//!   item's `ET`;
//! - with every mark forced back to a text glyph.
//!
//! Contract with the writer: a `#[doc(hidden)]` process-global switch,
//! `pdfwrite::set_force_mark_text_fallback(bool)`, makes every mark take the
//! fallback emission (a text glyph with a CID, no ToUnicode entry, placed by
//! `TJ` and `Ts`) while it is true. Tests here serialize on a mutex and reset
//! it to false.
//!
//! Both builds are rasterized by `pdftoppm -gray -r 600`. Every pixel of one
//! image must lie within the min-to-max range of the (2n+1) x (2n+1)
//! neighborhood of the same pixel in the other, in both directions; n is
//! `neighborhood` in `fixtures/render/marks.tsv` (2: 5 x 5). The window is
//! wider than a pixel because path fills and glyph rendering rasterize the
//! same mark with small edge differences that do not shrink with dpi (checked
//! up to 2400 dpi), so the comparison allows for them at any resolution.
//!
//! Needs `pdftoppm`. Without it the test prints a notice and passes, and
//! with `HEW_REQUIRE_PDF_ORACLE=1` it panics instead.

mod support;

use std::path::PathBuf;
use std::sync::Mutex;

use pdfwrite::{
    Align, Face, FontRef, Item, PageSpec, PdfSpec, build, set_force_mark_text_fallback,
};
use support::oracle;
use support::pdf::{Pdf, content_items};
use support::raster::{Gray, decode_pnm};
use support::shape::{self, ShapeRow};

static SWITCH: Mutex<()> = Mutex::new(());

/// Holds the switch for one test and puts it back to off on the way out.
struct Forced<'a>(#[allow(dead_code)] std::sync::MutexGuard<'a, ()>);

impl Forced<'_> {
    fn take() -> Self {
        let g = SWITCH.lock().unwrap_or_else(|e| e.into_inner());
        set_force_mark_text_fallback(false);
        Forced(g)
    }
}

impl Drop for Forced<'_> {
    fn drop(&mut self) {
        set_force_mark_text_fallback(false);
    }
}

fn fonts_owned() -> Vec<Vec<u8>> {
    [
        "noto-sans/NotoSans-Regular.ttf",
        "noto-sans/NotoSans-Bold.ttf",
        "noto-sans-arabic/NotoSansArabic-Regular.ttf",
        "noto-sans-arabic/NotoSansArabic-Bold.ttf",
    ]
    .iter()
    .map(|r| std::fs::read(oracle::fonts_dir().join(r)).unwrap())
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

/// One case: a string, its weight, and the item's rotation.
#[derive(Clone)]
struct Case {
    text: String,
    bold: bool,
    rotate: f64,
}

fn cases() -> Vec<Case> {
    let mut out: Vec<Case> = Vec::new();
    let mut seen = std::collections::BTreeSet::new();
    let mut add = |text: &str, bold: bool, rotate: f64| {
        if seen.insert((text.to_string(), bold, rotate.to_bits())) {
            out.push(Case {
                text: text.into(),
                bold,
                rotate,
            });
        }
    };
    for name in ["arabic", "marks", "dates", "catalog_ar"] {
        let rows: Vec<ShapeRow> = shape::load(name);
        for r in &rows {
            add(&r.source, r.weight == "bold", 0.0);
        }
    }
    // The string that starts with marks (fatha and shadda, then a letter).
    add("\u{64E}\u{651} \u{627}", false, 0.0);
    add("\u{64E}\u{651} \u{627}", true, 0.0);
    // One item rotated 90 degrees.
    add("قائمة القطع", false, 90.0);
    out
}

fn build_case(c: &Case, owned: &[Vec<u8>]) -> Vec<u8> {
    let blobs: Vec<&[u8]> = owned.iter().map(|v| v.as_slice()).collect();
    let rotated = c.rotate != 0.0;
    let (w_mm, h_mm, x, y) = if rotated {
        (40.0, 70.0, 25.0, 5.0)
    } else {
        (200.0, 14.0, 5.0, 9.0)
    };
    let spec = PdfSpec {
        title: "marks".into(),
        pages: vec![PageSpec {
            w_mm,
            h_mm,
            items: vec![Item::Text {
                x,
                y,
                size_mm: 5.0,
                bold: c.bold,
                text: c.text.clone(),
                gray: 0.0,
                align: Align::Left,
                rotate_deg: c.rotate,
                builtin: false,
            }],
        }],
        fonts: all_fonts(),
    };
    build(&spec, &blobs).expect("build")
}

fn raster(dir: &std::path::Path, tag: &str, pdf: &[u8]) -> Gray {
    let path = dir.join(format!("{tag}.pdf"));
    std::fs::write(&path, pdf).unwrap();
    decode_pnm(&oracle::pdftoppm_page1_gray(&path, 600)).unwrap()
}

/// A pixel outside its neighborhood range: (x, y, value, lo, hi).
type OutsidePixel = (usize, usize, u8, u8, u8);

/// Pixels of `a` outside the min-max range of the (2n+1)^2 neighborhood of
/// the same pixel in `b`: (count, first few as (x, y, value, lo, hi)).
fn outside(a: &Gray, b: &Gray, n: usize) -> (usize, Vec<OutsidePixel>) {
    assert_eq!((a.w, a.h), (b.w, b.h), "image sizes");
    let mut count = 0;
    let mut first = Vec::new();
    for y in 0..a.h {
        for x in 0..a.w {
            let (mut lo, mut hi) = (255u8, 0u8);
            for yy in y.saturating_sub(n)..=(y + n).min(a.h - 1) {
                for xx in x.saturating_sub(n)..=(x + n).min(a.w - 1) {
                    let v = b.px[yy * b.w + xx];
                    lo = lo.min(v);
                    hi = hi.max(v);
                }
            }
            let v = a.px[y * a.w + x];
            if v < lo || v > hi {
                count += 1;
                if first.len() < 3 {
                    first.push((x, y, v, lo, hi));
                }
            }
        }
    }
    (count, first)
}

fn neighborhood() -> usize {
    let path =
        PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").expect("run the tests through cargo"))
            .join("tests/fixtures/render/marks.tsv");
    std::fs::read_to_string(path)
        .expect("fixtures/render/marks.tsv")
        .lines()
        .filter(|l| !l.starts_with('#'))
        .filter_map(|l| l.split_once('\t'))
        .find(|(k, _)| *k == "neighborhood")
        .map(|(_, v)| v.trim().parse().unwrap())
        .expect("a neighborhood row")
}

#[test]
fn paths_and_text_marks_rasterize_alike() {
    if !oracle::have_pdftoppm() {
        let msg = "paths_and_text_marks_rasterize_alike: pdftoppm not found";
        if oracle::required() {
            panic!("HEW_REQUIRE_PDF_ORACLE=1 but {msg}");
        }
        eprintln!("SKIPPED: {msg}");
        return;
    }
    let _g = Forced::take();
    let n = neighborhood();
    let owned = fonts_owned();
    let dir = oracle::scratch("mark_raster");
    let mut bad = Vec::new();
    let mut with_marks = 0;
    let cs = cases();
    assert!(cs.len() > 100, "{} cases", cs.len());
    for (i, c) in cs.iter().enumerate() {
        let label = format!("{:?} bold={} rotate={}", c.text, c.bold, c.rotate);
        set_force_mark_text_fallback(false);
        let paths = build_case(c, &owned);
        set_force_mark_text_fallback(true);
        let text = build_case(c, &owned);
        set_force_mark_text_fallback(false);

        // The two builds must really differ in how they draw marks, or the
        // comparison proves nothing.
        let (pp, pt) = (Pdf::parse(&paths).unwrap(), Pdf::parse(&text).unwrap());
        let (page_p, page_t) = (pp.pages()[0].1, pt.pages()[0].1);
        let ip = content_items(&pp.page_content(page_p).unwrap());
        let it = content_items(&pt.page_content(page_t).unwrap());
        let (marks_p, marks_t) = (ip[0].marks().len(), it[0].marks().len());
        let textless_p = pp.textless_cids(page_p, &ip[0]);
        let textless_t = pt.textless_cids(page_t, &it[0]);
        if marks_t != 0 || textless_p != 0 || textless_t != marks_p {
            bad.push(format!(
                "{label}: paths build has {marks_p} path blocks and {textless_p} text-less \
                 CIDs; forced build has {marks_t} path blocks and {textless_t} text-less CIDs"
            ));
            continue;
        }
        with_marks += (marks_p > 0) as usize;

        let a = raster(&dir, &format!("p{i}"), &paths);
        let b = raster(&dir, &format!("t{i}"), &text);
        for (what, x, y) in [("paths vs text", &a, &b), ("text vs paths", &b, &a)] {
            let (count, first) = outside(x, y, n);
            if count > 0 {
                bad.push(format!(
                    "{label}: {what}: {count} pixels outside the {0}x{0} neighborhood, \
                     e.g. (x, y, value, lo, hi) {first:?}; PDFs in {1:?} as p{i}.pdf and t{i}.pdf",
                    2 * n + 1,
                    dir
                ));
            }
        }
    }
    assert!(
        bad.is_empty(),
        "{} of {} cases differ:\n{}",
        bad.len(),
        cs.len(),
        bad.iter().take(20).cloned().collect::<Vec<_>>().join("\n")
    );
    assert!(with_marks > 50, "cases with marks: {with_marks}");
}
