//! `Object::push_pull_reach`: how far a push or pull of a face must go to
//! leave nothing of the object beyond its end (the farthest any vertex lies
//! from the face's plane in the direction of travel, never negative). The
//! Push/Pull tool's memo relies on it: a verdict is reused for every deeper
//! depth of the same sign only from this depth on. A reach too small is a
//! missed red cue (a block shown as clear past a blind depth), one too large
//! loses the reuse, zero or a dropped sign makes the memo stand in for depths
//! it must not; none of these shows in any other spec.

use kernel::{Document, FaceId, ObjectId, Vec3};

use crate::face_arrangement_support;
use face_arrangement_support::*;

const W: f64 = 2.0;
const D: f64 = 1.5;
const H: f64 = 0.7;

fn boxed() -> (Document, ObjectId) {
    let w = wall_of_box(ground(), W, D, H, |_| Vec3::new(0.0, 0.0, 1.0));
    (w.doc, w.id)
}

fn facing(doc: &Document, id: ObjectId, n: Vec3) -> FaceId {
    let o = doc.object(id).expect("object");
    o.faces()
        .iter()
        .max_by(|(_, a), (_, b)| {
            a.plane
                .normal()
                .dot(n)
                .partial_cmp(&b.plane.normal().dot(n))
                .expect("finite")
        })
        .map(|(f, _)| f)
        .expect("a face")
}

fn reach(doc: &Document, id: ObjectId, f: FaceId, d: f64) -> f64 {
    doc.object(id)
        .expect("object")
        .push_pull_reach(f, d)
        .expect("a live face")
}

#[test]
fn an_inward_push_reaches_the_extent_of_the_object_across_that_face() {
    let (doc, id) = boxed();
    for (n, extent) in [
        (Vec3::new(0.0, 0.0, 1.0), H),
        (Vec3::new(0.0, 0.0, -1.0), H),
        (Vec3::new(1.0, 0.0, 0.0), W),
        (Vec3::new(-1.0, 0.0, 0.0), W),
        (Vec3::new(0.0, 1.0, 0.0), D),
        (Vec3::new(0.0, -1.0, 0.0), D),
    ] {
        let f = facing(&doc, id, n);
        for d in [-0.01, -extent, -extent - 1.0, -1000.0] {
            let r = reach(&doc, id, f, d);
            assert!(
                (r - extent).abs() < 1e-9,
                "{n:?} d={d}: reach {r}, want {extent}"
            );
        }
    }
}

#[test]
fn a_pull_has_no_reach() {
    let (doc, id) = boxed();
    for n in [
        Vec3::new(0.0, 0.0, 1.0),
        Vec3::new(1.0, 0.0, 0.0),
        Vec3::new(0.0, -1.0, 0.0),
    ] {
        let f = facing(&doc, id, n);
        for d in [0.01, 1.0, 1000.0] {
            let r = reach(&doc, id, f, d);
            assert!(
                r.abs() < 1e-12,
                "{n:?} d={d}: a pull reaches nothing, got {r}"
            );
        }
    }
}

#[test]
fn the_reach_is_one_value_for_every_depth_of_a_sign() {
    let (doc, id) = boxed();
    let f = facing(&doc, id, Vec3::new(0.0, 0.0, 1.0));
    let r = reach(&doc, id, f, -0.3);
    for d in [-1e-6, -0.5, -H, -9.0] {
        assert_eq!(reach(&doc, id, f, d), r, "d={d}");
    }
}
