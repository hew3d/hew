//! A tangent chain keeps its convexity: a propagating pick stops where the
//! next edge folds the other way. A round on one base edge of a boss runs
//! out into the next wall and leaves a flat ear there, whose outline is
//! convex and tangent to the wall's concave base edge by the round's own
//! rail. Following it would take a pick from an inside corner up onto an
//! outside one.
//!
//! The boss is a 20 mm square, 5 mm tall, on a 60 mm plate 4 mm thick.
//! Its first wall (y = -10 mm) carries a 1 mm, 6-segment round at its base.

use crate::common;

use common::curves::*;
use kernel::{
    BlendId, BlendKind, BlendProfile, BlendRole, BlendSpec, BlendTag, BooleanOp, Convexity,
    CornerStyle, EdgeId, EdgeSmoothness, FaceId, Object, Point3, SurfaceRef, Transform, Vec3,
};
use std::collections::BTreeSet;

const MM: f64 = 1e-3;
/// Facets in the round's quarter turn.
const SEGMENTS: u32 = 6;
/// The volume a 1 mm, 6-segment round adds along 20 mm of the base: the
/// section between the wall, the plate and the chords, times the length.
const ADDED: f64 = 4.470857e-9;

fn pt(x: f64, y: f64, z: f64) -> Point3 {
    p3(x * MM, y * MM, z * MM)
}

/// An axis-aligned box from `lo` to `hi`, in millimeters.
fn block(lo: (f64, f64, f64), hi: (f64, f64, f64)) -> Object {
    let mut b = box_xyz((hi.0 - lo.0) * MM, (hi.1 - lo.1) * MM, (hi.2 - lo.2) * MM);
    b.apply_transform(&Transform::translation(Vec3::new(
        lo.0 * MM,
        lo.1 * MM,
        lo.2 * MM,
    )))
    .unwrap();
    b
}

fn union(a: &Object, b: &Object) -> Object {
    Object::boolean(BooleanOp::Union, a, b, &Transform::IDENTITY).unwrap()
}

/// The plate, 60 mm square from z = 0 to 4 mm.
fn plate() -> Object {
    block((-30.0, -30.0, 0.0), (30.0, 30.0, 4.0))
}

/// The plate with the plain square boss: from 2 mm into the plate to 5 mm
/// above it.
fn boss() -> Object {
    union(&plate(), &block((-10.0, -10.0, 2.0), (10.0, 10.0, 9.0)))
}

/// Point `k` of the round's end section on the side wall at `x`: `k` = 0 on
/// the plate rail, `k` = [`SEGMENTS`] on the wall rail.
fn arc_point(x: f64, k: u32) -> Point3 {
    match k {
        0 => pt(x, -11.0, 4.0),
        k if k == SEGMENTS => pt(x, -10.0, 5.0),
        k => {
            let a = std::f64::consts::FRAC_PI_2 * f64::from(k) / f64::from(SEGMENTS);
            pt(x, -11.0 + kernel::trig::sin(a), 5.0 - kernel::trig::cos(a))
        }
    }
}

