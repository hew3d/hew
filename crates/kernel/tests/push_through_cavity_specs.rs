//! Push/Pull through a hollow solid (one Object holding an outer shell and
//! a fully enclosed cavity shell) keeps the cavity with the solid that
//! contains it. The result is never split into a filled solid plus an
//! inside-out cavity Object, in the world or inside a component.

use kernel::{
    BooleanOp, Document, FaceId, KernelOp, NodeId, Object, ObjectId, Plane, Point3, Vec3,
};

fn p3(x: f64, y: f64, z: f64) -> Point3 {
    Point3::new(x, y, z)
}

fn box_at(doc: &mut Document, lo: Point3, hi: Point3) -> ObjectId {
    let plane = Plane::from_point_normal(lo, Vec3::new(0.0, 0.0, 1.0)).unwrap();
    let s = doc.add_sketch(plane);
    doc.begin_sketch_gesture(s).unwrap();
    {
        let sk = doc.sketch_mut(s).unwrap();
        let c = [(lo.x, lo.y), (hi.x, lo.y), (hi.x, hi.y), (lo.x, hi.y)];
        for i in 0..4 {
            let (a, b) = (c[i], c[(i + 1) % 4]);
            sk.add_segment(p3(a.0, a.1, lo.z), p3(b.0, b.1, lo.z))
                .unwrap();
        }
    }
    doc.end_sketch_gesture(s).unwrap();
    let r = doc.extrudable_regions(s).unwrap()[0];
    doc.extrude_region(s, r, hi.z - lo.z).unwrap().0
}

/// A 4 m box hollowed by a fully enclosed 1 m cube (volume 63), with a
/// 1 x 1 rectangle imprinted on its top face well away from the cavity.
/// Returns the hollow solid and the imprinted sub-face.
fn hollow_with_imprint(doc: &mut Document) -> (ObjectId, FaceId) {
    let a = box_at(doc, p3(0., 0., 0.), p3(4., 4., 4.));
    let b = box_at(doc, p3(0.5, 0.5, 0.5), p3(1.5, 1.5, 1.5));
    let (h, _) = doc.boolean(BooleanOp::Subtract, a, b).unwrap();
    assert!((doc.object(h).unwrap().signed_volume() - 63.0).abs() < 1e-9);
    let top = doc
        .object(h)
        .unwrap()
        .faces()
        .iter()
        .find(|(_, f)| f.plane.normal().z > 0.9 && (f.plane.point().z - 4.0).abs() < 1e-6)
        .unwrap()
        .0;
    doc.apply_object_op(
        h,
        KernelOp::SplitFaceInner {
            face: top,
            loop_path: vec![
                p3(2.5, 2.5, 4.),
                p3(3.5, 2.5, 4.),
                p3(3.5, 3.5, 4.),
                p3(2.5, 3.5, 4.),
            ],
            restore: None,
            curves: vec![],
            edge_attrs: vec![],
        },
    )
    .unwrap();
    let obj = doc.object(h).unwrap();
    let sub = obj
        .faces()
        .keys()
        .find(|&f| obj.is_flat_sub_face(f))
        .unwrap();
    assert!(
        obj.push_pull_overshoots(sub, -4.5),
        "a push past the bottom routes to push-through"
    );
    (h, sub)
}

/// The result is one valid, right-side-out solid of the expected volume:
/// the 63 m^3 hollow minus the 1 m^3 through-hole, cavity still inside.
fn assert_one_hollow_solid(doc: &Document, ids: &[ObjectId]) {
    let vols: Vec<f64> = ids
        .iter()
        .map(|&id| doc.object(id).unwrap().signed_volume())
        .collect();
    assert_eq!(
        ids.len(),
        1,
        "the hole misses the cavity, so the solid stays one Object; got signed volumes {vols:?}"
    );
    let o: &Object = doc.object(ids[0]).unwrap();
    o.validate().expect("result validates");
    // 60 would mean the cavity was filled in.
    assert!(
        (vols[0] - 59.0).abs() < 1e-9,
        "64 - 1 (cavity) - 4 (through-hole) = 59, got {vols:?}"
    );
}

#[test]
fn world_push_through_keeps_the_cavity_with_its_solid() {
    let mut doc = Document::new();
    let (h, sub) = hollow_with_imprint(&mut doc);
    let (res, _) = doc.push_pull_through(h, sub, -4.5).unwrap();
    assert_one_hollow_solid(&doc, &res);
    // No visible Object is inside-out.
    for id in doc.visible_object_ids() {
        assert!(
            doc.object(id).unwrap().signed_volume() > 0.0,
            "no inside-out solid is left in the document"
        );
    }
}

#[test]
fn component_push_through_keeps_the_cavity_with_its_solid() {
    let mut doc = Document::new();
    let (h, sub) = hollow_with_imprint(&mut doc);
    let (cid, _inst, _) = doc.make_component(&[NodeId::Object(h)]).unwrap();
    let (res, _) = doc
        .push_pull_through_in_component(cid, h, sub, -4.5)
        .unwrap();
    assert_one_hollow_solid(&doc, &res);
}
