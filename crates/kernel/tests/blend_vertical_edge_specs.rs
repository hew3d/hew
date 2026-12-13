//! Executable specs for rounding the vertical edge of a square boss on a
//! plate, alone and beside rounds on the boss's base, and for a plate hole
//! under a base round.
//!
//! The fixture: a 60 mm square plate 4 mm thick (z 0..4 mm) and a 20 mm
//! square boss standing 5 mm on its middle (z 4..9 mm), joined by a union,
//! so the plate's top face carries the boss's footprint as a hole. The
//! vertical edge picked is the one at the corner (10, 10) mm unless a spec
//! says otherwise.
//!
//! The expected geometry, all on 6-segment rounds:
//!
//! - Vertical round alone, size r: the round runs the full height of the
//!   edge, from the plate (z 4) to the boss top (z 9), and is cut flat at
//!   both ends by those two planes, which are square to the edge. Its end
//!   outlines are the same 6-segment quarter arc, of radius r about the
//!   axis (10 - r, 10 - r), in the plate's plane and in the top's plane.
//!   The boss top's corner and the corner of the footprint hole in the
//!   plate are each replaced by that arc (3 corners + 7 arc points). The
//!   volume falls by the corner's area (r² less the inscribed quarter
//!   polygon) times 5 mm.
//! - Vertical round with the base loop present: the result does not depend
//!   on the order the rounds were made in (the corner re-solve's promise).
//!   It is the solid made by rounding the vertical edge first, which turns
//!   the footprint's corner into the arc above, and then the base round
//!   following the whole footprint, the arc's 6 edges included. So the
//!   vertical round runs from the boss top down to the base round's wall
//!   rail, at z = 4 + base size, and ends there on the base round's strip,
//!   tangent to it; below it the base round sweeps around the arc as the
//!   faceted torus the rim blends build (its section in the radial plane
//!   through each of the arc's 7 points), and meets the straight walls'
//!   rounds square at the arc's ends; the other three corners keep their
//!   45 degree miters. The plate's footprint hole follows: the base round's
//!   plate rail runs straight along the walls and on the circle of radius
//!   (vertical size + base size) about the vertical round's axis, at the
//!   arc's 7 angles.
//! - A plate hole the base round would cover: a size refusal naming the
//!   hole, at the size where the base round's plate rail reaches it.
//! - Two command orders with the whole base loop: at unequal sizes two
//!   blends, each removable leaving the other as it would be alone; at
//!   equal sizes one blend, and resizing one of two to the other's size
//!   merges them.
//! - A base edge picked beside an already rounded vertical edge: the pick
//!   runs round the arc to the next base edge, and the round over it is the
//!   loop's geometry along that run, ending flat in the two far walls.
//! - A single base round first and the vertical edge at its end second:
//!   above the base round's height the ordinary vertical round; below it a
//!   faceted torus about the base round's cylinder axis, cut flat by the
//!   plate.

use crate::common;

use common::curves::*;
use kernel::{
    BlendError, BlendId, BlendProfile, BlendSpec, BooleanOp, CornerStyle, Document, EdgeId,
    EdgeSmoothness, FaceId, LimitFeature, Object, ObjectId, Plane, Point3, Transform, Vec3,
    WatertightState,
};

const MM: f64 = 1e-3;
const SEGMENTS: u32 = 6;
/// Volume agreement, in m³ (1e-6 mm³).
const VOL_EPS: f64 = 1e-15;
/// Area agreement, in m² (1e-6 mm²).
const AREA_EPS: f64 = 1e-12;

// ------------------------------------------------------------- fixtures

/// The plate and boss, joined.
fn boss() -> Object {
    let mut plate = box_xyz(60.0 * MM, 60.0 * MM, 4.0 * MM);
    plate
        .apply_transform(&Transform::translation(Vec3::new(
            -30.0 * MM,
            -30.0 * MM,
            0.0,
        )))
        .unwrap();
    // The boss starts inside the plate so the union has a proper overlap.
    let mut b = box_xyz(20.0 * MM, 20.0 * MM, 7.0 * MM);
    b.apply_transform(&Transform::translation(Vec3::new(
        -10.0 * MM,
        -10.0 * MM,
        2.0 * MM,
    )))
    .unwrap();
    Object::boolean(BooleanOp::Union, &plate, &b, &Transform::IDENTITY).unwrap()
}

/// The boss with a through hole of radius `r` (16 facets) at `(cx, cy)`,
/// all in millimeters.
fn boss_with_hole(cx: f64, cy: f64, r: f64) -> Object {
    let mut c = cylinder(r * MM, 6.0 * MM, 16);
    c.apply_transform(&Transform::translation(Vec3::new(cx * MM, cy * MM, -MM)))
        .unwrap();
    Object::boolean(BooleanOp::Subtract, &boss(), &c, &Transform::IDENTITY).unwrap()
}

/// The fixture's volume before any round: plate plus boss above it.
fn v0() -> f64 {
    (60.0 * 60.0 * 4.0 + 20.0 * 20.0 * 5.0) * MM * MM * MM
}

fn round(edges: Vec<EdgeId>, r: f64) -> BlendSpec {
    BlendSpec {
        pick: None,
        edges,
        profile: BlendProfile::Round {
            radius: r,
            segments: SEGMENTS,
        },
        primary: None,
        corners: CornerStyle::Default,
        stops: None,
        handles: Vec::new(),
    }
}

/// The base edge of the boss wall `side` (0: y = -10, 1: x = 10,
/// 2: y = 10, 3: x = -10), at the plate's top.
fn base_edge(o: &Object, side: usize) -> EdgeId {
    let c = [(-10.0, -10.0), (10.0, -10.0), (10.0, 10.0), (-10.0, 10.0)];
    let (a, b) = (c[side], c[(side + 1) % 4]);
    edge_between(
        o,
        p3(a.0 * MM, a.1 * MM, 4.0 * MM),
        p3(b.0 * MM, b.1 * MM, 4.0 * MM),
    )
}

fn all_base_edges(o: &Object) -> Vec<EdgeId> {
    (0..4).map(|s| base_edge(o, s)).collect()
}

/// The edge on the vertical line through `(x, y)` mm whose top is the boss
/// top (z 9 mm), whatever its bottom.
fn vertical_edge(o: &Object, x: f64, y: f64) -> EdgeId {
    o.edges()
        .keys()
        .find(|&e| {
            let (p, q) = o.edge_endpoints(e).unwrap();
            let on =
                |p: Point3| (p.x - x * MM).abs() < LOOKUP_EPS && (p.y - y * MM).abs() < LOOKUP_EPS;
            on(p) && on(q) && (p.z.max(q.z) - 9.0 * MM).abs() < LOOKUP_EPS
        })
        .unwrap_or_else(|| panic!("no vertical edge at ({x}, {y}) mm"))
}

// ------------------------------------------------------------- oracles

/// The area a 6-segment round of size `r` takes off a square corner: r²
/// less the inscribed quarter polygon.
fn corner_area(r: f64) -> f64 {
    let n = f64::from(SEGMENTS);
    r * r * (1.0 - n / 2.0 * kernel::trig::sin(std::f64::consts::FRAC_PI_2 / n))
}

/// The 6-segment fillet's cross-section between a wall and the plate: its
/// area (equal to [`corner_area`]) and its centroid's distance from the
/// wall.
fn fillet_section(r: f64) -> (f64, f64) {
    // In (u, h): u out from the wall, h up from the plate. The arc runs
    // about (r, r) from (r, 0) round to (0, r).
    let mut ring = vec![(0.0, 0.0)];
    for k in 0..=SEGMENTS {
        let a = 1.5 * std::f64::consts::PI
            - std::f64::consts::FRAC_PI_2 * f64::from(k) / f64::from(SEGMENTS);
        ring.push((r + r * kernel::trig::cos(a), r + r * kernel::trig::sin(a)));
    }
    let (mut area, mut cu) = (0.0, 0.0);
    for i in 0..ring.len() {
        let (a, b) = (ring[i], ring[(i + 1) % ring.len()]);
        let cross = a.0 * b.1 - b.0 * a.1;
        area += cross / 2.0;
        cu += (a.0 + b.0) * cross / 6.0;
    }
    (area.abs(), (cu / area).abs())
}

/// The angle each facet of a 6-segment quarter round turns.
fn step() -> f64 {
    std::f64::consts::FRAC_PI_2 / f64::from(SEGMENTS)
}

/// The solid's volume after a base round of `rb` around the whole
/// footprint and a vertical round of `rv` at the corner (10, 10) (either
/// 0 for none).
///
/// Along a straight wall the base round is a prism of its section, and at
/// a square corner the two prisms meet in a 45 degree miter (each adds its
/// section times the centroid's distance `d` from the wall). Around the
/// vertical round's arc it is the faceted torus the rim blends build: the
/// section stands in the radial plane through each of the arc's 7 points,
/// at the same angles, and straight edges join like points of neighboring
/// sections. Between two such planes `step` apart that solid holds
/// `sin(step) * A * (rv + d)`, its section's area times its centroid's
/// radius times `sin(step)`. The straight walls beside the arc stop square
/// at its ends.
fn expected_volume(rb: f64, rv: f64) -> f64 {
    let carved = corner_area(rv) * 5.0 * MM;
    if rb == 0.0 {
        return v0() - carved;
    }
    let (a, d) = fillet_section(rb);
    let side = 20.0 * MM;
    let added = if rv == 0.0 {
        a * (4.0 * side + 8.0 * d)
    } else {
        a * (4.0 * side - 2.0 * rv + 6.0 * d)
            + f64::from(SEGMENTS) * kernel::trig::sin(step()) * a * (rv + d)
    };
    v0() - carved + added
}

/// The plate top's area left uncovered after those rounds: the plate less
/// the footprint and the band the base round covers, a strip `rb` wide
/// along each straight wall, a square `rb` on a side at each square
/// corner, and around the arc the ring between radii `rv` and `rv + rb`
/// over the same 6 facets.
fn expected_plate_top_area(rb: f64, rv: f64) -> f64 {
    let side = 20.0 * MM;
    let plate = 60.0 * MM * 60.0 * MM;
    let covered = if rv == 0.0 {
        side * side + 4.0 * side * rb + 4.0 * rb * rb
    } else {
        side * side - corner_area(rv)
            + (4.0 * side - 2.0 * rv) * rb
            + 3.0 * rb * rb
            + f64::from(SEGMENTS) / 2.0 * kernel::trig::sin(step()) * ((rv + rb).powi(2) - rv * rv)
    };
    plate - covered
}

/// The face with outward normal +Z whose outer loop lies at height `z`.
fn up_face_at(o: &Object, z: f64) -> FaceId {
    let hits: Vec<FaceId> = o
        .faces()
        .iter()
        .filter(|(_, f)| {
            f.plane.normal().approx_eq(Vec3::new(0.0, 0.0, 1.0), 1e-12)
                && o.loop_positions(f.outer_loop)
                    .all(|p| (p.z - z).abs() < LOOKUP_EPS)
        })
        .map(|(id, _)| id)
        .collect();
    assert_eq!(hits.len(), 1, "one face up at z = {z}");
    hits[0]
}

