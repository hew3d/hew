//! Executable specs for which face takes which setback when an unequal
//! chamfer rolls as one swept chain and a face is named side A.
//!
//! The solid is a union that was then deformed (`golden/blend_numbering/`),
//! whose upright edge runs in four stretches that turn slightly from one to
//! the next, each between its own pair of faces. The four faces on one side
//! of the upright are one side of the run. Naming any face on either side
//! gives that face, and every face of its side, setback A, and the faces
//! across setback B.
//!
//! The setbacks are measured on the result alone: the distance from the
//! middle of a stretch of the old upright to the nearest boundary of what is
//! left of the face beside it. Nothing here asks the planner which side is
//! which, or compares one blend with another.
//!
//! Lengths are meters.

use kernel::{
    BlendProfile, BlendSpec, CornerStyle, Document, EdgeId, FaceId, Object, ObjectId, Plane,
    Point3, Vec3,
};

const A: f64 = 0.0018865301194349927;
const B: f64 = 0.0005659590358304977;

/// The corners of the four stretches of the upright, from the top.
const UPRIGHT: [(f64, f64, f64); 5] = [
    (0.04077088099735848, -0.03768821473048645, 0.5),
    (0.030302596733236542, -0.028568206917952477, 0.375),
    (0.02001538975917283, -0.01924442599989573, 0.25),
    (0.009913225989281738, -0.009720466471346612, 0.125),
    (0.0, 0.0, 0.0),
];

/// The outward normal of the top stretch's face on one side of the upright.
/// Every face of that side is nearer to it than any face of the other.
const ONE_SIDE: (f64, f64, f64) = (0.0684095, -0.9945804, -0.0782937);

const SEEDS: std::ops::RangeInclusive<u64> = 1..=24;

fn corner(i: usize) -> Point3 {
    let (x, y, z) = UPRIGHT[i];
    Point3::new(x, y, z)
}

fn stretch(obj: &Object, i: usize) -> Option<EdgeId> {
    let (a, b) = (corner(i), corner(i + 1));
    obj.edges().keys().find(|&e| {
        obj.edge_endpoints(e).is_some_and(|(p, q)| {
            (p.approx_eq(a, 1e-9) && q.approx_eq(b, 1e-9))
                || (p.approx_eq(b, 1e-9) && q.approx_eq(a, 1e-9))
        })
    })
}

fn fixture() -> (Document, ObjectId) {
    let bytes = include_bytes!("golden/blend_numbering/deformed_union.hew");
    let doc = Document::load(bytes).expect("the fixture loads");
    let o = doc
        .visible_object_ids()
        .into_iter()
        .find(|&o| {
            doc.object(o)
                .is_some_and(|obj| (0..4).all(|i| stretch(obj, i).is_some()))
        })
        .expect("the object with the upright");
    (doc, o)
}

/// The two faces beside stretch `i`: the one on the [`ONE_SIDE`] side of the
/// upright first.
fn sides(obj: &Object, i: usize) -> [FaceId; 2] {
    let edge = &obj.edges()[stretch(obj, i).unwrap()];
    let face = |h| obj.loops()[obj.half_edges()[h].loop_id].face;
    let (f, g) = (face(edge.half_edge), face(edge.twin_half_edge.unwrap()));
    let one = Vec3::new(ONE_SIDE.0, ONE_SIDE.1, ONE_SIDE.2);
    let off = |f: FaceId| (obj.faces()[f].plane.normal() - one).length();
    let (near, far) = if off(f) < off(g) { (f, g) } else { (g, f) };
    assert!(off(near) < 0.5 && off(far) > 0.5, "stretch {i}: sides");
    [near, far]
}

fn segment_distance(p: Point3, a: Point3, b: Point3) -> f64 {
    let d = b - a;
    let t = ((p - a).dot(d) / d.dot(d)).clamp(0.0, 1.0);
    (p - (a + d * t)).length()
}

