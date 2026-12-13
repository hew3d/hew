//! An upright edge picked exactly beside a base round (D5, D6 of the
//! picked-edges design): on a 20 mm square boss whose base edge carries a
//! 1 mm round, a 0.5 mm round on the upright edge at the end of that round,
//! both picked exactly, must leave the base round on its own cylinder.
//!
//! Without a pick the upright round rides down the base round's end arc
//! and every face of the base round stays on its rolling-ball arc. With an
//! exact pick the new blend's group is built in form 1 inside the corner
//! re-solve, its edge is held from propagating onto that end arc, and the
//! planner ends the chain where the arc carries it on: the base round's top
//! facet is stretched up the boss corner to about z = 8.8 mm and cuts the
//! upright round off on a slant. The checker of the single-edge table reads
//! that solid as wrong.
//!
//! Lengths are meters unless named in millimeters.

use crate::common;

use common::curves::*;
use kernel::{
    BlendId, BlendPick, BlendProfile, BlendSpec, BooleanOp, CornerStyle, Document, EdgeId, Object,
    ObjectId, Plane, Point3, Vec3,
};

const MM: f64 = 1e-3;
const SEGMENTS: u32 = 6;

fn mm(x: f64, y: f64, z: f64) -> Point3 {
    p3(x * MM, y * MM, z * MM)
}

fn draw_prism(doc: &mut Document, outline: &[(f64, f64)], z: f64, h: f64) -> ObjectId {
    let s = doc
        .add_sketch(Plane::from_point_normal(mm(0.0, 0.0, z), Vec3::new(0.0, 0.0, 1.0)).unwrap());
    doc.begin_sketch_gesture(s).unwrap();
    {
        let sk = doc.sketch_mut(s).unwrap();
        for i in 0..outline.len() {
            let (a, b) = (outline[i], outline[(i + 1) % outline.len()]);
            sk.add_segment(mm(a.0, a.1, z), mm(b.0, b.1, z)).unwrap();
        }
    }
    doc.end_sketch_gesture(s).unwrap();
    let region = doc.extrudable_regions(s).unwrap()[0];
    doc.extrude_region(s, region, h * MM).unwrap().0
}

/// A 60 mm square plate 4 mm thick with a 20 mm square boss standing to
/// z = 9 mm.
fn square_boss() -> (Document, ObjectId) {
    let mut doc = Document::new();
    let plate = draw_prism(
        &mut doc,
        &[(-30.0, -30.0), (30.0, -30.0), (30.0, 30.0), (-30.0, 30.0)],
        0.0,
        4.0,
    );
    let stem = draw_prism(
        &mut doc,
        &[(-10.0, -10.0), (10.0, -10.0), (10.0, 10.0), (-10.0, 10.0)],
        2.0,
        7.0,
    );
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

/// A round of `r` mm on the edge through `at`, picked exactly or with no
/// pick.
fn round_on(doc: &mut Document, o: ObjectId, at: Point3, r: f64, exact: bool) {
    let e = edge_through(doc.object(o).unwrap(), at);
    let spec = BlendSpec {
        pick: exact.then(|| BlendPick {
            follow: Vec::new(),
            exact: vec![e],
        }),
        edges: vec![e],
        profile: BlendProfile::Round {
            radius: r * MM,
            segments: SEGMENTS,
        },
        primary: None,
        corners: CornerStyle::Default,
        stops: None,
        handles: Vec::new(),
    };
    doc.blend_edges(o, &spec)
        .unwrap_or_else(|e| panic!("the {r} mm round at {at:?} builds: {e:?}"));
}

/// Every vertex of a face of blend `id`, in millimeters.
fn blend_vertices(obj: &Object, id: BlendId) -> Vec<Point3> {
    let mut out: Vec<Point3> = Vec::new();
    for e in obj.edges().keys() {
        let Some((f, g)) = obj.edge_faces_for_test(e) else {
            continue;
        };
        if ![f, g]
            .iter()
            .any(|&x| obj.faces()[x].blend.is_some_and(|t| t.id == id))
        {
            continue;
        }
        let (p, q) = obj.edge_endpoints(e).unwrap();
        for v in [p, q] {
            let v = p3(v.x / MM, v.y / MM, v.z / MM);
            if !out.iter().any(|w| w.approx_eq(v, 1e-6)) {
                out.push(v);
            }
        }
    }
    out
}

/// The blend of a face along the edge through `at`.
fn blend_at(obj: &Object, at: Point3) -> BlendId {
    obj.edges()
        .keys()
        .filter_map(|e| {
            let (p, q) = obj.edge_endpoints(e).unwrap();
            let d = q - p;
            let t = (at - p).dot(d) / d.dot(d);
            if !((0.0..=1.0).contains(&t) && (p + d * t).approx_eq(at, 1e-9)) {
                return None;
            }
            let (f, g) = obj.edge_faces_for_test(e)?;
            obj.faces()[f].blend.or(obj.faces()[g].blend).map(|t| t.id)
        })
        .next()
        .unwrap_or_else(|| panic!("a blend face at {at:?}"))
}

/// The base edge of the wall y = -10 rounded 1 mm, then the upright edge at
/// (10, -10) rounded 0.5 mm; each picked as `exact` says. Every vertex of
/// the base round lies on its arc about the axis y = -11 mm, z = 5 mm,
/// between the facet chord's depth and the radius.
fn base_round_stays_on_its_arc(exact: bool) {
    let (mut doc, o) = square_boss();
    round_on(&mut doc, o, mm(0.0, -10.0, 4.0), 1.0, exact);
    round_on(&mut doc, o, mm(10.0, -10.0, 6.5), 0.5, exact);
    let obj = doc.object(o).unwrap();
    obj.validate().expect("a valid solid");
    // The plate-side rail of the base round at the middle of its edge.
    let base = blend_at(obj, mm(0.0, -11.0, 4.0));
    let chord = libm::cos(std::f64::consts::FRAC_PI_4 / f64::from(SEGMENTS));
    let off: Vec<Point3> = blend_vertices(obj, base)
        .into_iter()
        .filter(|v| {
            let d = ((v.y + 11.0).powi(2) + (v.z - 5.0).powi(2)).sqrt();
            !(chord - 1e-6..=1.0 + 1e-6).contains(&d)
        })
        .collect();
    assert!(
        off.is_empty(),
        "vertices of the base round off its 1 mm arc (mm): {off:?}"
    );
}

/// The control: with no pick (as before the API sent picks) the base round
/// stays on its arc.
#[test]
fn without_a_pick_the_base_round_stays_on_its_arc() {
    base_round_stays_on_its_arc(false);
}

/// Fails at the picked-edges commit that makes the API send picks: the base
/// round's top facet runs up the boss corner.
#[test]
fn an_exact_upright_round_beside_a_base_round_leaves_the_base_round_on_its_arc() {
    base_round_stays_on_its_arc(true);
}