/// The area of the face up at `z`, holes taken off.
fn up_face_area_at(o: &Object, z: f64) -> f64 {
    let f = &o.faces()[up_face_at(o, z)];
    let shoelace = |l| {
        let ring: Vec<Point3> = o.loop_positions(l).collect();
        let mut a = 0.0;
        for i in 0..ring.len() {
            let (p, q) = (ring[i], ring[(i + 1) % ring.len()]);
            a += p.x * q.y - q.x * p.y;
        }
        (a / 2.0).abs()
    };
    shoelace(f.outer_loop) - f.inner_loops.iter().map(|&l| shoelace(l)).sum::<f64>()
}

/// The number of vertices in each loop of the face up at `z`, outer loop
/// first.
fn up_face_loop_sizes(o: &Object, z: f64) -> Vec<usize> {
    let f = &o.faces()[up_face_at(o, z)];
    std::iter::once(f.outer_loop)
        .chain(f.inner_loops.iter().copied())
        .map(|l| o.loop_positions(l).count())
        .collect()
}

/// Every vertex that sits on a straight edge: two of its edges run on in
/// one line with the same two faces beside them, so the vertex divides
/// nothing.
fn vertices_on_straight_edges(o: &Object) -> Vec<Point3> {
    let mut at: Vec<(Point3, Vec<(Vec3, EdgeId)>)> = Vec::new();
    for e in o.edges().keys() {
        let (p, q) = o.edge_endpoints(e).unwrap();
        for (a, b) in [(p, q), (q, p)] {
            let dir = (b - a).normalized().unwrap();
            match at.iter_mut().find(|(v, _)| v.approx_eq(a, LOOKUP_EPS)) {
                Some((_, list)) => list.push((dir, e)),
                None => at.push((a, vec![(dir, e)])),
            }
        }
    }
    let faces = |e: EdgeId| {
        let (f, g) = o.edge_faces_for_test(e).unwrap();
        (f.min(g), f.max(g))
    };
    at.into_iter()
        .filter(|(_, list)| {
            list.iter().enumerate().any(|(i, &(d, e))| {
                list[i + 1..]
                    .iter()
                    .any(|&(d2, e2)| d.dot(d2) < -1.0 + 1e-12 && faces(e) == faces(e2))
            })
        })
        .map(|(p, _)| p)
        .collect()
}

/// Rails that do not read `Tangent`: edges between a blend face and a face
/// of no blend whose planes meet within 10 degrees.
fn rails_not_tangent(o: &Object) -> Vec<Point3> {
    o.edges()
        .keys()
        .filter(|&e| {
            let (f, g) = o.edge_faces_for_test(e).unwrap();
            let (ff, gf) = (&o.faces()[f], &o.faces()[g]);
            ff.blend.is_some() != gf.blend.is_some()
                && ff.plane.normal().dot(gf.plane.normal()) > kernel::trig::cos(10f64.to_radians())
                && o.edge_smoothness(e) != EdgeSmoothness::Tangent
        })
        .map(|e| {
            let (p, q) = o.edge_endpoints(e).unwrap();
            p + (q - p) * 0.5
        })
        .collect()
}

/// Faces of a blend that stand upright and are square to neither wall: the
/// vertical round's facets.
fn vertical_round_faces(o: &Object) -> Vec<FaceId> {
    o.faces()
        .iter()
        .filter(|(_, f)| {
            let n = f.plane.normal();
            f.blend.is_some() && n.z.abs() < 1e-9 && n.x.abs() > 1e-6 && n.y.abs() > 1e-6
        })
        .map(|(id, _)| id)
        .collect()
}

/// The lowest and highest z over `faces`' outer loops.
fn z_span(o: &Object, faces: &[FaceId]) -> (f64, f64) {
    faces
        .iter()
        .flat_map(|&f| o.loop_positions(o.faces()[f].outer_loop))
        .fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), p| {
            (lo.min(p.z), hi.max(p.z))
        })
}

/// Everything a finished round on this fixture must be: valid, watertight,
/// no vertex left on a straight edge, rails tangent.
fn assert_clean(what: &str, o: &Object) {
    o.validate()
        .unwrap_or_else(|e| panic!("{what}: invalid: {e:?}"));
    assert_eq!(
        o.watertight(),
        WatertightState::Watertight,
        "{what}: not watertight"
    );
    let stray = vertices_on_straight_edges(o);
    assert!(
        stray.is_empty(),
        "{what}: vertices on straight edges: {stray:?}"
    );
    let hard = rails_not_tangent(o);
    assert!(hard.is_empty(), "{what}: rails not tangent at {hard:?}");
}

/// The vertical edge at `(x, y)` mm on `o`, picked with default
/// propagation, rounded at `rv`.
fn round_vertical(what: &str, o: &Object, x: f64, y: f64, rv: f64) -> Object {
    let v = vertical_edge(o, x, y);
    let picked = o.picked_edge(v, true);
    o.blend_edges(&round(picked, rv))
        .unwrap_or_else(|e| panic!("{what}: the vertical round refused: {e:?}"))
        .0
}

// ------------------------------------------------------------- the oracle itself

#[test]
fn the_volume_and_plate_oracles_match_the_base_loop_that_builds_today() {
    // The formulas the specs below rest on, checked where the kernel
    // already builds: all four base edges in one command.
    for rb in [0.5 * MM, 1.0 * MM] {
        let o = boss();
        let (after, _) = o.blend_edges(&round(all_base_edges(&o), rb)).unwrap();
        assert!(
            (signed_volume(&after) - expected_volume(rb, 0.0)).abs() < VOL_EPS,
            "rb {rb}: {} vs {}",
            signed_volume(&after),
            expected_volume(rb, 0.0)
        );
        assert!(
            (up_face_area_at(&after, 4.0 * MM) - expected_plate_top_area(rb, 0.0)).abs() < AREA_EPS,
            "rb {rb}: plate top area"
        );
    }
}

// ------------------------------------------------------------- vertical edge alone

fn vertical_alone(rv: f64) {
    let what = format!("vertical {rv} alone");
    let after = round_vertical(&what, &boss(), 10.0, 10.0, rv);
    assert_clean(&what, &after);
    assert!(
        (signed_volume(&after) - expected_volume(0.0, rv)).abs() < VOL_EPS,
        "{what}: volume {} expected {}",
        signed_volume(&after),
        expected_volume(0.0, rv)
    );
    // Six facets from the plate to the top.
    let faces = vertical_round_faces(&after);
    assert_eq!(faces.len(), SEGMENTS as usize, "{what}: facets");
    let (lo, hi) = z_span(&after, &faces);
    assert!(
        (lo - 4.0 * MM).abs() < LOOKUP_EPS && (hi - 9.0 * MM).abs() < LOOKUP_EPS,
        "{what}: runs {lo}..{hi}"
    );
    // The plate under the round: its outer loop as it was, the footprint
    // hole with the arc for a corner, and the corner's area given back.
    assert_eq!(
        up_face_loop_sizes(&after, 4.0 * MM),
        vec![4, 3 + 7],
        "{what}: plate loops"
    );
    assert!(
        (up_face_area_at(&after, 4.0 * MM) - expected_plate_top_area(0.0, rv)).abs() < AREA_EPS,
        "{what}: plate top area"
    );
    // The top: the same arc for a corner.
    assert_eq!(
        up_face_loop_sizes(&after, 9.0 * MM),
        vec![3 + 7],
        "{what}: top loop"
    );
    assert!(
        (up_face_area_at(&after, 9.0 * MM) - (400.0 * MM * MM - corner_area(rv))).abs() < AREA_EPS,
        "{what}: top area"
    );
    // Both arcs lie on the round's circle: 7 points at the plate, 7 at the
    // top.
    let axis = (10.0 * MM - rv, 10.0 * MM - rv);
    let on_arc = after
        .vertices()
        .values()
        .filter(|v| {
            let p = v.position;
            let d = ((p.x - axis.0).powi(2) + (p.y - axis.1).powi(2)).sqrt();
            (d - rv).abs() < 1e-12 && p.x > axis.0 - 1e-12 && p.y > axis.1 - 1e-12
        })
        .count();
    assert_eq!(on_arc, 2 * 7, "{what}: arc points at the plate and the top");
}

#[test]
fn a_vertical_boss_edge_rounds_from_the_top_to_the_plate_at_half_a_millimeter() {
    vertical_alone(0.5 * MM);
}

#[test]
fn a_vertical_boss_edge_rounds_from_the_top_to_the_plate_at_one_millimeter() {
    vertical_alone(1.0 * MM);
}

// ------------------------------------------------------------- with the base loop present

fn vertical_after_base_loop(rb: f64, rv: f64) {
    let what = format!("vertical {rv} after base loop {rb}");
    let o = boss();
    let (looped, _) = o
        .blend_edges(&round(all_base_edges(&o), rb))
        .expect("the base loop builds");
    let after = round_vertical(&what, &looped, 10.0, 10.0, rv);
    assert_clean(&what, &after);
    assert!(
        (signed_volume(&after) - expected_volume(rb, rv)).abs() < VOL_EPS,
        "{what}: volume {} expected {}",
        signed_volume(&after),
        expected_volume(rb, rv)
    );
    // The vertical round runs from the top down to the base round's wall
    // rail.
    let faces = vertical_round_faces(&after);
    assert_eq!(faces.len(), SEGMENTS as usize, "{what}: facets");
    let (lo, hi) = z_span(&after, &faces);
    assert!(
        (lo - (4.0 * MM + rb)).abs() < LOOKUP_EPS && (hi - 9.0 * MM).abs() < LOOKUP_EPS,
        "{what}: runs {lo}..{hi}"
    );
    // The base round follows the rounded footprint: the plate's hole is its
    // mitered offset.
    assert!(
        (up_face_area_at(&after, 4.0 * MM) - expected_plate_top_area(rb, rv)).abs() < AREA_EPS,
        "{what}: plate top area {} expected {}",
        up_face_area_at(&after, 4.0 * MM),
        expected_plate_top_area(rb, rv)
    );
    // Around the corner the plate rail lies on the circle of radius
    // rv + rb about the vertical round's axis, at the arc's 7 angles.
    let axis = (10.0 * MM - rv, 10.0 * MM - rv);
    let plate = &after.faces()[up_face_at(&after, 4.0 * MM)];
    let on_ring = plate
        .inner_loops
        .iter()
        .flat_map(|&l| after.loop_positions(l))
        .filter(|p| {
            let d = ((p.x - axis.0).powi(2) + (p.y - axis.1).powi(2)).sqrt();
            (d - (rv + rb)).abs() < 1e-12 && p.x > axis.0 - 1e-12 && p.y > axis.1 - 1e-12
        })
        .count();
    assert_eq!(on_ring, 7, "{what}: plate rail points around the corner");
    // The top as with the vertical round alone.
    assert!(
        (up_face_area_at(&after, 9.0 * MM) - (400.0 * MM * MM - corner_area(rv))).abs() < AREA_EPS,
        "{what}: top area"
    );
}

#[test]
fn a_vertical_boss_edge_rounds_at_half_a_millimeter_after_a_one_millimeter_base_loop() {
    vertical_after_base_loop(1.0 * MM, 0.5 * MM);
}

