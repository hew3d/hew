//! `hew.print.pdf` and the document's annotations: they are on the page, or
//! the result says they are not.

use api::PrintPdfParams;
use kernel::{Anchor, Document, Plane, Point3, Vec3};

fn slab(doc: &mut Document, x0: f64, y0: f64, w: f64, d: f64, h: f64) -> kernel::ObjectId {
    let ground = Plane::from_polygon(&[
        Point3::new(0.0, 0.0, 0.0),
        Point3::new(1.0, 0.0, 0.0),
        Point3::new(0.0, 1.0, 0.0),
    ])
    .unwrap();
    let s = doc.add_sketch(ground);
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
    doc.extrude_region(s, regions[0], h).unwrap().0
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

// ------------------------------------------------------------ PDF reading

/// Every stream of the PDF with its dictionary text, inflated.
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

// PDF-7
#[test]
fn a_leader_text_is_printed_or_reported_as_not_printed() {
    let mut doc = Document::new();
    slab(&mut doc, 0.0, 0.0, 0.5, 0.3, 0.02);
    doc.add_leader_text(
        Anchor {
            node: None,
            point: Point3::new(0.25, 0.15, 0.02),
        },
        Vec3::new(0.05, 0.05, 0.1),
        "ZQXLEADER".to_string(),
    )
    .unwrap();
    let result = hew_cli::print::print_pdf(&doc, &params(), "annotated").unwrap();
    let drawn = streams(&result.pdf)
        .iter()
        .any(|(_, data)| String::from_utf8_lossy(data).contains("ZQXLEADER"));
    assert!(
        drawn || !result.warnings.is_empty(),
        "the leader text is missing from the PDF and no warning says so"
    );
}
