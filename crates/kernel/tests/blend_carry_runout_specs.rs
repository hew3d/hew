//! Diagnosis specs: carries and run-outs that refuse or lose a blend.
//!
//! Lengths are meters.

use crate::common;

use common::curves::*;
use kernel::{
    BlendProfile, BlendPush, BlendSpec, BooleanOp, CornerStyle, Document, FaceId, ObjectId, Plane,
    Point3, PushSite, Vec3,
};

const MM: f64 = 1e-3;

fn mm(x: f64, y: f64, z: f64) -> Point3 {
    p3(x * MM, y * MM, z * MM)
}

fn draw_prism(doc: &mut Document, pts: &[(f64, f64)], z: f64, h: f64) -> ObjectId {
    let plane = Plane::from_point_normal(mm(0.0, 0.0, z), Vec3::new(0.0, 0.0, 1.0)).unwrap();
    let s = doc.add_sketch(plane);
    doc.begin_sketch_gesture(s).unwrap();
    {
        let sk = doc.sketch_mut(s).unwrap();
        for i in 0..pts.len() {
            let (a, b) = (pts[i], pts[(i + 1) % pts.len()]);
            sk.add_segment(mm(a.0, a.1, z), mm(b.0, b.1, z)).unwrap();
        }
    }
    doc.end_sketch_gesture(s).unwrap();
    let r = doc.extrudable_regions(s).unwrap()[0];
    doc.extrude_region(s, r, h * MM).unwrap().0
}

/// A 60 mm square plate 4 mm thick under a 20 mm square boss 5 mm tall.
fn boss() -> (Document, ObjectId) {
    let square = |h: f64| [(-h, -h), (h, -h), (h, h), (-h, h)];
    let mut doc = Document::new();
    let plate = draw_prism(&mut doc, &square(30.0), 0.0, 4.0);
    let top = draw_prism(&mut doc, &square(10.0), 2.0, 7.0);
    let o = doc.boolean(BooleanOp::Union, plate, top).unwrap().0;
    (doc, o)
}

#[derive(Clone, Copy)]
enum K {
    Round(f64),
    Chamfer(f64),
}

impl K {
    fn profile(self) -> BlendProfile {
        match self {
            K::Round(r) => BlendProfile::Round {
                radius: r * MM,
                segments: 6,
            },
            K::Chamfer(d) => BlendProfile::Chamfer {
                setback_a: d * MM,
                setback_b: d * MM,
            },
        }
    }
}

fn blend(doc: &mut Document, o: ObjectId, a: Point3, b: Point3, k: K) {
    let edge = edge_between(doc.object(o).unwrap(), a, b);
    let spec = BlendSpec {
        pick: None,
        edges: vec![edge],
        profile: k.profile(),
        primary: None,
        corners: CornerStyle::Default,
        stops: None,
        handles: Vec::new(),
    };
    doc.blend_edges(o, &spec).unwrap();
}

/// The boss's base edge on the wall facing -y, +x, +y (index 0, 1, 2). A
/// blend already beside it has moved the shared corner, so the edge is found
/// by its middle.
fn base_edge(doc: &mut Document, o: ObjectId, side: usize, k: K) {
    let obj = doc.object(o).unwrap();
    let mid = [mm(0.0, -10.0, 4.0), mm(10.0, 0.0, 4.0), mm(0.0, 10.0, 4.0)][side];
    let hits: Vec<_> = obj
        .edges()
        .keys()
        .filter_map(|e| obj.edge_endpoints(e))
        .filter(|(a, b)| {
            let d = *b - *a;
            let t = (mid - *a).dot(d) / d.dot(d);
            t > 0.05 && t < 0.95 && (*a + d * t - mid).length() < 1e-9
        })
        .collect();
    assert_eq!(hits.len(), 1, "one edge through {mid:?}");
    blend(doc, o, hits[0].0, hits[0].1, k);
}

