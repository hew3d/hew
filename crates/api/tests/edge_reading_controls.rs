//! Controls for the two readings the checker makes of a convex round at a
//! seam: a rail riding a seam that is concave on the solid, and a bridge
//! across a seam that is convex on it. Each one is paired with a solid, or
//! a question put to the checker, that must still read wrong.
//!
//! The blend commands are Preview features, so the whole file is compiled
//! into a preview build only.
#![cfg(hew_preview)]

use kernel::topo::{BlendId, BlendKind, BlendRole, BlendTag, Object};
use kernel::{Plane, Point3, Vec3};
use serde_json::json;
use std::sync::OnceLock;

mod common;
use common::edge_reading::{
    EdgeReads, check_edge_classes, corner_ball, edge_problem, edge_problems, expected_reading,
    interior_turn, point, rides_a_seam, within_face, within_seam,
};
use common::*;

// ------------------------------------------------------- the corner ball

/// A point given in millimeters.
fn mm(x: f64, y: f64, z: f64) -> Point3 {
    Point3::new(x * 1e-3, y * 1e-3, z * 1e-3)
}

fn plane(through: Point3, normal: [f64; 3]) -> Plane {
    Plane::from_point_normal(through, Vec3::new(normal[0], normal[1], normal[2])).expect("a plane")
}

fn close(got: Point3, want: Point3, what: &str) {
    assert!(
        (got - want).length() <= 1e-12,
        "{what}: {got:?}, not {want:?}"
    );
}

#[test]
fn a_square_valleys_corner_ball_is_the_one_worked_by_hand() {
    // The solid is x <= 10, y <= 20, z <= 5 (mm); the walls are x = 10 and
    // y = 20, the third face the top z = 5. A ball of 2 mm inside all three
    // and touching each has its center 2 mm in from each: (8, 18, 3). It
    // touches each plane straight out from there. The walls' seam is the
    // upright line x = 10, y = 20, whose point nearest the center is
    // (10, 20, 3), sqrt(2^2 + 2^2) = 2 sqrt 2 away: the fill is
    // 2 sqrt 2 / 2 - 1 = sqrt 2 - 1 = 0.414, past the bound of 0.165.
    let corner = mm(10.0, 20.0, 5.0);
    let ball = corner_ball(
        [
            plane(corner, [1.0, 0.0, 0.0]),
            plane(corner, [0.0, 1.0, 0.0]),
            plane(corner, [0.0, 0.0, 1.0]),
        ],
        0.002,
    )
    .expect("three planes that meet in a point");
    close(ball.center, mm(8.0, 18.0, 3.0), "center");
    close(ball.contacts[0], mm(10.0, 18.0, 3.0), "contact on wall A");
    close(ball.contacts[1], mm(8.0, 20.0, 3.0), "contact on wall B");
    close(ball.contacts[2], mm(8.0, 18.0, 5.0), "contact on the top");
    close(ball.seam_point, mm(10.0, 20.0, 3.0), "seam point");
    let fill = std::f64::consts::SQRT_2 - 1.0;
    assert!((ball.fill - fill).abs() <= 1e-9, "fill {}", ball.fill);
    assert!(ball.fill > 0.165);
}

#[test]
fn a_shallow_valleys_fill_is_the_one_worked_by_hand_and_under_the_bound() {
    // Walls with outward normals (1, 0, 0) and (0.6, 0.8, 0) through the
    // upright line x = 10, y = 20, under the top z = 5 (mm); a 2 mm ball.
    // Its center (10 + a, 20 + b, 5 - 2) is 2 mm inside each wall: a = -2,
    // and 0.6 a + 0.8 b = -2 gives b = -1, so (8, 19, 3). Each contact is
    // 2 mm along the plane's normal: (10, 19, 3), (9.2, 20.6, 3) and
    // (8, 19, 5). The seam's nearest point is (10, 20, 3), sqrt(2^2 + 1^2)
    // = sqrt 5 away: the fill is sqrt 5 / 2 - 1 = 0.118.
    let corner = mm(10.0, 20.0, 5.0);
    let ball = corner_ball(
        [
            plane(corner, [1.0, 0.0, 0.0]),
            plane(corner, [0.6, 0.8, 0.0]),
            plane(corner, [0.0, 0.0, 1.0]),
        ],
        0.002,
    )
    .expect("three planes that meet in a point");
    close(ball.center, mm(8.0, 19.0, 3.0), "center");
    close(ball.contacts[0], mm(10.0, 19.0, 3.0), "contact on wall A");
    close(ball.contacts[1], mm(9.2, 20.6, 3.0), "contact on wall B");
    close(ball.contacts[2], mm(8.0, 19.0, 5.0), "contact on the top");
    close(ball.seam_point, mm(10.0, 20.0, 3.0), "seam point");
    let fill = 5.0_f64.sqrt() / 2.0 - 1.0;
    assert!((ball.fill - fill).abs() <= 1e-9, "fill {}", ball.fill);
    assert!(ball.fill < 0.165);
}

#[test]
fn three_planes_that_do_not_meet_in_a_point_have_no_corner_ball() {
    let o = mm(0.0, 0.0, 0.0);
    // All three normals level: the planes' lines of meeting are upright and
    // parallel.
    let level = [
        plane(o, [1.0, 0.0, 0.0]),
        plane(o, [0.0, 1.0, 0.0]),
        plane(mm(1.0, 1.0, 0.0), [0.6, 0.8, 0.0]),
    ];
    assert!(corner_ball(level, 0.002).is_none());
    // Two parallel walls: no seam at all.
    let parallel = [
        plane(o, [1.0, 0.0, 0.0]),
        plane(mm(10.0, 0.0, 0.0), [1.0, 0.0, 0.0]),
        plane(o, [0.0, 0.0, 1.0]),
    ];
    assert!(corner_ball(parallel, 0.002).is_none());
}