#[test]
fn a_vertical_boss_edge_rounds_at_one_millimeter_after_a_one_millimeter_base_loop() {
    vertical_after_base_loop(1.0 * MM, 1.0 * MM);
}

#[test]
fn a_vertical_boss_edge_rounds_at_one_millimeter_after_a_half_millimeter_base_loop() {
    vertical_after_base_loop(0.5 * MM, 1.0 * MM);
}

#[test]
fn a_vertical_boss_edge_rounds_at_half_a_millimeter_after_a_half_millimeter_base_loop() {
    vertical_after_base_loop(0.5 * MM, 0.5 * MM);
}

// ------------------------------------------------------------- with one base round first

/// One base round of `rb` on the wall y = -10, then the vertical edge at
/// `(x, y)` mm with default propagation at `rv`: both results.
fn vertical_after_one_base_round(rb: f64, rv: f64, x: f64, y: f64) -> (Object, Object) {
    let what = format!("vertical ({x}, {y}) {rv} after one base round {rb}");
    let o = boss();
    let (based, _) = o
        .blend_edges(&round(vec![base_edge(&o, 0)], rb))
        .unwrap_or_else(|e| panic!("{what}: the single base round refused: {e:?}"));
    let after = round_vertical(&what, &based, x, y, rv);
    assert_clean(&what, &after);
    (based, after)
}

#[test]
fn a_vertical_boss_edge_away_from_a_single_base_round_rounds_as_if_alone() {
    // The corner (10, 10) does not touch the round on the wall y = -10:
    // the volume falls exactly as on the plain boss.
    for rv in [0.5 * MM, 1.0 * MM] {
        let (based, after) = vertical_after_one_base_round(1.0 * MM, rv, 10.0, 10.0);
        assert!(
            (signed_volume(&based) - signed_volume(&after) - corner_area(rv) * 5.0 * MM).abs()
                < VOL_EPS,
            "rv {rv}: volume taken off"
        );
    }
}

#[test]
fn a_vertical_boss_edge_at_the_end_of_a_single_base_round_rounds_down_over_its_end() {
    // The corner (10, -10) is where the base round ends, flat in the wall
    // x = 10. With default propagation the pick is the vertical edge and
    // the outline of that flat end, and the round runs from the top down
    // that outline to the plate.
    for rv in [0.5 * MM, 1.0 * MM] {
        let (based, after) = vertical_after_one_base_round(1.0 * MM, rv, 10.0, -10.0);
        assert!(
            signed_volume(&after) < signed_volume(&based),
            "rv {rv}: nothing taken off"
        );
        let new: Vec<FaceId> = after
            .faces()
            .iter()
            .filter(|(id, f)| f.blend.is_some() && !based.faces().contains_key(*id))
            .map(|(id, _)| id)
            .collect();
        let (lo, hi) = z_span(&after, &new);
        assert!(
            (lo - 4.0 * MM).abs() < LOOKUP_EPS && (hi - 9.0 * MM).abs() < LOOKUP_EPS,
            "rv {rv}: runs {lo}..{hi}, not from the top to the plate"
        );
        assert!(
            (up_face_area_at(&after, 9.0 * MM) - (400.0 * MM * MM - corner_area(rv))).abs()
                < AREA_EPS,
            "rv {rv}: top area"
        );
    }
}

// ------------------------------------------------------------- the two blends' life

/// The boss of [`boss`] in a document: the same two boxes, drawn and joined.
fn boss_document() -> (Document, ObjectId) {
    let mut doc = Document::new();
    let mut draw = |half: f64, z: f64, h: f64| {
        let at = |x: f64, y: f64| p3(x * MM, y * MM, z * MM);
        let s = doc.add_sketch(Plane::from_point_normal(at(0.0, 0.0), Z).unwrap());
        doc.begin_sketch_gesture(s).unwrap();
        let c = [(-half, -half), (half, -half), (half, half), (-half, half)];
        for i in 0..4 {
            let (a, b) = (c[i], c[(i + 1) % 4]);
            doc.sketch_mut(s)
                .unwrap()
                .add_segment(at(a.0, a.1), at(b.0, b.1))
                .unwrap();
        }
        doc.end_sketch_gesture(s).unwrap();
        let r = doc.extrudable_regions(s).unwrap()[0];
        doc.extrude_region(s, r, h * MM).unwrap().0
    };
    let plate = draw(30.0, 0.0, 4.0);
    let stem = draw(10.0, 2.0, 7.0);
    let o = doc.boolean(BooleanOp::Union, plate, stem).unwrap().0;
    (doc, o)
}

/// A base round of `rb` on the wall y = -10, then the vertical edge at
/// (10, -10) mm with default propagation at `rv`, as two commands.
fn base_then_vertical_document(what: &str, rb: f64, rv: f64) -> (Document, ObjectId) {
    let (mut doc, o) = boss_document();
    let base = base_edge(doc.object(o).unwrap(), 0);
    doc.blend_edges(o, &round(vec![base], rb))
        .unwrap_or_else(|e| panic!("{what}: the single base round refused: {e:?}"));
    let obj = doc.object(o).unwrap();
    let picked = obj.picked_edge(vertical_edge(obj, 10.0, -10.0), true);
    doc.blend_edges(o, &round(picked, rv))
        .unwrap_or_else(|e| panic!("{what}: the vertical round refused: {e:?}"));
    (doc, o)
}

/// The vertical round's blend (the one reaching the boss top) or the base
/// round's (the other): told apart by place, since the sizes may be equal.
fn blend_at(what: &str, o: &Object, vertical: bool) -> BlendId {
    let hits: Vec<BlendId> = o
        .blend_features()
        .into_iter()
        .filter(|b| {
            let (_, hi) = z_span(o, &b.faces);
            ((hi - 9.0 * MM).abs() < LOOKUP_EPS) == vertical
        })
        .map(|b| b.id)
        .collect();
    assert_eq!(hits.len(), 1, "{what}: one blend, vertical {vertical}");
    hits[0]
}

/// Two intact blends of these sizes, each of the size asked in its place.
fn assert_base_and_vertical(what: &str, o: &Object, rb: f64, rv: f64) {
    assert_clean(what, o);
    assert_sizes(what, o, &[rb.min(rv), rb.max(rv)]);
    for (vertical, want) in [(false, rb), (true, rv)] {
        let id = blend_at(what, o, vertical);
        let size = o
            .blend_features()
            .into_iter()
            .find(|b| b.id == id)
            .and_then(|b| b.size)
            .expect("a size");
        assert!(
            (size - want).abs() < 1e-9,
            "{what}: vertical {vertical} reads {size}, wants {want}"
        );
    }
}

/// How far the volume may stand from the solid made by booleans: the
/// corner's section moved by a facet's sagitta.
fn facet_volume(rb: f64, rv: f64) -> f64 {
    corner_area(rv) * sagittas(rb, rv).1
}

fn assert_reference_volume(what: &str, o: &Object, rb: f64, rv: f64) {
    let want = signed_volume(&rounded_end_reference(rb, rv).1);
    let got = signed_volume(o);
    assert!(
        (got - want).abs() < facet_volume(rb, rv),
        "{what}: volume {got} expected {want}"
    );
}

/// The base and vertical sizes (mm) the lifecycle specs below build or
/// resize to.
const END_SIZES: [(f64, f64); 6] = [
    (1.0, 0.5),
    (1.0, 1.0),
    (1.0, 0.8),
    (1.5, 0.5),
    (0.5, 0.5),
    (0.5, 1.0),
];

#[test]
fn reference_the_rounded_end_volume_tells_the_corner_taken_off_from_left_on() {
    for (rb, rv) in END_SIZES {
        let (rb, rv) = (rb * MM, rv * MM);
        let (based, after) = rounded_end_reference(rb, rv);
        assert_valid_solid(&after);
        let (plain, o) = boss_document();
        let (kernel_base, _) = plain
            .object(o)
            .unwrap()
            .blend_edges(&round(vec![base_edge(plain.object(o).unwrap(), 0)], rb))
            .expect("one base round builds");
        assert!(
            (signed_volume(&kernel_base) - signed_volume(&based)).abs() < VOL_EPS,
            "{rb}, {rv}: the base round alone"
        );
        // Stopping the vertical round at the base round's height would
        // leave far more on than the tolerance allows.
        let above = corner_area(rv) * (5.0 * MM - rb);
        let below = signed_volume(&based) - signed_volume(&after) - above;
        assert!(
            below > 2.0 * facet_volume(rb, rv),
            "{rb}, {rv}: {below} below the base round's height"
        );
    }
}

fn two_blends_over_the_end(rb: f64, rv: f64) {
    let what = format!("two blends {rb}, {rv}");
    let (doc, o) = base_then_vertical_document(&what, rb, rv);
    let obj = doc.object(o).unwrap();
    assert_base_and_vertical(&what, obj, rb, rv);
    assert_rounded_end(&what, obj, rb, rv);
    assert_reference_volume(&what, obj, rb, rv);
}

#[test]
fn a_vertical_round_over_a_base_rounds_end_is_a_second_intact_blend() {
    two_blends_over_the_end(1.0 * MM, 0.5 * MM);
}

#[test]
fn equal_rounds_over_a_base_rounds_end_stay_two_blends() {
    two_blends_over_the_end(1.0 * MM, 1.0 * MM);
    two_blends_over_the_end(0.5 * MM, 0.5 * MM);
}

fn removing_over_the_end(rb: f64, rv: f64) {
    let what = format!("removing over the end {rb}, {rv}");
    let (doc, o) = base_then_vertical_document(&what, rb, rv);
    let (plain, p) = boss_document();
    let plain = plain.object(p).unwrap();
    let (base_alone, _) = plain
        .blend_edges(&round(vec![base_edge(plain, 0)], rb))
        .expect("one base round builds");
    let upright_alone = round_vertical(&what, plain, 10.0, -10.0, rv);
    for (vertical, left, alone) in [(true, rb, &base_alone), (false, rv, &upright_alone)] {
        let what = format!("{what}, removing vertical {vertical}");
        let mut d = doc.clone();
        let id = blend_at(&what, d.object(o).unwrap(), vertical);
        d.remove_blend(o, id)
            .unwrap_or_else(|e| panic!("{what}: refused: {e:?}"));
        let rest = d.object(o).unwrap();
        assert_clean(&what, rest);
        assert_sizes(&what, rest, &[left]);
        assert_same_solid(&what, rest, alone);
    }
}

#[test]
fn removing_either_over_a_base_rounds_end_leaves_the_other_alone() {
    removing_over_the_end(1.0 * MM, 0.5 * MM);
    removing_over_the_end(1.0 * MM, 1.0 * MM);
}

