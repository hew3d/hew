//! Frozen histories of blends, mirrors and facet pushes. The last step of
//! each commits, and leaves no blend tagged and broken: neither one that was
//! intact before it nor one it made. A facet push that the blend can take on
//! its own is never refused on account of the blends around it. Undo, redo
//! and a reopened file give the same states.

use crate::common;

use common::curves::*;
use kernel::{
    BlendId, BlendProfile, BlendPush, BlendSpec, BooleanOp, CornerStyle, Document, FaceId, Object,
    ObjectId, Point3, PushSite, Transform, Vec3,
};

const MM: f64 = 1e-3;

/// One step of a history; positions and sizes are in millimeters.
#[derive(Clone, Copy, Debug)]
enum Op {
    /// Blends the edge with this midpoint: whether the pick propagates, the
    /// profile (0 chamfer, 1 round, 2 cove), and its sizes.
    B([f64; 3], bool, u8, f64, f64),
    /// Mirrors the object through the box center, across this axis.
    M(u8),
    /// Pushes the blend facet with this vertex average by a distance.
    P([f64; 3], f64),
}
use Op::{B, M, P};

fn mm(x: f64, y: f64, z: f64) -> Point3 {
    p3(x * MM, y * MM, z * MM)
}

fn near(p: Point3, at: [f64; 3]) -> bool {
    (p - mm(at[0], at[1], at[2])).length() < 1e-6 * MM
}

/// A 100 x 60 x 40 mm box.
fn drawn_box() -> (Document, ObjectId) {
    let mut doc = Document::new();
    let s = doc.add_sketch(ground());
    doc.begin_sketch_gesture(s).unwrap();
    {
        let sk = doc.sketch_mut(s).unwrap();
        let c = [(0.0, 0.0), (100.0, 0.0), (100.0, 60.0), (0.0, 60.0)];
        for i in 0..4 {
            let (a, b) = (c[i], c[(i + 1) % 4]);
            sk.add_segment(mm(a.0, a.1, 0.0), mm(b.0, b.1, 0.0))
                .unwrap();
        }
    }
    doc.end_sketch_gesture(s).unwrap();
    let r = doc.extrudable_regions(s).unwrap()[0];
    let o = doc.extrude_region(s, r, 40.0 * MM).unwrap().0;
    (doc, o)
}

fn listed(doc: &Document, o: ObjectId) -> Vec<(BlendId, bool)> {
    doc.blend_features(o)
        .unwrap()
        .iter()
        .map(|f| (f.id, f.intact))
        .collect()
}

fn facet_at(doc: &Document, o: ObjectId, at: [f64; 3]) -> FaceId {
    let obj = doc.object(o).unwrap();
    obj.faces()
        .iter()
        .filter(|(_, f)| f.blend.is_some())
        .find(|(_, f)| {
            let v: Vec<Point3> = obj.loop_positions(f.outer_loop).collect();
            let n = v.len() as f64;
            let c = v.iter().fold([0.0; 3], |c, p| {
                [c[0] + p.x / n, c[1] + p.y / n, c[2] + p.z / n]
            });
            near(p3(c[0], c[1], c[2]), at)
        })
        .map(|(id, _)| id)
        .unwrap_or_else(|| panic!("no blend facet at {at:?}"))
}

fn apply(doc: &mut Document, o: ObjectId, op: Op) {
    match op {
        B(at, propagate, kind, a, b) => {
            let obj = doc.object(o).unwrap();
            let edge = obj
                .edges()
                .keys()
                .find(|&e| {
                    let (p, q) = obj.edge_endpoints(e).unwrap();
                    obj.edge_convexity(e).is_some() && near(p + (q - p) * 0.5, at)
                })
                .unwrap_or_else(|| panic!("no edge at {at:?}"));
            let profile = match kind {
                0 => BlendProfile::Chamfer {
                    setback_a: a * MM,
                    setback_b: b * MM,
                },
                1 => BlendProfile::Round {
                    radius: a * MM,
                    segments: 4,
                },
                _ => BlendProfile::Cove {
                    radius: a * MM,
                    segments: 4,
                },
            };
            let spec = BlendSpec {
                pick: None,
                edges: obj.picked_edge(edge, propagate),
                profile,
                primary: None,
                corners: CornerStyle::Default,
                stops: None,
                handles: Vec::new(),
            };
            doc.blend_edges(o, &spec)
                .unwrap_or_else(|e| panic!("{op:?}: {e:?}"));
        }
        M(axis) => {
            let n = match axis {
                0 => Vec3::new(1.0, 0.0, 0.0),
                1 => Vec3::new(0.0, 1.0, 0.0),
                _ => Vec3::new(0.0, 0.0, 1.0),
            };
            let t = Transform::reflection(mm(50.0, 30.0, 20.0), n).unwrap();
            doc.transform_object(o, &t).unwrap();
        }
        P(at, distance) => {
            let facet = facet_at(doc, o, at);
            let got = doc
                .push_pull_near_blend(PushSite::World, o, facet, distance * MM)
                .unwrap_or_else(|e| panic!("{op:?}: {e:?}"));
            assert!(matches!(got, BlendPush::Edited(_)), "{op:?}: {got:?}");
        }
    }
}

