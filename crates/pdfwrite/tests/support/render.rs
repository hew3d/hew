//! The render harness of work package F6, with its control case. F0 owns the
//! number it is judged by (`fixtures/render/control.tsv`); changing that
//! number needs the design session (docs/design/pdf-fonts.md section 6).
//!
//! Control: the Latin control string in Noto Sans Regular, drawn by Chromium
//! twice from one HTML file. Once printed to PDF (Chromium's own PDF writer,
//! with the font embedded) and rasterized by `pdftoppm` at 150 dpi; once as a
//! screenshot at device scale factor 150/96. Both images are 1200 x 150. The
//! metric is [`raster::mean_abs_error`]: mean absolute luma difference per
//! pixel, 0..255. The recorded threshold is twice the value measured on the
//! machine that wrote the fixture.

use super::{oracle, raster};
use std::path::{Path, PathBuf};

pub const DPI: u32 = 150;
pub const PAGE_W_PX: u32 = 768; // 8 in at 96 css px per inch
pub const PAGE_H_PX: u32 = 96; // 1 in
pub const CONTROL: &str = "AVATAR To Wa fi ffi 12:30 Müller Zażółć ⅜ ½ İstanbul Ελληνικά Привет";

pub fn control_file() -> PathBuf {
    PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").expect("run the tests through cargo"))
        .join("tests/fixtures/render/control.tsv")
}

/// The HTML for a string in the bundled Noto Sans Regular under
/// `direction: ltr`, as one page of `PAGE_W_PX` x `PAGE_H_PX` css pixels,
/// every length multiplied by `scale`. The print uses 1; the screenshot uses
/// `DPI / 96` at device scale 1, because the headless shell's treatment of
/// `--force-device-scale-factor` with `--window-size` is not stable.
pub fn control_html(dir: &Path, text: &str, scale: f64, name: &str) -> PathBuf {
    let font = oracle::fonts_dir().join("noto-sans/NotoSans-Regular.ttf");
    let font = font.canonicalize().expect("font file");
    let html = format!(
        "<!doctype html><meta charset=utf-8><style>\
@font-face{{font-family:HewNoto;src:url(file://{font})}}\
@page{{size:{PAGE_W_PX}px {PAGE_H_PX}px;margin:0}}\
html,body{{margin:0;background:#fff;color:#000}}\
body{{text-rendering:geometricPrecision;direction:ltr;font:{fs}px/{lh}px HewNoto;white-space:nowrap;padding-left:{pad}px}}\
</style><body>{text}</body>",
        font = font.display(),
        fs = 20.0 * scale,
        lh = PAGE_H_PX as f64 * scale,
        pad = 16.0 * scale,
    );
    let p = dir.join(name);
    std::fs::write(&p, html).unwrap();
    p
}

/// Run the control and return its mean pixel error.
pub fn measure(chromium: &Path, text: &str) -> f64 {
    let dir = oracle::scratch("render");
    let html = control_html(&dir, text, 1.0, "print.html");
    let shot_html = control_html(&dir, text, DPI as f64 / 96.0, "shot.html");
    let pdf = dir.join("control.pdf");
    let png = dir.join("control.png");
    oracle::print_pdf(chromium, &html, &pdf);
    oracle::screenshot(
        chromium,
        &shot_html,
        &png,
        PAGE_W_PX * DPI / 96,
        PAGE_H_PX * DPI / 96,
        1.0,
    );
    let a = raster::decode_pnm(&oracle::pdftoppm_page1(&pdf, DPI)).unwrap();
    let b = raster::decode_png(&std::fs::read(&png).unwrap()).unwrap();
    raster::mean_abs_error(&a, &b).unwrap()
}

/// `key<TAB>value` lines of the control fixture.
pub fn read_control() -> std::collections::BTreeMap<String, String> {
    std::fs::read_to_string(control_file())
        .expect("control.tsv")
        .lines()
        .filter(|l| !l.starts_with('#') && !l.is_empty())
        .filter_map(|l| l.split_once('\t'))
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect()
}
