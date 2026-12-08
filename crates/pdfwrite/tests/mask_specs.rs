//! Executable specs for `Item::Mask` (work package F2 of
//! docs/design/pdf-fonts.md, decision 20): a box filled with `gray` under
//! an 8-bit `/SMask` built from the blob.
//!
//! The unrotated box runs `ascent_mm` above the baseline to `descent_mm`
//! below it, `w_mm` wide, anchored on the baseline at `(x_mm, y_mm)` per
//! `align` and rotated clockwise about the anchor by `rotate_deg`, the same
//! convention as `Item::Text`.

// The expected matrix is computed with std trig; nothing here reaches a document.
#![allow(clippy::disallowed_methods)]

mod support;

use pdfwrite::{Align, Item, PT_PER_MM, PageSpec, PdfError, PdfSpec, Rect, build};
use support::pdf::Pdf;

const PAGE_W: f64 = 210.0;
const PAGE_H: f64 = 297.0;

#[allow(clippy::too_many_arguments)]
fn mask(
    x: f64,
    y: f64,
    align: Align,
    rotate: f64,
    w: f64,
    asc: f64,
    desc: f64,
    blob: usize,
    px_w: u32,
    px_h: u32,
    gray: f64,
) -> Item {
    Item::Mask {
        x_mm: x,
        y_mm: y,
        align,
        rotate_deg: rotate,
        w_mm: w,
        ascent_mm: asc,
        descent_mm: desc,
        blob,
        px_w,
        px_h,
        gray,
    }
}

fn spec(items: Vec<Item>) -> PdfSpec {
    PdfSpec {
        title: "mask".into(),
        pages: vec![PageSpec {
            w_mm: PAGE_W,
            h_mm: PAGE_H,
            items,
        }],
        fonts: Vec::new(),
    }
}

fn alpha(n: usize) -> Vec<u8> {
    (0..n).map(|i| (i * 7 % 256) as u8).collect()
}

/// Numbers before the first `cm` that precedes `/<name> Do`.
fn cm_of(content: &str) -> [f64; 6] {
    let i = content.find(" cm ").expect("a cm operator");
    let nums: Vec<f64> = content[..i]
        .split_whitespace()
        .rev()
        .take(6)
        .map(|t| t.parse().unwrap())
        .collect();
    let mut m = [0.0; 6];
    for (k, v) in nums.iter().rev().enumerate() {
        m[k] = *v;
    }
    m
}

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() < 2e-4
}

/// The matrix the writer must produce for an anchor and box (decision 20).
#[allow(clippy::too_many_arguments)]
fn expected_cm(x: f64, y: f64, align: Align, rot: f64, w: f64, asc: f64, desc: f64) -> [f64; 6] {
    let shift = match align {
        Align::Left => 0.0,
        Align::Center => w / 2.0,
        Align::Right => w,
    };
    let (sr, cr) = rot.to_radians().sin_cos();
    let x0 = x - shift * cr;
    let y0 = y - shift * sr;
    let h = asc + desc;
    let bx = x0 * PT_PER_MM;
    let by = PAGE_H * PT_PER_MM - y0 * PT_PER_MM;
    [
        w * PT_PER_MM * cr,
        -w * PT_PER_MM * sr,
        h * PT_PER_MM * sr,
        h * PT_PER_MM * cr,
        bx - desc * PT_PER_MM * sr,
        by - desc * PT_PER_MM * cr,
    ]
}

fn build_one(item: Item, blob: &[u8]) -> (Vec<u8>, Pdf) {
    let bytes = build(&spec(vec![item]), &[blob]).expect("builds");
    let pdf = Pdf::parse(&bytes).expect("parses");
    (bytes, pdf)
}

