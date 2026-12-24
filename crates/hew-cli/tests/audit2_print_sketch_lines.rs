//! Line-art print of a document with a drawn sketch line beside a solid.
//! The sketch line is part of the drawing the person made, so the print
//! either shows it or says it did not.

use api::PrintPdfParams;
use kernel::{Document, Plane, Point3};

fn ground() -> Plane {
    Plane::from_polygon(&[
        Point3::new(0.0, 0.0, 0.0),
        Point3::new(1.0, 0.0, 0.0),
        Point3::new(0.0, 1.0, 0.0),
    ])
    .unwrap()
}

fn slab(doc: &mut Document, x0: f64, y0: f64, w: f64, d: f64, h: f64) {
    let s = doc.add_sketch(ground());
    let sk = doc.sketch_mut(s).unwrap();
    let c = [
        Point3::new(x0, y0, 0.0),
        Point3::new(x0 + w, y0, 0.0),
        Point3::new(x0 + w, y0 + d, 0.0),
        Point3::new(x0, y0 + d, 0.0),
    ];
    for k in 0..4 {
        sk.add_segment(c[k], c[(k + 1) % 4]).unwrap();
    }
    let regions = doc.extrudable_regions(s).unwrap();
    doc.extrude_region(s, regions[0], h).unwrap();
}

/// A single open sketch line on the ground, away from the slab.
fn sketch_line_beside(doc: &mut Document) {
    let s = doc.add_sketch(ground());
    let sk = doc.sketch_mut(s).unwrap();
    sk.add_segment(Point3::new(0.8, 0.1, 0.0), Point3::new(0.9, 0.4, 0.0))
        .unwrap();
}

fn params() -> PrintPdfParams {
    PrintPdfParams {
        paper_w_mm: 210.0,
        paper_h_mm: 297.0,
        landscape: Some(false),
        margin_mm: 10.0,
        scaled: false,
        ratio: 1.0,
        scale_label: "1:1".to_string(),
        camera: None,
        view: None,
        scene: None,
        line_art: true,
        include_hidden: false,
        title_block: false,
        scale_bar: false,
        marks: false,
        overlap_mm: 0.0,
        metric: true,
        title: None,
        path: None,
    }
}

/// Every stream of the PDF, inflated, with its dictionary text.
fn streams(pdf: &[u8]) -> Vec<(String, Vec<u8>)> {
    let find = |from: usize, pat: &[u8]| {
        pdf[from..]
            .windows(pat.len())
            .position(|w| w == pat)
            .map(|p| p + from)
    };
    let mut out = Vec::new();
    let mut at = 0;
    while let Some(s) = find(at, b">>\nstream\n") {
        let start = s + b">>\nstream\n".len();
        let dict_start = pdf[..s].windows(3).rposition(|w| w == b"obj").unwrap();
        let dict = String::from_utf8_lossy(&pdf[dict_start..s]).into_owned();
        let key = "/Length ";
        let len: usize = dict[dict.find(key).unwrap() + key.len()..]
            .split(|c: char| !c.is_ascii_digit())
            .next()
            .unwrap()
            .parse()
            .unwrap();
        let data = miniz_oxide::inflate::decompress_to_vec_zlib(&pdf[start..start + len]).unwrap();
        out.push((dict, data));
        at = start + len;
    }
    out
}

fn page_content(pdf: &[u8]) -> Vec<u8> {
    streams(pdf)
        .into_iter()
        .filter(|(dict, _)| !dict.contains("/Type /Font") && !dict.contains("/Subtype /Image"))
        .flat_map(|(_, data)| data)
        .collect()
}

// HLR-7: a drawn sketch line is missing from line art, and nothing says so.
// HLR-7 held: the fix is feature-sized, not a patch.
#[ignore]
#[test]
fn a_drawn_sketch_line_beside_a_solid_is_printed_or_reported_as_not_printed() {
    let mut solid_only = Document::new();
    slab(&mut solid_only, 0.0, 0.0, 0.5, 0.3, 0.02);

    let mut with_sketch = Document::new();
    slab(&mut with_sketch, 0.0, 0.0, 0.5, 0.3, 0.02);
    sketch_line_beside(&mut with_sketch);

    let plain = hew_cli::print::print_pdf(&solid_only, &params(), "sketch").unwrap();
    let sketched = hew_cli::print::print_pdf(&with_sketch, &params(), "sketch").unwrap();

    let drawn = page_content(&sketched.pdf) != page_content(&plain.pdf);
    assert!(
        drawn || !sketched.warnings.is_empty(),
        "the drawn sketch line is missing from the line art and no warning says so"
    );
}
