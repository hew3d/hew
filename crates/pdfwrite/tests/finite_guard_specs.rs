//! Executable specs for the writer's number guard
//! (docs/design/plugins/impl/M5-PLAN.md D19, D21): every number a page item
//! carries is written finite. A coordinate or length is clamped to
//! +-1e6 mm, so a point far off the page is clipped by the page box the way
//! the preview clips it, and is never bent to 0. NaN is written as 0. A dash
//! whose entries are all under 0.01 mm is written as a solid line, since a
//! PDF dash array of zeros is an error.

mod support;

use pdfwrite::{Align, Item, PT_PER_MM, PageSpec, PdfSpec, Rect, ShapeOp, build};
use support::pdf::Pdf;

const PAGE_H: f64 = 297.0;
const LIMIT_MM: f64 = 1e6;

fn content(items: Vec<Item>, blobs: &[&[u8]]) -> String {
    let spec = PdfSpec {
        title: "guard".into(),
        pages: vec![PageSpec {
            w_mm: 210.0,
            h_mm: PAGE_H,
            items,
        }],
        fonts: Vec::new(),
    };
    let bytes = build(&spec, blobs).expect("builds");
    let pdf = Pdf::parse(&bytes).expect("parses");
    let pages = pdf.pages();
    String::from_utf8(pdf.page_content(pages[0].1).unwrap()).unwrap()
}

fn assert_finite(content: &str) {
    for tok in content.split_whitespace() {
        let t = tok.to_ascii_lowercase();
        assert!(
            !t.contains("nan") && !t.contains("inf"),
            "bad token {tok} in {content}"
        );
    }
}

/// The numbers before each operator, in order.
fn ops(content: &str) -> Vec<(String, Vec<f64>)> {
    let mut out = Vec::new();
    let mut nums = Vec::new();
    for tok in content.split_whitespace() {
        if let Ok(v) = tok.parse::<f64>() {
            nums.push(v);
        } else {
            out.push((tok.to_string(), std::mem::take(&mut nums)));
        }
    }
    out
}

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() <= 1e-3 * b.abs().max(1.0)
}

fn path(segs: Vec<[f64; 4]>, width_mm: f64, dash: Option<Vec<f64>>) -> Item {
    Item::Path {
        segs,
        width_mm,
        dash,
        gray: 0.0,
        clip: None,
    }
}

#[test]
fn huge_line_coordinates_and_width_are_written_finite() {
    let c = content(
        vec![path(
            vec![[1e308, -1e308, f64::MAX, 5.0]],
            1e308,
            Some(vec![1e308, 2.0]),
        )],
        &[],
    );
    assert_finite(&c);
}

#[test]
fn a_far_line_point_is_clamped_to_the_limit_not_zeroed() {
    let c = content(vec![path(vec![[10.0, 10.0, 1e300, 10.0]], 0.2, None)], &[]);
    let o = ops(&c);
    let l = o.iter().find(|(n, _)| n == "l").expect("l");
    assert!(close(l.1[0], LIMIT_MM * PT_PER_MM), "{c}");
}

#[test]
fn huge_rect_text_and_image_numbers_are_written_finite() {
    let rect = Item::Rect {
        rect: Rect {
            x: -1e308,
            y: 1e308,
            w: 1e308,
            h: f64::NAN,
        },
        stroke_mm: Some(1e308),
        fill_gray: None,
        gray: 0.0,
    };
    let text = Item::Text {
        x: 1e308,
        y: -1e308,
        size_mm: 4.0,
        bold: false,
        text: "A".into(),
        gray: 0.0,
        align: Align::Left,
        rotate_deg: 0.0,
        builtin: false,
    };
    let rgb = [0u8, 0, 0];
    let image = Item::Rgb {
        data: 0,
        w: 1,
        h: 1,
        rect: Rect {
            x: 1e308,
            y: 1e308,
            w: 1e308,
            h: 1e308,
        },
    };
    let c = content(vec![rect, text, image], &[&rgb]);
    assert_finite(&c);
}

#[test]
fn a_far_shape_point_is_clamped_to_the_limit_not_zeroed() {
    let shape = Item::Shape {
        ops: vec![
            ShapeOp::Move(10.0, 10.0),
            ShapeOp::Line(1e13, 10.0),
            ShapeOp::Line(10.0, 20.0),
            ShapeOp::Close,
        ],
        fill: Some(0.5),
        stroke: None,
        width_mm: 0.2,
    };
    let c = content(vec![shape], &[]);
    let o = ops(&c);
    let l = o.iter().find(|(n, _)| n == "l").expect("l");
    assert!(
        close(l.1[0], LIMIT_MM * PT_PER_MM),
        "a far point must not be bent to 0: {c}"
    );
    assert!(close(l.1[1], (PAGE_H - 10.0) * PT_PER_MM), "{c}");
}

#[test]
fn a_dash_of_tiny_entries_is_written_solid() {
    let c = content(
        vec![path(
            vec![[0.0, 0.0, 10.0, 0.0]],
            0.2,
            Some(vec![1e-9, 0.005]),
        )],
        &[],
    );
    assert!(c.contains("[] 0 d"), "{c}");
}

#[test]
fn a_dash_with_one_real_entry_is_kept() {
    let c = content(
        vec![path(vec![[0.0, 0.0, 10.0, 0.0]], 0.2, Some(vec![1.5, 0.0]))],
        &[],
    );
    assert!(!c.contains("[] 0 d"), "{c}");
    assert_finite(&c);
}