/// The face with outward normal `n` that holds a vertex at `at`.
fn face_at(doc: &Document, o: ObjectId, n: Vec3, at: Point3) -> FaceId {
    let obj = doc.object(o).unwrap();
    let hits: Vec<FaceId> = obj
        .faces()
        .iter()
        .filter(|(f, fc)| {
            obj.blend_of_face(*f).is_none()
                && fc.plane.normal().approx_eq(n, 1e-9)
                && fc.plane.signed_distance(at).abs() < 1e-9
        })
        .map(|(f, _)| f)
        .collect();
    assert_eq!(hits.len(), 1, "one face {n:?} through {at:?}");
    hits[0]
}

fn sizes(doc: &Document, o: ObjectId) -> Vec<(Option<i64>, bool)> {
    let mut out: Vec<_> = doc
        .blend_features(o)
        .unwrap()
        .iter()
        .map(|f| (f.size.map(|s| (s * 1e9).round() as i64), f.intact))
        .collect();
    out.sort();
    out
}

fn assert_carried(mut doc: Document, o: ObjectId, n: Vec3, at: Point3, by: f64) {
    let before = sizes(&doc, o);
    assert!(before.iter().all(|b| b.1), "set up intact: {before:?}");
    let face = face_at(&doc, o, n, at);
    let r = doc
        .push_pull_near_blend(PushSite::World, o, face, by * MM)
        .unwrap();
    assert!(matches!(r, BlendPush::Carried(_)), "{r:?}");
    assert_eq!(sizes(&doc, o), before);
    doc.object(o).unwrap().validate().unwrap();
}

const UP: Vec3 = Vec3 {
    x: 0.0,
    y: 0.0,
    z: 1.0,
};
const MINUS_Y: Vec3 = Vec3 {
    x: 0.0,
    y: -1.0,
    z: 0.0,
};
const MINUS_X: Vec3 = Vec3 {
    x: -1.0,
    y: 0.0,
    z: 0.0,
};

fn plate_top() -> Point3 {
    mm(30.0, 30.0, 4.0)
}

#[test]
fn the_plate_top_carries_a_base_chamfer_beside_a_base_round() {
    for by in [0.5, -0.5] {
        let (mut doc, o) = boss();
        base_edge(&mut doc, o, 0, K::Round(1.0));
        base_edge(&mut doc, o, 1, K::Chamfer(1.0));
        assert_carried(doc, o, UP, plate_top(), by);
    }
}

#[test]
fn the_plate_top_carries_base_rounds_of_two_sizes() {
    for by in [0.5, -0.5] {
        let (mut doc, o) = boss();
        base_edge(&mut doc, o, 0, K::Round(0.5));
        base_edge(&mut doc, o, 1, K::Round(1.0));
        assert_carried(doc, o, UP, plate_top(), by);
    }
}

fn chamfer_between_rounds() -> (Document, ObjectId) {
    let (mut doc, o) = boss();
    base_edge(&mut doc, o, 0, K::Round(1.0));
    base_edge(&mut doc, o, 2, K::Round(1.0));
    base_edge(&mut doc, o, 1, K::Chamfer(1.0));
    (doc, o)
}

#[test]
fn the_plate_top_carries_a_base_chamfer_between_two_base_rounds() {
    for by in [0.5, -0.5] {
        let (doc, o) = chamfer_between_rounds();
        assert_carried(doc, o, UP, plate_top(), by);
    }
}

#[test]
fn a_wall_push_keeps_the_base_chamfer_two_blends_away() {
    for (n, at) in [
        (MINUS_Y, mm(-10.0, -10.0, 9.0)),
        (MINUS_X, mm(-10.0, -10.0, 9.0)),
    ] {
        for by in [0.5, -0.5] {
            let (doc, o) = chamfer_between_rounds();
            assert_carried(doc, o, n, at, by);
        }
    }
}

