//! A box corner with two 1 mm rounds and a 0.5 mm round: the 100 x 60 x 40
//! mm box, the top front edge (along x) at 0.5 mm, and the top edge along y
//! and the upright edge under the same corner at 1 mm.
//!
//! The two orders must give one solid: the two 1 mm edges together and then
//! the 0.5 mm one, and the 0.5 mm one first and then the other two together.
//! Away from the corner each round stands as it would alone.
//!
//! Lengths are meters.

use crate::common;

use common::curves::*;
use kernel::{
    BlendProfile, BlendSpec, CornerStyle, Document, EdgeId, Object, ObjectId, Plane, Point3, Vec3,
};

const MM: f64 = 1e-3;
const SEGMENTS: u32 = 6;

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
    obj.edges()
        .keys()
        .find(|&e| {
            let (p, q) = obj.edge_endpoints(e).unwrap();
            let d = q - p;
            let t = (at - p).dot(d) / d.dot(d);
            obj.edge_convexity(e).is_some()
                && (0.0..=1.0).contains(&t)
                && (p + d * t).approx_eq(at, 1e-9)
        })
        .unwrap_or_else(|| panic!("no sharp edge through {at:?}"))
}

fn spec(edges: Vec<EdgeId>, radius: f64) -> BlendSpec {
    BlendSpec {
        pick: None,
        edges,
        profile: BlendProfile::Round {
            radius,
            segments: SEGMENTS,
        },
        primary: None,
        corners: CornerStyle::Default,
        stops: None,
        handles: Vec::new(),
    }
}

/// Clicks each of `at` and rounds what the clicks take at `radius` in one
/// command: for each, the longest chain offered that reaches the radius.
fn click(doc: &mut Document, o: ObjectId, at: &[Click], radius: f64) {
    let obj = doc.object(o).unwrap();
    let mut edges: Vec<EdgeId> = Vec::new();
    for &c in at {
        let offered = obj.pick_candidates(edge_through(obj, c), true, &spec(Vec::new(), radius));
        let chosen = offered
            .iter()
            .find(|c| c.max.is_none_or(|m| m >= radius))
            .or_else(|| offered.last())
            .expect("a candidate");
        edges.extend(
            chosen
                .edges
                .iter()
                .filter(|e| !edges.contains(e))
                .copied()
                .collect::<Vec<_>>(),
        );
    }
    doc.blend_edges(o, &spec(edges, radius))
        .unwrap_or_else(|e| panic!("{radius} at {at:?}: {e:?}"));
}

/// Every rail of a round of `radius` (millimeters) runs straight past the
/// middle of its edge: `point(a, b, along)` places the rail whose distances
/// in from the edge's two faces are `a` and `b`, at `along` the edge.
fn assert_as_alone(
    obj: &Object,
    radius: f64,
    middle: f64,
    point: impl Fn(f64, f64, f64) -> Point3,
    what: &str,
) {
    for k in 0..=SEGMENTS {
        let t = std::f64::consts::FRAC_PI_2 * f64::from(k) / f64::from(SEGMENTS);
        let (a, b) = (radius * (1.0 - libm::cos(t)), radius * (1.0 - libm::sin(t)));
        let at = point(a, b, middle);
        let runs = obj.edges().keys().any(|e| {
            let (p, q) = obj.edge_endpoints(e).unwrap();
            let d = q - p;
            let s = (at - p).dot(d) / d.dot(d);
            (0.0..=1.0).contains(&s) && (p + d * s).approx_eq(at, 1e-8)
        });
        assert!(runs, "{what}: no rail {k} of {radius} mm through {at:?}");
    }
}

#[test]
#[ignore = "needs a new corner construction"]
fn one_millimeter_rounds_beside_a_half_millimeter_round_build_in_both_orders() {
    let (mut pair_first, a) = drawn_box();
    click(&mut pair_first, a, &[ALONG_Y, UPRIGHT], 1.0 * MM);
    click(&mut pair_first, a, &[ALONG_X], 0.5 * MM);
    let (mut small_first, b) = drawn_box();
    click(&mut small_first, b, &[ALONG_X], 0.5 * MM);
    click(&mut small_first, b, &[ALONG_Y, UPRIGHT], 1.0 * MM);

    let one = pair_first.object(a).unwrap();
    let other = small_first.object(b).unwrap();
    assert_valid_solid(one);
    assert_valid_solid(other);
    assert!((signed_volume(one) - signed_volume(other)).abs() < 1e-15);
    assert!(kernel::same_geometry_for_test(one, other, 1e-9));
    for (obj, order) in [(one, "the pair first"), (other, "the 0.5 mm first")] {
        assert_as_alone(
            obj,
            1.0,
            30.0,
            |x, z, y| mm(x, y, 40.0 - z),
            &format!("{order}, along y"),
        );
        assert_as_alone(obj, 1.0, 20.0, mm, &format!("{order}, upright"));
        assert_as_alone(
            obj,
            0.5,
            50.0,
            |y, z, x| mm(x, y, 40.0 - z),
            &format!("{order}, along x"),
        );
    }
}