/// The boss with the 1 mm round already on its first base edge, built from
/// faces with no blend call: the boss is a prism along x whose section has
/// the round's chords between the plate and the first wall, so each side
/// wall (x = ±10 mm) gains the flat ear that caps the round, the corner
/// vertex under it is gone and the side wall's base edge runs 21 mm. The
/// strip facets carry the claim and the tags a rolling-ball round stamps.
pub fn ear_boss() -> Object {
    // The section in (y, z), counterclockwise seen from +x.
    let mut section: Vec<(f64, f64)> = vec![(-11.0 * MM, 2.0 * MM)];
    section.extend((0..=SEGMENTS).map(|k| {
        let p = arc_point(0.0, k);
        (p.y, p.z)
    }));
    section.push((-10.0 * MM, 9.0 * MM));
    section.push((10.0 * MM, 9.0 * MM));
    section.push((10.0 * MM, 2.0 * MM));
    if signed_area(&section) < 0.0 {
        section.reverse();
    }
    // Extruded along +z, then the axes cycled, (a, b, c) -> (c, a, b),
    // which keeps orientation and every coordinate exact.
    let (points, faces) = prism(&section, 20.0 * MM).to_polygons();
    let points: Vec<Point3> = points
        .iter()
        .map(|p| p3(p.z - 10.0 * MM, p.x, p.y))
        .collect();
    let bar = Object::from_polygons(&points, &faces).unwrap();
    let mut obj = union(&plate(), &bar);

    let claim = SurfaceRef::Cylinder {
        axis_point: pt(0.0, -11.0, 5.0),
        axis: Vec3::new(1.0, 0.0, 0.0),
        radius: MM,
    };
    let within = |p: Point3| {
        p.y >= -11.0 * MM - LOOKUP_EPS
            && p.y <= -10.0 * MM + LOOKUP_EPS
            && p.z >= 4.0 * MM - LOOKUP_EPS
            && p.z <= 5.0 * MM + LOOKUP_EPS
    };
    let strip: Vec<FaceId> = obj
        .faces()
        .iter()
        .filter(|(_, f)| {
            f.plane.normal().x.abs() < 0.5 && obj.loop_positions(f.outer_loop).all(within)
        })
        .map(|(id, _)| id)
        .collect();
    assert_eq!(strip.len(), SEGMENTS as usize, "the fixture's strip");
    for f in strip {
        obj.set_face_surface_for_test(f, Some(claim));
        obj.set_face_blend_for_test(
            f,
            Some(BlendTag {
                id: BlendId(1),
                kind: BlendKind::Fillet,
                role: BlendRole::Strip,
            }),
        );
    }
    obj
}

/// The shoelace area of a closed ring, positive when counterclockwise.
fn signed_area(ring: &[(f64, f64)]) -> f64 {
    (0..ring.len())
        .map(|i| {
            let (a, b) = (ring[i], ring[(i + 1) % ring.len()]);
            a.0 * b.1 - b.0 * a.1
        })
        .sum::<f64>()
        / 2.0
}

fn round(edges: Vec<EdgeId>) -> BlendSpec {
    BlendSpec {
        pick: None,
        edges,
        profile: BlendProfile::Round {
            radius: MM,
            segments: SEGMENTS,
        },
        primary: None,
        corners: CornerStyle::Default,
        stops: None,
        handles: Vec::new(),
    }
}

/// The boss's first base edge, on its y = -10 mm wall.
fn first_base_edge(obj: &Object) -> EdgeId {
    edge_between(obj, pt(-10.0, -10.0, 4.0), pt(10.0, -10.0, 4.0))
}

/// [`boss`] with its first base edge rounded by the blend operation.
fn blended_boss() -> Object {
    let b = boss();
    let e = first_base_edge(&b);
    let (after, _) = b
        .blend_edges(&round(vec![e]))
        .expect("one base edge of a boss rounds");
    after
}

/// The base edge on the side wall at `x`, which the round's ear has
/// lengthened to 21 mm.
fn next_base_edge(obj: &Object, x: f64) -> EdgeId {
    edge_between(obj, pt(x, -11.0, 4.0), pt(x, 10.0, 4.0))
}

/// The vertical corner edge above the ear on the side wall at `x`.
fn vertical_edge(obj: &Object, x: f64) -> EdgeId {
    edge_between(obj, pt(x, -10.0, 5.0), pt(x, -10.0, 9.0))
}

/// The ear's outline on the side wall at `x`, from the plate rail up.
fn ear_outline(obj: &Object, x: f64) -> Vec<EdgeId> {
    (0..SEGMENTS)
        .map(|k| edge_between(obj, arc_point(x, k), arc_point(x, k + 1)))
        .collect()
}

fn set(edges: &[EdgeId]) -> BTreeSet<EdgeId> {
    edges.iter().copied().collect()
}

// ------------------------------------------------------------- the checks