/// Resizes one of the two, and checks the result against the two made
/// fresh at the new sizes; then undo and redo.
fn resizing_over_the_end(rb: f64, rv: f64, vertical: bool, to: f64) {
    let what = format!("{rb}, {rv}: vertical {vertical} resized to {to}");
    let (mut doc, o) = base_then_vertical_document(&what, rb, rv);
    let id = blend_at(&what, doc.object(o).unwrap(), vertical);
    let before = doc.state_hash();
    let profile = BlendProfile::Round {
        radius: to,
        segments: SEGMENTS,
    };
    doc.resize_blend(o, id, &profile)
        .unwrap_or_else(|e| panic!("{what}: refused: {e:?}"));
    let (nb, nv) = if vertical { (rb, to) } else { (to, rv) };
    let got = doc.object(o).unwrap();
    assert_base_and_vertical(&what, got, nb, nv);
    assert_reference_volume(&what, got, nb, nv);
    let (fresh, f) = base_then_vertical_document(&what, nb, nv);
    assert_same_solid(&what, got, fresh.object(f).unwrap());
    let after = doc.state_hash();
    doc.undo().unwrap();
    assert_eq!(doc.state_hash(), before, "{what}: undo");
    doc.redo().unwrap();
    assert_eq!(doc.state_hash(), after, "{what}: redo");
}

#[test]
fn resizing_the_vertical_round_over_a_base_rounds_end_rebuilds_it() {
    resizing_over_the_end(1.0 * MM, 0.5 * MM, true, 0.8 * MM);
    resizing_over_the_end(1.0 * MM, 0.5 * MM, true, 1.0 * MM);
    resizing_over_the_end(1.0 * MM, 1.0 * MM, true, 0.5 * MM);
}

#[test]
fn resizing_the_base_round_under_a_vertical_round_rebuilds_both() {
    resizing_over_the_end(1.0 * MM, 0.5 * MM, false, 1.5 * MM);
    resizing_over_the_end(1.0 * MM, 0.5 * MM, false, 0.5 * MM);
    resizing_over_the_end(1.0 * MM, 1.0 * MM, false, 0.5 * MM);
}

#[test]
fn undo_and_redo_walk_a_vertical_round_over_a_base_rounds_end() {
    for rv in [0.5 * MM, 1.0 * MM] {
        let (mut doc, o) = base_then_vertical_document("undo", 1.0 * MM, rv);
        let (mut one, p) = boss_document();
        let base = base_edge(one.object(p).unwrap(), 0);
        one.blend_edges(p, &round(vec![base], 1.0 * MM)).unwrap();
        let after = doc.state_hash();
        for _ in 0..2 {
            doc.undo().unwrap();
            assert_eq!(doc.state_hash(), one.state_hash(), "rv {rv}: undo");
            doc.redo().unwrap();
            assert_eq!(doc.state_hash(), after, "rv {rv}: redo");
        }
        assert_base_and_vertical("after redo", doc.object(o).unwrap(), 1.0 * MM, rv);
    }
}

#[test]
fn a_vertical_round_over_a_base_rounds_end_saves_and_reopens_editable() {
    for rv in [0.5 * MM, 1.0 * MM] {
        let rb = 1.0 * MM;
        let what = format!("reopened {rb}, {rv}");
        let (doc, o) = base_then_vertical_document(&what, rb, rv);
        let bytes = doc.save();
        let loaded = Document::load(&bytes).unwrap_or_else(|e| panic!("{what}: {e:?}"));
        assert_eq!(loaded.save(), bytes, "{what}: saved again differently");
        let ids = loaded.visible_object_ids();
        assert_eq!(ids.len(), 1, "{what}");
        let l = ids[0];
        let got = loaded.object(l).unwrap();
        assert_same_solid(&what, got, doc.object(o).unwrap());
        assert_base_and_vertical(&what, got, rb, rv);
        // Still editable: the vertical comes off, the base round resizes.
        let mut d = loaded.clone();
        d.remove_blend(l, blend_at(&what, got, true))
            .unwrap_or_else(|e| panic!("{what}: remove: {e:?}"));
        assert_sizes(&what, d.object(l).unwrap(), &[rb]);
        let mut d = loaded.clone();
        let bigger = BlendProfile::Round {
            radius: 1.5 * MM,
            segments: SEGMENTS,
        };
        d.resize_blend(l, blend_at(&what, got, false), &bigger)
            .unwrap_or_else(|e| panic!("{what}: resize: {e:?}"));
        assert_base_and_vertical(&what, d.object(l).unwrap(), 1.5 * MM, rv);
    }
}

// ------------------------------------------------------------- a plate hole under a base round

/// `RadiusTooLarge` naming the hole, with a positive limit within 1 µm of
/// `expect`, and the round at 99% of that limit building clean.
fn refused_by_the_hole(what: &str, o: &Object, edges: Vec<EdgeId>, asked: f64, expect: f64) {
    match o.blend_edges(&round(edges.clone(), asked)) {
        Err(BlendError::RadiusTooLarge { max, limited_by }) => {
            assert!(max > 0.0, "{what}: max {max}");
            assert!(
                (max - expect).abs() < 1e-6,
                "{what}: max {max} expected {expect}"
            );
            assert_eq!(limited_by, LimitFeature::Hole, "{what}");
            let (fits, _) = o
                .blend_edges(&round(edges, max * 0.99))
                .unwrap_or_else(|e| panic!("{what}: 99% of the limit refused: {e:?}"));
            assert_clean(what, &fits);
        }
        other => panic!("{what}: expected a size refusal naming the hole, got {other:?}"),
    }
}

#[test]
fn a_plate_hole_under_the_base_loop_at_the_corner_is_a_size_refusal_naming_the_hole() {
    // A 0.3 mm hole centered (10.5, -10.5) mm, wholly under a 1 mm loop's
    // mitered corner. The plate rail first touches it at the 16-gon's
    // vertex nearest the corner, 0.5 - 0.3 / sqrt 2 mm out.
    let o = boss_with_hole(10.5, -10.5, 0.3);
    let expect = (0.5 - 0.3 / 2f64.sqrt()) * MM;
    refused_by_the_hole(
        "loop, hole at the corner",
        &o,
        all_base_edges(&o),
        1.0 * MM,
        expect,
    );
}

#[test]
fn a_plate_hole_under_the_base_loop_along_a_wall_is_a_size_refusal_naming_the_hole() {
    // A 0.3 mm hole centered (0, -10.5) mm: reached at 0.2 mm.
    let o = boss_with_hole(0.0, -10.5, 0.3);
    refused_by_the_hole(
        "loop, hole along a wall",
        &o,
        all_base_edges(&o),
        1.0 * MM,
        0.2 * MM,
    );
}

#[test]
fn a_plate_hole_under_a_single_base_round_near_its_end_is_a_size_refusal_naming_the_hole() {
    // A 0.3 mm hole centered (9.6, -10.5) mm, under the round on the wall
    // y = -10 just short of its end at the corner: reached at 0.2 mm.
    let o = boss_with_hole(9.6, -10.5, 0.3);
    refused_by_the_hole(
        "single, hole near the end",
        &o,
        vec![base_edge(&o, 0)],
        1.0 * MM,
        0.2 * MM,
    );
}

#[test]
fn a_plate_hole_under_a_single_base_round_along_its_wall_is_a_size_refusal_naming_the_hole() {
    let o = boss_with_hole(0.0, -10.5, 0.3);
    refused_by_the_hole(
        "single, hole along the wall",
        &o,
        vec![base_edge(&o, 0)],
        1.0 * MM,
        0.2 * MM,
    );
}

// ------------------------------------------------------------- either command order

/// The whole footprint's base edges once the vertical edge at (10, 10) is
/// rounded at `rv`: the two untouched edges and the tangent run through the
/// arc.
fn footprint_after_vertical(o: &Object, rv: f64) -> Vec<EdgeId> {
    let a = edge_between(
        o,
        p3(10.0 * MM, -10.0 * MM, 4.0 * MM),
        p3(10.0 * MM, 10.0 * MM - rv, 4.0 * MM),
    );
    let mut edges = vec![base_edge(o, 0), base_edge(o, 3)];
    edges.extend(o.picked_edge(a, true));
    assert_eq!(
        edges.len(),
        2 + 2 + SEGMENTS as usize,
        "the footprint's edges"
    );
    edges
}

fn loop_then_vertical(what: &str, rb: f64, rv: f64) -> Object {
    let o = boss();
    let (looped, _) = o
        .blend_edges(&round(all_base_edges(&o), rb))
        .unwrap_or_else(|e| panic!("{what}: the base loop refused: {e:?}"));
    round_vertical(what, &looped, 10.0, 10.0, rv)
}

fn vertical_then_loop(what: &str, rb: f64, rv: f64) -> Object {
    let upright = round_vertical(what, &boss(), 10.0, 10.0, rv);
    upright
        .blend_edges(&round(footprint_after_vertical(&upright, rv), rb))
        .unwrap_or_else(|e| panic!("{what}: the base loop refused: {e:?}"))
        .0
}

/// The sizes of the blends listed on `o`, smallest first, every one intact.
fn intact_sizes(what: &str, o: &Object) -> Vec<f64> {
    let mut sizes: Vec<f64> = o
        .blend_features()
        .iter()
        .map(|f| {
            assert!(f.intact, "{what}: blend {:?} not intact", f.id);
            f.size
                .unwrap_or_else(|| panic!("{what}: blend {:?} has no size", f.id))
        })
        .collect();
    sizes.sort_by(f64::total_cmp);
    sizes
}

fn assert_sizes(what: &str, o: &Object, expect: &[f64]) {
    let sizes = intact_sizes(what, o);
    assert!(
        sizes.len() == expect.len() && sizes.iter().zip(expect).all(|(a, b)| (a - b).abs() < 1e-9),
        "{what}: blends {sizes:?}, expected {expect:?}"
    );
}

fn blend_of_size(o: &Object, size: f64) -> kernel::BlendFeature {
    o.blend_features()
        .into_iter()
        .find(|f| f.size.is_some_and(|s| (s - size).abs() < 1e-9))
        .unwrap_or_else(|| panic!("no blend of size {size}"))
}

fn assert_same_solid(what: &str, got: &Object, expect: &Object) {
    assert!(
        kernel::same_geometry_for_test(got, expect, kernel::tol::BLEND_VERIFY),
        "{what}: not the same solid (volume {} vs {})",
        signed_volume(got),
        signed_volume(expect)
    );
}

fn assert_loop_geometry(what: &str, o: &Object, rb: f64, rv: f64) {
    assert_clean(what, o);
    assert!(
        (signed_volume(o) - expected_volume(rb, rv)).abs() < VOL_EPS,
        "{what}: volume {} expected {}",
        signed_volume(o),
        expected_volume(rb, rv)
    );
    assert!(
        (up_face_area_at(o, 4.0 * MM) - expected_plate_top_area(rb, rv)).abs() < AREA_EPS,
        "{what}: plate top area"
    );
    let (lo, hi) = z_span(o, &vertical_round_faces(o));
    assert!(
        (lo - (4.0 * MM + rb)).abs() < LOOKUP_EPS && (hi - 9.0 * MM).abs() < LOOKUP_EPS,
        "{what}: the vertical round runs {lo}..{hi}"
    );
}

fn both_orders_agree(rb: f64, rv: f64) {
    let what = format!("base {rb}, vertical {rv}");
    let first = loop_then_vertical(&format!("{what}, loop first"), rb, rv);
    let second = vertical_then_loop(&format!("{what}, vertical first"), rb, rv);
    let expect: Vec<f64> = if rb == rv {
        vec![rb]
    } else {
        vec![rb.min(rv), rb.max(rv)]
    };
    for (order, o) in [("loop first", &first), ("vertical first", &second)] {
        let what = format!("{what}, {order}");
        assert_loop_geometry(&what, o, rb, rv);
        assert_sizes(&what, o, &expect);
    }
    assert_same_solid(&what, &second, &first);
}