/// How far the face lying on `plane` now stands back from `p`.
fn setback(obj: &Object, plane: Plane, p: Point3) -> f64 {
    let mut best = f64::INFINITY;
    for (_, face) in obj.faces().iter() {
        if (face.plane.normal() - plane.normal()).length() > 1e-7
            || face.plane.signed_distance(p).abs() > 1e-7
        {
            continue;
        }
        let ring: Vec<Point3> = obj.loop_positions(face.outer_loop).collect();
        for k in 0..ring.len() {
            best = best.min(segment_distance(p, ring[k], ring[(k + 1) % ring.len()]));
        }
    }
    best
}

/// Chamfers the upright with the face of side `side` beside stretch `at`
/// named side A, and says what is wrong with the setbacks it built.
fn wrong_setbacks(doc: &Document, o: ObjectId, at: usize, side: usize) -> Option<String> {
    let mut doc = doc.clone();
    let obj = doc.object(o).unwrap();
    let before: Vec<[(Plane, Point3); 2]> = (0..4)
        .map(|i| {
            let mid = corner(i) + (corner(i + 1) - corner(i)) * 0.5;
            sides(obj, i).map(|f| (obj.faces()[f].plane, mid))
        })
        .collect();
    let spec = BlendSpec {
        pick: None,
        edges: (0..4).map(|i| stretch(obj, i).unwrap()).collect(),
        profile: BlendProfile::Chamfer {
            setback_a: A,
            setback_b: B,
        },
        primary: Some(sides(obj, at)[side]),
        corners: CornerStyle::Default,
        stops: None,
        handles: Vec::new(),
    };
    if let Err(e) = doc.blend_edges(o, &spec) {
        return Some(format!("refused: {e:?}"));
    }
    let after = doc.object(o).unwrap();
    let got: Vec<[f64; 2]> = before
        .iter()
        .map(|pair| pair.map(|(plane, mid)| setback(after, plane, mid)))
        .collect();
    let want = if side == 0 { [A, B] } else { [B, A] };
    // The two setbacks differ more than threefold; the stretches turn a
    // little, so a rail stands off by not quite its setback.
    let right = got
        .iter()
        .all(|g| (0..2).all(|s| (g[s] - want[s]).abs() <= 0.1 * want[s]));
    (!right).then(|| {
        let mm: Vec<String> = got
            .iter()
            .map(|g| format!("{:.3}/{:.3}", g[0] * 1e3, g[1] * 1e3))
            .collect();
        format!(
            "named side {side} at stretch {at}: built {} mm, wanted {:.3}/{:.3} on every stretch",
            mm.join(" "),
            want[0] * 1e3,
            want[1] * 1e3
        )
    })
}

#[test]
fn reference_the_upright_is_one_swept_run_with_its_own_faces_on_each_stretch() {
    let (doc, o) = fixture();
    let obj = doc.object(o).unwrap();
    assert!(doc.blend_features(o).unwrap().is_empty());
    let faces: std::collections::BTreeSet<FaceId> = (0..4).flat_map(|i| sides(obj, i)).collect();
    assert_eq!(faces.len(), 8);
}

/// No renumbering: the solid as the file stores it, each of its eight faces
/// beside the upright named in turn.
#[test]
fn a_swept_uneven_chamfer_gives_whichever_face_is_named_setback_a() {
    let (doc, o) = fixture();
    let wrong: Vec<String> = (0..4)
        .flat_map(|at| [(at, 0), (at, 1)])
        .filter_map(|(at, side)| wrong_setbacks(&doc, o, at, side))
        .collect();
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// The same solid stored differently, again with each face named in turn.
#[test]
fn the_named_face_takes_setback_a_however_the_solid_is_numbered() {
    let (doc, o) = fixture();
    let mut wrong = Vec::new();
    for seed in SEEDS {
        let mut copy = doc.clone();
        copy.renumber_object_for_test(o, seed);
        for at in 0..4 {
            for side in 0..2 {
                if let Some(w) = wrong_setbacks(&copy, o, at, side) {
                    wrong.push(format!("seed {seed}, {w}"));
                }
            }
        }
    }
    assert!(
        wrong.is_empty(),
        "{} of 192 wrong\n{}",
        wrong.len(),
        wrong.join("\n")
    );
}