/// What the geometry of a boss with one base round is: the strip's rails
/// are structure lines, the ear's outline folds outward and the side wall's
/// base edge folds inward.
fn assert_is_the_ear_geometry(obj: &Object) {
    assert_valid_solid(obj);
    let added = signed_volume(obj) - signed_volume(&boss());
    assert!(
        (added - ADDED).abs() < 1e-14,
        "the round adds its section along the edge: {added:e}"
    );
    for (a, b) in [
        (pt(-10.0, -11.0, 4.0), pt(10.0, -11.0, 4.0)),
        (pt(-10.0, -10.0, 5.0), pt(10.0, -10.0, 5.0)),
    ] {
        let rail = edge_between(obj, a, b);
        assert_eq!(obj.edge_smoothness(rail), EdgeSmoothness::Tangent, "rail");
    }
    for x in [10.0, -10.0] {
        for e in ear_outline(obj, x) {
            assert_eq!(obj.edge_convexity(e), Some(Convexity::Convex), "ear {x}");
        }
        assert_eq!(
            obj.edge_convexity(next_base_edge(obj, x)),
            Some(Convexity::Concave),
            "base {x}"
        );
        assert_eq!(
            obj.edge_convexity(vertical_edge(obj, x)),
            Some(Convexity::Convex),
            "vertical {x}"
        );
    }
}

fn assert_next_base_edge_picks_itself(obj: &Object) {
    for x in [10.0, -10.0] {
        let e = next_base_edge(obj, x);
        assert_eq!(obj.logical_edge(e, true), vec![e], "logical edge, wall {x}");
        assert_eq!(obj.picked_edge(e, true), vec![e], "pick, wall {x}");
    }
}

/// The vertical edge and the outline of the round's end on its wall are one
/// chain, all convex, from whichever of them is clicked.
fn assert_vertical_edge_picks_itself_and_the_outline(obj: &Object) {
    for x in [10.0, -10.0] {
        let mut expected = ear_outline(obj, x);
        expected.push(vertical_edge(obj, x));
        for &e in &expected {
            let picked = obj.picked_edge(e, true);
            assert_eq!(picked.len(), expected.len(), "wall {x}: {picked:?}");
            assert_eq!(set(&picked), set(&expected), "wall {x}");
            assert_eq!(obj.logical_edge(e, true), picked, "wall {x}");
        }
    }
}

/// What a corner re-solve pass does with the edge it was asked for: finds
/// the edge lying along the original second base edge and expands it with
/// propagation. It must not carry on round the ear.
fn assert_a_re_solve_expansion_stays_on_the_base(obj: &Object) {
    for x in [10.0, -10.0] {
        let along: Vec<EdgeId> = obj
            .sharp_edges()
            .into_iter()
            .filter(|&e| {
                let (p, q) = obj.edge_endpoints(e).unwrap();
                [p, q].iter().all(|r| {
                    (r.x - x * MM).abs() <= LOOKUP_EPS && (r.z - 4.0 * MM).abs() <= LOOKUP_EPS
                }) && p.y.max(q.y) <= 10.0 * MM + LOOKUP_EPS
                    && p.y.min(q.y) >= -11.0 * MM - LOOKUP_EPS
            })
            .collect();
        assert!(!along.is_empty());
        let mut expanded = BTreeSet::new();
        for &e in &along {
            expanded.extend(obj.logical_edge(e, true));
        }
        assert_eq!(expanded, set(&along), "wall {x}");
    }
}

/// No propagating chain of the object holds both an inside and an outside
/// edge.
fn assert_every_chain_keeps_its_convexity(obj: &Object) {
    for e in obj.sharp_edges() {
        let chain = obj.logical_edge(e, true);
        for &o in &chain {
            assert_eq!(
                obj.edge_convexity(o),
                obj.edge_convexity(e),
                "the chain from {:?} mixes convexity",
                obj.edge_endpoints(e)
            );
        }
    }
}

// --------------------------------------------------- the ear, built by hand

#[test]
fn the_hand_built_ear_has_the_geometry_of_a_boss_with_one_base_round() {
    assert_is_the_ear_geometry(&ear_boss());
}

#[test]
fn on_a_hand_built_ear_the_next_base_edge_picks_itself_alone() {
    assert_next_base_edge_picks_itself(&ear_boss());
}