/// The same loss on a box: the push moves both rounds' face, and the later
/// one is put back where it was before the push.
#[test]
fn a_box_top_carries_rounds_of_two_sizes_on_opposite_edges() {
    let mut doc = Document::new();
    let o = draw_prism(
        &mut doc,
        &[(0.0, 0.0), (100.0, 0.0), (100.0, 60.0), (0.0, 60.0)],
        0.0,
        40.0,
    );
    blend(
        &mut doc,
        o,
        mm(0.0, 0.0, 40.0),
        mm(100.0, 0.0, 40.0),
        K::Round(5.0),
    );
    blend(
        &mut doc,
        o,
        mm(0.0, 60.0, 40.0),
        mm(100.0, 60.0, 40.0),
        K::Round(2.0),
    );
    let at = mm(50.0, 30.0, 40.0);
    assert_carried(doc, o, UP, at, 1.0);
}

fn single_edge(pts: &[(f64, f64)], a: (f64, f64), b: (f64, f64), k: K) -> Result<(), String> {
    let mut doc = Document::new();
    let o = draw_prism(&mut doc, pts, 0.0, 20.0);
    let obj = doc.object(o).unwrap();
    let edge = edge_between(obj, mm(a.0, a.1, 20.0), mm(b.0, b.1, 20.0));
    let spec = BlendSpec {
        pick: None,
        edges: vec![edge],
        profile: k.profile(),
        primary: None,
        corners: CornerStyle::Default,
        stops: None,
        handles: Vec::new(),
    };
    let (after, _) = obj.blend_edges(&spec).map_err(|e| format!("{e:?}"))?;
    after.validate().map_err(|e| format!("{e:?}"))?;
    match kernel::patch::self_intersection_for_test(&after) {
        None => Ok(()),
        Some(p) => Err(format!("self-intersects {p:?}")),
    }
}

/// A top edge of a prism that ends where the outline turns back inward.
const L: [(f64, f64); 6] = [
    (0.0, 0.0),
    (40.0, 0.0),
    (40.0, 20.0),
    (20.0, 20.0),
    (20.0, 40.0),
    (0.0, 40.0),
];
/// A rectangle with a notch: the notch's floor edge ends inward at both ends.
const NOTCH: [(f64, f64); 8] = [
    (0.0, 0.0),
    (40.0, 0.0),
    (40.0, 40.0),
    (30.0, 40.0),
    (30.0, 36.0),
    (10.0, 36.0),
    (10.0, 40.0),
    (0.0, 40.0),
];
/// A hexagon with one side pushed outward: the next side ends at a shallow
/// inward turn.
const TAB: [(f64, f64); 8] = [
    (12.7, -22.0),
    (25.4, 0.0),
    (12.7, 22.0),
    (-12.7, 22.0),
    (-25.4, 0.0),
    (-27.132050808, -1.0),
    (-14.432050808, -23.0),
    (-12.7, -22.0),
];

#[test]
fn reference_a_chamfer_runs_out_at_an_inward_turn() {
    single_edge(&L, (40.0, 20.0), (20.0, 20.0), K::Chamfer(0.2)).unwrap();
    single_edge(&NOTCH, (30.0, 36.0), (10.0, 36.0), K::Chamfer(0.2)).unwrap();
    single_edge(&TAB, (-12.7, -22.0), (12.7, -22.0), K::Chamfer(0.2)).unwrap();
}

#[test]
fn a_round_runs_out_at_a_square_inward_turn() {
    single_edge(&L, (40.0, 20.0), (20.0, 20.0), K::Round(0.2)).unwrap();
}

#[test]
fn a_round_runs_out_between_two_inward_turns() {
    single_edge(&NOTCH, (30.0, 36.0), (10.0, 36.0), K::Round(0.2)).unwrap();
}

#[test]
fn a_round_runs_out_at_a_shallow_inward_turn() {
    single_edge(&TAB, (-12.7, -22.0), (12.7, -22.0), K::Round(0.2)).unwrap();
}