fn check(ops: &[Op]) -> (Document, ObjectId) {
    let (mut doc, o) = drawn_box();
    let (&last, setup) = ops.split_last().unwrap();
    for &op in setup {
        apply(&mut doc, o, op);
    }
    let before_list = listed(&doc, o);
    let before = doc.state_hash();

    apply(&mut doc, o, last);

    assert_valid_solid(doc.object(o).unwrap());
    let after_list = listed(&doc, o);
    let left: Vec<BlendId> = after_list
        .iter()
        .filter(|a| !a.1 && !before_list.iter().any(|b| b.0 == a.0 && !b.1))
        .map(|a| a.0)
        .collect();
    assert!(
        left.is_empty(),
        "left tagged and broken: {left:?}\nbefore {before_list:?}\nafter {after_list:?}"
    );

    let after = doc.state_hash();
    let again = Document::load(&doc.save()).expect("the saved document opens");
    assert_eq!(
        listed(&again, again.live_object_ids()[0]),
        after_list,
        "after reopening"
    );
    doc.undo().unwrap();
    assert_eq!(doc.state_hash(), before, "undo");
    assert_eq!(listed(&doc, o), before_list, "undo");
    doc.redo().unwrap();
    assert_eq!(doc.state_hash(), after, "redo");
    assert_eq!(listed(&doc, o), after_list, "redo");
    (doc, o)
}

#[test]
fn a_third_blend_is_not_left_tagged_and_broken() {
    check(&[
        B([0.0, 30.0, 40.0], true, 1, 1.0, 1.0),
        B([50.5, 60.0, 40.0], true, 0, 5.0, 2.0),
        B([100.0, 60.0, 17.5], true, 1, 8.0, 8.0),
    ]);
}

#[test]
fn a_seventh_blend_is_not_left_tagged_and_broken() {
    check(&[
        B([100.0, 60.0, 20.0], false, 0, 8.0, 8.0),
        B([0.0, 30.0, 40.0], false, 1, 5.0, 5.0),
        B([52.50000000000001, 0.0, 40.0], true, 1, 3.0, 3.0),
        B([100.0, 52.0, 20.0], false, 1, 2.0, 2.0),
        B([51.5, 0.0, 0.0], true, 0, 3.0, 2.0),
        B([0.0, 60.0, 19.000000000000004], true, 0, 2.0, 2.0),
        B([100.0, 27.085786437626904, 40.0], false, 0, 5.0, 5.0),
    ]);
}

#[test]
fn a_blend_after_a_facet_push_is_not_left_tagged_and_broken() {
    check(&[
        B([50.0, 0.0, 40.0], false, 0, 5.0, 5.0),
        P([50.0, 2.5, 37.5], -1.0),
        B([50.0, 0.0, 0.0], true, 2, 5.0, 5.0),
        B([50.0, 5.0, 0.0], true, 2, 2.0, 2.0),
        B([50.0, 60.0, 40.0], false, 0, 2.0, 3.0),
        P([50.0, 6.90256894474234, 0.4294849175667925], -0.1),
        B([0.0, 33.55, 0.0], true, 0, 3.0, 1.0),
    ]);
}

/// Blends and three facet pushes that leave the box's upright edge at
/// x = 100, y = 60 mm standing on a chamfer along a pushed cove facet.
const BEFORE_THE_UPRIGHT_CHAMFER: [Op; 6] = [
    B([50.0, 60.0, 0.0], true, 2, 2.0, 2.0),
    P([50.0, 58.07612046748871, 0.38268343236508984], -2.0),
    P([50.0, 56.15224093497742, 0.7653668647301797], 0.1),
    B([0.0, 0.0, 20.0], false, 0, 3.0, 1.0),
    P([50.0, 56.248434911602985, 0.7462326931119253], 0.3),
    B([50.0, 60.0, 3.6], false, 0, 3.0, 3.0),
];