// ------------------------------------------------- the plinth's top rim

/// How far a control moves a vertex, in millimeters (10 micrometers).
const MOVE: f64 = 0.01;
/// The smaller move of the `V T2` wall contact, in millimeters.
const SMALL_MOVE: f64 = 0.005;
/// The smaller move of a bridge's seam point, in millimeters.
const SMALL_SEAM_MOVE: f64 = 0.003;
/// How the two messages a control expects begin.
const NEITHER: &str = "strip facet neither";
const TURNS: &str = "a strip facet that turns";
/// The moves of the third corner of each bridge's facet at 0.5 mm, along
/// the facet's normal (mm), in the bridges' order.
const THIRD_CORNER_AT_0_5: [&[f64]; 2] = [
    &[-0.02, -0.01, 0.01, -0.05, 0.02, 0.05, 0.1],
    &[-0.05, -0.02, -0.01, 0.01, 0.02, 0.05],
];

/// Corners of the solid before the round (mm): the lifted vertex `V`, the
/// two on the top rim whose seams from `V` are convex (`T1`, `T2`), and the
/// foot `S` of the concave seam from `T2`.
const V: [f64; 3] = [14.167648, 14.167648, 4.0039];
const T1: [f64; 3] = [11.566101, 15.073236, 5.4];
const T2: [f64; 3] = [13.427486, 13.427486, 5.4];
const S: [f64; 3] = [14.218934, 13.040718, 4.0];

/// The rails of the rim rounded at one radius (mm).
struct Size {
    /// The radius the rim is rounded at, in meters.
    radius: f64,
    /// A rail riding the seam `T2 S` (Class A): the end on the wall facet
    /// `V T2 S` alone, then the other.
    ride: [[f64; 3]; 2],
    /// The two bridge rails (Class B), across the seam `V T1` and across
    /// `V T2`: each from its contact on a wall facet to the seam point.
    bridges: [[[f64; 3]; 2]; 2],
}

/// The tops of the seams from `V` the bridges cross, in the bridges' order.
const TOPS: [[f64; 3]; 2] = [T1, T2];

const AT_0_2: Size = Size {
    radius: 0.0002,
    ride: [
        [13.493672, 13.395142, 5.282923],
        [13.503629, 13.390276, 5.265310],
    ],
    bridges: [
        [
            [11.759503, 15.019097, 5.245547],
            [11.775541, 15.000331, 5.287606],
        ],
        [
            [13.416795, 13.517020, 5.319831],
            [13.468880, 13.468880, 5.321922],
        ],
    ],
};

const AT_0_5: Size = Size {
    radius: 0.0005,
    ride: [
        [13.607916, 13.339313, 5.080836],
        [13.634132, 13.326501, 5.034462],
    ],
    bridges: [
        [
            [12.049607, 14.937889, 5.013868],
            [12.089701, 14.890973, 5.119014],
        ],
        [
            [13.400760, 13.651320, 5.199578],
            [13.530971, 13.530971, 5.204806],
        ],
    ],
};

const AT_1: Size = Size {
    radius: 0.001,
    ride: [
        [13.749868, 13.269943, 4.829736],
        [13.798682, 13.246088, 4.743388],
    ],
    bridges: [
        [
            [12.533113, 14.802543, 4.627736],
            [12.613301, 14.708710, 4.838028],
        ],
        [
            [13.374033, 13.875155, 4.999155],
            [13.634456, 13.634456, 5.009612],
        ],
    ],
};

struct Rim {
    size: &'static Size,
    before: Object,
    after: Object,
}

