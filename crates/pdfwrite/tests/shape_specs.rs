//! Executable specs for `Item::Shape { ops, fill, stroke, width_mm }`
//! (work package W3a; docs/design/plugins/impl/M5-PLAN.md D21): a filled
//! and/or stroked outline of move, line, cubic and close operations, in mm
//! from the page's top-left, written as PDF path operators.
//!
//! Contract pinned here:
//! - `fill` / `stroke` are gray levels. `fill` becomes `g`, `stroke` becomes
//!   `G`, and `width_mm` becomes `w` in points, only when the matching paint
//!   is on.
//! - The paint operator is `B` (both), `f` (fill only), `S` (stroke only);
//!   neither paints nothing (no `B`, `f`, `S`).
//! - `Move` is `m`, `Line` is `l`, `Cubic` is `c`, `Close` is `h`, all
//!   with y flipped to the PDF page (y up).
//! - Nothing is clipped by the writer: coordinates outside the page are
//!   written as given and the page box clips.
//! - A shape adds no image object and nothing for the text plan.

mod support;

use pdfwrite::{Item, PT_PER_MM, PageSpec, PdfSpec, Rect, ShapeOp, build, plan};
use support::pdf::Pdf;

const PAGE_W: f64 = 210.0;
const PAGE_H: f64 = 297.0;

fn spec(items: Vec<Item>) -> PdfSpec {
    PdfSpec {
        title: "shape".into(),
        pages: vec![PageSpec {
            w_mm: PAGE_W,
            h_mm: PAGE_H,
            items,
        }],
        fonts: Vec::new(),
    }
}

fn shape(ops: Vec<ShapeOp>, fill: Option<f64>, stroke: Option<f64>, width_mm: f64) -> Item {
    Item::Shape {
        ops,
        fill,
        stroke,
        width_mm,
    }
}

fn triangle() -> Vec<ShapeOp> {
    vec![
        ShapeOp::Move(10.0, 20.0),
        ShapeOp::Line(50.0, 20.0),
        ShapeOp::Line(30.0, 60.0),
        ShapeOp::Close,
    ]
}

/// The page content as (operator, numbers before it), in order.
fn content_ops(items: Vec<Item>) -> (Vec<(String, Vec<f64>)>, Pdf) {
    let bytes = build(&spec(items), &[]).expect("builds");
    let pdf = Pdf::parse(&bytes).expect("parses");
    let pages = pdf.pages();
    let content = String::from_utf8(pdf.page_content(pages[0].1).unwrap()).unwrap();
    let mut out = Vec::new();
    let mut nums: Vec<f64> = Vec::new();
    for tok in content.split_whitespace() {
        if let Ok(v) = tok.parse::<f64>() {
            nums.push(v);
        } else {
            out.push((tok.to_string(), std::mem::take(&mut nums)));
        }
    }
    (out, pdf)
}

fn find<'a>(ops: &'a [(String, Vec<f64>)], name: &str) -> Vec<&'a Vec<f64>> {
    ops.iter()
        .filter(|(o, _)| o == name)
        .map(|(_, n)| n)
        .collect()
}

fn has(ops: &[(String, Vec<f64>)], name: &str) -> bool {
    ops.iter().any(|(o, _)| o == name)
}

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() < 2e-3
}

fn pt_x(x: f64) -> f64 {
    x * PT_PER_MM
}
fn pt_y(y: f64) -> f64 {
    (PAGE_H - y) * PT_PER_MM
}

#[test]
fn fill_and_stroke_is_one_b_with_both_grays_and_the_width() {
    let (ops, _) = content_ops(vec![shape(triangle(), Some(0.5), Some(0.1), 0.4)]);
    assert!(has(&ops, "B"), "{ops:?}");
    assert!(!has(&ops, "f") && !has(&ops, "S"), "{ops:?}");
    assert!(close(find(&ops, "g")[0][0], 0.5), "{ops:?}");
    assert!(close(find(&ops, "G")[0][0], 0.1), "{ops:?}");
    assert!(close(find(&ops, "w")[0][0], 0.4 * PT_PER_MM), "{ops:?}");
}