/// Chamfers that upright edge `d` mm after the history above, checks it as
/// [`check`] does, and checks the solid is the one before it with the
/// corner beyond the chamfer's plane x + y = 160 - d mm cut away, which is
/// what a `d` mm chamfer there is: the cut is made here with a boolean.
fn upright_chamfer_cuts_its_plane(d: f64) {
    let (mut doc, o) = drawn_box();
    for op in BEFORE_THE_UPRIGHT_CHAMFER {
        apply(&mut doc, o, op);
    }
    let before = doc.object(o).unwrap();
    let mut corner = prism(
        &[
            ((99.0 - d) * MM, 61.0 * MM),
            (101.0 * MM, (59.0 - d) * MM),
            (101.0 * MM, 61.0 * MM),
        ],
        42.0 * MM,
    );
    corner
        .apply_transform(&Transform::translation(Vec3::new(0.0, 0.0, -MM)))
        .unwrap();
    let want = Object::boolean(BooleanOp::Subtract, before, &corner, &Transform::IDENTITY)
        .unwrap()
        .volume()
        .unwrap();
    let removed = before.volume().unwrap() - want;
    assert!(removed > 0.0);

    let mut ops = BEFORE_THE_UPRIGHT_CHAMFER.to_vec();
    ops.push(B([100.0, 60.0, 23.3], false, 0, d, d));
    let (doc, o) = check(&ops);
    let got = doc.object(o).unwrap().volume().unwrap();
    assert!(
        (got - want).abs() < 1e-9 * removed,
        "volume {got:e}, the plane's cut {want:e}"
    );
}

/// 2.5 mm stays within the chamfer along the cove facet, which reaches
/// 2.65 mm back from the upright face.
#[test]
fn a_blend_after_three_facet_pushes_breaks_no_blend_it_keeps() {
    upright_chamfer_cuts_its_plane(2.5);
}

/// At 3 mm the chamfer's plane runs past the chamfer along the cove facet
/// onto the facet beyond it. The solid is still a plain cut by that plane.
#[test]
#[ignore = "open defect: a 3 mm chamfer that runs past the neighboring chamfer onto a pushed cove facet is refused as too large"]
fn a_chamfer_past_a_neighboring_chamfer_onto_a_pushed_facet_builds() {
    upright_chamfer_cuts_its_plane(3.0);
}

#[test]
fn a_push_after_a_mirror_leaves_no_blend_without_a_record_broken() {
    check(&[
        B([0.0, 30.0, 40.0], false, 1, 2.0, 2.0),
        P([0.07612046748871326, 30.0, 38.382683432365084], 0.3),
        B([0.0, 60.0, 19.362132034355962], false, 1, 5.0, 5.0),
        P(
            [0.41672448380207094, 55.91167018328015, 39.41940633520889],
            -0.5,
        ),
        P(
            [4.427461830470467, 57.87834375042526, 39.905502426012745],
            0.5,
        ),
        B([0.0, 27.5, 0.0], false, 0, 3.0, 2.0),
        M(1),
        P(
            [0.7487973029204502, 4.154383207313117, 39.764617990623634],
            1.0,
        ),
    ]);
}

#[test]
fn a_chamfer_facet_push_beside_coves_is_not_refused() {
    check(&[
        B([0.0, 30.0, 0.0], true, 2, 1.0, 1.0),
        B([50.5, 60.0, 0.0], false, 2, 3.0, 3.0),
        B([0.0, 60.0, 21.5], true, 0, 5.0, 5.0),
        P(
            [0.8154931568489171, 27.907746578424458, 0.5448951067758186],
            -0.3,
        ),
    ]);
}

#[test]
fn a_chamfer_facet_push_beside_a_round_and_a_cove_is_not_refused() {
    check(&[
        B([0.0, 60.0, 20.0], true, 1, 1.0, 1.0),
        P([0.45510489322418135, 59.81549315684891, 20.0], 0.1),
        B([50.379289321881345, 60.0, 0.0], false, 1, 3.0, 3.0),
        B([50.379289321881345, 60.0, 40.0], false, 0, 3.0, 3.0),
        B([0.0, 28.499999999999996, 40.0], false, 2, 2.0, 2.0),
        P(
            [0.13996295084248403, 57.50796770203482, 0.44627391083591506],
            -0.1,
        ),
    ]);
}