/// [`build_rim`] of `size`, built once and shared by every test at that size.
fn rim(size: &'static Size) -> &'static Rim {
    static BUILT: [OnceLock<Rim>; 3] = [const { OnceLock::new() }; 3];
    let at = [&AT_0_2, &AT_0_5, &AT_1]
        .iter()
        .position(|s| s.radius == size.radius)
        .expect("a size of this file");
    BUILT[at].get_or_init(|| build_rim(size))
}

/// The plinth's whole top rim rounded at `size`'s radius, picked at one edge.
fn build_rim(size: &'static Size) -> Rim {
    let text = std::fs::read_to_string(corpus_dir().join("faceted-plinth-seam.json")).unwrap();
    let model: Model = serde_json::from_str(&text).unwrap();
    let mut s = Session::build(&model, "faceted-plinth-seam");
    let id = s
        .object(s.labels["joined"]["result"].as_str().unwrap())
        .expect("the plinth on its plate");
    let before = s.doc.object(id).unwrap().clone();
    let entity = kernel::EntityRef::Object(id);
    let public = api::ids::public_id(&entity, s.doc.sid_of(&entity).expect("a stable id"));
    let params = json!({
        "edges": [{
            "object": public,
            "from": [-0.0189957, 0.0, 0.0054],
            "to": [-0.0188493, 0.0024816, 0.0054],
        }],
        "radius": size.radius,
    });
    match s.call("hew.solid.fillet", params) {
        Called::Ok(_) => {}
        Called::Refused(code, detail) => panic!("refused {code} {detail}"),
        Called::Broken(why) => panic!("{why}"),
    }
    let after = s.doc.object(id).expect("the rounded object").clone();
    Rim {
        size,
        before,
        after,
    }
}

/// The vertex of `obj` at `at` (mm, written to a nanometer), in mm as it is.
fn vertex(obj: &Object, at: [f64; 3]) -> [f64; 3] {
    let want = mm(at[0], at[1], at[2]);
    let found: Vec<Point3> = obj
        .vertices()
        .values()
        .map(|v| v.position)
        .filter(|&p| (p - want).length() < 5e-9)
        .collect();
    assert_eq!(found.len(), 1, "one vertex at {at:?}");
    [found[0].x * 1e3, found[0].y * 1e3, found[0].z * 1e3]
}

/// The edge of `obj` between the vertices at `ends` (mm).
fn edge(obj: &Object, ends: [[f64; 3]; 2]) -> kernel::ids::EdgeId {
    let [a, b] = ends.map(|p| mm(p[0], p[1], p[2]));
    obj.edges()
        .keys()
        .find(|&e| {
            let (p, q) = obj.edge_endpoints(e).expect("a live edge");
            ((p - a).length() < 5e-9 && (q - b).length() < 5e-9)
                || ((p - b).length() < 5e-9 && (q - a).length() < 5e-9)
        })
        .unwrap_or_else(|| panic!("an edge {ends:?}"))
}

/// Whether `x` (mm) lies on the line from `a` to `b` (mm), to `slack` meters.
fn on_line(x: [f64; 3], a: [f64; 3], b: [f64; 3], slack: f64) -> bool {
    let [x, a, b] = [x, a, b].map(|p| mm(p[0], p[1], p[2]));
    let u = (b - a).normalized().expect("a line");
    let s = (x - a).dot(u);
    ((x - a) - u * s).length() <= slack && s >= 0.0 && s <= (b - a).length()
}

/// How far the second face of the edge from `a` to `b` of `obj` reaches in
/// front of the first face's plane (positive, a concave edge) or behind it
/// (negative, a convex one), and the two planes.
fn seam(obj: &Object, a: [f64; 3], b: [f64; 3]) -> (f64, [Plane; 2]) {
    let e = edge(obj, [a, b]);
    let (f, g) = obj.edge_faces_for_test(e).expect("two faces");
    let p = obj.faces()[f].plane;
    let far = obj
        .loop_positions(obj.faces()[g].outer_loop)
        .map(|x| p.signed_distance(x))
        .fold(0.0_f64, |m, d| if d.abs() > m.abs() { d } else { m });
    (far, [p, obj.faces()[g].plane])
}

/// Asserts that the edge of `obj` between `ends` reads wrong as a rail, and
/// that what is said of it names it.
fn reads_wrong(obj: &Object, ends: [[f64; 3]; 2], before: Option<&Object>, radius: Option<f64>) {
    assert_eq!(not_wrong(obj, ends, before, radius, NEITHER), None);
}

/// `None` where the edge of `obj` between `ends` reads wrong with a message
/// that names it and begins with `says`; otherwise what was said of it.
fn not_wrong(
    obj: &Object,
    ends: [[f64; 3]; 2],
    before: Option<&Object>,
    radius: Option<f64>,
    says: &str,
) -> Option<String> {
    let e = edge(obj, ends);
    let (p, q) = obj.edge_endpoints(e).expect("a live edge");
    let mid = p + (q - p) * 0.5;
    let named = format!("edge at {}: {says}", point(&json!([mid.x, mid.y, mid.z])));
    let why = edge_problem(obj, e, before, radius);
    if why.as_deref().is_some_and(|w| w.starts_with(&named)) {
        assert!(check_edge_classes(obj, before, radius).is_some());
        None
    } else {
        Some(format!("{ends:?}: {why:?}"))
    }
}

/// What is said of every edge of `obj` that reads wrong, in a steady order.
fn problems(obj: &Object, before: &Object, radius: f64) -> Vec<String> {
    let mut all = edge_problems(obj, Some(before), Some(radius));
    all.sort();
    all
}

/// The result with the vertex at `from` moved to `to`, a valid solid. The
/// same result rebuilt with nothing moved reads edge for edge as the result
/// does, so what a control finds is the move's doing.
fn moved(rim: &Rim, from: [f64; 3], to: [f64; 3]) -> Object {
    let same = rebuilt(&rim.after, from, from);
    let radius = rim.size.radius;
    assert_eq!(
        problems(&same, &rim.before, radius),
        problems(&rim.after, &rim.before, radius)
    );
    let wrong = rebuilt(&rim.after, from, to);
    wrong.validate().expect("a valid solid");
    wrong
}

/// The Class A rail is what it is said to be: both ends on the seam `T2 S`,
/// which is concave on the solid.
fn assert_a_ride(rim: &Rim) {
    let (far, _) = seam(&rim.before, T2, S);
    assert!(far > 1e-9, "T2 S is concave on the solid: {far}");
    for end in rim.size.ride {
        let end = vertex(&rim.after, end);
        assert!(on_line(end, T2, S, 1e-9), "{end:?} on T2 S");
    }
    edge(&rim.after, rim.size.ride);
}

/// The Class B rails are what they are said to be: the seam from `V` is
/// convex on the solid, the second end on it, the first off it on one of its
/// two facets.
fn assert_bridges(rim: &Rim) {
    for (ends, top) in rim.size.bridges.into_iter().zip(TOPS) {
        let (far, planes) = seam(&rim.before, V, top);
        assert!(far < -1e-9, "V {top:?} is convex on the solid: {far}");
        let [contact, point] = ends.map(|p| vertex(&rim.after, p));
        assert!(on_line(point, V, top, 1e-9), "{point:?} on V {top:?}");
        assert!(!on_line(contact, V, top, 1e-6), "{contact:?} off V {top:?}");
        let c = mm(contact[0], contact[1], contact[2]);
        assert!(
            planes.iter().any(|p| p.signed_distance(c).abs() <= 1e-9),
            "{contact:?} on a facet of V {top:?}"
        );
        edge(&rim.after, ends);
    }
}

fn reads_correct_on_every_edge(size: &'static Size) {
    let rim = rim(size);
    assert_a_ride(rim);
    assert_bridges(rim);
    assert_eq!(
        check_edge_classes(&rim.after, Some(&rim.before), Some(size.radius)),
        None
    );
}

fn ride_end_moved_off_its_seam(size: &'static Size) {
    let rim = rim(size);
    assert_a_ride(rim);
    // Perpendicular to the seam, in the face the rail edge lies in, toward
    // that face's inside (where `V` is), so every face stays flat.
    let from = vertex(&rim.after, size.ride[0]);
    let e = edge(&rim.after, size.ride);
    let (f, g) = rim.after.edge_faces_for_test(e).expect("two faces");
    let lies_in = [f, g]
        .into_iter()
        .find(|&f| rim.after.faces()[f].blend.is_none())
        .expect("a rail on a face of no blend");
    let n = rim.after.faces()[lies_in].plane.normal();
    let [a, b, v] = [T2, S, V].map(|x| mm(x[0], x[1], x[2]));
    let off = n.cross(b - a).normalized().expect("off the seam");
    let off = if off.dot(v - a) < 0.0 { -off } else { off };
    let to = [
        from[0] + off.x * MOVE,
        from[1] + off.y * MOVE,
        from[2] + off.z * MOVE,
    ];
    assert!(!on_line(to, T2, S, 1e-6));
    let wrong = moved(rim, from, to);
    let ends = [to, size.ride[1]];
    assert!(!rides_as_convex(rim, &wrong, ends), "{ends:?} rides a seam");
    if size.radius == AT_0_5.radius {
        reads_wrong(&wrong, ends, Some(&rim.before), Some(size.radius));
    } else {
        // At the other sizes the same move can leave the facet on its
        // rail's tangent, which is a right reading of the moved solid.
        let said = not_wrong(&wrong, ends, Some(&rim.before), Some(size.radius), NEITHER);
        let reads = expected_reading(&wrong, edge(&wrong, ends), Some(&rim.before));
        assert!(
            said.is_none() || reads == Ok(Some(EdgeReads::Tangent)),
            "{said:?}, {reads:?}"
        );
    }
}

/// Whether the rail of `obj` between `ends` rides a seam of the solid before
/// the round, taken as a convex one.
fn rides_as_convex(rim: &Rim, obj: &Object, ends: [[f64; 3]; 2]) -> bool {
    let e = edge(obj, ends);
    let (f, g) = obj.edge_faces_for_test(e).expect("two faces");
    let (strip, wall) = if obj.faces()[f].blend.is_some() {
        (f, g)
    } else {
        (g, f)
    };
    let n = obj.faces()[strip].plane.normal();
    let gap = obj
        .swept_rail_gap(strip, n, e, wall)
        .expect("a facet across the strip");
    let inner = interior_turn(obj, strip, gap.next).expect("an interior turn");
    let (p, q) = obj.edge_endpoints(e).expect("a live edge");
    rides_a_seam(&rim.before, [p, q], n, inner, true)
}

/// Moves each bridge's seam point `by` (mm) along its seam, and asserts
/// that the bridge then reads wrong with a message beginning as `says` does,
/// in the bridges' order.
fn seam_points_moved(size: &'static Size, by: f64, says: [&str; 2]) {
    let rim = rim(size);
    assert_bridges(rim);
    let mut missed = Vec::new();
    for ((ends, top), says) in size.bridges.into_iter().zip(TOPS).zip(says) {
        // Along the seam, toward its top, so both facets stay flat.
        let from = vertex(&rim.after, ends[1]);
        let [v, t] = [V, top].map(|x| mm(x[0], x[1], x[2]));
        let along = (t - v).normalized().expect("a seam");
        let to = [
            from[0] + along.x * by,
            from[1] + along.y * by,
            from[2] + along.z * by,
        ];
        assert!(on_line(to, V, top, 1e-9));
        let wrong = moved(rim, from, to);
        missed.extend(not_wrong(
            &wrong,
            [ends[0], to],
            Some(&rim.before),
            Some(size.radius),
            says,
        ));
    }
    assert!(missed.is_empty(), "{missed:#?}");
}

/// The third corner of the strip facet on the bridge rail `ends`, the one
/// that is neither of the rail's (mm), and that facet's normal.
fn third_corner(obj: &Object, ends: [[f64; 3]; 2]) -> ([f64; 3], Vec3) {
    let e = edge(obj, ends);
    let (f, g) = obj.edge_faces_for_test(e).expect("two faces");
    let strip = [f, g]
        .into_iter()
        .find(|&f| obj.faces()[f].blend.is_some())
        .expect("a strip facet");
    let (p, q) = obj.edge_endpoints(e).expect("a live edge");
    let third: Vec<Point3> = obj
        .loop_positions(obj.faces()[strip].outer_loop)
        .filter(|&x| (x - p).length() > 1e-12 && (x - q).length() > 1e-12)
        .collect();
    assert_eq!(third.len(), 1, "a triangle on {ends:?}");
    let c = third[0];
    (
        [c.x * 1e3, c.y * 1e3, c.z * 1e3],
        obj.faces()[strip].plane.normal(),
    )
}

/// Moves the third corner of each bridge's facet along the facet's normal by
/// each of `by` (mm), and asserts that the bridge's rail reads wrong.
fn third_corners_moved(size: &'static Size, by: [&[f64]; 2]) {
    let rim = rim(size);
    assert_bridges(rim);
    let mut missed = Vec::new();
    for (ends, steps) in size.bridges.into_iter().zip(by) {
        let (from, n) = third_corner(&rim.after, ends);
        for &step in steps {
            let to = [
                from[0] + n.x * step,
                from[1] + n.y * step,
                from[2] + n.z * step,
            ];
            let wrong = moved(rim, from, to);
            let said = not_wrong(&wrong, ends, Some(&rim.before), Some(size.radius), NEITHER);
            missed.extend(said.map(|w| format!("moved {step} mm, {w}")));
        }
    }
    assert!(missed.is_empty(), "{missed:#?}");
}

/// The direction (a unit vector) a wall contact at `at` (mm) can move in
/// with every face staying flat: in its wall plane, and in the plane of each
/// strip facet there that has more than three corners.
fn along_the_wall(obj: &Object, at: [f64; 3]) -> Vec3 {
    let p = mm(at[0], at[1], at[2]);
    let (mut walls, mut strips) = (Vec::new(), Vec::new());
    for face in obj.faces().values() {
        let corners: Vec<Point3> = obj.loop_positions(face.outer_loop).collect();
        if !corners.iter().any(|&c| (c - p).length() < 1e-12) {
            continue;
        }
        if face.blend.is_none() {
            walls.push(face.plane.normal());
        } else if corners.len() > 3 {
            strips.push(face.plane.normal());
        }
    }
    assert_eq!(walls.len(), 1, "one wall face at {at:?}");
    let first = *strips.first().expect("a strip facet with four corners");
    let along = walls[0].cross(first).normalized().expect("a direction");
    assert!(strips.iter().all(|n| n.dot(along).abs() <= 1e-9));
    along
}

/// Moves the wall contact of one bridge by `by` (mm), each way along its
/// wall, and asserts that the bridge then reads wrong.
fn contact_moved(rim: &Rim, ends: [[f64; 3]; 2], by: f64) {
    let from = vertex(&rim.after, ends[0]);
    let along = along_the_wall(&rim.after, from);
    for step in [by, -by] {
        let to = [
            from[0] + along.x * step,
            from[1] + along.y * step,
            from[2] + along.z * step,
        ];
        let wrong = moved(rim, from, to);
        reads_wrong(
            &wrong,
            [to, ends[1]],
            Some(&rim.before),
            Some(rim.size.radius),
        );
    }
}

fn wall_contact_moved(size: &'static Size) {
    let rim = rim(size);
    assert_bridges(rim);
    for ends in size.bridges {
        contact_moved(rim, ends, MOVE);
    }
}

fn second_wall_contact_moved_less(size: &'static Size) {
    let rim = rim(size);
    assert_bridges(rim);
    contact_moved(rim, size.bridges[1], SMALL_MOVE);
}

fn wrong_at_half_the_radius(size: &'static Size) {
    let rim = rim(size);
    assert_bridges(rim);
    for ends in size.bridges {
        reads_wrong(&rim.after, ends, Some(&rim.before), Some(0.5 * size.radius));
    }
}

fn wrong_with_no_radius(size: &'static Size) {
    let rim = rim(size);
    assert_bridges(rim);
    for ends in size.bridges {
        reads_wrong(&rim.after, ends, Some(&rim.before), None);
    }
}

fn wrong_with_no_solid_before(size: &'static Size) {
    let rim = rim(size);
    assert_a_ride(rim);
    assert_bridges(rim);
    reads_wrong(&rim.after, size.ride, None, Some(size.radius));
    for ends in size.bridges {
        reads_wrong(&rim.after, ends, None, Some(size.radius));
    }
}

/// The controls on the rim, each at every size.
macro_rules! at_size {
    ($name:ident, $size:expr, $moved_says:expr) => {
        mod $name {
            use super::*;

            #[test]
            fn the_plinths_rounded_top_rim_reads_correct_on_every_edge() {
                reads_correct_on_every_edge(&$size);
            }

            #[test]
            fn a_ride_rail_end_moved_off_its_seam_reads_wrong() {
                ride_end_moved_off_its_seam(&$size);
            }

            #[test]
            fn a_bridges_seam_point_moved_along_its_seam_reads_wrong() {
                seam_points_moved(&$size, MOVE, $moved_says);
            }

            #[test]
            fn a_bridges_seam_point_moved_less_far_reads_wrong() {
                seam_points_moved(&$size, SMALL_SEAM_MOVE, [NEITHER, NEITHER]);
            }

            #[test]
            fn a_bridge_facets_third_corner_moved_off_it_reads_wrong() {
                third_corners_moved(&$size, [&[-MOVE, MOVE], &[-MOVE, MOVE]]);
            }

            #[test]
            fn a_bridges_wall_contact_moved_in_its_wall_reads_wrong() {
                wall_contact_moved(&$size);
            }

            #[test]
            fn the_second_bridges_contact_moved_half_as_far_reads_wrong() {
                second_wall_contact_moved_less(&$size);
            }

            #[test]
            fn the_bridges_read_wrong_at_half_the_radius() {
                wrong_at_half_the_radius(&$size);
            }

            #[test]
            fn the_bridges_read_wrong_with_no_radius() {
                wrong_with_no_radius(&$size);
            }

            #[test]
            fn the_ride_and_the_bridges_read_wrong_with_no_solid_before() {
                wrong_with_no_solid_before(&$size);
            }
        }
    };
}

// At 0.2 mm the 10 um move of the `V T1` seam point turns the facet past the
// limit across the strip, which is said first.
at_size!(at_0_2mm, AT_0_2, [TURNS, NEITHER]);
at_size!(at_0_5mm, AT_0_5, [NEITHER, NEITHER]);
at_size!(at_1mm, AT_1, [NEITHER, NEITHER]);

#[test]
fn a_bridge_facets_third_corner_moved_near_or_far_reads_wrong_at_0_5mm() {
    third_corners_moved(&AT_0_5, THIRD_CORNER_AT_0_5);
}

// ------------------------------------------- the extent of a seam and a face

#[test]
fn a_point_is_within_a_seam_by_where_it_projects_on_it() {
    let (a, b) = (mm(0.0, 0.0, 0.0), mm(10.0, 0.0, 0.0));
    for x in [
        mm(0.0, 0.0, 0.0),
        mm(5.0, 0.0, 0.0),
        mm(10.0, 0.0, 0.0),
        // Off the line, between the ends.
        mm(5.0, 3.0, -2.0),
        // Past an end by less than the seam tolerance, 1e-9 m.
        mm(-5e-7, 0.0, 0.0),
        mm(10.000_000_5, 0.0, 0.0),
    ] {
        assert!(within_seam(a, b, x), "{x:?}");
        assert!(within_seam(b, a, x), "{x:?}, from the other end");
    }
    for x in [
        mm(-0.001, 0.0, 0.0),
        mm(10.001, 0.0, 0.0),
        mm(12.0, 3.0, 0.0),
    ] {
        assert!(!within_seam(a, b, x), "{x:?}");
        assert!(!within_seam(b, a, x), "{x:?}, from the other end");
    }
}

/// A square tube, 10 mm outside, 4 mm bore, 2 mm tall: its top face has a
/// hole.
fn tube() -> Object {
    let mut positions = Vec::new();
    for z in [0.0, 2.0] {
        for (lo, hi) in [(0.0, 10.0), (3.0, 7.0)] {
            for (x, y) in [(lo, lo), (hi, lo), (hi, hi), (lo, hi)] {
                positions.push(mm(x, y, z));
            }
        }
    }
    // Vertices 0..4 outer and 4..8 inner at the bottom, 8..16 the same on top.
    let mut outers = vec![vec![8, 9, 10, 11], vec![0, 3, 2, 1]];
    let mut holes = vec![vec![vec![12, 15, 14, 13]], vec![vec![4, 5, 6, 7]]];
    for i in 0..4 {
        let j = (i + 1) % 4;
        outers.push(vec![i, j, j + 8, i + 8]);
        outers.push(vec![j + 4, i + 4, i + 12, j + 12]);
        holes.extend([Vec::new(), Vec::new()]);
    }
    let tube = Object::from_polygons_with_holes_import_for_test(&positions, &outers, &holes)
        .expect("a tube");
    tube.validate().expect("a valid solid");
    tube
}

#[test]
fn a_point_is_within_a_face_inside_its_outline_and_outside_its_holes() {
    let tube = tube();
    let (top, _) = tube
        .faces()
        .iter()
        .find(|(_, f)| f.plane.normal().z > 0.5)
        .expect("the top");
    // All in the top's plane. 0.0005 mm is half the 1e-6 m allowed on the
    // boundary, 0.002 mm twice it.
    for (x, y) in [
        (1.0, 1.0),
        (8.5, 5.0),
        (5.0, 1.5),
        (0.0, 5.0),
        (10.0, 10.0),
        (3.0, 5.0),
        (7.0, 7.0),
        (-0.0005, 5.0),
        (3.0005, 5.0),
    ] {
        assert!(within_face(&tube, top, mm(x, y, 2.0)), "({x}, {y})");
    }
    for (x, y) in [
        (5.0, 5.0),
        (3.5, 6.0),
        (3.002, 5.0),
        (-0.002, 5.0),
        (12.0, 5.0),
        (10.002, 10.002),
    ] {
        assert!(!within_face(&tube, top, mm(x, y, 2.0)), "({x}, {y})");
    }
}

// ------------------------------------------------ the bridge rule's bounds

/// A solid from its faces, each a loop of positions in millimeters wound
/// outward.
fn solid(faces: &[Vec<[f64; 3]>]) -> Object {
    let mut positions: Vec<Point3> = Vec::new();
    let rings: Vec<Vec<usize>> = faces
        .iter()
        .map(|face| {
            face.iter()
                .map(|p| {
                    let p = mm(p[0], p[1], p[2]);
                    let found = positions.iter().position(|&q| (p - q).length() < 1e-12);
                    found.unwrap_or_else(|| {
                        positions.push(p);
                        positions.len() - 1
                    })
                })
                .collect()
        })
        .collect();
    let holes = vec![Vec::new(); rings.len()];
    let solid = Object::from_polygons_with_holes_import_for_test(&positions, &rings, &holes)
        .expect("a solid");
    solid.validate().expect("a valid solid");
    solid
}

/// [`solid`] of `walls` and `strips`, the latter tagged as one round's strip
/// with soft joints.
fn rounded(walls: Vec<Vec<[f64; 3]>>, strips: Vec<Vec<[f64; 3]>>) -> Object {
    let first = walls.len();
    let mut obj = solid(&[walls, strips].concat());
    let tag = BlendTag {
        id: BlendId(1),
        kind: BlendKind::Fillet,
        role: BlendRole::Strip,
    };
    let strips: Vec<_> = obj.faces().keys().skip(first).collect();
    for &f in &strips {
        obj.set_face_blend_for_test(f, Some(tag));
    }
    let joints: Vec<_> = obj
        .edges()
        .keys()
        .filter(|&e| {
            let (f, g) = obj.edge_faces_for_test(e).expect("two faces");
            strips.contains(&f) && strips.contains(&g)
        })
        .collect();
    for e in joints {
        obj.set_edge_soft_for_test(e, true);
    }
    obj
}

/// A solid with walls `x = 10` and one through the upright line `x = 10,
/// y = 20` with the outward normal `(c, s, 0)`, under a top at `z = 5`, its
/// top rim along both walls rounded at 2 mm with a bridge across the seam;
/// and the bridge's rail, in the wall `x = 10`.
fn bridged(c: f64, s: f64) -> (Object, [[f64; 3]; 2]) {
    let r = 2.0;
    // The corner ball's center, and the points of its round at 0, 45 and 90
    // degrees up, out along each wall's normal.
    let y = 20.0 + r * (c - 1.0) / s;
    let h = std::f64::consts::FRAC_1_SQRT_2 * r;
    let [con, a1, top] = [[10.0, y, 3.0], [8.0 + h, y, 3.0 + h], [8.0, y, 5.0]];
    let [d, d1] = [
        [8.0 + r * c, y + r * s, 3.0],
        [8.0 + h * c, y + h * s, 3.0 + h],
    ];
    let seam = [10.0, 20.0, 3.0];
    let along = |p: [f64; 3]| [p[0] - 8.0 * s, p[1] + 8.0 * c, p[2]];
    let [e, e1, e2] = [d, d1, top].map(along);
    let e0 = [e[0], e[1], 0.0];
    // Where the far end meets `x = 0`; square walls end at `x = 2` instead.
    let square = c == 0.0;
    let left = if square { e[0] } else { 0.0 };
    let far = if square {
        0.0
    } else {
        (c * e[1] - s * e[0]) / c
    };
    let [l0, l5] = [[left, 0.0, 0.0], [left, 0.0, 5.0]];
    let [f0, f5] = [[left, far, 0.0], [left, far, 5.0]];
    let [s0, o1] = [[10.0, 20.0, 0.0], [10.0, 0.0, 0.0]];
    let [b0, b1, b2] = [[10.0, 0.0, 3.0], [8.0 + h, 0.0, 3.0 + h], [8.0, 0.0, 5.0]];
    let mut walls = vec![
        vec![o1, s0, seam, con, b0],
        vec![s0, e0, e, d, seam],
        vec![l0, o1, b0, b1, b2, l5],
    ];
    if square {
        walls.push(vec![l0, e0, s0, o1]);
        walls.push(vec![e0, l0, l5, e2, e1, e]);
        walls.push(vec![l5, b2, top, e2]);
    } else {
        walls.push(vec![l0, f0, e0, s0, o1]);
        walls.push(vec![e0, f0, f5, e2, e1, e]);
        walls.push(vec![f0, l0, l5, f5]);
        walls.push(vec![l5, b2, top, e2, f5]);
    }
    let strips = vec![
        vec![con, seam, a1],
        vec![b0, con, a1, b1],
        vec![b1, a1, top, b2],
        vec![seam, d, d1],
        vec![seam, d1, a1],
        vec![a1, d1, top],
        vec![d, e, e1, d1],
        vec![d1, e1, e2, top],
    ];
    (rounded(walls, strips), [con, seam])
}

/// The solid with the footprint `ring` (mm, counterclockwise from above),
/// its top at `z = 5` and its flat bottom at `bottom`.
fn prism(ring: &[[f64; 2]], bottom: impl Fn(f64, f64) -> f64) -> Object {
    let low: Vec<[f64; 3]> = ring.iter().map(|&[x, y]| [x, y, bottom(x, y)]).collect();
    let high: Vec<[f64; 3]> = ring.iter().map(|&[x, y]| [x, y, 5.0]).collect();
    let mut faces = vec![low.iter().rev().copied().collect(), high.clone()];
    for i in 0..ring.len() {
        let j = (i + 1) % ring.len();
        faces.push(vec![low[i], low[j], high[j], high[i]]);
    }
    solid(&faces)
}

/// The walls of the shallow bridge, a fill of 0.118.
const SHALLOW: [[f64; 2]; 5] = [
    [0.0, 0.0],
    [10.0, 0.0],
    [10.0, 20.0],
    [2.0, 26.0],
    [0.0, 26.0],
];

fn reads(obj: &Object, ends: [[f64; 3]; 2], before: &Object) -> Option<String> {
    edge_problem(obj, edge(obj, ends), Some(before), Some(0.002))
}

/// The baseline of the three controls after it: with every bound met the
/// same rail reads correct.
#[test]
fn a_shallow_bridge_inside_its_seam_and_wall_reads_correct() {
    let (after, rail) = bridged(0.6, 0.8);
    let before = prism(&SHALLOW, |_, _| 0.0);
    assert_eq!(reads(&after, rail, &before), None);
}

#[test]
fn a_bridge_over_a_fill_deeper_than_the_bound_reads_wrong() {
    // Square walls: a fill of 0.414, every other condition met.
    let (after, rail) = bridged(0.0, 1.0);
    let ring = [[0.0, 0.0], [10.0, 0.0], [10.0, 20.0], [0.0, 20.0]];
    let before = prism(&ring, |_, _| 0.0);
    reads_wrong(&after, rail, Some(&before), Some(0.002));
}

#[test]
fn a_bridge_whose_seam_point_is_past_its_seams_end_reads_wrong() {
    // The bottom slopes so that the seam ends at z = 3.5, above the seam
    // point at z = 3, while the wall still reaches under the contact.
    let (after, rail) = bridged(0.6, 0.8);
    let before = prism(&SHALLOW, |x, y| x + y - 26.5);
    reads_wrong(&after, rail, Some(&before), Some(0.002));
}

#[test]
fn a_bridge_whose_contact_is_off_its_wall_face_reads_wrong() {
    // The wall x = 10 runs only from y = 19.5 to the seam: the contact at
    // y = 19 is in its plane and off the face.
    let (after, rail) = bridged(0.6, 0.8);
    let ring = [
        [0.0, 0.0],
        [8.0, 0.0],
        [8.0, 19.5],
        [10.0, 19.5],
        [10.0, 20.0],
        [2.0, 26.0],
        [0.0, 26.0],
    ];
    let before = prism(&ring, |_, _| 0.0);
    reads_wrong(&after, rail, Some(&before), Some(0.002));
}

// ------------------------------------------------------- a concave round

/// A floor and the wall `x = 0` on it, the floor rising at 0.4 past a fold
/// that runs along `x = 2` to `y = 10` and then slants out to `x = 3`; and
/// that solid with the edge of floor and wall rounded at 2 mm, so that the
/// round's floor rail rides the concave fold up to `y = 10`.
fn concave_ride() -> (Object, Object, [[f64; 3]; 2]) {
    let [x0, x1, x2] = [[6.0, 0.0, 1.6], [6.0, 10.0, 1.6], [6.0, 20.0, 1.2]];
    let [q, g] = [[2.0, 10.0, 0.0], [3.0, 20.0, 0.0]];
    let [u0, u20, v0, v20] = [
        [-2.0, 0.0, -2.0],
        [-2.0, 20.0, -2.0],
        [-2.0, 0.0, 5.0],
        [-2.0, 20.0, 5.0],
    ];
    let [r0, r20] = [[6.0, 0.0, -2.0], [6.0, 20.0, -2.0]];
    let [t0, t20] = [[0.0, 0.0, 5.0], [0.0, 20.0, 5.0]];
    let shared = [
        vec![u0, u20, r20, r0],
        vec![v0, t0, t20, v20],
        vec![u20, u0, v0, v20],
        vec![r0, r20, x2, x1, x0],
    ];
    // The round's section, from the floor up to the wall, every 30 degrees.
    let half = 0.75_f64.sqrt();
    let section = [(0.0, 1.0), (0.5, half), (half, 0.5), (1.0, 0.0)]
        .map(|(sin, cos)| [2.0 - 2.0 * sin, 2.0 - 2.0 * cos]);
    let at = |i: usize, y: f64| [section[i][0], y, section[i][1]];
    let p0 = at(0, 0.0);
    let (w0, w20) = ([0.0, 0.0, 0.0], [0.0, 20.0, 0.0]);
    let mut walls = shared.to_vec();
    walls.extend([
        vec![w0, w20, t20, t0],
        vec![w0, p0, q, g, w20],
        vec![p0, x0, x1, q],
        vec![q, x1, x2, g],
        vec![u0, r0, x0, p0, w0, t0, v0],
        vec![r20, u20, v20, t20, w20, g, x2],
    ]);
    let before = solid(&walls);

    let mut walls = shared.to_vec();
    walls.extend([
        vec![at(3, 0.0), at(3, 20.0), t20, t0],
        vec![q, g, at(0, 20.0)],
        vec![p0, x0, x1, q],
        vec![q, x1, x2, g],
        vec![u0, r0, x0, p0, at(1, 0.0), at(2, 0.0), at(3, 0.0), t0, v0],
        vec![
            r20,
            u20,
            v20,
            t20,
            at(3, 20.0),
            at(2, 20.0),
            at(1, 20.0),
            at(0, 20.0),
            g,
            x2,
        ],
    ]);
    let strips = vec![
        vec![at(1, 0.0), p0, q, at(0, 20.0), at(1, 20.0)],
        vec![at(2, 0.0), at(1, 0.0), at(1, 20.0), at(2, 20.0)],
        vec![at(3, 0.0), at(2, 0.0), at(2, 20.0), at(3, 20.0)],
    ];
    (before, rounded(walls, strips), [p0, q])
}

#[test]
fn a_concave_rounds_rail_riding_a_concave_fold_reads_wrong() {
    // The facet's normal is within the fold's fan by the strip's turn, so
    // the round taken for a convex one would read the rail as that crease.
    let (before, after, rail) = concave_ride();
    let (far, _) = seam(&before, rail[0], rail[1]);
    assert!(far > 1e-9, "the fold is concave: {far}");
    let [a, b] = rail.map(|p| mm(p[0], p[1], p[2]));
    let e = edge(&after, rail);
    let (f, g) = after.edge_faces_for_test(e).expect("two faces");
    let strip = if after.faces()[f].blend.is_some() {
        f
    } else {
        g
    };
    let n = after.faces()[strip].plane.normal();
    assert!(rides_a_seam(&before, [a, b], n, 0.5, true));
    assert!(!rides_a_seam(&before, [a, b], n, 0.5, false));
    reads_wrong(&after, rail, Some(&before), Some(0.002));
}