#[test]
fn either_order_gives_one_solid_with_a_larger_base_loop() {
    both_orders_agree(1.0 * MM, 0.5 * MM);
}

#[test]
fn either_order_gives_one_solid_with_a_larger_vertical_round() {
    both_orders_agree(0.5 * MM, 1.0 * MM);
}

#[test]
fn either_order_gives_one_blend_at_one_millimeter_each() {
    both_orders_agree(1.0 * MM, 1.0 * MM);
}

#[test]
fn either_order_gives_one_blend_at_half_a_millimeter_each() {
    both_orders_agree(0.5 * MM, 0.5 * MM);
}

fn removing_either_leaves_the_other_alone(rb: f64, rv: f64, loop_first: bool) {
    let what = format!("base {rb}, vertical {rv}, loop first {loop_first}");
    let o = if loop_first {
        loop_then_vertical(&what, rb, rv)
    } else {
        vertical_then_loop(&what, rb, rv)
    };
    let plain = boss();
    let (base_alone, _) = plain
        .blend_edges(&round(all_base_edges(&plain), rb))
        .expect("the base loop builds");
    let vertical_alone = round_vertical(&what, &plain, 10.0, 10.0, rv);
    for (gone, left, alone) in [(rv, rb, &base_alone), (rb, rv, &vertical_alone)] {
        let what = format!("{what}, removing the blend of size {gone}");
        let (rest, _) = o
            .remove_blend_for_test(blend_of_size(&o, gone).id)
            .unwrap_or_else(|e| panic!("{what}: refused: {e:?}"));
        assert_clean(&what, &rest);
        assert_sizes(&what, &rest, &[left]);
        assert_same_solid(&what, &rest, alone);
    }
}

#[test]
fn removing_either_of_a_larger_base_loop_and_a_vertical_round_leaves_the_other_alone() {
    removing_either_leaves_the_other_alone(1.0 * MM, 0.5 * MM, true);
    removing_either_leaves_the_other_alone(1.0 * MM, 0.5 * MM, false);
}

#[test]
fn removing_either_of_a_smaller_base_loop_and_a_vertical_round_leaves_the_other_alone() {
    removing_either_leaves_the_other_alone(0.5 * MM, 1.0 * MM, true);
    removing_either_leaves_the_other_alone(0.5 * MM, 1.0 * MM, false);
}

fn resizing_the_vertical_round_to_the_base_size_merges(rb: f64, rv: f64, loop_first: bool) {
    let what = format!("base {rb}, vertical {rv} resized, loop first {loop_first}");
    let o = if loop_first {
        loop_then_vertical(&what, rb, rv)
    } else {
        vertical_then_loop(&what, rb, rv)
    };
    let (merged, _) = o
        .resize_blend_for_test(
            blend_of_size(&o, rv).id,
            &BlendProfile::Round {
                radius: rb,
                segments: SEGMENTS,
            },
        )
        .unwrap_or_else(|e| panic!("{what}: refused: {e:?}"));
    assert_loop_geometry(&what, &merged, rb, rb);
    assert_sizes(&what, &merged, &[rb]);
}

#[test]
fn resizing_a_smaller_vertical_round_to_the_base_size_merges_them() {
    resizing_the_vertical_round_to_the_base_size_merges(1.0 * MM, 0.5 * MM, true);
    resizing_the_vertical_round_to_the_base_size_merges(1.0 * MM, 0.5 * MM, false);
}

#[test]
fn resizing_a_larger_vertical_round_to_the_base_size_merges_them() {
    resizing_the_vertical_round_to_the_base_size_merges(0.5 * MM, 1.0 * MM, true);
    resizing_the_vertical_round_to_the_base_size_merges(0.5 * MM, 1.0 * MM, false);
}

// ------------------------------------------------------------- flat ends in a wall

/// Whether a vertex of `o` stands within `tol` of `p`.
fn vertex_near(o: &Object, p: Point3, tol: f64) -> Option<Point3> {
    o.vertices()
        .values()
        .map(|v| v.position)
        .find(|q| q.approx_eq(p, tol))
}

/// Whether an edge of `o` joins points within `tol` of `a` and of `b`.
fn edge_joins(o: &Object, a: Point3, b: Point3, tol: f64) -> bool {
    o.edges().keys().any(|e| {
        let (p, q) = o.edge_endpoints(e).unwrap();
        (p.approx_eq(a, tol) && q.approx_eq(b, tol)) || (p.approx_eq(b, tol) && q.approx_eq(a, tol))
    })
}

/// The faces facing `n` whose outer loop lies in the plane through `at`.
fn faces_in(o: &Object, n: Vec3, at: Point3) -> Vec<FaceId> {
    o.faces()
        .iter()
        .filter(|(_, f)| {
            f.plane.normal().approx_eq(n, 1e-9)
                && o.loop_positions(f.outer_loop)
                    .all(|p| (p - at).dot(n).abs() < LOOKUP_EPS)
        })
        .map(|(id, _)| id)
        .collect()
}

/// The flat end of a base round of `rb` in a far wall: the wall that
/// faces `n` and meets the rounded wall at `corner` (mm, at the plate's
/// top), the round standing out from the rounded wall along `out`. The wall
/// carries the section's 7 arc points, its base edge runs on past the old
/// corner to the plate rail's end, and the corner vertex is gone.
fn assert_flat_end(what: &str, o: &Object, rb: f64, corner: (f64, f64), out: Vec3, n: Vec3) {
    let c = p3(corner.0 * MM, corner.1 * MM, 4.0 * MM);
    let walls = faces_in(o, n, c);
    assert_eq!(walls.len(), 1, "{what}: one wall facing {n:?}");
    let ring: Vec<Point3> = o.loop_positions(o.faces()[walls[0]].outer_loop).collect();
    for k in 0..=SEGMENTS {
        let a = step() * f64::from(k);
        let p = c + out * (rb - rb * kernel::trig::cos(a)) + Z * (rb - rb * kernel::trig::sin(a));
        // k = 0 is (0, rb) up the wall, the last (rb, 0) out on the plate.
        assert!(
            ring.iter().any(|q| q.approx_eq(p, LOOKUP_EPS)),
            "{what}: the wall's end lacks {p:?}"
        );
    }
    assert!(
        vertex_near(o, c, LOOKUP_EPS).is_none(),
        "{what}: the corner vertex at {c:?} remains"
    );
}

// ------------------------------------------------------------- beside a rounded vertical edge

/// The two straight base edges beside the rounded vertical edge at
/// (10, 10): A on the wall x = 10, B on the wall y = 10.
fn edges_beside_the_arc(o: &Object, rv: f64) -> (EdgeId, EdgeId) {
    let z = 4.0 * MM;
    (
        edge_between(
            o,
            p3(10.0 * MM, -10.0 * MM, z),
            p3(10.0 * MM, 10.0 * MM - rv, z),
        ),
        edge_between(
            o,
            p3(10.0 * MM - rv, 10.0 * MM, z),
            p3(-10.0 * MM, 10.0 * MM, z),
        ),
    )
}

#[test]
fn a_base_edge_beside_a_rounded_vertical_edge_picks_the_whole_tangent_run() {
    for rv in [0.5 * MM, 1.0 * MM] {
        let upright = round_vertical("pick", &boss(), 10.0, 10.0, rv);
        let (a, b) = edges_beside_the_arc(&upright, rv);
        for from in [a, b] {
            let picked = upright.picked_edge(from, true);
            assert_eq!(picked.len(), 2 + SEGMENTS as usize, "rv {rv}: {picked:?}");
            assert!(
                picked.contains(&a) && picked.contains(&b),
                "rv {rv}: A and B"
            );
            let axis = (10.0 * MM - rv, 10.0 * MM - rv);
            let on_arc = picked
                .iter()
                .filter(|&&e| {
                    let (p, q) = upright.edge_endpoints(e).unwrap();
                    [p, q].iter().all(|p| {
                        let d = ((p.x - axis.0).powi(2) + (p.y - axis.1).powi(2)).sqrt();
                        (p.z - 4.0 * MM).abs() < LOOKUP_EPS && (d - rv).abs() < 1e-12
                    })
                })
                .count();
            assert_eq!(on_arc, SEGMENTS as usize, "rv {rv}: the arc's edges");
        }
        assert_eq!(upright.picked_edge(a, false), vec![a], "rv {rv}: none");
    }
}

fn round_the_run_beside_a_rounded_vertical_edge(rb: f64, rv: f64) {
    let what = format!("run {rb} beside vertical {rv}");
    let upright = round_vertical(&what, &boss(), 10.0, 10.0, rv);
    let (a, _) = edges_beside_the_arc(&upright, rv);
    let picked = upright.picked_edge(a, true);
    assert_eq!(picked.len(), 2 + SEGMENTS as usize, "{what}: the pick");
    let (after, _) = upright
        .blend_edges(&round(picked, rb))
        .unwrap_or_else(|e| panic!("{what}: refused: {e:?}"));
    assert_clean(&what, &after);
    // Two straight runs of 20 mm less the arc, square at both of their
    // ends, and the torus round the arc.
    let (area, d) = fillet_section(rb);
    let straight = 20.0 * MM - rv;
    let expect = v0() - corner_area(rv) * 5.0 * MM
        + area * (2.0 * straight + f64::from(SEGMENTS) * kernel::trig::sin(step()) * (rv + d));
    assert!(
        (signed_volume(&after) - expect).abs() < VOL_EPS,
        "{what}: volume {} expected {expect}",
        signed_volume(&after)
    );
    let covered = 400.0 * MM * MM - corner_area(rv)
        + 2.0 * straight * rb
        + f64::from(SEGMENTS) / 2.0 * kernel::trig::sin(step()) * ((rv + rb).powi(2) - rv * rv);
    assert!(
        (up_face_area_at(&after, 4.0 * MM) - (3600.0 * MM * MM - covered)).abs() < AREA_EPS,
        "{what}: plate top area {} expected {}",
        up_face_area_at(&after, 4.0 * MM),
        3600.0 * MM * MM - covered
    );
    let (lo, hi) = z_span(&after, &vertical_round_faces(&after));
    assert!(
        (lo - (4.0 * MM + rb)).abs() < LOOKUP_EPS && (hi - 9.0 * MM).abs() < LOOKUP_EPS,
        "{what}: the vertical round runs {lo}..{hi}"
    );
    // The plate rail round the arc, at the arc's 7 angles.
    let axis = p3(10.0 * MM - rv, 10.0 * MM - rv, 4.0 * MM);
    for k in 0..=SEGMENTS {
        let a = step() * f64::from(k);
        let p = axis
            + Vec3::new(
                (rv + rb) * kernel::trig::cos(a),
                (rv + rb) * kernel::trig::sin(a),
                0.0,
            );
        assert!(
            vertex_near(&after, p, LOOKUP_EPS).is_some(),
            "{what}: no plate rail point {p:?}"
        );
    }
    assert_flat_end(
        &what,
        &after,
        rb,
        (10.0, -10.0),
        Vec3::new(1.0, 0.0, 0.0),
        Vec3::new(0.0, -1.0, 0.0),
    );
    assert_flat_end(
        &what,
        &after,
        rb,
        (-10.0, 10.0),
        Vec3::new(0.0, 1.0, 0.0),
        Vec3::new(-1.0, 0.0, 0.0),
    );
}