#[test]
fn a_facet_push_among_six_blends_is_not_refused() {
    check(&[
        B([0.0, 30.0, 0.0], true, 2, 8.0, 8.0),
        B([0.0, 30.0, 40.0], true, 2, 5.0, 5.0),
        P([4.359160854206549, 30.0, 6.523945254791337], 0.1),
        B([0.0, 30.0, 35.0], true, 2, 3.0, 3.0),
        B([100.0, 60.0, 20.0], true, 2, 8.0, 8.0),
        B([100.0, 0.0, 20.0], true, 0, 1.0, 1.0),
        B([53.45, 0.0, 0.0], false, 1, 1.0, 1.0),
        P([2.6763503272351645, 30.0, 33.92645614340584], -1.0),
    ]);
}

#[test]
fn a_facet_push_after_earlier_pushes_is_not_refused() {
    check(&[
        B([100.0, 30.0, 40.0], false, 1, 8.0, 8.0),
        P([99.69551813004514, 30.0, 33.53073372946036], 0.1),
        P([93.7259611090721, 30.0, 39.70470668329442], 2.0),
        P([97.63050870130701, 30.0, 39.888477748279854], -2.0),
        B([0.0, 0.0, 20.0], false, 2, 1.0, 1.0),
        P([0.8154931568489171, 0.5448951067758186, 20.0], -1.0),
        B([100.0, 0.0, 16.120710678118655], false, 0, 5.0, 2.0),
        B([100.0, 32.5, 0.0], true, 1, 8.0, 8.0),
        P([1.9238795325112867, 0.3826834323650898, 20.0], -0.5),
    ]);
}

/// The top face of the box, flat at `z` millimeters.
fn top_face(doc: &Document, o: ObjectId, z: f64) -> FaceId {
    let obj = doc.object(o).unwrap();
    obj.faces()
        .iter()
        .find(|(_, f)| {
            f.plane.normal().z > 0.999
                && obj
                    .loop_positions(f.outer_loop)
                    .all(|p| (p.z - z * MM).abs() < 1e-9)
        })
        .map(|(id, _)| id)
        .expect("a top face")
}

/// Pushes the top face beside an uneven chamfer up (its inverse is the
/// recorded un-build of the wall it raises along the chamfer), then runs
/// `then`, an action whose undo puts back a copy of the object taken before
/// it ran. Undoing both, redoing both and undoing both again must succeed
/// and land where the first undo did: the redone push's walls are found in
/// the restored copy by where they are, not by handles the copy never had.
fn push_beside_chamfer_then(then: impl Fn(&mut Document, ObjectId)) {
    let (mut doc, o) = drawn_box();
    apply(&mut doc, o, B([50.0, 0.0, 40.0], false, 0, 5.0, 2.0));
    let start = doc.state_hash();
    let top = top_face(&doc, o, 40.0);
    doc.apply_object_op(
        o,
        kernel::KernelOp::PushPull {
            face: top,
            distance: 10.0 * MM,
        },
    )
    .expect("the push");
    assert!(
        matches!(
            doc.peek_undo_object_op(),
            Some(kernel::KernelOp::UnbuildPushPull { .. })
        ),
        "the push raised a wall along the chamfer: {:?}",
        doc.peek_undo_object_op()
    );
    let pushed = doc.state_hash();
    then(&mut doc, o);
    let top_state = doc.state_hash();
    for round in 0..2 {
        doc.undo()
            .unwrap_or_else(|e| panic!("round {round}: undo of the second step: {e}"));
        assert_eq!(
            doc.state_hash(),
            pushed,
            "round {round}: undo of the second step"
        );
        doc.undo()
            .unwrap_or_else(|e| panic!("round {round}: undo of the push: {e}"));
        assert_eq!(doc.state_hash(), start, "round {round}: undo of the push");
        doc.redo()
            .unwrap_or_else(|e| panic!("round {round}: redo of the push: {e}"));
        doc.redo()
            .unwrap_or_else(|e| panic!("round {round}: redo of the second step: {e}"));
        assert_eq!(doc.state_hash(), top_state, "round {round}: redo of both");
    }
}

#[test]
fn a_push_beside_a_chamfer_undoes_again_after_a_redone_chamfer() {
    push_beside_chamfer_then(|doc, o| {
        apply(doc, o, B([50.0, 60.0, 0.0], false, 0, 3.0, 3.0));
    });
}

#[test]
fn a_push_beside_a_chamfer_undoes_again_after_a_redone_move() {
    push_beside_chamfer_then(|doc, o| {
        doc.transform_object(o, &Transform::translation(Vec3::new(0.5, 0.0, 0.0)))
            .unwrap();
    });
}
