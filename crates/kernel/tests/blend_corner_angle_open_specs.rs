//! Executable specs for an upright blend that sits above a base blend, where
//! the corner between the two walls is not a right angle.
//!
//! Each spec states a build that should succeed and is ignored while the
//! refusal stands. Run them with `--ignored` to see the refusals.
//!
//! Lengths are meters unless named in millimeters.

use crate::common;

use common::curves::*;
use kernel::{
    BlendProfile, BlendSpec, BooleanOp, CornerStyle, Document, EdgeId, Object, ObjectId, Plane,
    Point3, Vec3,
};

const MM: f64 = 1e-3;
const SEGMENTS: u32 = 6;

const HEXAGON: [(f64, f64); 6] = [
    (-10.0, -10.0),
    (10.0, -10.0),
    (16.0, 0.0),
    (10.0, 10.0),
    (-10.0, 10.0),
    (-16.0, 0.0),
];

const TRIANGLE: [(f64, f64); 3] = [(-10.0, -10.0), (10.0, -10.0), (0.0, 7.32)];

fn mm(x: f64, y: f64, z: f64) -> Point3 {
    p3(x * MM, y * MM, z * MM)
}

/// A prism over the polygon `pts` (millimeters), from height `z` up `h`.
fn prism(doc: &mut Document, pts: &[(f64, f64)], z: f64, h: f64) -> ObjectId {
    let s = doc
        .add_sketch(Plane::from_point_normal(mm(0.0, 0.0, z), Vec3::new(0.0, 0.0, 1.0)).unwrap());
    doc.begin_sketch_gesture(s).unwrap();
    {
        let sk = doc.sketch_mut(s).unwrap();
        for i in 0..pts.len() {
            let (a, b) = (pts[i], pts[(i + 1) % pts.len()]);
            sk.add_segment(mm(a.0, a.1, z), mm(b.0, b.1, z)).unwrap();
        }
    }
    doc.end_sketch_gesture(s).unwrap();
    let region = doc.extrudable_regions(s).unwrap()[0];
    doc.extrude_region(s, region, h * MM).unwrap().0
}

/// A square plate of half-size `half` and thickness `t`, with a boss over
/// `pts` standing from `z` up `h` on its middle.
fn plate_with_boss(half: f64, t: f64, pts: &[(f64, f64)], z: f64, h: f64) -> (Document, ObjectId) {
    let mut doc = Document::new();
    let plate = prism(
        &mut doc,
        &[(-half, -half), (half, -half), (half, half), (-half, half)],
        0.0,
        t,
    );
    let stem = prism(&mut doc, pts, z, h);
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

fn blend(doc: &mut Document, o: ObjectId, at: Point3, profile: &BlendProfile, propagate: bool) {
    let obj = doc.object(o).unwrap();
    let spec = BlendSpec {
        pick: None,
        edges: obj.picked_edge(edge_through(obj, at), propagate),
        profile: profile.clone(),
        primary: None,
        corners: CornerStyle::Default,
        stops: None,
        handles: Vec::new(),
    };
    doc.blend_edges(o, &spec)
        .unwrap_or_else(|e| panic!("{profile:?} at {at:?}: {e:?}"));
}

fn assert_builds(doc: &Document, o: ObjectId, blends: usize) {
    assert_valid_solid(doc.object(o).unwrap());
    let feats = doc.blend_features(o).unwrap();
    assert_eq!(feats.len(), blends, "{feats:?}");
    assert!(feats.iter().all(|f| f.intact), "{feats:?}");
}

#[test]
#[ignore = "open defect: a round or chamfer on an upright edge above a chamfered base edge is refused where the two walls meet at more than 90 degrees"]
fn a_round_on_the_upright_above_a_chamfered_base_builds_at_an_obtuse_corner() {
    let (mut doc, o) = plate_with_boss(40.0, 4.0, &HEXAGON, 2.0, 12.0);
    blend(&mut doc, o, mm(0.0, -10.0, 4.0), &chamfer(1.0), true);
    blend(&mut doc, o, mm(10.0, -10.0, 9.0), &round(1.0), true);
    assert_builds(&doc, o, 2);
}

#[test]
#[ignore = "open defect: a round or chamfer on an upright edge above a rounded base edge builds only where the walls are vertical and meet square; at any other corner it is refused"]
fn an_upright_round_above_a_rounded_base_builds_at_a_sixty_degree_corner() {
    let (mut doc, o) = plate_with_boss(30.0, 4.0, &TRIANGLE, 2.0, 12.0);
    blend(&mut doc, o, mm(0.0, -10.0, 4.0), &round(1.0), false);
    blend(&mut doc, o, mm(-10.0, -10.0, 9.0), &round(1.0), true);
    assert_builds(&doc, o, 2);
}
