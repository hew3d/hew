//! Executable specs for `plan` (docs/design/pdf-fonts.md decision 18 and the
//! "Expected plans for F3" list), written before the implementation.

use pdfwrite::{
    Align, Face, FaceNeed, FontRef, Item, PageSpec, PdfSpec, TextPlan, Uncovered, plan,
};

fn pdf_font_dir() -> std::path::PathBuf {
    std::path::PathBuf::from(
        std::env::var_os("CARGO_MANIFEST_DIR").expect("run the tests through cargo"),
    )
    .join("../../app/src/assets/pdf-fonts")
}

fn read(rel: &str) -> Vec<u8> {
    std::fs::read(pdf_font_dir().join(rel)).unwrap_or_else(|e| panic!("{rel}: {e}"))
}

/// Blob order: 0 sans regular, 1 sans bold, 2 arabic regular, 3 arabic bold.
fn blobs_owned() -> Vec<Vec<u8>> {
    vec![
        read("noto-sans/NotoSans-Regular.ttf"),
        read("noto-sans/NotoSans-Bold.ttf"),
        read("noto-sans-arabic/NotoSansArabic-Regular.ttf"),
        read("noto-sans-arabic/NotoSansArabic-Bold.ttf"),
    ]
}

fn all_fonts() -> Vec<FontRef> {
    vec![
        FontRef {
            face: Face::Sans,
            bold: false,
            blob: 0,
        },
        FontRef {
            face: Face::Sans,
            bold: true,
            blob: 1,
        },
        FontRef {
            face: Face::Arabic,
            bold: false,
            blob: 2,
        },
        FontRef {
            face: Face::Arabic,
            bold: true,
            blob: 3,
        },
    ]
}

fn text(s: &str, bold: bool, builtin: bool) -> Item {
    Item::Text {
        x: 10.0,
        y: 10.0,
        size_mm: 3.0,
        bold,
        text: s.to_string(),
        gray: 0.0,
        align: Align::Left,
        rotate_deg: 0.0,
        builtin,
    }
}

fn spec(pages: Vec<Vec<Item>>, fonts: Vec<FontRef>) -> PdfSpec {
    PdfSpec {
        title: String::new(),
        pages: pages
            .into_iter()
            .map(|items| PageSpec {
                w_mm: 210.0,
                h_mm: 297.0,
                items,
            })
            .collect(),
        fonts,
    }
}

fn run(s: &PdfSpec) -> TextPlan {
    let owned = blobs_owned();
    let refs: Vec<&[u8]> = owned.iter().map(|v| v.as_slice()).collect();
    plan(s, &refs)
}

fn need(face: Face, bold: bool) -> FaceNeed {
    FaceNeed { face, bold }
}

fn unc(page: usize, item: usize, t: &str) -> Uncovered {
    Uncovered {
        page,
        item,
        text: t.to_string(),
    }
}

fn sorted(mut v: Vec<FaceNeed>) -> Vec<FaceNeed> {
    v.sort_by_key(|n| (n.face, n.bold));
    v
}

#[test]
fn western_strings_need_nothing() {
    for t in ["Table Leg", "Müller", "→ B4", "✂ trim"] {
        let p = run(&spec(vec![vec![text(t, false, false)]], vec![]));
        assert!(p.faces.is_empty(), "{t}");
        assert!(p.uncovered.is_empty(), "{t}");
    }
}

#[test]
fn eighth_sign_needs_sans_and_is_uncovered_without_fonts() {
    let p = run(&spec(
        vec![vec![text("3/8″ = 1′ with ⅜", false, false)]],
        vec![],
    ));
    assert_eq!(p.faces, vec![need(Face::Sans, false)]);
    assert_eq!(p.uncovered, vec![unc(0, 0, "3/8″ = 1′ with ⅜")]);
}

#[test]
fn eighth_sign_is_covered_once_fonts_load() {
    let p = run(&spec(vec![vec![text("with ⅜", false, false)]], all_fonts()));
    assert_eq!(p.faces, vec![need(Face::Sans, false)]);
    assert!(p.uncovered.is_empty());
}

