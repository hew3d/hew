//! Executable specs for resizing a blend below a neighbor that ran along
//! its end: a 0.5 mm round on one edge of a box, then a 1 mm round on an
//! edge beside it picked alone. The 0.5 mm round carries on over the 1 mm
//! round's end to the third edge at that corner. A blend owns its edges once
//! made, so resizing the 1 mm round to 0.4 mm leaves the 0.5 mm round on
//! both of its edges and the 0.4 mm round on its own, a valid solid.
//!
//! The box is 100 x 60 x 40 mm, drawn and pushed up, with one corner at the
//! origin; the three edges meet at (0, 0, 40). Lengths are meters unless
//! named in millimeters.

use crate::common;

use common::curves::*;
use kernel::{
    BlendId, BlendProfile, BlendSpec, CornerStyle, Document, EdgeId, Object, ObjectId, Plane,
    Point3, Vec3,
};

const MM: f64 = 1e-3;

/// A point on the middle of an edge, millimeters.
type Click = (f64, f64, f64);

const ALONG_X: Click = (50.0, 0.0, 40.0);
const ALONG_Y: Click = (0.0, 30.0, 40.0);
const UPRIGHT: Click = (0.0, 0.0, 20.0);

/// The first and second edges: level then level, level then upright,
/// upright then level.
const PAIRS: [(Click, Click); 3] = [(ALONG_X, ALONG_Y), (ALONG_X, UPRIGHT), (UPRIGHT, ALONG_X)];

fn mm(x: f64, y: f64, z: f64) -> Point3 {
    p3(x * MM, y * MM, z * MM)
}

fn drawn_box() -> (Document, ObjectId) {
    let mut doc = Document::new();
    let s = doc
        .add_sketch(Plane::from_point_normal(mm(0.0, 0.0, 0.0), Vec3::new(0.0, 0.0, 1.0)).unwrap());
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
    let region = doc.extrudable_regions(s).unwrap()[0];
    let o = doc.extrude_region(s, region, 40.0 * MM).unwrap().0;
    (doc, o)
}

/// The sharp edge that passes through `at`.
fn edge_through(obj: &Object, at: Click) -> EdgeId {
    let at = mm(at.0, at.1, at.2);
    let hits: Vec<EdgeId> = obj
        .edges()
        .keys()
        .filter(|&e| {
            let (p, q) = obj.edge_endpoints(e).unwrap();
            let d = q - p;
            let t = (at - p).dot(d) / d.dot(d);
            obj.edge_convexity(e).is_some()
                && (0.0..=1.0).contains(&t)
                && (p + d * t).approx_eq(at, 1e-9)
        })
        .collect();
    assert_eq!(hits.len(), 1, "one sharp edge through {at:?}");
    hits[0]
}

fn round(millimeters: f64) -> BlendProfile {
    BlendProfile::Round {
        radius: millimeters * MM,
        segments: 6,
    }
}

/// Rounds the edge through `at`, picked with or without propagation.
fn pick(doc: &mut Document, o: ObjectId, at: Click, propagate: bool, millimeters: f64) {
    let obj = doc.object(o).unwrap();
    let spec = BlendSpec {
        pick: None,
        edges: obj.picked_edge(edge_through(obj, at), propagate),
        profile: round(millimeters),
        primary: None,
        corners: CornerStyle::Default,
        stops: None,
        handles: Vec::new(),
    };
    doc.blend_edges(o, &spec)
        .unwrap_or_else(|e| panic!("{millimeters} mm at {at:?}: {e:?}"));
}

/// The box with `first` rounded 0.5 mm, then `second` picked alone and
/// rounded `millimeters`.
fn two_rounds(first: Click, second: Click, millimeters: f64) -> (Document, ObjectId) {
    let (mut doc, o) = drawn_box();
    pick(&mut doc, o, first, true, 0.5);
    pick(&mut doc, o, second, false, millimeters);
    (doc, o)
}

/// The blends of `o`, all intact, as `(size in micrometers, id)` by size.
fn blends(doc: &Document, o: ObjectId, what: &str) -> Vec<(i64, BlendId)> {
    let feats = doc.blend_features(o).unwrap();
    assert!(feats.iter().all(|f| f.intact), "{what}: {feats:?}");
    let mut out: Vec<(i64, BlendId)> = feats
        .iter()
        .map(|f| ((f.size.expect("a size") * 1e6).round() as i64, f.id))
        .collect();
    out.sort_by_key(|x| x.0);
    out
}

/// How far from the edge through `at` the faces of `blend` reach at that
/// edge's end away from the corner, millimeters; `None` where the blend does
/// not run to that end.
fn reach(obj: &Object, blend: BlendId, at: Click) -> Option<f64> {
    obj.faces()
        .values()
        .filter(|f| f.blend.is_some_and(|t| t.id == blend))
        .flat_map(|f| obj.loop_positions(f.outer_loop))
        .filter_map(|p| {
            let (x, y, below) = (p.x / MM, p.y / MM, 40.0 - p.z / MM);
            let (along, far, a, b) = match at {
                ALONG_X => (x, 100.0, y, below),
                ALONG_Y => (y, 60.0, x, below),
                _ => (below, 40.0, x, y),
            };
            ((along - far).abs() < 1e-6 && a < 2.0 && b < 2.0).then(|| a.max(b))
        })
        .reduce(f64::max)
}

/// The blend of `micrometers` runs along exactly the edges of `on`, at its
/// own size.
fn assert_runs_on(obj: &Object, blend: (i64, BlendId), on: &[Click], what: &str) {
    let size = blend.0 as f64 / 1000.0;
    for edge in [ALONG_X, ALONG_Y, UPRIGHT] {
        let got = reach(obj, blend.1, edge);
        if on.contains(&edge) {
            assert!(
                got.is_some_and(|r| (r - size).abs() < 1e-6),
                "{what}: the {size} mm blend reaches {got:?} on {edge:?}"
            );
        } else {
            assert_eq!(got, None, "{what}: the {size} mm blend on {edge:?}");
        }
    }
}

#[test]
#[ignore = "needs a new corner construction"]
fn a_round_resized_below_the_round_beside_it_leaves_each_on_its_own_edges() {
    for (first, second) in PAIRS {
        let what = format!("{first:?} then {second:?}");
        let third = [ALONG_X, ALONG_Y, UPRIGHT]
            .into_iter()
            .find(|&e| e != first && e != second)
            .expect("a third edge");
        let (mut doc, o) = two_rounds(first, second, 1.0);
        let made = blends(&doc, o, &what);
        assert_eq!(made.iter().map(|b| b.0).collect::<Vec<_>>(), [500, 1000]);
        let obj = doc.object(o).unwrap();
        assert_runs_on(obj, made[0], &[first, third], &what);
        assert_runs_on(obj, made[1], &[second], &what);

        let resized = made[1].1;
        doc.resize_blend(o, resized, &round(0.4))
            .unwrap_or_else(|e| panic!("{what}: resizing 1 mm to 0.4 mm: {e:?}"));
        let obj = doc.object(o).unwrap();
        assert_valid_solid(obj);
        let after = blends(&doc, o, &what);
        assert_eq!(after.iter().map(|b| b.0).collect::<Vec<_>>(), [400, 500]);
        assert_eq!(after[0].1, resized, "{what}: the resized blend");
        assert_runs_on(obj, after[1], &[first, third], &what);
        assert_runs_on(obj, after[0], &[second], &what);
    }
}
