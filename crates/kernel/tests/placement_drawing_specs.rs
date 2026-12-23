//! A Subtract through a placement keeps the drawing the cutter carried, as
//! the world Boolean does (`carry_owned_sketches` for both operands): the
//! drawing is part of no solid, so it stays in the model.

use kernel::{BooleanOp, Document, NodeId, ObjectId, Plane, Point3, Transform, Vec3};

fn p(x: f64, y: f64, z: f64) -> Point3 {
    Point3::new(x, y, z)
}

fn plane_z(z: f64) -> Plane {
    Plane::from_polygon(&[p(0.0, 0.0, z), p(1.0, 0.0, z), p(0.0, 1.0, z)]).unwrap()
}

fn make_box(doc: &mut Document, x0: f64, x1: f64, h: f64) -> ObjectId {
    let s = doc.add_sketch(plane_z(0.0));
    let c = [
        p(x0, 0.0, 0.0),
        p(x1, 0.0, 0.0),
        p(x1, 1.0, 0.0),
        p(x0, 1.0, 0.0),
    ];
    for k in 0..4 {
        doc.sketch_mut(s)
            .unwrap()
            .add_segment(c[k], c[(k + 1) % 4])
            .unwrap();
    }
    let region = doc.extrudable_regions(s).unwrap()[0];
    doc.extrude_region(s, region, h).unwrap().0
}

/// Whether a shown sketch holds the line (10.5, 0.5, 2) to (11, 0.5, 2).
fn line_is_drawn(doc: &Document) -> bool {
    let (a, b) = (p(10.5, 0.5, 2.0), p(11.0, 0.5, 2.0));
    doc.sketch_ids().into_iter().any(|s| {
        let sk = doc.sketch(s).unwrap();
        doc.sketch_shown(s)
            && sk.edges().values().any(|e| {
                let (u, v) = (sk.vertices()[e.from].position, sk.vertices()[e.to].position);
                (u.approx_eq(a, 1e-9) && v.approx_eq(b, 1e-9))
                    || (u.approx_eq(b, 1e-9) && v.approx_eq(a, 1e-9))
            })
    })
}

#[test]
fn a_subtract_through_a_placement_keeps_the_drawing_on_its_cutter() {
    let mut doc = Document::new();
    let host = make_box(&mut doc, 0.0, 1.0, 1.0);
    let (comp, inst, _) = doc.make_component(&[NodeId::Object(host)]).unwrap();
    let _ = comp;
    doc.transform_instance(inst, &Transform::translation(Vec3::new(10.0, 0.0, 0.0)))
        .unwrap();
    // The cutter overlaps the placed host (world x 10.5..11.5) and carries
    // a line on its top face, over the void.
    let tool = make_box(&mut doc, 10.5, 12.0, 2.0);
    let s = doc.add_sketch(plane_z(2.0));
    doc.sketch_mut(s)
        .unwrap()
        .add_segment(p(10.5, 0.5, 2.0), p(11.0, 0.5, 2.0))
        .unwrap();
    doc.set_sketch_object_owner(s, Some(tool)).unwrap();
    assert!(line_is_drawn(&doc));

    let depth = doc.undo_depth();
    doc.boolean_through_placement(&[inst], host, tool, BooleanOp::Subtract)
        .unwrap();
    assert_eq!(doc.undo_depth(), depth + 1, "one undo entry");
    assert!(line_is_drawn(&doc), "the cutter's line vanished");

    doc.undo().unwrap();
    assert!(line_is_drawn(&doc), "after undo");
    assert_eq!(doc.sketch_owner_object(s), Some(tool));
    doc.redo().unwrap();
    assert!(line_is_drawn(&doc), "after redo");
}
