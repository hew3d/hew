//! The render oracle for the CFF path (docs/design/japanese-pdf-font.md D6):
//! a line written by Hew and rasterized by `pdftoppm` is compared with
//! Chromium's screenshot of the same text in the same font file.
//!
//! The two rasterizers differ at glyph edges and may place the baseline a
//! pixel or two apart, so the images are compared at the best shift within
//! a few pixels, and the judgement is relative: the right text must be far
//! closer than a blank page and than other text of the same length.
//!
//! Needs Chromium and `pdftoppm`; see `support::oracle::require`.

mod support;

use std::path::Path;

use pdfwrite::{Align, Item, PageSpec, PdfSpec};
use support::japanese as jp;
use support::oracle;
use support::raster::{Gray, decode_png, decode_pnm};
use support::render::{DPI, PAGE_H_PX, PAGE_W_PX};

const TEXT: &str = "日本語の図面カタカナひら";
const OTHER: &str = "（）ーがなカ面図の語本日";
const FONT_PX: f64 = 40.0;
const PAD_PX: f64 = 16.0;
/// hhea ascender and descender of the fixtures, in em.
const ASCENT: f64 = 1.160;
const DESCENT: f64 = 0.288;

fn mm(px: f64) -> f64 {
    px * 25.4 / 96.0
}

fn hew_pdf(font: Vec<u8>, text: &str) -> Vec<u8> {
    let (fonts, blobs) = jp::fonts(font, None);
    // Where CSS puts the baseline in a line box as tall as the page.
    let content = (ASCENT + DESCENT) * FONT_PX;
    let baseline = (PAGE_H_PX as f64 - content) / 2.0 + ASCENT * FONT_PX;
    let spec = PdfSpec {
        title: "render".into(),
        pages: vec![PageSpec {
            w_mm: mm(PAGE_W_PX as f64),
            h_mm: mm(PAGE_H_PX as f64),
            items: vec![Item::Text {
                x: mm(PAD_PX),
                y: mm(baseline),
                size_mm: mm(FONT_PX),
                bold: false,
                text: text.to_string(),
                gray: 0.0,
                align: Align::Left,
                rotate_deg: 0.0,
                builtin: false,
            }],
        }],
        fonts,
    };
    let refs: Vec<&[u8]> = blobs.iter().map(|v| v.as_slice()).collect();
    pdfwrite::build(&spec, &refs).expect("build")
}

fn screenshot(chromium: &Path, dir: &Path, font: &Path, text: &str, name: &str) -> Gray {
    let s = DPI as f64 / 96.0;
    let html = format!(
        "<!doctype html><meta charset=utf-8><style>\
@font-face{{font-family:HewJp;src:url(file://{font})}}\
html,body{{margin:0;background:#fff;color:#000}}\
body{{text-rendering:geometricPrecision;font:{fs}px/{lh}px HewJp;white-space:nowrap;padding-left:{pad}px}}\
</style><body lang=ja>{text}</body>",
        font = font.display(),
        fs = FONT_PX * s,
        lh = PAGE_H_PX as f64 * s,
        pad = PAD_PX * s,
    );
    let page = dir.join(format!("{name}.html"));
    std::fs::write(&page, html).unwrap();
    let png = dir.join(format!("{name}.png"));
    oracle::screenshot(
        chromium,
        &page,
        &png,
        PAGE_W_PX * DPI / 96,
        PAGE_H_PX * DPI / 96,
        1.0,
    );
    decode_png(&std::fs::read(&png).unwrap()).unwrap()
}

/// Mean absolute difference at the best shift of up to 4 pixels each way,
/// pixels off an image being white.
fn best_error(a: &Gray, b: &Gray) -> f64 {
    assert_eq!((a.w, a.h), (b.w, b.h), "image sizes");
    let mut best = f64::MAX;
    for dy in -4i64..=4 {
        for dx in -4i64..=4 {
            let mut sum = 0u64;
            for y in 0..a.h as i64 {
                for x in 0..a.w as i64 {
                    let (u, v) = (x + dx, y + dy);
                    let other = if u < 0 || v < 0 || u >= b.w as i64 || v >= b.h as i64 {
                        255
                    } else {
                        b.px[v as usize * b.w + u as usize]
                    };
                    sum += u64::from(a.px[y as usize * a.w + x as usize].abs_diff(other));
                }
            }
            best = best.min(sum as f64 / a.px.len() as f64);
        }
    }
    best
}

#[test]
fn a_cff_line_renders_like_chromiums_rendering_of_the_font() {
    // Built before the tools are looked for, so a writer that cannot build
    // fails on every machine.
    let pdf = hew_pdf(jp::cff(), TEXT);
    let Some(chromium) = oracle::require("japanese_render", true) else {
        return;
    };
    let dir = oracle::scratch("japanese_render");
    let font = dir.join("jp.otf");
    std::fs::write(&font, jp::cff()).unwrap();
    let path = dir.join("hew.pdf");
    std::fs::write(&path, pdf).unwrap();
    let ours = decode_pnm(&oracle::pdftoppm_page1(&path, DPI)).unwrap();
    let same = screenshot(&chromium, &dir, &font, TEXT, "same");
    let other = screenshot(&chromium, &dir, &font, OTHER, "other");
    let blank = Gray {
        w: ours.w,
        h: ours.h,
        px: vec![255; ours.px.len()],
    };
    let (e_same, e_other, e_blank) = (
        best_error(&ours, &same),
        best_error(&ours, &other),
        best_error(&ours, &blank),
    );
    assert!(
        e_same * 2.0 < e_blank && e_same * 2.0 < e_other,
        "same {e_same:.2}, other text {e_other:.2}, blank {e_blank:.2}; files in {dir:?}"
    );
}