#[test]
fn cyrillic_bold_beside_latin_regular_needs_both_weights() {
    let p = run(&spec(
        vec![vec![text("Привет", true, false), text("Leg", false, false)]],
        vec![],
    ));
    assert_eq!(
        sorted(p.faces),
        vec![need(Face::Sans, false), need(Face::Sans, true)]
    );
    // Fonts empty: Cyrillic is not built-in encodable.
    assert_eq!(p.uncovered, vec![unc(0, 0, "Привет")]);
}

#[test]
fn arabic_needs_sans_and_arabic() {
    let p = run(&spec(vec![vec![text("قائمة القطع", false, false)]], vec![]));
    assert_eq!(
        sorted(p.faces),
        vec![need(Face::Sans, false), need(Face::Arabic, false)]
    );
    // No fonts: nothing in this string is built-in encodable.
    assert_eq!(p.uncovered, vec![unc(0, 0, "قائمة القطع")]);
}

#[test]
fn arabic_weight_follows_its_string() {
    let p = run(&spec(
        vec![vec![text("Leg", false, false), text("قائمة", true, false)]],
        vec![],
    ));
    assert_eq!(
        sorted(p.faces),
        vec![
            need(Face::Sans, false),
            need(Face::Sans, true),
            need(Face::Arabic, true)
        ]
    );
}

#[test]
fn japanese_alone_needs_the_japanese_face_and_is_uncovered_without_it() {
    let p = run(&spec(vec![vec![text("日本語", false, false)]], vec![]));
    assert_eq!(
        sorted(p.faces),
        vec![need(Face::Sans, false), need(Face::Japanese, false)]
    );
    assert_eq!(p.uncovered, vec![unc(0, 0, "日本語")]);
}

#[test]
fn japanese_among_latin_without_a_japanese_font_is_uncovered() {
    let p = run(&spec(
        vec![vec![text("Part 日本語", false, false)]],
        all_fonts(),
    ));
    // The plan names the face whether or not a font for it was handed in.
    assert_eq!(
        sorted(p.faces),
        vec![need(Face::Sans, false), need(Face::Japanese, false)]
    );
    assert_eq!(p.uncovered, vec![unc(0, 0, "Part 日本語")]);
}

#[test]
fn mixed_arabic_line_with_fonts_has_nothing_uncovered() {
    let p = run(&spec(
        vec![vec![text("صفحة 3 من 5 · بلاطة B3", false, false)]],
        all_fonts(),
    ));
    assert!(p.uncovered.is_empty());
    assert_eq!(
        sorted(p.faces),
        vec![need(Face::Sans, false), need(Face::Arabic, false)]
    );
}

#[test]
fn builtin_items_are_never_listed() {
    let items = vec![
        text("日本語 ⅜ قائمة Привет", true, true),
        text("Leg", false, false),
    ];
    for fonts in [vec![], all_fonts()] {
        let p = run(&spec(vec![items.clone()], fonts));
        assert!(p.faces.is_empty());
        assert!(p.uncovered.is_empty());
    }
}

#[test]
fn indexes_are_zero_based_per_page() {
    let p = run(&spec(
        vec![
            vec![text("Leg", false, false)],
            vec![text("Leg", false, false), text("日本", false, false)],
        ],
        vec![],
    ));
    assert_eq!(p.uncovered, vec![unc(1, 1, "日本")]);
}

#[test]
fn faces_do_not_depend_on_spec_fonts() {
    let items = vec![text("Привет قائمة", true, false)];
    let a = run(&spec(vec![items.clone()], vec![]));
    let b = run(&spec(vec![items], all_fonts()));
    assert_eq!(a.faces, b.faces);
}

#[test]
fn missing_or_garbage_blobs_never_panic() {
    let s = spec(
        vec![vec![text("Part 日本語 قائمة", false, false)]],
        all_fonts(),
    );
    let p = plan(&s, &[]);
    assert_eq!(p.uncovered.len(), 1);
    let junk: Vec<&[u8]> = vec![b"x", &[], b"garbage", &[0u8; 64]];
    let p = plan(&s, &junk);
    assert_eq!(p.uncovered.len(), 1);
}