#[test]
fn a_one_millimeter_run_beside_a_one_millimeter_vertical_round_builds_with_flat_ends() {
    round_the_run_beside_a_rounded_vertical_edge(1.0 * MM, 1.0 * MM);
}

#[test]
fn a_one_millimeter_run_beside_a_half_millimeter_vertical_round_builds_with_flat_ends() {
    round_the_run_beside_a_rounded_vertical_edge(1.0 * MM, 0.5 * MM);
}

#[test]
fn a_half_millimeter_run_beside_a_one_millimeter_vertical_round_builds_with_flat_ends() {
    round_the_run_beside_a_rounded_vertical_edge(0.5 * MM, 1.0 * MM);
}

#[test]
fn a_half_millimeter_run_beside_a_half_millimeter_vertical_round_builds_with_flat_ends() {
    round_the_run_beside_a_rounded_vertical_edge(0.5 * MM, 0.5 * MM);
}

#[test]
fn a_base_edge_alone_beside_a_rounded_vertical_edge_never_smears_round_the_corner() {
    // With propagation off the pick stops where the arc starts. A refusal is
    // acceptable; a result must end flat there, square to the edge.
    for (rb, rv) in [(1.0, 1.0), (1.0, 0.5), (0.5, 1.0), (0.5, 0.5)] {
        let (rb, rv) = (rb * MM, rv * MM);
        let what = format!("edge alone {rb} beside vertical {rv}");
        let upright = round_vertical(&what, &boss(), 10.0, 10.0, rv);
        let (a, _) = edges_beside_the_arc(&upright, rv);
        let after = match upright.blend_edges(&round(vec![a], rb)) {
            Ok((after, _)) => after,
            Err(BlendError::RadiusTooLarge { max, limited_by }) => {
                assert!(max > 0.0, "{what}: a limit of {max} ({limited_by:?})");
                continue;
            }
            Err(_) => continue,
        };
        assert_clean(&what, &after);
        let start = 10.0 * MM - rv;
        let sagitta = rb.max(rv) * (1.0 - kernel::trig::cos(step() / 2.0));
        for v in after.vertices().values() {
            let p = v.position;
            assert!(
                vertex_near(&upright, p, LOOKUP_EPS).is_some() || p.y < start + sagitta,
                "{what}: new geometry past the arc's start at {p:?}"
            );
        }
        for p in [
            p3(10.0 * MM + rb, start, 4.0 * MM),
            p3(10.0 * MM, start, 4.0 * MM + rb),
        ] {
            assert!(
                vertex_near(&after, p, sagitta).is_some(),
                "{what}: the end is not square at {p:?}"
            );
        }
        let added = fillet_section(rb).0 * (20.0 * MM - rv);
        assert!(
            (signed_volume(&after) - signed_volume(&upright) - added).abs()
                < fillet_section(rb).0 * sagitta,
            "{what}: added {} expected {added}",
            signed_volume(&after) - signed_volume(&upright)
        );
    }
}

// ------------------------------------------------------------- over the end of a single base round

/// The point at angle `k` steps down the base round's end outline and `j`
/// steps round the vertical round's section: on the torus about the base
/// round's cylinder axis (along X at y = -10 mm - rb, z = 4 mm + rb) with
/// major radius rb + rv. `j = 0` is the rail on the base round's strip,
/// `j = 6` the rail on the wall x = 10.
fn torus_point(rb: f64, rv: f64, k: u32, j: u32) -> Point3 {
    let (t, a) = (step() * f64::from(k), step() * f64::from(j));
    let rho = rb + rv - rv * kernel::trig::cos(a);
    p3(
        10.0 * MM - rv + rv * kernel::trig::sin(a),
        -10.0 * MM - rb + rho * kernel::trig::cos(t),
        4.0 * MM + rb - rho * kernel::trig::sin(t),
    )
}

/// How far inside the old corner the rail on the wall reaches the plate.
fn wall_foot_inset(rb: f64, rv: f64) -> f64 {
    (2.0 * rb * rv + rv * rv).sqrt() - rb
}

/// A facet's sagitta along the torus's long way, and that plus its
/// section's.
fn sagittas(rb: f64, rv: f64) -> (f64, f64) {
    let s = 1.0 - kernel::trig::cos(step() / 2.0);
    ((rb + rv) * s, (rb + rv) * s + rv * s)
}

/// The wall W (x = 10): its rail curves down from the vertical round and
/// meets the base line, where W's base edge ends. Returns that foot.
fn assert_wall_rail(what: &str, o: &Object, rb: f64, rv: f64) -> Point3 {
    let (tol, _) = sagittas(rb, rv);
    let corner = p3(10.0 * MM, -10.0 * MM, 4.0 * MM);
    let walls = faces_in(o, Vec3::new(1.0, 0.0, 0.0), corner);
    assert_eq!(walls.len(), 1, "{what}: one wall W");
    let ring: Vec<Point3> = o.loop_positions(o.faces()[walls[0]].outer_loop).collect();
    let foot = ring
        .iter()
        .copied()
        .filter(|p| (p.z - 4.0 * MM).abs() < LOOKUP_EPS)
        .min_by(|a, b| a.y.total_cmp(&b.y))
        .unwrap_or_else(|| panic!("{what}: W does not reach the base line"));
    let expect = -10.0 * MM + wall_foot_inset(rb, rv);
    assert!(
        (foot.y - expect).abs() <= tol,
        "{what}: W's rail foot at y = {}, expected {expect} within {tol}",
        foot.y
    );
    assert!(
        edge_joins(o, foot, p3(10.0 * MM, 10.0 * MM, 4.0 * MM), LOOKUP_EPS),
        "{what}: W's base edge does not end at its rail's foot"
    );
    // The rail: every section above the plate puts its point on W.
    for k in 0..=SEGMENTS {
        let p = torus_point(rb, rv, k, SEGMENTS);
        if p.z > 4.0 * MM + tol {
            assert!(
                ring.iter().any(|q| q.approx_eq(p, tol)),
                "{what}: W's rail misses {p:?}"
            );
        }
    }
    // Nothing of W below the rail: no point nearer the base round's axis.
    for q in &ring {
        let d = ((q.y + 10.0 * MM + rb).powi(2) + (q.z - 4.0 * MM - rb).powi(2)).sqrt();
        assert!(
            d >= rb + rv - tol,
            "{what}: W reaches below its rail at {q:?}"
        );
    }
    foot
}

/// The rail on the base round's strip runs `rv` from W's plane, down the
/// strip's section to the plate rail. Returns its foot.
fn assert_strip_rail(what: &str, o: &Object, rb: f64, rv: f64) -> Point3 {
    let (tol, _) = sagittas(rb, rv);
    let rail: Vec<Point3> = (0..=SEGMENTS)
        .map(|k| {
            let p = torus_point(rb, rv, k, 0);
            vertex_near(o, p, tol).unwrap_or_else(|| panic!("{what}: no strip rail point {p:?}"))
        })
        .collect();
    for w in rail.windows(2) {
        assert!(
            edge_joins(o, w[0], w[1], LOOKUP_EPS),
            "{what}: the strip rail breaks between {:?} and {:?}",
            w[0],
            w[1]
        );
    }
    let foot = rail[SEGMENTS as usize];
    assert!(
        (foot.z - 4.0 * MM).abs() < LOOKUP_EPS && (foot.y + 10.0 * MM + rb).abs() <= tol,
        "{what}: the strip rail ends at {foot:?}, not on the plate rail"
    );
    // The plate rail ends there, rv from W's plane.
    assert!(
        edge_joins(
            o,
            p3(-10.0 * MM, -10.0 * MM - rb, 4.0 * MM),
            foot,
            LOOKUP_EPS
        ),
        "{what}: the plate rail does not end at the strip rail's foot"
    );
    foot
}

/// The plate cuts the torus piece in a curve running, along the plate
/// face's boundary, from the strip rail's foot to W's rail foot.
fn assert_plate_cut(what: &str, o: &Object, rb: f64, rv: f64, from: Point3, to: Point3) {
    let (_, tol) = sagittas(rb, rv);
    let plate = &o.faces()[up_face_at(o, 4.0 * MM)];
    let path = std::iter::once(plate.outer_loop)
        .chain(plate.inner_loops.iter().copied())
        .find_map(|l| {
            let mut ring: Vec<Point3> = o.loop_positions(l).collect();
            let start = ring.iter().position(|p| p.approx_eq(from, LOOKUP_EPS))?;
            ring.rotate_left(start);
            let end = ring.iter().position(|p| p.approx_eq(to, LOOKUP_EPS))?;
            let one: Vec<Point3> = ring[..=end].to_vec();
            let mut other: Vec<Point3> = ring[end..].to_vec();
            other.push(from);
            other.reverse();
            // The cut is the way that stays by the corner.
            let near = |way: &[Point3]| way.iter().all(|p| p.x > 10.0 * MM - rv - tol && p.y < 0.0);
            [one, other].into_iter().find(|w| near(w))
        })
        .unwrap_or_else(|| panic!("{what}: the plate has no cut from {from:?} to {to:?}"));
    let off = |p: Point3| {
        let rho = ((p.y + 10.0 * MM + rb).powi(2) + rb * rb).sqrt();
        (((rho - rb - rv).powi(2) + (p.x - 10.0 * MM + rv).powi(2)).sqrt() - rv).abs()
    };
    for w in path.windows(2) {
        for p in [w[0], w[0] + (w[1] - w[0]) * 0.5, w[1]] {
            assert!(
                off(p) <= tol && p.x <= 10.0 * MM + LOOKUP_EPS,
                "{what}: the plate cut leaves the torus by {} at {p:?}",
                off(p)
            );
        }
    }
}

/// Above the base round's height the ordinary vertical round; below it,
/// down the end outline, the faceted torus.
fn assert_torus_piece(what: &str, o: &Object, rb: f64, rv: f64) {
    let axis = (10.0 * MM - rv, -10.0 * MM + rv);
    for j in 0..=SEGMENTS {
        let a = step() * f64::from(j);
        for z in [4.0 * MM + rb, 9.0 * MM] {
            let p = p3(
                axis.0 + rv * kernel::trig::sin(a),
                axis.1 - rv * kernel::trig::cos(a),
                z,
            );
            assert!(
                vertex_near(o, p, LOOKUP_EPS).is_some(),
                "{what}: the vertical round misses {p:?}"
            );
        }
        for k in 0..=SEGMENTS {
            let p = torus_point(rb, rv, k, j);
            if p.z > 4.0 * MM + 1e-6 * MM {
                assert!(
                    vertex_near(o, p, LOOKUP_EPS).is_some(),
                    "{what}: the torus misses section {k} point {j} at {p:?}"
                );
            }
        }
    }
}

fn assert_rounded_end(what: &str, o: &Object, rb: f64, rv: f64) {
    let wall = assert_wall_rail(what, o, rb, rv);
    let strip = assert_strip_rail(what, o, rb, rv);
    assert_plate_cut(what, o, rb, rv, strip, wall);
    assert_torus_piece(what, o, rb, rv);
}