#[test]
fn on_a_hand_built_ear_the_vertical_edge_picks_itself_and_the_end_outline() {
    assert_vertical_edge_picks_itself_and_the_outline(&ear_boss());
}

#[test]
fn on_a_hand_built_ear_a_re_solve_expansion_stays_on_the_base_edge() {
    assert_a_re_solve_expansion_stays_on_the_base(&ear_boss());
}

#[test]
fn on_a_hand_built_ear_no_chain_mixes_inside_and_outside_edges() {
    assert_every_chain_keeps_its_convexity(&ear_boss());
}

// ----------------------------------------- the same through the blend call

#[test]
fn a_blended_base_edge_leaves_the_ear_geometry() {
    assert_is_the_ear_geometry(&blended_boss());
}

#[test]
fn after_one_base_round_the_next_base_edge_picks_itself_alone() {
    assert_next_base_edge_picks_itself(&blended_boss());
}

#[test]
fn after_one_base_round_the_vertical_edge_picks_itself_and_the_end_outline() {
    assert_vertical_edge_picks_itself_and_the_outline(&blended_boss());
}

#[test]
fn after_one_base_round_a_re_solve_expansion_stays_on_the_base_edge() {
    assert_a_re_solve_expansion_stays_on_the_base(&blended_boss());
}

#[test]
fn after_one_base_round_no_chain_mixes_inside_and_outside_edges() {
    assert_every_chain_keeps_its_convexity(&blended_boss());
}

#[test]
fn rounding_the_next_base_edge_as_picked_gives_both_edges_rounded_together() {
    let first = blended_boss();
    let picked = first.picked_edge(next_base_edge(&first, 10.0), true);
    let (second, _) = first
        .blend_edges(&round(picked))
        .expect("the second base edge rounds as picked");
    assert_valid_solid(&second);

    let b = boss();
    let both = vec![
        first_base_edge(&b),
        edge_between(&b, pt(10.0, -10.0, 4.0), pt(10.0, 10.0, 4.0)),
    ];
    let (together, _) = b
        .blend_edges(&round(both))
        .expect("two adjacent base edges round together");
    assert_eq!(second.faces().len(), together.faces().len());
    let (one, two) = (signed_volume(&second), signed_volume(&together));
    assert!((one - two).abs() < 1e-14, "{one:e} against {two:e}");
}

// ------------------------------------------------- a true tangent corner

/// The plate with the square boss joined to a drawn circle of radius 10 mm
/// centered on the middle of its x = +10 mm wall, so the circle runs on
/// tangentially from both y walls.
fn boss_with_a_round_end() -> Object {
    // The disc spans z = 2 to 9 mm, as the square does.
    let disc = Object::from_extrusion(
        &circle_profile(pt(10.0, 0.0, 2.0), Vec3::new(0.0, 0.0, 1.0), 10.0 * MM, 24),
        7.0 * MM,
    )
    .unwrap();
    let square = block((-10.0, -10.0, 2.0), (10.0, 10.0, 9.0));
    union(&plate(), &union(&square, &disc))
}

#[test]
fn a_base_chain_still_runs_round_a_tangent_corner() {
    let obj = boss_with_a_round_end();
    assert_valid_solid(&obj);
    let base: BTreeSet<EdgeId> = sharp_edges_at_height(&obj, 4.0 * MM)
        .into_iter()
        .filter(|&e| obj.edge_convexity(e) == Some(Convexity::Concave))
        .collect();
    let straight = edge_between(&obj, pt(-10.0, -10.0, 4.0), pt(10.0, -10.0, 4.0));
    let other = edge_between(&obj, pt(-10.0, 10.0, 4.0), pt(10.0, 10.0, 4.0));
    // Both straight walls and the half circle's twelve facets.
    let picked = obj.picked_edge(straight, true);
    assert_eq!(picked.len(), 14, "{picked:?}");
    assert!(picked.contains(&other), "the chain reaches the far wall");
    assert!(set(&picked).is_subset(&base));
    assert_eq!(obj.picked_edge(straight, false), vec![straight]);
}