fn check_placement(x: f64, y: f64, align: Align, rot: f64) {
    let (w, asc, desc) = (40.0, 2.4, 0.7);
    let (px_w, px_h) = (12u32, 5u32);
    let blob = alpha((px_w * px_h) as usize);
    let (_, pdf) = build_one(
        mask(x, y, align, rot, w, asc, desc, 0, px_w, px_h, 0.25),
        &blob,
    );
    let pages = pdf.pages();
    let content = String::from_utf8(pdf.page_content(pages[0].1).unwrap()).unwrap();
    let got = cm_of(&content);
    let want = expected_cm(x, y, align, rot, w, asc, desc);
    for k in 0..6 {
        assert!(
            close(got[k], want[k]),
            "{align:?} rot {rot}: cm[{k}] {} != {} in {content}",
            got[k],
            want[k]
        );
    }
    assert!(content.contains(" Do"), "{content}");
}

#[test]
fn unrotated_all_three_aligns() {
    for align in [Align::Left, Align::Center, Align::Right] {
        check_placement(60.0, 100.0, align, 0.0);
    }
}

#[test]
fn rotated_all_three_aligns() {
    for align in [Align::Left, Align::Center, Align::Right] {
        for rot in [90.0, -90.0, 30.0, 180.0] {
            check_placement(60.0, 100.0, align, rot);
        }
    }
}

#[test]
fn unrotated_left_box_corners_are_where_the_doc_says() {
    // Baseline at y=100, ascent 2.4 above, descent 0.7 below, 40 wide.
    let got = expected_cm(10.0, 100.0, Align::Left, 0.0, 40.0, 2.4, 0.7);
    let top = PAGE_H * PT_PER_MM - (100.0 - 2.4) * PT_PER_MM;
    assert!(close(got[5] + got[3], top));
    assert!(close(got[4], 10.0 * PT_PER_MM));
}

#[test]
fn image_pair_has_the_blob_sizes_and_the_smask_link() {
    let (px_w, px_h) = (30u32, 4u32);
    let blob = alpha((px_w * px_h) as usize);
    let (bytes, pdf) = build_one(
        mask(
            5.0,
            50.0,
            Align::Left,
            0.0,
            20.0,
            2.0,
            0.5,
            0,
            px_w,
            px_h,
            0.1,
        ),
        &blob,
    );
    assert!(bytes.starts_with(b"%PDF-1.4"));
    let imgs = pdf.image_xobjects();
    assert_eq!(imgs.len(), 2, "{imgs:?}");
    let base = imgs.iter().find(|i| i.smask.is_some()).expect("base image");
    let sm = imgs
        .iter()
        .find(|i| Some(i.obj) == base.smask)
        .expect("linked smask");
    assert_eq!(base.color_space.as_deref(), Some("DeviceGray"));
    assert_eq!(sm.color_space.as_deref(), Some("DeviceGray"));
    assert_eq!((base.bits, sm.bits), (8, 8));
    assert_eq!((sm.width, sm.height), (px_w as i64, px_h as i64));
    assert_eq!((base.width, base.height), (px_w as i64, px_h as i64));
    assert_eq!(pdf.stream(sm.obj).unwrap(), blob, "alpha round-trips");
    let g = pdf.stream(base.obj).unwrap();
    assert_eq!(g.len(), (px_w * px_h) as usize);
    assert!(g.iter().all(|&b| b == 26), "gray 0.1 is byte 26: {g:?}");
}

#[test]
fn the_page_lists_the_base_image_as_an_xobject() {
    let blob = alpha(6);
    let (_, pdf) = build_one(
        mask(5.0, 50.0, Align::Left, 0.0, 20.0, 2.0, 0.5, 0, 3, 2, 0.0),
        &blob,
    );
    let pages = pdf.pages();
    let res = pdf.get(pages[0].1, "Resources").unwrap().as_dict().unwrap();
    let xo = pdf.get(res, "XObject").unwrap().as_dict().unwrap();
    let base = pdf
        .image_xobjects()
        .into_iter()
        .find(|i| i.smask.is_some())
        .unwrap();
    assert!(xo.values().any(|v| v.as_ref() == Some(base.obj)));
}

