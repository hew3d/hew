//! A push beside a round that brings a step's low face flush with the high
//! one is the push of the solid without the round, as a face with no blend
//! is pushed (through, where the sharp solid's push reaches past its other
//! material), and the round goes back on it where a fresh round there
//! builds. Undo and redo give the same states.
//!
//! Lengths are meters.

use crate::common;

use common::curves::*;
use kernel::{
    BlendProfile, BlendPush, BlendSpec, CornerStyle, Document, FaceId, ObjectId, Point3, PushSite,
    Vec3,
};

const MM: f64 = 1e-3;

fn mm(x: f64, y: f64, z: f64) -> Point3 {
    p3(x * MM, y * MM, z * MM)
}

/// A 100 mm cube with the half x < 50 cut back to y = 50: an L step whose
/// low face (normal +y) sits 50 mm below the high one.
fn step() -> (Document, ObjectId) {
    let mut doc = Document::new();
    let s = doc.add_sketch(ground());
    doc.begin_sketch_gesture(s).unwrap();
    {
        let sk = doc.sketch_mut(s).unwrap();
        let c = [
            (0.0, 0.0),
            (100.0, 0.0),
            (100.0, 100.0),
            (50.0, 100.0),
            (50.0, 50.0),
            (0.0, 50.0),
        ];
        for i in 0..c.len() {
            let (a, b) = (c[i], c[(i + 1) % c.len()]);
            sk.add_segment(mm(a.0, a.1, 0.0), mm(b.0, b.1, 0.0))
                .unwrap();
        }
    }
    doc.end_sketch_gesture(s).unwrap();
    let r = doc.extrudable_regions(s).unwrap()[0];
    let o = doc.extrude_region(s, r, 100.0 * MM).unwrap().0;
    (doc, o)
}

fn round_edge_through(doc: &mut Document, o: ObjectId, at: Point3) {
    let obj = doc.object(o).unwrap();
    let edge = obj
        .edges()
        .keys()
        .find(|&e| {
            let (a, b) = obj.edge_endpoints(e).unwrap();
            let d = b - a;
            let t = (at - a).dot(d) / d.dot(d);
            (0.0..=1.0).contains(&t) && (at - (a + d * t)).length() < 1e-7
        })
        .unwrap_or_else(|| panic!("no edge through {at:?}"));
    let spec = BlendSpec {
        pick: None,
        edges: obj.picked_edge(edge, false),
        profile: BlendProfile::Round {
            radius: 5.0 * MM,
            segments: 6,
        },
        primary: None,
        corners: CornerStyle::Default,
        stops: None,
        handles: Vec::new(),
    };
    doc.blend_edges(o, &spec).expect("the round");
}

fn low_face(doc: &Document, o: ObjectId) -> FaceId {
    let obj = doc.object(o).unwrap();
    obj.faces()
        .iter()
        .find(|&(id, f)| {
            f.plane.normal().approx_eq(Vec3::new(0.0, 1.0, 0.0), 1e-9)
                && obj
                    .loop_positions(obj.faces()[id].outer_loop)
                    .all(|p| (p.y - 50.0 * MM).abs() < 1e-9)
        })
        .map(|(id, _)| id)
        .expect("the low face")
}

/// The live objects' total volume, face count and blends (id, intact).
fn summary(doc: &Document) -> (f64, usize, Vec<(kernel::BlendId, bool)>) {
    let mut v = 0.0;
    let mut faces = 0;
    let mut blends = Vec::new();
    for o in doc.live_object_ids() {
        let obj = doc.object(o).unwrap();
        assert_valid_solid(obj);
        v += signed_volume(obj);
        faces += obj.faces().len();
        blends.extend(
            doc.blend_features(o)
                .unwrap()
                .iter()
                .map(|f| (f.id, f.intact)),
        );
    }
    (v, faces, blends)
}

fn assert_the_round_goes_back(at: Point3) {
    // The push of the sharp step, as Push/Pull makes it, then a fresh round.
    let (mut sharp, o) = step();
    let face = low_face(&sharp, o);
    assert!(
        sharp
            .object(o)
            .unwrap()
            .push_pull_overshoots(face, 50.0 * MM),
        "the flush push goes through"
    );
    let (pieces, _) = sharp.push_pull_through(o, face, 50.0 * MM).unwrap();
    assert_eq!(pieces.len(), 1);
    let pushed = sharp.object(pieces[0]).unwrap();
    assert_eq!(pushed.faces().len(), 6, "the step is gone");
    round_edge_through(&mut sharp, pieces[0], at);
    let want = summary(&sharp);

    // The rounded step pushed the same way.
    let (mut doc, o) = step();
    round_edge_through(&mut doc, o, at);
    let before = doc.state_hash();
    let face = low_face(&doc, o);
    let got = doc
        .push_pull_near_blend(PushSite::World, o, face, 50.0 * MM)
        .expect("the push");
    assert!(
        matches!(got, BlendPush::Carried(_) | BlendPush::Through(..)),
        "{got:?}"
    );
    let have = summary(&doc);
    assert_eq!(have.2.len(), 1, "the round goes back: {have:?}");
    assert!(have.2[0].1, "the round reads intact: {have:?}");
    assert_eq!(have.1, want.1, "faces: {have:?} against {want:?}");
    assert!(
        (have.0 - want.0).abs() < 1e-12,
        "volume {} against {}",
        have.0,
        want.0
    );
    let after = doc.state_hash();
    doc.undo().unwrap();
    assert_eq!(doc.state_hash(), before, "undo");
    doc.redo().unwrap();
    assert_eq!(doc.state_hash(), after, "redo");
}

#[test]
#[ignore = "open defect: a push that brings a face flush with its neighbor can remove a fillet whose edges are still there"]
fn a_round_on_the_high_face_goes_back_when_the_low_face_is_pushed_flush() {
    assert_the_round_goes_back(mm(75.0, 100.0, 100.0));
}

#[test]
#[ignore = "open defect: a push that brings a face flush with its neighbor can remove a fillet whose edges are still there"]
fn a_round_on_the_high_faces_bottom_edge_goes_back_when_the_low_face_is_pushed_flush() {
    assert_the_round_goes_back(mm(75.0, 100.0, 0.0));
}
