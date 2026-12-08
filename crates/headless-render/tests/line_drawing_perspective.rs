//! `hew.view.line_drawing` with a perspective camera frames the drawing by
//! the camera's lens: a rail starting just past the near plane projects far
//! off the page and must not drop the distant part's short lines.

use api::{LineDrawingFormat, LineDrawingParams, SnapshotCamera, SnapshotProjection};
use kernel::{Document, ObjectId, Plane, Point3};

fn block(doc: &mut Document, x0: f64, y0: f64, x1: f64, y1: f64, h: f64) -> ObjectId {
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
        Point3::new(x1, y0, 0.0),
        Point3::new(x1, y1, 0.0),
        Point3::new(x0, y1, 0.0),
    ];
    for k in 0..4 {
        sk.add_segment(c[k], c[(k + 1) % 4]).unwrap();
    }
    let regions = doc.extrudable_regions(s).unwrap();
    doc.extrude_region(s, regions[0], h).unwrap().0
}

fn drawn(doc: &Document, projection: SnapshotProjection) -> api::LineDrawingResult {
    headless_render::line_drawing(
        doc,
        &LineDrawingParams {
            camera: Some(SnapshotCamera {
                eye: [0.0, 0.0, 0.05],
                target: [0.0, 3.0, 0.05],
                up: Some([0.0, 0.0, 1.0]),
                projection: Some(projection),
                fov_deg: Some(60.0),
                parallel_height: None,
            }),
            view: None,
            scene: None,
            include_hidden: false,
            include_soft: false,
            format: LineDrawingFormat::Segments,
            scale: 1.0,
            path: None,
            selection: None,
        },
    )
    .unwrap()
}

#[test]
fn a_perspective_drawing_keeps_distant_detail_beside_a_near_vertex() {
    let mut alone = Document::new();
    let part = block(&mut alone, -0.1, 3.0, -0.08, 3.02, 0.02);
    let mut with = Document::new();
    let part_w = block(&mut with, -0.1, 3.0, -0.08, 3.02, 0.02);
    block(&mut with, 0.5, 0.01, 0.6, 3.0, 0.1);
    let id = |d: &Document, o: ObjectId| {
        api::ids::public_id(
            &kernel::EntityRef::Object(o),
            d.sid_of(&kernel::EntityRef::Object(o)).unwrap(),
        )
    };
    let (pa, pw) = (id(&alone, part), id(&with, part_w));
    let a = drawn(&alone, SnapshotProjection::Perspective);
    let w = drawn(&with, SnapshotProjection::Perspective);
    let n_a = a.ids.iter().filter(|i| **i == pa).count();
    let n_w = w.ids.iter().filter(|i| **i == pw).count();
    assert!(n_a > 0);
    assert_eq!(n_w, n_a, "the part's lines vanished next to the rail");
}

#[test]
fn a_wide_perspective_drawing_keeps_geometry_beyond_a_square_window() {
    // The camera looks down +y from 3 m away at 60 degrees: a square window
    // covers about +-1.7 m across at the target, a 16:9 view about +-3.1 m.
    // A block at x 2.5..2.7 is in the wide view, and the API gives no image
    // shape, so it must not be trimmed.
    let mut doc = Document::new();
    let far = block(&mut doc, 2.5, 3.0, 2.7, 3.2, 0.2);
    let id = api::ids::public_id(
        &kernel::EntityRef::Object(far),
        doc.sid_of(&kernel::EntityRef::Object(far)).unwrap(),
    );
    let d = drawn(&doc, SnapshotProjection::Perspective);
    let n = d.ids.iter().filter(|i| **i == id).count();
    assert!(n > 0, "a block inside a wide view was trimmed away");
    let b = d.bounds.expect("bounds");
    assert!(b[2] > 1.8, "drawing is clipped to a square window: {b:?}");
}
