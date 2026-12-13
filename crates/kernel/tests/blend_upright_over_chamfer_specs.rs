//! Executable specs for blending a boss's upright edge after the base edge
//! beside it has been chamfered.
//!
//! The base chamfer ends flat in the next wall, so the upright edge now
//! starts at the top of that flat end, where it meets the chamfer's face.
//! The upright blend runs down to the plane of the base chamfer and ends on
//! it. The chamfer's face grows in its own plane to close the end: past the
//! old corner it takes the shape of the upright blend's section. The corner
//! vertex at the foot of the upright edge is gone.
//!
//! The fixture: a 60 mm square plate 4 mm thick and a 20 mm square boss
//! 5 mm tall on its middle, drawn and pushed up. The base edge is the one
//! along the wall at x = -10, the upright edge the one at (-10, -10). A
//! base chamfer of `b` mm fills up to the plane `z = x + 14 + b`.
//!
//! Lengths are meters unless named in millimeters.

use crate::common;

use common::curves::*;
use kernel::trig;
use kernel::{
    BlendId, BlendProfile, BlendSpec, BooleanOp, CornerStyle, Document, EdgeId, FaceId, Object,
    ObjectId, Plane, Point3, Vec3,
};

const MM: f64 = 1e-3;
const SEGMENTS: u32 = 6;

fn mm(x: f64, y: f64, z: f64) -> Point3 {
    p3(x * MM, y * MM, z * MM)
}

fn draw_box(doc: &mut Document, half: f64, z: f64, h: f64) -> ObjectId {
    let s = doc
        .add_sketch(Plane::from_point_normal(mm(0.0, 0.0, z), Vec3::new(0.0, 0.0, 1.0)).unwrap());
    doc.begin_sketch_gesture(s).unwrap();
    {
        let sk = doc.sketch_mut(s).unwrap();
        let c = [(-half, -half), (half, -half), (half, half), (-half, half)];
        for i in 0..4 {
            let (a, b) = (c[i], c[(i + 1) % 4]);
            sk.add_segment(mm(a.0, a.1, z), mm(b.0, b.1, z)).unwrap();
        }
    }
    doc.end_sketch_gesture(s).unwrap();
    let region = doc.extrudable_regions(s).unwrap()[0];
    doc.extrude_region(s, region, h * MM).unwrap().0
}

fn boss() -> (Document, ObjectId) {
    let mut doc = Document::new();
    let plate = draw_box(&mut doc, 30.0, 0.0, 4.0);
    let stem = draw_box(&mut doc, 10.0, 2.0, 7.0);
    let o = doc.boolean(BooleanOp::Union, plate, stem).unwrap().0;
    (doc, o)
}