/// The solid expected of a base round of `rb` on the wall y = -10 and then
/// a vertical round of `rv` at (10, -10), made with booleans and no blend:
/// the boss with the base round's section, less the swept corner, joined to
/// the plate. Returns it before and after the corner comes off.
fn rounded_end_reference(rb: f64, rv: f64) -> (Object, Object) {
    let m = 0.2 * MM;
    // The boss and the base round's fill as one prism, drawn on x = -10 and
    // pushed to x = 10, its foot sunk into the plate.
    let at = |y: f64, z: f64| p3(-10.0 * MM, y, z);
    let mut ring = vec![
        at(-10.0 * MM - rb, 2.0 * MM),
        at(10.0 * MM, 2.0 * MM),
        at(10.0 * MM, 9.0 * MM),
        at(-10.0 * MM, 9.0 * MM),
    ];
    for k in 0..=SEGMENTS {
        // From up the wall, (0, rb), to out on the plate, (rb, 0).
        let a = std::f64::consts::PI + step() * f64::from(k);
        ring.push(at(
            -10.0 * MM - rb - rb * kernel::trig::cos(a),
            4.0 * MM + rb + rb * kernel::trig::sin(a),
        ));
    }
    let plane = kernel::Plane::from_point_normal(at(0.0, 0.0), Vec3::new(1.0, 0.0, 0.0)).unwrap();
    let mut s = kernel::Sketch::on_plane(plane);
    for i in 0..ring.len() {
        s.add_segment(ring[i], ring[(i + 1) % ring.len()]).unwrap();
    }
    let block = extrude_only_region(&s, 20.0 * MM);
    let mut plate = box_xyz(60.0 * MM, 60.0 * MM, 4.0 * MM);
    plate
        .apply_transform(&Transform::translation(Vec3::new(
            -30.0 * MM,
            -30.0 * MM,
            0.0,
        )))
        .unwrap();
    let join = |top: &Object| {
        Object::boolean(BooleanOp::Union, &plate, top, &Transform::IDENTITY)
            .expect("the rounded boss joins")
    };

    // The corner to take off: the section outside the vertical round, swept
    // from above the boss down to the base round and on round its axis. In
    // (rho from that axis, x).
    let mut section: Vec<(f64, f64)> = (0..=SEGMENTS)
        .map(|j| {
            let a = step() * f64::from(j);
            (
                rb + rv - rv * kernel::trig::cos(a),
                10.0 * MM - rv + rv * kernel::trig::sin(a),
            )
        })
        .collect();
    section.extend([
        (rb + rv, 10.0 * MM + m),
        (rb - m, 10.0 * MM + m),
        (rb - m, 10.0 * MM - rv),
    ]);
    let (ay, az) = (-10.0 * MM - rb, 4.0 * MM + rb);
    let mut points: Vec<Point3> = section
        .iter()
        .map(|&(rho, x)| p3(x, ay + rho, 10.0 * MM))
        .collect();
    for k in 0..=SEGMENTS {
        let t = step() * f64::from(k);
        points.extend(section.iter().map(|&(rho, x)| {
            p3(
                x,
                ay + rho * kernel::trig::cos(t),
                az - rho * kernel::trig::sin(t),
            )
        }));
    }
    // Past its low end the sweep runs straight on, clear of the block's face.
    points.extend(section.iter().map(|&(rho, x)| p3(x, ay - m, az - rho)));
    let n = section.len();
    let stations = points.len() / n;
    let mut faces: Vec<Vec<usize>> = Vec::new();
    for i in 0..stations - 1 {
        for j in 0..n {
            let l = (j + 1) % n;
            faces.push(vec![i * n + j, i * n + l, (i + 1) * n + l, (i + 1) * n + j]);
        }
    }
    faces.push((0..n).rev().collect());
    faces.push(((stations - 1) * n..stations * n).collect());
    let mut cutter = Object::from_polygons(&points, &faces).expect("the cutter");
    if signed_volume(&cutter) < 0.0 {
        for f in &mut faces {
            f.reverse();
        }
        cutter = Object::from_polygons(&points, &faces).expect("the cutter");
    }
    // The corner comes off the boss alone, whose foot is sunk into the
    // plate, so that joining the plate afterwards trims the cut there.
    let cut = Object::boolean(BooleanOp::Subtract, &block, &cutter, &Transform::IDENTITY)
        .expect("the corner comes off");
    (join(&block), join(&cut))
}

#[test]
fn reference_the_flat_end_check_matches_a_base_round_made_by_union() {
    for (rb, rv) in [(1.0, 0.5), (1.0, 1.0)] {
        let (based, _) = rounded_end_reference(rb * MM, rv * MM);
        assert_flat_end(
            "reference, far end",
            &based,
            rb * MM,
            (10.0, -10.0),
            Vec3::new(0.0, -1.0, 0.0),
            Vec3::new(1.0, 0.0, 0.0),
        );
    }
}

#[test]
fn reference_the_rounded_end_checks_match_a_solid_made_by_booleans() {
    for (rb, rv) in [(1.0, 0.5), (1.0, 1.0)] {
        let (rb, rv) = (rb * MM, rv * MM);
        let what = format!("reference {rb}, {rv}");
        let (_, after) = rounded_end_reference(rb, rv);
        assert_valid_solid(&after);
        assert_rounded_end(&what, &after, rb, rv);
    }
}

#[test]
fn reference_the_wall_foot_formula_gives_the_stated_distances() {
    assert!((wall_foot_inset(1.0 * MM, 0.5 * MM) - 0.118 * MM).abs() < 0.001 * MM);
    assert!((wall_foot_inset(1.0 * MM, 1.0 * MM) - 0.732 * MM).abs() < 0.001 * MM);
}

fn rails_over_the_end_of_a_single_base_round(rb: f64, rv: f64) {
    let what = format!("rounded end {rb}, {rv}");
    let (_, after) = vertical_after_one_base_round(rb, rv, 10.0, -10.0);
    assert_rounded_end(&what, &after, rb, rv);
}

#[test]
fn a_half_millimeter_vertical_round_over_a_base_rounds_end_runs_its_rails_to_the_plate() {
    rails_over_the_end_of_a_single_base_round(1.0 * MM, 0.5 * MM);
}

#[test]
fn a_one_millimeter_vertical_round_over_a_base_rounds_end_runs_its_rails_to_the_plate() {
    rails_over_the_end_of_a_single_base_round(1.0 * MM, 1.0 * MM);
}

// ------------------------------------------------------------- a tapered base round first

/// The boss with the base round on the wall y = -10 tapered from 1.5 mm at
/// the corner (-10, -10) to 0.5 mm at the corner (10, -10).
fn boss_with_tapered_base_round() -> Object {
    let o = boss();
    let base = base_edge(&o, 0);
    let mut spec = round(vec![base], 1.0 * MM);
    // The chain starts at the corner (10, -10).
    spec.handles = vec![
        kernel::RadiusHandle {
            at: 0.0,
            radius: 0.5 * MM,
        },
        kernel::RadiusHandle {
            at: 20.0 * MM,
            radius: 1.5 * MM,
        },
    ];
    let (after, _) = o.blend_edges(&spec).expect("the tapered base round");
    // The two ends are the sizes the specs below read them as.
    for (x, re) in [(10.0, 0.5), (-10.0, 1.5)] {
        let foot = p3(x * MM, -(10.0 + re) * MM, 4.0 * MM);
        assert!(
            after
                .vertices()
                .values()
                .any(|v| v.position.approx_eq(foot, LOOKUP_EPS)),
            "no plate rail end at {foot:?}"
        );
    }
    after
}

/// The volume a vertical round of `rv` takes off at the end of a base round
/// of `re`, and how far a tapered round's end may stand from that. Both come
/// from solids made by booleans, with no blend. At the end the taper's
/// section is the circle of `re`; within the vertical round's reach `rv` of
/// that end its size differs by at most `rv` times the taper's slope, so the
/// answer lies between the constant references that far either side, give or
/// take a facet.
fn tapered_end_removal(re: f64, rv: f64) -> (f64, f64) {
    let removed = |rb: f64| {
        let (before, after) = rounded_end_reference(rb, rv);
        signed_volume(&before) - signed_volume(&after)
    };
    let reach = rv * (1.0 * MM) / (20.0 * MM);
    let mid = removed(re);
    let spread = (removed(re - reach) - mid)
        .abs()
        .max((removed(re + reach) - mid).abs());
    (mid, spread + facet_volume(re, rv))
}

#[test]
fn reference_the_tapered_end_window_tells_a_round_stopped_at_the_junction_apart() {
    // The window above is narrower than the part of the answer that runs
    // down over the base round's end, so a round that stopped where that
    // end begins would fall outside it.
    for re in [0.5 * MM, 1.5 * MM] {
        let rv = 0.5 * MM;
        let (mid, tol) = tapered_end_removal(re, rv);
        let stopped = corner_area(rv) * (5.0 * MM - re);
        assert!(
            (mid - stopped).abs() > 2.0 * tol,
            "re {re}: removed {mid}, stopped {stopped}, window {tol}"
        );
    }
}

fn vertical_over_a_tapered_base_rounds_end(x: f64, re: f64) {
    let rv = 0.5 * MM;
    let based = boss_with_tapered_base_round();
    let v = vertical_edge(&based, x, -10.0);
    let (want, tol) = tapered_end_removal(re, rv);
    for (how, picked) in [
        ("the default pick", based.picked_edge(v, true)),
        ("the edge alone", vec![v]),
    ] {
        let what = format!("vertical at ({x}, -10) over the taper, {how}");
        let after = based
            .blend_edges(&round(picked, rv))
            .unwrap_or_else(|e| panic!("{what}: refused: {e:?}"))
            .0;
        assert_clean(&what, &after);
        assert!(
            kernel::patch::self_intersection_for_test(&after).is_none(),
            "{what}: self-intersects"
        );
        let got = signed_volume(&based) - signed_volume(&after);
        assert!(
            (got - want).abs() < tol,
            "{what}: removed {got} expected {want} within {tol}"
        );
        // Down from the top, over the base round's end, to the plate.
        let new: Vec<FaceId> = after
            .faces()
            .iter()
            .filter(|(id, f)| f.blend.is_some() && !based.faces().contains_key(*id))
            .map(|(id, _)| id)
            .collect();
        let (lo, hi) = z_span(&after, &new);
        assert!(
            (lo - 4.0 * MM).abs() < LOOKUP_EPS && (hi - 9.0 * MM).abs() < LOOKUP_EPS,
            "{what}: runs {lo}..{hi}"
        );
        assert!(
            (up_face_area_at(&after, 9.0 * MM) - (400.0 * MM * MM - corner_area(rv))).abs()
                < AREA_EPS,
            "{what}: top area"
        );
        assert_eq!(after.blend_features().len(), 2, "{what}: blends");
    }
}

#[test]
#[ignore = "open defect: a round cannot yet end over the tapered end of a neighboring round; it needs a new corner construction"]
fn a_vertical_boss_edge_rounds_down_over_the_small_end_of_a_tapered_base_round() {
    vertical_over_a_tapered_base_rounds_end(10.0, 0.5 * MM);
}