#[test]
fn masks_and_ordinary_images_coexist() {
    let rgb = vec![200u8; 2 * 2 * 3];
    let a = alpha(8);
    let s = spec(vec![
        Item::Rgb {
            data: 0,
            w: 2,
            h: 2,
            rect: Rect {
                x: 1.0,
                y: 1.0,
                w: 5.0,
                h: 5.0,
            },
        },
        mask(5.0, 50.0, Align::Center, 15.0, 20.0, 2.0, 0.5, 1, 4, 2, 0.0),
        mask(5.0, 70.0, Align::Left, 0.0, 20.0, 2.0, 0.5, 1, 4, 2, 0.5),
    ]);
    let bytes = build(&s, &[&rgb, &a]).unwrap();
    let pdf = Pdf::parse(&bytes).unwrap();
    assert_eq!(pdf.image_xobjects().len(), 5);
    assert_eq!(build(&s, &[&rgb, &a]).unwrap(), bytes, "deterministic");
}

#[test]
fn bad_blob_index_is_an_error_not_a_panic() {
    let s = spec(vec![mask(
        5.0,
        50.0,
        Align::Left,
        0.0,
        20.0,
        2.0,
        0.5,
        3,
        2,
        2,
        0.0,
    )]);
    assert_eq!(build(&s, &[&[0u8; 4]]), Err(PdfError::MissingBlob(3)));
    assert_eq!(build(&s, &[]), Err(PdfError::MissingBlob(3)));
}

#[test]
fn wrong_blob_length_is_an_error_not_a_panic() {
    for len in [0usize, 5, 7, 9, 100] {
        let blob = vec![9u8; len];
        let s = spec(vec![mask(
            5.0,
            50.0,
            Align::Left,
            0.0,
            20.0,
            2.0,
            0.5,
            0,
            4,
            2,
            0.0,
        )]);
        match build(&s, &[&blob]) {
            Err(PdfError::BadMaskLength {
                index,
                expected,
                actual,
            }) => {
                assert_eq!((index, expected, actual), (0, 8, len));
            }
            other => panic!("len {len}: {other:?}"),
        }
    }
}

#[test]
fn huge_dimensions_do_not_overflow() {
    let s = spec(vec![mask(
        5.0,
        50.0,
        Align::Left,
        0.0,
        20.0,
        2.0,
        0.5,
        0,
        u32::MAX,
        u32::MAX,
        0.0,
    )]);
    assert!(matches!(
        build(&s, &[&[0u8; 4]]),
        Err(PdfError::BadMaskLength { .. })
    ));
}

#[test]
fn empty_alpha_draws_nothing_and_is_not_an_error() {
    for (pw, ph) in [(0u32, 0u32), (0, 5), (5, 0)] {
        let s = spec(vec![mask(
            5.0,
            50.0,
            Align::Left,
            0.0,
            20.0,
            2.0,
            0.5,
            0,
            pw,
            ph,
            0.0,
        )]);
        let bytes = build(&s, &[&[]]).expect("empty alpha builds");
        let pdf = Pdf::parse(&bytes).unwrap();
        assert!(pdf.image_xobjects().is_empty());
        let pages = pdf.pages();
        let content = String::from_utf8(pdf.page_content(pages[0].1).unwrap()).unwrap();
        assert!(!content.contains(" Do"), "{content}");
    }
}

#[test]
fn a_document_without_a_mask_has_no_images() {
    let s = spec(vec![Item::Text {
        x: 10.0,
        y: 20.0,
        size_mm: 3.0,
        bold: false,
        text: "x".into(),
        gray: 0.0,
        align: Align::Left,
        rotate_deg: 0.0,
        builtin: false,
    }]);
    let pdf = Pdf::parse(&build(&s, &[]).unwrap()).unwrap();
    assert!(pdf.image_xobjects().is_empty());
}