fn edge_through(obj: &Object, at: Point3) -> EdgeId {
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

fn base_point() -> Point3 {
    mm(-10.0, 0.0, 4.0)
}

fn upright_point() -> Point3 {
    mm(-10.0, -10.0, 7.5)
}

fn chamfer(d: f64) -> BlendProfile {
    BlendProfile::Chamfer {
        setback_a: d * MM,
        setback_b: d * MM,
    }
}

fn round(r: f64) -> BlendProfile {
    BlendProfile::Round {
        radius: r * MM,
        segments: SEGMENTS,
    }
}

fn blend(doc: &mut Document, o: ObjectId, at: Point3, profile: &BlendProfile) {
    let obj = doc.object(o).unwrap();
    let spec = BlendSpec {
        pick: None,
        edges: obj.picked_edge(edge_through(obj, at), true),
        profile: profile.clone(),
        primary: None,
        corners: CornerStyle::Default,
        stops: None,
        handles: Vec::new(),
    };
    doc.blend_edges(o, &spec)
        .unwrap_or_else(|e| panic!("{profile:?} at {at:?}: {e:?}"));
}

fn base_then_upright(b: f64, upright: &BlendProfile) -> (Document, ObjectId) {
    let (mut doc, o) = boss();
    blend(&mut doc, o, base_point(), &chamfer(b));
    blend(&mut doc, o, upright_point(), upright);
    (doc, o)
}

/// The upright blend's section across the corner, millimeters, from the
/// wall at x = -10 round to the wall at y = -10: the profile's points.
fn section(upright: &BlendProfile) -> Vec<(f64, f64)> {
    match upright {
        BlendProfile::Chamfer { setback_a, .. } => {
            let d = setback_a / MM;
            vec![(-10.0, -10.0 + d), (-10.0 + d, -10.0)]
        }
        BlendProfile::Round { radius, segments } => {
            let r = radius / MM;
            (0..=*segments)
                .map(|i| {
                    let a = std::f64::consts::FRAC_PI_2 * f64::from(i) / f64::from(*segments);
                    (-10.0 + r - r * trig::cos(a), -10.0 + r - r * trig::sin(a))
                })
                .collect()
        }
        other => panic!("no section for {other:?}"),
    }
}

/// The volume with both blends, mm^3: the boss, what the base chamfer
/// fills, less the corner taken off above the chamfer's plane (the corner's
/// area times its height above the plane at its centroid).
fn expected_volume(b: f64, upright: &BlendProfile) -> f64 {
    let mut ring = vec![(-10.0, -10.0)];
    ring.extend(section(upright));
    let (mut area, mut cx) = (0.0, 0.0);
    for i in 1..ring.len() - 1 {
        let (o, p, q) = (ring[0], ring[i], ring[i + 1]);
        let a = ((p.0 - o.0) * (q.1 - o.1) - (p.1 - o.1) * (q.0 - o.0)).abs() / 2.0;
        area += a;
        cx += a * (o.0 + p.0 + q.0) / 3.0;
    }
    cx /= area;
    let boss = 60.0 * 60.0 * 4.0 + 20.0 * 20.0 * 5.0;
    boss + b * b / 2.0 * 20.0 - area * (9.0 - (cx + 14.0 + b))
}

fn chamfer_face(obj: &Object) -> FaceId {
    let n = Vec3::new(-1.0, 0.0, 1.0).normalized().unwrap();
    face_with_normal(obj, n)
}

fn sizes(doc: &Document, o: ObjectId) -> Vec<(i64, BlendId)> {
    let feats = doc.blend_features(o).unwrap();
    assert!(feats.iter().all(|f| f.intact), "{feats:?}");
    let mut out: Vec<(i64, BlendId)> = feats
        .iter()
        .map(|f| ((f.size.expect("a size") * 1e6).round() as i64, f.id))
        .collect();
    out.sort_by_key(|x| x.0);
    out
}

fn ends_on_the_chamfers_plane(b: f64, upright: BlendProfile) {
    let (doc, o) = base_then_upright(b, &upright);
    let obj = doc.object(o).unwrap();
    assert_valid_solid(obj);
    let (got, want) = (signed_volume(obj) * 1e9, expected_volume(b, &upright));
    assert!((got - want).abs() < 1e-6, "{got} mm^3, wants {want}");

    let on_plane: Vec<Point3> = section(&upright)
        .into_iter()
        .map(|(x, y)| mm(x, y, x + 14.0 + b))
        .collect();
    let mut want = vec![
        mm(-10.0 - b, -10.0, 4.0),
        mm(-10.0 - b, 10.0, 4.0),
        mm(-10.0, 10.0, 4.0 + b),
    ];
    want.extend(on_plane);
    let ring: Vec<Point3> = obj
        .loop_positions(obj.faces()[chamfer_face(obj)].outer_loop)
        .collect();
    assert_eq!(ring.len(), want.len(), "the chamfer face: {ring:?}");
    for p in want {
        assert!(
            ring.iter().any(|q| q.approx_eq(p, 1e-9)),
            "the chamfer face misses {p:?}: {ring:?}"
        );
    }
    assert!(
        !obj.vertices()
            .values()
            .any(|v| v.position.approx_eq(mm(-10.0, -10.0, 4.0 + b), 1e-9)),
        "the old corner is left"
    );
    assert_eq!(sizes(&doc, o).len(), 2);
}

fn undo_and_redo(b: f64, upright: BlendProfile) {
    let (mut doc, o) = boss();
    blend(&mut doc, o, base_point(), &chamfer(b));
    let before = doc.state_hash();
    blend(&mut doc, o, upright_point(), &upright);
    let after = doc.state_hash();
    doc.undo().unwrap();
    assert_eq!(doc.state_hash(), before, "undo");
    doc.redo().unwrap();
    assert_eq!(doc.state_hash(), after, "redo");
}

/// Removing the upright blend (`size` its micrometers) leaves the base
/// chamfer as it was alone.
fn removing_the_upright(b: f64, upright: BlendProfile) {
    let (mut doc, o) = base_then_upright(b, &upright);
    let size = (upright.size().unwrap() * 1e6).round() as i64;
    let id = sizes(&doc, o)
        .into_iter()
        .find(|x| x.0 == size)
        .expect("the upright blend")
        .1;
    doc.remove_blend(o, id).unwrap();
    let (mut alone, a) = boss();
    blend(&mut alone, a, base_point(), &chamfer(b));
    assert!(kernel::same_geometry_for_test(
        doc.object(o).unwrap(),
        alone.object(a).unwrap(),
        1e-9
    ));
}

#[test]
fn reference_the_base_chamfer_alone_builds_and_the_volume_formula_starts_there() {
    let (mut doc, o) = boss();
    blend(&mut doc, o, base_point(), &chamfer(1.0));
    let got = signed_volume(doc.object(o).unwrap()) * 1e9;
    assert!((got - 16410.0).abs() < 1e-6, "{got}");
    let want = expected_volume(1.0, &chamfer(1.0));
    assert!((want - (16410.0 - 11.0 / 6.0)).abs() < 1e-9, "{want}");
}

#[test]
fn a_one_millimeter_upright_chamfer_ends_on_a_one_millimeter_base_chamfer() {
    ends_on_the_chamfers_plane(1.0, chamfer(1.0));
}

#[test]
fn a_half_millimeter_upright_chamfer_ends_on_a_one_millimeter_base_chamfer() {
    ends_on_the_chamfers_plane(1.0, chamfer(0.5));
}

#[test]
fn a_half_millimeter_upright_chamfer_ends_on_a_half_millimeter_base_chamfer() {
    ends_on_the_chamfers_plane(0.5, chamfer(0.5));
}

#[test]
fn a_one_millimeter_upright_chamfer_ends_on_a_two_millimeter_base_chamfer() {
    ends_on_the_chamfers_plane(2.0, chamfer(1.0));
}

#[test]
fn a_half_millimeter_upright_round_ends_on_a_one_millimeter_base_chamfer() {
    ends_on_the_chamfers_plane(1.0, round(0.5));
}

#[test]
fn undo_and_redo_walk_an_upright_chamfer_over_a_base_chamfers_end() {
    undo_and_redo(1.0, chamfer(0.5));
}

#[test]
fn removing_an_upright_chamfer_leaves_the_base_chamfer_as_alone() {
    removing_the_upright(1.0, chamfer(0.5));
}

/// Removing the base chamfer leaves the upright chamfer running down to
/// the plate, as made alone.
#[test]
fn removing_the_base_chamfer_leaves_the_upright_chamfer_as_alone() {
    let (mut doc, o) = base_then_upright(1.0, &chamfer(0.5));
    let id = sizes(&doc, o)[1].1;
    doc.remove_blend(o, id).unwrap();
    let (mut alone, a) = boss();
    blend(&mut alone, a, mm(-10.0, -10.0, 6.5), &chamfer(0.5));
    assert!(kernel::same_geometry_for_test(
        doc.object(o).unwrap(),
        alone.object(a).unwrap(),
        1e-9
    ));
}