#[test]
#[ignore = "open defect: a round cannot yet end over the tapered end of a neighboring round; it needs a new corner construction"]
fn a_vertical_boss_edge_rounds_down_over_the_large_end_of_a_tapered_base_round() {
    vertical_over_a_tapered_base_rounds_end(-10.0, 1.5 * MM);
}

// ------------------------------------------------------------- the rail down the base round's end

/// The rail of the upright round on the base round's strip is a tangent
/// joint all the way down to the plate, the pieces beside the plate among
/// them: the facets there are cut by the plate, and the cut must not turn
/// the end of that rail into a crease.
#[test]
fn the_upright_rounds_rail_on_the_base_round_is_tangent_down_to_the_plate() {
    let mut wrong = Vec::new();
    for (rb, rv) in [(1.0, 1.0), (1.0, 0.5), (0.5, 1.0)] {
        let (_, o) = vertical_after_one_base_round(rb * MM, rv * MM, 10.0, -10.0);
        let mut rails = 0;
        for e in o.edges().keys() {
            let (f, g) = o.edge_faces_for_test(e).unwrap();
            let (ff, gf) = (&o.faces()[f], &o.faces()[g]);
            let two_blends = ff.blend.zip(gf.blend).is_some_and(|(a, b)| a.id != b.id);
            if !two_blends
                || ff.plane.normal().dot(gf.plane.normal()) <= kernel::trig::cos(10f64.to_radians())
            {
                continue;
            }
            rails += 1;
            if o.edge_smoothness(e) != EdgeSmoothness::Tangent {
                let (p, q) = o.edge_endpoints(e).unwrap();
                wrong.push(format!(
                    "base {rb} mm, upright {rv} mm: ({:.3}, {:.3}, {:.3}) - ({:.3}, {:.3}, {:.3}) mm reads {:?}",
                    p.x / MM,
                    p.y / MM,
                    p.z / MM,
                    q.x / MM,
                    q.y / MM,
                    q.z / MM,
                    o.edge_smoothness(e)
                ));
            }
        }
        assert!(
            rails > 0,
            "base {rb} mm, upright {rv} mm: no rail between the two rounds"
        );
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

// ------------------------------------------------------------- the short pieces beside the plate

/// The edge of `o` between the points `a` and `b`, given in millimeters to
/// the nearest micrometer.
fn edge_near(what: &str, o: &Object, a: [f64; 3], b: [f64; 3]) -> EdgeId {
    let near = |p: Point3, w: [f64; 3]| {
        (p.x / MM - w[0]).abs() < 1e-3
            && (p.y / MM - w[1]).abs() < 1e-3
            && (p.z / MM - w[2]).abs() < 1e-3
    };
    o.edges()
        .keys()
        .find(|&e| {
            let (p, q) = o.edge_endpoints(e).unwrap();
            (near(p, a) && near(q, b)) || (near(p, b) && near(q, a))
        })
        .unwrap_or_else(|| panic!("{what}: no edge from {a:?} to {b:?}"))
}

/// The pieces of the upright round's rail on the base round's strip that the
/// plate cuts into: (base size, upright size, ends), all in millimeters. At
/// base 0.5 and upright 1 there are two, the lower on a triangle.
type ShortPiece = (f64, f64, [f64; 3], [f64; 3]);

const SHORT_RAIL_PIECES: [ShortPiece; 4] = [
    (1.0, 0.5, [9.5, -11.0, 4.0], [9.5, -10.741, 4.034]),
    (1.0, 1.0, [9.0, -11.0, 4.0], [9.0, -10.741, 4.034]),
    (0.5, 1.0, [9.0, -10.5, 4.0], [9.0, -10.371, 4.017]),
    (0.5, 1.0, [9.0, -10.371, 4.017], [9.0, -10.25, 4.067]),
];

#[test]
fn each_short_rail_piece_beside_the_plate_reads_tangent() {
    let mut wrong = Vec::new();
    for (rb, rv, a, b) in SHORT_RAIL_PIECES {
        let what = format!("base {rb} mm, upright {rv} mm");
        let (_, o) = vertical_after_one_base_round(rb * MM, rv * MM, 10.0, -10.0);
        let e = edge_near(&what, &o, a, b);
        let (f, g) = o.edge_faces_for_test(e).unwrap();
        let (ff, gf) = (&o.faces()[f], &o.faces()[g]);
        assert!(
            ff.blend.zip(gf.blend).is_some_and(|(a, b)| a.id != b.id),
            "{what}: {a:?} - {b:?} is not between the two rounds"
        );
        let reads = o.edge_smoothness(e);
        if reads != EdgeSmoothness::Tangent {
            wrong.push(format!("{what}: {a:?} - {b:?} reads {reads:?}"));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// Where the plate cuts the upright round at between 23 and 39 degrees, the
/// edge on the plate is a crease.
#[test]
fn the_plate_cut_between_23_and_39_degrees_stays_a_crease() {
    // The cosines of 23 and 39 degrees.
    let (shallow, steep) = (0.920_504_9, 0.777_146_0);
    for (rb, rv) in [(1.0, 0.5), (1.0, 1.0), (0.5, 1.0)] {
        let what = format!("base {rb} mm, upright {rv} mm");
        let (_, o) = vertical_after_one_base_round(rb * MM, rv * MM, 10.0, -10.0);
        let mut creases = 0;
        for e in o.edges().keys() {
            let (p, q) = o.edge_endpoints(e).unwrap();
            if [p, q].iter().any(|p| (p.z - 4.0 * MM).abs() > LOOKUP_EPS) {
                continue;
            }
            let (f, g) = o.edge_faces_for_test(e).unwrap();
            let (ff, gf) = (&o.faces()[f], &o.faces()[g]);
            let (strip, plate) = match (ff.blend, gf.blend) {
                (Some(_), None) => (ff, gf),
                (None, Some(_)) => (gf, ff),
                _ => continue,
            };
            let cos = strip.plane.normal().dot(plate.plane.normal());
            if strip.surface.is_some() || cos > shallow || cos < steep {
                continue;
            }
            creases += 1;
            assert_eq!(o.edge_smoothness(e), EdgeSmoothness::Hard, "{what}");
        }
        assert!(creases > 0, "{what}: no cut edge between 23 and 39 degrees");
    }
}

/// A rail piece beside the plate is tangent only because the two rounds are:
/// with the base round's facet across it claiming instead a sphere that runs
/// through the same arc but meets the upright round at a real angle, the
/// piece is a crease, claim or no claim on the other side.
#[test]
fn a_real_crease_across_a_facet_with_no_claim_stays_hard() {
    for (rb, rv, a, b) in SHORT_RAIL_PIECES {
        let what = format!("base {rb} mm, upright {rv} mm: {a:?} - {b:?}");
        let (_, o) = vertical_after_one_base_round(rb * MM, rv * MM, 10.0, -10.0);
        let e = edge_near(&what, &o, a, b);
        let (f, g) = o.edge_faces_for_test(e).unwrap();
        let base = if o.faces()[f].surface.is_some() { f } else { g };
        let Some(kernel::SurfaceRef::Cylinder {
            axis_point, radius, ..
        }) = o.faces()[base].surface
        else {
            panic!("{what}: the base round's facet claims no cylinder");
        };
        let (p, q) = o.edge_endpoints(e).unwrap();
        // The sphere's center slid along the base round's axis from the
        // rail's plane by `slide` radii: the normals part by 20 degrees
        // (tan 20) and by 45 degrees.
        for slide in [0.363_970_234, 1.0] {
            let sphere = kernel::SurfaceRef::Sphere {
                center: Point3::new(p.x + slide * radius, axis_point.y, axis_point.z),
                radius: radius * (1.0_f64 + slide * slide).sqrt(),
            };
            for x in [p, q] {
                assert!(sphere.distance(x).abs() < 1e-12, "{what}: off the sphere");
            }
            let mut creased = o.clone();
            creased.set_face_surface_for_test(base, Some(sphere));
            assert_eq!(
                creased.edge_smoothness(e),
                EdgeSmoothness::Hard,
                "{what}: slid {slide}"
            );
        }
    }
}

/// Each short rail piece with the base round's facet across it claiming a
/// sphere through the same arc, whose normals part from the base round's by 2
/// degrees: further from the unclaimed facet's normal when `with_the_turn`,
/// so that the upright strip turns 2 degrees on across the rail, and nearer
/// to it otherwise, a 2 degree fold back. Either is a crease.
fn assert_a_two_degree_crease_stays_hard(with_the_turn: bool) {
    // The tangent of 2 degrees.
    let tan = 0.034_920_769_491_747_73;
    let mut wrong = Vec::new();
    for (rb, rv, a, b) in SHORT_RAIL_PIECES {
        let what = format!("base {rb} mm, upright {rv} mm: {a:?} - {b:?}");
        let (_, o) = vertical_after_one_base_round(rb * MM, rv * MM, 10.0, -10.0);
        let e = edge_near(&what, &o, a, b);
        let (f, g) = o.edge_faces_for_test(e).unwrap();
        let (base, bare) = if o.faces()[f].surface.is_some() {
            (f, g)
        } else {
            (g, f)
        };
        let Some(
            cylinder @ kernel::SurfaceRef::Cylinder {
                axis_point, radius, ..
            },
        ) = o.faces()[base].surface
        else {
            panic!("{what}: the base round's facet claims no cylinder");
        };
        let (p, q) = o.edge_endpoints(e).unwrap();
        // The unclaimed facet leans toward +x from the base round, whose
        // normals here point in toward its axis: so do the sphere's, and a
        // center slid toward -x tips them away from the facet's.
        let slide = if with_the_turn { -tan } else { tan };
        let sphere = kernel::SurfaceRef::Sphere {
            center: Point3::new(p.x + slide * radius, axis_point.y, axis_point.z),
            radius: radius * (1.0_f64 + slide * slide).sqrt(),
        };
        let facet = o.faces()[bare].plane.normal();
        for x in [p, q] {
            assert!(sphere.distance(x).abs() < 1e-12, "{what}: off the sphere");
            let outward = |s: &kernel::SurfaceRef| {
                let n = s.normal_at(x).unwrap();
                if n.dot(facet) < 0.0 { -n } else { n }
            };
            let (was, now) = (outward(&cylinder), outward(&sphere));
            // The chord of 2 degrees between unit normals.
            assert!(
                ((was - now).length() - 0.034_904_812_874_567).abs() < 1e-9,
                "{what}: not 2 degrees"
            );
            assert_eq!(
                (now - facet).length() > (was - facet).length(),
                with_the_turn,
                "{what}: tipped the other way"
            );
        }
        let mut creased = o.clone();
        creased.set_face_surface_for_test(base, Some(sphere));
        let reads = creased.edge_smoothness(e);
        if reads != EdgeSmoothness::Hard {
            wrong.push(format!("{what} reads {reads:?}"));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

#[test]
fn a_two_degree_crease_the_way_the_unclaimed_strip_turns_stays_hard() {
    assert_a_two_degree_crease_stays_hard(true);
}

#[test]
fn a_two_degree_crease_against_the_unclaimed_strips_turn_stays_hard() {
    assert_a_two_degree_crease_stays_hard(false);
}