#[test]
fn fill_only_is_f_and_has_no_stroke_color() {
    let (ops, _) = content_ops(vec![shape(triangle(), Some(0.3), None, 0.2)]);
    assert!(has(&ops, "f"), "{ops:?}");
    assert!(!has(&ops, "B") && !has(&ops, "S"), "{ops:?}");
    assert!(close(find(&ops, "g")[0][0], 0.3), "{ops:?}");
    assert!(!has(&ops, "G"), "{ops:?}");
}

#[test]
fn stroke_only_is_s_with_color_and_width_and_no_fill_color() {
    let (ops, _) = content_ops(vec![shape(triangle(), None, Some(0.0), 1.5)]);
    assert!(has(&ops, "S"), "{ops:?}");
    assert!(!has(&ops, "B") && !has(&ops, "f"), "{ops:?}");
    assert!(close(find(&ops, "G")[0][0], 0.0), "{ops:?}");
    assert!(close(find(&ops, "w")[0][0], 1.5 * PT_PER_MM), "{ops:?}");
    assert!(!has(&ops, "g"), "{ops:?}");
}

#[test]
fn gray_zero_is_black_not_absent() {
    let (ops, _) = content_ops(vec![shape(triangle(), Some(0.0), Some(0.0), 0.2)]);
    assert!(has(&ops, "B"), "{ops:?}");
    assert!(close(find(&ops, "g")[0][0], 0.0));
    assert!(close(find(&ops, "G")[0][0], 0.0));
}

#[test]
fn neither_fill_nor_stroke_paints_nothing() {
    let (ops, _) = content_ops(vec![shape(triangle(), None, None, 0.2)]);
    for paint in ["B", "f", "S", "b", "s", "F", "B*", "f*"] {
        assert!(!has(&ops, paint), "{paint}: {ops:?}");
    }
}

#[test]
fn operations_are_written_with_y_flipped_to_the_pdf_page() {
    let ops_in = vec![
        ShapeOp::Move(10.0, 20.0),
        ShapeOp::Line(50.0, 25.0),
        ShapeOp::Cubic(60.0, 30.0, 70.0, 40.0, 80.0, 50.0),
        ShapeOp::Close,
    ];
    let (ops, _) = content_ops(vec![shape(ops_in, None, Some(0.0), 0.2)]);
    let m = find(&ops, "m");
    assert_eq!(m.len(), 1, "{ops:?}");
    assert!(
        close(m[0][0], pt_x(10.0)) && close(m[0][1], pt_y(20.0)),
        "{ops:?}"
    );
    let l = find(&ops, "l");
    assert_eq!(l.len(), 1, "{ops:?}");
    assert!(
        close(l[0][0], pt_x(50.0)) && close(l[0][1], pt_y(25.0)),
        "{ops:?}"
    );
    let c = find(&ops, "c");
    assert_eq!(c.len(), 1, "{ops:?}");
    let want = [
        pt_x(60.0),
        pt_y(30.0),
        pt_x(70.0),
        pt_y(40.0),
        pt_x(80.0),
        pt_y(50.0),
    ];
    for k in 0..6 {
        assert!(
            close(c[0][k], want[k]),
            "c[{k}] {} != {} in {ops:?}",
            c[0][k],
            want[k]
        );
    }
    assert_eq!(find(&ops, "h").len(), 1, "{ops:?}");
}

#[test]
fn close_comes_before_the_paint_operator_and_the_path_is_in_order() {
    let (ops, _) = content_ops(vec![shape(triangle(), Some(0.5), Some(0.0), 0.2)]);
    let names: Vec<&str> = ops.iter().map(|(o, _)| o.as_str()).collect();
    let at = |n: &str| {
        names
            .iter()
            .position(|x| *x == n)
            .unwrap_or_else(|| panic!("{n} in {names:?}"))
    };
    assert!(
        at("m") < at("l") && at("l") < at("h") && at("h") < at("B"),
        "{names:?}"
    );
    assert!(
        at("g") < at("m") && at("G") < at("m") && at("w") < at("m"),
        "{names:?}"
    );
    assert_eq!(names.iter().filter(|n| **n == "l").count(), 2);
}