/// Shrinking a base round to its neighbor's size makes the two one blend,
/// the same solid as rounding both edges at that size.
#[test]
fn reference_a_resize_to_the_neighbors_size_merges_into_one_round() {
    let (mut doc, o) = boss();
    base_edge(&mut doc, o, 0, K::Round(0.5));
    base_edge(&mut doc, o, 1, K::Round(1.0));
    let obj = doc.object(o).unwrap();
    let larger = obj
        .blend_features()
        .into_iter()
        .find(|f| f.size.is_some_and(|s| (s - MM).abs() < 1e-9))
        .unwrap();
    let (resized, _) = obj
        .resize_blend_for_test(larger.id, &K::Round(0.5).profile())
        .unwrap();
    assert_eq!(resized.blend_features().len(), 1);
    let (mut fresh, p) = boss();
    base_edge(&mut fresh, p, 0, K::Round(0.5));
    base_edge(&mut fresh, p, 1, K::Round(0.5));
    let (a, b) = (
        resized.volume().unwrap(),
        fresh.object(p).unwrap().volume().unwrap(),
    );
    assert!((a - b).abs() < 1e-15, "{a} {b}");
}

/// The edge of `obj` whose middle is `mid`.
fn edge_through(obj: &kernel::Object, mid: Point3) -> kernel::EdgeId {
    let hits: Vec<_> = obj
        .edges()
        .keys()
        .filter(|&e| {
            let (a, b) = obj.edge_endpoints(e).unwrap();
            let d = b - a;
            let t = (mid - a).dot(d) / d.dot(d);
            t > 0.05 && t < 0.95 && (a + d * t - mid).length() < 1e-9
        })
        .collect();
    assert_eq!(hits.len(), 1, "one edge through {mid:?}");
    hits[0]
}

/// Pushing the face of `obj` with normal `n` through `at` by `by` beside
/// the blends made, in order, on the edges through `mids`: the push is
/// carried, and the solid is the one made by pushing the sharp solid and
/// making the same blends on it, in the same order and sizes.
fn assert_as_fresh(
    sharp: (Document, ObjectId),
    blends: &[(Point3, K)],
    (n, at, by): (Vec3, Point3, f64),
) {
    let (mut doc, o) = sharp;
    let mut fresh = doc.object(o).unwrap().clone();
    for &(mid, k) in blends {
        let e = edge_through(doc.object(o).unwrap(), mid);
        let a = doc.object(o).unwrap().edge_endpoints(e).unwrap();
        blend(&mut doc, o, a.0, a.1, k);
    }
    let face = face_at(&doc, o, n, at);
    let r = doc
        .push_pull_near_blend(PushSite::World, o, face, by * MM)
        .unwrap();
    assert!(matches!(r, BlendPush::Carried(_)), "{r:?}");
    let shift = n * (by * MM);
    let top = fresh
        .faces()
        .iter()
        .find(|(_, fc)| {
            fc.plane.normal().approx_eq(n, 1e-9) && fc.plane.signed_distance(at).abs() < 1e-9
        })
        .map(|(f, _)| f)
        .unwrap();
    fresh.push_pull(top, by * MM).unwrap();
    for &(mid, k) in blends {
        // A middle on the pushed face's plane went with it.
        let moved = if (mid - at).dot(n).abs() < 1e-9 {
            mid + shift
        } else {
            mid
        };
        let e = edge_through(&fresh, moved);
        let spec = BlendSpec {
            pick: None,
            edges: vec![e],
            profile: k.profile(),
            primary: None,
            corners: CornerStyle::Default,
            stops: None,
            handles: Vec::new(),
        };
        fresh = fresh.blend_edges(&spec).unwrap().0;
    }
    let got = doc.object(o).unwrap();
    got.validate().unwrap();
    assert!(got.blend_features().iter().all(|f| f.intact));
    assert!(
        kernel::same_geometry_for_test(got, &fresh, kernel::tol::BLEND_VERIFY),
        "volumes {} {}",
        got.volume().unwrap(),
        fresh.volume().unwrap()
    );
}

