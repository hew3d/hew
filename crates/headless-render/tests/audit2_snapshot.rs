//! `hew.view.snapshot` frames what it is asked to, the same way the line
//! drawing of the same request does.

use api::{
    LineDrawingFormat, LineDrawingParams, SnapshotCamera, SnapshotParams, SnapshotResult,
    StandardView,
};
use kernel::{Document, EntityRef, ObjectId, Plane, Point3};

/// A box standing on the ground with its low corner at `(x0, 0, 0)`.
fn add_box(doc: &mut Document, x0: f64, side: f64) -> ObjectId {
    let ground = Plane::from_polygon(&[
        Point3::new(0.0, 0.0, 0.0),
        Point3::new(1.0, 0.0, 0.0),
        Point3::new(0.0, 1.0, 0.0),
    ])
    .unwrap();
    let sketch = doc.add_sketch(ground);
    let c = [
        Point3::new(x0, 0.0, 0.0),
        Point3::new(x0 + side, 0.0, 0.0),
        Point3::new(x0 + side, side, 0.0),
        Point3::new(x0, side, 0.0),
    ];
    for k in 0..4 {
        doc.sketch_mut(sketch)
            .unwrap()
            .add_segment(c[k], c[(k + 1) % 4])
            .unwrap();
    }
    let region = doc.extrudable_regions(sketch).unwrap()[0];
    doc.extrude_region(sketch, region, side).unwrap().0
}

fn params(camera: Option<SnapshotCamera>, view: Option<StandardView>) -> SnapshotParams {
    SnapshotParams {
        width: 128,
        height: 128,
        camera,
        view,
        scene: None,
        include_ids: true,
        include_depth: false,
        depth_bits: 8,
        include_normals: false,
        path: None,
        selection: None,
        background: softrender::BACKGROUND_RGBA,
        transparency: false,
    }
}

fn camera(eye: [f64; 3], target: [f64; 3], up: Option<[f64; 3]>) -> SnapshotCamera {
    SnapshotCamera {
        eye,
        target,
        up,
        projection: None,
        fov_deg: None,
        parallel_height: None,
    }
}

fn ids(r: &SnapshotResult) -> Vec<u16> {
    r.id_buffer
        .as_ref()
        .unwrap()
        .as_chunks::<2>()
        .0
        .iter()
        .map(|b| u16::from_le_bytes([b[0], b[1]]))
        .collect()
}

// RND-1: waits for a ruling, it would add a call site for a refusal.
#[test]
#[ignore]
fn a_camera_whose_eye_sits_on_its_target_is_refused_as_the_line_drawing_refuses_it() {
    let mut doc = Document::new();
    add_box(&mut doc, 0.0, 1.0);
    let cam = camera([3.0, 3.0, 3.0], [3.0, 3.0, 3.0], None);

    let drawing = headless_render::line_drawing(
        &doc,
        &LineDrawingParams {
            camera: Some(cam),
            view: None,
            scene: None,
            include_hidden: false,
            include_soft: false,
            format: LineDrawingFormat::Segments,
            scale: 1.0,
            path: None,
            selection: None,
        },
    );
    let drawing_name = drawing.expect_err("the line drawing refuses").name;
    let snapshot = headless_render::snapshot(&doc, &params(Some(cam), None));
    assert_eq!(
        snapshot.err().map(|r| r.name),
        Some(drawing_name),
        "the snapshot must not render a view the camera does not name"
    );
}

#[test]
fn a_view_along_the_up_direction_still_shows_the_model() {
    let mut doc = Document::new();
    add_box(&mut doc, 0.0, 1.0);
    let cam = camera([-10.0, 0.5, 0.5], [0.5, 0.5, 0.5], Some([1.0, 0.0, 0.0]));

    let r = headless_render::snapshot(&doc, &params(Some(cam), None)).unwrap();
    let covered = ids(&r).iter().filter(|i| **i != 0).count();
    assert!(covered > 100, "the box must be visible, covered {covered}");
}

#[test]
fn the_bottom_view_has_positive_x_on_the_right() {
    let mut doc = Document::new();
    add_box(&mut doc, 0.0, 1.0);
    let east = add_box(&mut doc, 3.0, 1.0);
    let east_id = api::ids::public_id(
        &EntityRef::Object(east),
        doc.sid_of(&EntityRef::Object(east)).unwrap(),
    );

    let r = headless_render::snapshot(&doc, &params(None, Some(StandardView::Bottom))).unwrap();
    let index = r.id_palette.iter().position(|p| *p == east_id).unwrap() + 1;
    let columns: Vec<usize> = ids(&r)
        .iter()
        .enumerate()
        .filter(|(_, id)| usize::from(**id) == index)
        .map(|(i, _)| i % 128)
        .collect();
    assert!(!columns.is_empty(), "the box at +X is drawn");
    let mean = columns.iter().sum::<usize>() / columns.len();
    assert!(
        mean > 64,
        "the box at +X belongs on the right, drawn around column {mean} of 128"
    );
}

#[test]
fn a_two_millimeter_cube_shows_in_a_fitted_view() {
    let mut doc = Document::new();
    add_box(&mut doc, 0.0, 0.002);

    let r = headless_render::snapshot(&doc, &params(None, Some(StandardView::Iso))).unwrap();
    let covered = ids(&r).iter().filter(|i| **i != 0).count();
    assert!(
        covered > 1000,
        "the fitted cube fills the view, covered {covered}"
    );
}