#[test]
fn state_is_saved_and_restored_around_each_shape() {
    let (ops, _) = content_ops(vec![
        shape(triangle(), Some(0.5), Some(0.1), 3.0),
        shape(triangle(), None, Some(0.9), 0.1),
    ]);
    let q = ops.iter().filter(|(o, _)| o == "q").count();
    let big_q = ops.iter().filter(|(o, _)| o == "Q").count();
    assert_eq!(q, big_q, "{ops:?}");
    assert!(q >= 2, "{ops:?}");
    // The second shape sets its own width and gray (nothing is inherited).
    let w = find(&ops, "w");
    assert_eq!(w.len(), 2, "{ops:?}");
    assert!(close(w[1][0], 0.1 * PT_PER_MM));
}

#[test]
fn coordinates_past_the_page_are_written_as_given() {
    let (ops, _) = content_ops(vec![shape(
        vec![
            ShapeOp::Move(-50.0, -50.0),
            ShapeOp::Line(500.0, 700.0),
            ShapeOp::Close,
        ],
        Some(0.5),
        None,
        0.2,
    )]);
    let m = find(&ops, "m");
    let l = find(&ops, "l");
    assert!(
        close(m[0][0], pt_x(-50.0)) && close(m[0][1], pt_y(-50.0)),
        "{ops:?}"
    );
    assert!(
        close(l[0][0], pt_x(500.0)) && close(l[0][1], pt_y(700.0)),
        "{ops:?}"
    );
}

#[test]
fn empty_ops_build_and_paint_nothing() {
    let (ops, _) = content_ops(vec![shape(Vec::new(), Some(0.5), Some(0.0), 0.2)]);
    for paint in ["B", "f", "S"] {
        assert!(!has(&ops, paint), "{paint}: {ops:?}");
    }
}

#[test]
fn a_shape_keeps_its_place_among_other_items() {
    let rect = Item::Rect {
        rect: Rect {
            x: 1.0,
            y: 1.0,
            w: 5.0,
            h: 5.0,
        },
        stroke_mm: Some(0.2),
        fill_gray: None,
        gray: 0.0,
    };
    let (ops, _) = content_ops(vec![rect, shape(triangle(), Some(0.5), None, 0.2)]);
    let names: Vec<&str> = ops.iter().map(|(o, _)| o.as_str()).collect();
    let re = names.iter().position(|n| *n == "re").expect("re");
    let m = names.iter().position(|n| *n == "m").expect("m");
    assert!(re < m, "{names:?}");
}

#[test]
fn a_shape_adds_no_image_and_nothing_to_the_text_plan() {
    let s = spec(vec![shape(triangle(), Some(0.5), Some(0.0), 0.2)]);
    let bytes = build(&s, &[]).expect("builds");
    let pdf = Pdf::parse(&bytes).expect("parses");
    assert!(pdf.image_xobjects().is_empty());
    let p = plan(&s, &[]);
    assert!(p.faces.is_empty() && p.uncovered.is_empty(), "{p:?}");
}

#[test]
fn non_finite_numbers_do_not_panic() {
    // The host checks numbers first; the writer still must not trap in WASM.
    let bad = shape(
        vec![
            ShapeOp::Move(f64::NAN, 1.0),
            ShapeOp::Line(f64::INFINITY, 2.0),
        ],
        Some(f64::NAN),
        Some(0.0),
        f64::NAN,
    );
    if let Ok(bytes) = build(&spec(vec![bad]), &[]) {
        let pdf = Pdf::parse(&bytes).expect("parses");
        let pages = pdf.pages();
        let content = String::from_utf8(pdf.page_content(pages[0].1).unwrap()).unwrap();
        for tok in content.split_whitespace() {
            let t = tok.to_ascii_lowercase();
            assert!(
                !t.contains("nan") && !t.contains("inf"),
                "bad token {tok} in {content}"
            );
        }
    }
}
