//! A subtract that hollows a solid (the cutter strictly inside it) keeps
//! the cavity with its solid wherever the pair sits. Shell assignment
//! ([`Object::split_solids`]) tells a cavity from a solid by the sign of
//! the shell's enclosed volume; that sign must not depend on the distance
//! from the world origin.

use kernel::{BooleanOp, Document, NodeId, Object, ObjectId, Plane, Point3, Transform, Vec3};

fn p3(x: f64, y: f64, z: f64) -> Point3 {
    Point3::new(x, y, z)
}

fn cube(doc: &mut Document, lo: Point3, side: f64) -> ObjectId {
    let s = doc.add_sketch(Plane::from_point_normal(lo, Vec3::new(0.0, 0.0, 1.0)).unwrap());
    doc.begin_sketch_gesture(s).unwrap();
    let c = [
        (lo.x, lo.y),
        (lo.x + side, lo.y),
        (lo.x + side, lo.y + side),
        (lo.x, lo.y + side),
    ];
    for i in 0..4 {
        let (a, b) = (c[i], c[(i + 1) % 4]);
        doc.sketch_mut(s)
            .unwrap()
            .add_segment(p3(a.0, a.1, lo.z), p3(b.0, b.1, lo.z))
            .unwrap();
    }
    doc.end_sketch_gesture(s).unwrap();
    let r = doc.extrudable_regions(s).unwrap()[0];
    doc.extrude_region(s, r, side).unwrap().0
}

/// Builds a cube of side 4s with a cube of side s inside it at the origin,
/// moves both to `at`, and hollows the first by the second. Returns how
/// many top-level Objects the result has.
fn hollow_piece_count(at: Vec3, s: f64) -> usize {
    let mut doc = Document::new();
    let a = cube(&mut doc, p3(0.0, 0.0, 0.0), 4.0 * s);
    let b = cube(&mut doc, p3(s, s, s), s);
    let t = Transform::translation(at);
    doc.transform_object(a, &t).unwrap();
    doc.transform_object(b, &t).unwrap();
    let (root, _) = doc
        .boolean_nodes(BooleanOp::Subtract, NodeId::Object(a), NodeId::Object(b))
        .expect("hollowing subtract");
    match root {
        NodeId::Object(_) => 1,
        NodeId::Group(g) => doc.group_members(g).unwrap().len(),
        other => panic!("unexpected result node {other:?}"),
    }
}

/// Placements from 3 km to 500 km out, for cavities of 1 cm to 1 m.
#[test]
fn hollowing_subtract_far_from_the_origin_stays_one_object() {
    let mut wrong = Vec::new();
    for s in [0.01, 0.1, 1.0] {
        for off in [3e3, 1e4, 3e4, 1e5, 5e5] {
            for k in 0..8 {
                let d = off + k as f64 * 2.59 * s;
                let at = Vec3::new(d, d * 1.3, d * 0.7);
                let n = hollow_piece_count(at, s);
                if n != 1 {
                    wrong.push(format!(
                        "cavity {s} m at ({}, {}, {}): {n} Objects",
                        at.x, at.y, at.z
                    ));
                }
            }
        }
    }
    assert!(
        wrong.is_empty(),
        "{} hollow results split apart:\n{}",
        wrong.len(),
        wrong.join("\n")
    );
}

/// The shell-assignment primitive on its own: a hollow 4 cm cube with a
/// 1 cm cavity, 100 km out, is one solid.
#[test]
fn split_solids_far_from_the_origin_keeps_the_cavity() {
    let s = 0.01;
    let mut wrong = Vec::new();
    for k in 0..8 {
        let d = 1e5 + k as f64 * 2.59 * s;
        let o = Vec3::new(d, d * 1.3, d * 0.7);
        let mut doc = Document::new();
        let a = cube(&mut doc, p3(o.x, o.y, o.z), 4.0 * s);
        let b = cube(&mut doc, p3(o.x + s, o.y + s, o.z + s), s);
        let hollow = Object::boolean(
            BooleanOp::Subtract,
            doc.object(a).unwrap(),
            doc.object(b).unwrap(),
            &Transform::IDENTITY,
        )
        .expect("hollowing subtract");
        let pieces = hollow.split_solids();
        if pieces.len() != 1 {
            wrong.push(format!("at {d}: {} pieces", pieces.len()));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}
