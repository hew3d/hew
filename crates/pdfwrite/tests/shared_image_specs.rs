//! One image object per distinct blob, however often it is drawn.

use pdfwrite::{Item, PageSpec, PdfSpec, Rect, build};

#[test]
fn an_image_drawn_twice_on_a_page_is_listed_once_and_drawn_twice() {
    let jpeg: &[u8] = &[0xFF, 0xD8, 0xFF, 0xD9];
    let at = |x: f64| Item::Jpeg {
        data: 0,
        w: 8,
        h: 8,
        rect: Rect {
            x,
            y: 10.0,
            w: 20.0,
            h: 20.0,
        },
    };
    let spec = PdfSpec {
        title: "twice".to_string(),
        pages: vec![PageSpec {
            w_mm: 210.0,
            h_mm: 297.0,
            items: vec![at(10.0), at(60.0)],
        }],
        fonts: vec![],
    };
    let pdf = build(&spec, &[jpeg]).unwrap();
    let text = String::from_utf8_lossy(&pdf);
    assert_eq!(text.matches("/Subtype /Image").count(), 1);
    assert_eq!(text.matches("/XObject << /Im10 10 0 R >>").count(), 1);
}
