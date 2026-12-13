//! Executable specs for a second round on a box, larger than the first, on
//! an edge that ends against the first round.
//!
//! The first round leaves a flat end on the next face, and the edge picked
//! second now ends at that end's outline. The outline is tangent to the
//! second edge and to the third edge at the same corner, so a pick with the
//! default propagation can run along it. A ball larger than the outline's
//! radius cannot roll round that bend, so such a click offers shorter chains
//! too, and the size asked decides which one is blended
//! ([`Object::pick_candidates`]). The two rounds themselves exist:
//! made larger first they build, and the order the rounds are made in does
//! not change the solid. So 0.5 mm then 1 mm on two edges is the solid of
//! 1 mm then 0.5 mm on the same two edges. (In both, the 0.5 mm round
//! carries on over the 1 mm round's end to the third edge.)
//!
//! The two pairs that share a first edge here (level then level, level then
//! upright) differ only in which edge was clicked second, so the pick has
//! to keep that.
//!
//! The box is 100 x 60 x 40 mm, drawn and pushed up, with one corner at the
//! origin. The edges are three that meet at (0, 0, 40): `ALONG_X` and
//! `ALONG_Y` on the top face, and `UPRIGHT`.
//!
//! Lengths are meters.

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

/// The edges a click on `at` blends at `spec`'s size: the longest chain the
/// pick offers whose largest size reaches it, else the shortest.
fn chosen(obj: &Object, at: Click, spec: &BlendSpec, propagate: bool) -> Vec<EdgeId> {
    let size = spec.profile.size().expect("a size");
    let mut offered = obj.pick_candidates(edge_through(obj, at), propagate, spec);
    let i = offered
        .iter()
        .position(|c| c.max.is_none_or(|m| m >= size))
        .unwrap_or(offered.len().checked_sub(1).expect("a candidate"));
    offered.swap_remove(i).edges
}

/// One fillet command on the edge clicked at `at`.
fn try_round(
    doc: &mut Document,
    o: ObjectId,
    at: Click,
    radius: f64,
    propagate: bool,
) -> Result<(), String> {
    let obj = doc.object(o).unwrap();
    let mut spec = BlendSpec {
        pick: None,
        edges: Vec::new(),
        profile: BlendProfile::Round {
            radius: radius * MM,
            segments: 6,
        },
        primary: None,
        corners: CornerStyle::Default,
        stops: None,
        handles: Vec::new(),
    };
    spec.edges = chosen(obj, at, &spec, propagate);
    doc.blend_edges(o, &spec)
        .map(|_| ())
        .map_err(|e| format!("{radius} mm at {at:?}: {e:?}"))
}

fn round(doc: &mut Document, o: ObjectId, at: Click, radius: f64, propagate: bool) {
    try_round(doc, o, at, radius, propagate).unwrap_or_else(|e| panic!("{e}"));
}

/// 1 mm on `second`, then 0.5 mm on `first`: the order that builds the
/// larger round first.
fn larger_first(first: Click, second: Click) -> (Document, ObjectId) {
    let (mut doc, o) = drawn_box();
    round(&mut doc, o, second, 1.0, true);
    round(&mut doc, o, first, 0.5, true);
    (doc, o)
}

/// The box with `first` rounded at 0.5 mm.
fn half_millimeter(first: Click) -> (Document, ObjectId) {
    let (mut doc, o) = drawn_box();
    round(&mut doc, o, first, 0.5, true);
    (doc, o)
}

fn points(obj: &Object) -> Vec<Point3> {
    obj.vertices().values().map(|v| v.position).collect()
}