fn base_mid(side: usize) -> Point3 {
    [mm(0.0, -10.0, 4.0), mm(10.0, 0.0, 4.0), mm(0.0, 10.0, 4.0)][side]
}

#[test]
fn a_plate_top_push_beside_a_half_and_a_one_millimeter_round_is_the_fresh_solid() {
    for by in [0.5, -0.5] {
        assert_as_fresh(
            boss(),
            &[(base_mid(0), K::Round(0.5)), (base_mid(1), K::Round(1.0))],
            (UP, plate_top(), by),
        );
    }
}

#[test]
fn a_plate_top_push_beside_a_chamfer_and_a_round_is_the_fresh_solid() {
    for by in [0.5, -0.5] {
        assert_as_fresh(
            boss(),
            &[(base_mid(0), K::Round(1.0)), (base_mid(1), K::Chamfer(1.0))],
            (UP, plate_top(), by),
        );
    }
}

#[test]
fn a_push_beside_a_chamfer_between_two_rounds_is_the_fresh_solid() {
    let made = [
        (base_mid(0), K::Round(1.0)),
        (base_mid(2), K::Round(1.0)),
        (base_mid(1), K::Chamfer(1.0)),
    ];
    for push in [
        (UP, plate_top()),
        (MINUS_Y, mm(-10.0, -10.0, 9.0)),
        (MINUS_X, mm(-10.0, -10.0, 9.0)),
    ] {
        for by in [0.5, -0.5] {
            assert_as_fresh(boss(), &made, (push.0, push.1, by));
        }
    }
}

#[test]
fn a_box_top_push_beside_rounds_of_two_sizes_is_the_fresh_solid() {
    let mut doc = Document::new();
    let o = draw_prism(
        &mut doc,
        &[(0.0, 0.0), (100.0, 0.0), (100.0, 60.0), (0.0, 60.0)],
        0.0,
        40.0,
    );
    assert_as_fresh(
        (doc, o),
        &[
            (mm(50.0, 0.0, 40.0), K::Round(5.0)),
            (mm(50.0, 60.0, 40.0), K::Round(2.0)),
        ],
        (UP, mm(50.0, 30.0, 40.0), 1.0),
    );
}

/// The plate top pushed up to the boss top: the base edge is gone on the
/// pushed sharp solid, so its blend is dropped, and no slot the blend's
/// width is left.
#[test]
fn the_plate_top_pushed_to_the_boss_top_drops_the_base_blend() {
    for k in [K::Chamfer(1.0), K::Round(1.0)] {
        let (mut doc, o) = boss();
        let mut sharp = doc.object(o).unwrap().clone();
        base_edge(&mut doc, o, 0, k);
        let face = face_at(&doc, o, UP, plate_top());
        let r = doc
            .push_pull_near_blend(PushSite::World, o, face, 5.0 * MM)
            .unwrap();
        assert!(matches!(r, BlendPush::Carried(_)), "{r:?}");
        let top = sharp
            .faces()
            .iter()
            .find(|(_, fc)| {
                fc.plane.normal().approx_eq(UP, 1e-9)
                    && fc.plane.signed_distance(plate_top()).abs() < 1e-9
            })
            .map(|(f, _)| f)
            .unwrap();
        sharp.push_pull(top, 5.0 * MM).unwrap();
        let got = doc.object(o).unwrap();
        got.validate().unwrap();
        assert!(got.blend_features().is_empty());
        assert!(
            kernel::same_geometry_for_test(got, &sharp, kernel::tol::BLEND_VERIFY),
            "volumes {} {}",
            got.volume().unwrap(),
            sharp.volume().unwrap()
        );
    }
}
