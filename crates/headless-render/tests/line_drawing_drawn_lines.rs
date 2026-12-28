//! `hew.view.line_drawing` of a document that holds only drawn lines.

use api::{LineDrawingFormat, LineDrawingParams, StandardView};
use kernel::{Document, EntityRef, Plane, Point3};

fn params() -> LineDrawingParams {
    LineDrawingParams {
        camera: None,
        view: Some(StandardView::Top),
        scene: None,
        selection: None,
        scale: 1.0,
        format: LineDrawingFormat::Segments,
        include_hidden: false,
        include_soft: false,
        path: None,
    }
}

#[test]
fn a_document_of_drawn_lines_is_drawn_and_an_empty_one_refuses() {
    let mut doc = Document::new();
    let refusal = headless_render::line_drawing(&doc, &params()).unwrap_err();
    assert_eq!(refusal.name, "nothing_to_render");

    let ground = Plane::from_polygon(&[
        Point3::new(0.0, 0.0, 0.0),
        Point3::new(1.0, 0.0, 0.0),
        Point3::new(0.0, 1.0, 0.0),
    ])
    .unwrap();
    let s = doc.add_sketch(ground);
    doc.sketch_mut(s)
        .unwrap()
        .add_segment(Point3::new(1.0, 1.0, 0.0), Point3::new(3.0, 1.0, 0.0))
        .unwrap();
    let r = headless_render::line_drawing(&doc, &params()).unwrap();
    let sid = doc.sid_of(&EntityRef::Sketch(s)).unwrap();
    assert_eq!(r.ids, [format!("skt_{sid:x}")]);
    assert_eq!(r.kinds, ["hard"]);
    let [x0, _, x1, _] = r.segments[0];
    assert!(((x1 - x0).abs() - 2.0).abs() < 1e-6);
}