fn assert_same_solid(got: &Object, want: &Object, what: &str) {
    assert_valid_solid(got);
    let (g, w) = (signed_volume(got), signed_volume(want));
    assert!(
        (g - w).abs() < 1e-15,
        "{what}: volume {} mm^3, wants {}",
        g * 1e9,
        w * 1e9
    );
    let (g, w) = (points(got), points(want));
    assert_eq!(g.len(), w.len(), "{what}: vertex count");
    for p in &w {
        assert!(
            g.iter().any(|q| q.approx_eq(*p, 1e-9)),
            "{what}: no vertex at {p:?}"
        );
    }
    assert!(
        kernel::same_geometry_for_test(got, want, 1e-9),
        "{what}: the faces differ"
    );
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

fn sizes(doc: &Document, o: ObjectId, what: &str) -> Vec<i64> {
    blends(doc, o, what).iter().map(|x| x.0).collect()
}

fn builds_as_larger_first(first: Click, second: Click) {
    let (mut doc, o) = half_millimeter(first);
    round(&mut doc, o, second, 1.0, true);
    let (want, w) = larger_first(first, second);
    assert_same_solid(
        doc.object(o).unwrap(),
        want.object(w).unwrap(),
        "0.5 then 1",
    );
    assert_eq!(sizes(&doc, o, "0.5 then 1"), [500, 1000]);
}

fn undo_and_redo(first: Click, second: Click) {
    let (mut doc, o) = half_millimeter(first);
    let before = doc.state_hash();
    round(&mut doc, o, second, 1.0, true);
    let after = doc.state_hash();
    assert_ne!(before, after);
    doc.undo().unwrap();
    assert_eq!(doc.state_hash(), before, "undo");
    doc.redo().unwrap();
    assert_eq!(doc.state_hash(), after, "redo");
}

/// Removing either blend gives what removing the blend of that size from
/// the larger-first solid gives.
fn remove_either(first: Click, second: Click) {
    let (mut doc, o) = half_millimeter(first);
    round(&mut doc, o, second, 1.0, true);
    let (want, w) = larger_first(first, second);
    for size in [500, 1000] {
        let what = format!("the {size} um blend removed");
        let without = |d: &Document, id: ObjectId| {
            let mut d = d.clone();
            let blend = blends(&d, id, &what)
                .into_iter()
                .find(|x| x.0 == size)
                .expect("a blend of that size")
                .1;
            d.remove_blend(id, blend).unwrap();
            d
        };
        let (got, expected) = (without(&doc, o), without(&want, w));
        assert_same_solid(got.object(o).unwrap(), expected.object(w).unwrap(), &what);
        assert_eq!(sizes(&got, o, &what), [1500 - size], "{what}");
    }
}

/// A pick of the clicked edge alone already makes the expected solid.
fn picked_alone(first: Click, second: Click) {
    let (mut doc, o) = half_millimeter(first);
    round(&mut doc, o, second, 1.0, false);
    let (want, w) = larger_first(first, second);
    assert_same_solid(
        doc.object(o).unwrap(),
        want.object(w).unwrap(),
        "picked alone",
    );
}

#[test]
fn reference_picking_the_second_edge_alone_gives_the_larger_first_solid() {
    for (first, second) in [(ALONG_X, ALONG_Y), (ALONG_X, UPRIGHT), (UPRIGHT, ALONG_X)] {
        picked_alone(first, second);
    }
}

#[test]
fn reference_which_edge_was_clicked_second_changes_the_solid() {
    let (level, a) = larger_first(ALONG_X, ALONG_Y);
    let (upright, b) = larger_first(ALONG_X, UPRIGHT);
    let (v, w) = (
        signed_volume(level.object(a).unwrap()),
        signed_volume(upright.object(b).unwrap()),
    );
    assert!((v - w).abs() > 1e-10, "{v} against {w}");
}

#[test]
fn a_one_millimeter_level_round_after_a_half_millimeter_level_round_builds() {
    builds_as_larger_first(ALONG_X, ALONG_Y);
}

#[test]
fn a_one_millimeter_upright_round_after_a_half_millimeter_level_round_builds() {
    builds_as_larger_first(ALONG_X, UPRIGHT);
}

#[test]
fn a_one_millimeter_level_round_after_a_half_millimeter_upright_round_builds() {
    builds_as_larger_first(UPRIGHT, ALONG_X);
}

#[test]
fn undo_and_redo_walk_a_larger_second_level_round() {
    undo_and_redo(ALONG_X, ALONG_Y);
}

#[test]
fn undo_and_redo_walk_a_larger_second_upright_round() {
    undo_and_redo(ALONG_X, UPRIGHT);
}

#[test]
fn undo_and_redo_walk_a_larger_level_round_after_an_upright_one() {
    undo_and_redo(UPRIGHT, ALONG_X);
}

#[test]
fn removing_either_of_two_level_rounds_matches_the_larger_first_solid() {
    remove_either(ALONG_X, ALONG_Y);
}

#[test]
fn removing_either_of_a_level_and_a_larger_upright_round_matches_it() {
    remove_either(ALONG_X, UPRIGHT);
}

#[test]
fn removing_either_of_an_upright_and_a_larger_level_round_matches_it() {
    remove_either(UPRIGHT, ALONG_X);
}
