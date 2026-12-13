//! Executable specs for radius points kept through an edit of an earlier
//! blend.
//!
//! A round with radius points inside its chain has the profile's radius at
//! the chain's ends and the points' radii where the points stand. When an
//! earlier blend beside it is removed or resized, the chain grows or
//! shrinks: each point keeps its place in space and its radius, and the
//! ends still take the profile's radius. The result is the solid made by
//! asking for the same thing without ever having had the old blend.
//!
//! The fixture is the 1 m cube: a chamfer on the upright edge at (1, 0),
//! a round on the top front edge, from (0, 0, 1) toward +x.

use crate::common;

use common::curves::*;
use kernel::{BlendId, BlendProfile, BlendSpec, CornerStyle, EdgeId, Object, Point3, RadiusHandle};

fn spec(edges: Vec<EdgeId>, profile: BlendProfile) -> BlendSpec {
    BlendSpec {
        pick: None,
        edges,
        profile,
        primary: None,
        corners: CornerStyle::Default,
        stops: None,
        handles: Vec::new(),
    }
}

fn chamfer(d: f64) -> BlendProfile {
    BlendProfile::Chamfer {
        setback_a: d,
        setback_b: d,
    }
}

/// A 0.05 m round with a radius point at each of `points`, `(x, radius)`.
type Points = [(f64, f64); 2];

/// Interior points that differ steeply, and interior points that differ a
/// little: the first extrapolated to the chain's ends goes below zero, the
/// second stays positive and so would build something else.
const STEEP: Points = [(0.3, 0.03), (0.5, 0.08)];
const GENTLE: Points = [(0.3, 0.05), (0.5, 0.06)];

/// Rounds the top front edge, which runs from x = 0 to `end`.
fn round_front(obj: &Object, end: f64, points: Points) -> (Object, BlendId) {
    let edge = edge_between(obj, p3(0.0, 0.0, 1.0), p3(end, 0.0, 1.0));
    let mut s = spec(
        vec![edge],
        BlendProfile::Round {
            radius: 0.05,
            segments: 6,
        },
    );
    s.handles = points
        .iter()
        .map(|&(at, radius)| RadiusHandle { at, radius })
        .collect();
    let (out, report) = obj
        .blend_edges(&s)
        .unwrap_or_else(|e| panic!("round {points:?} to x = {end}: {e:?}"));
    (out, report.blends[0])
}

fn chamfer_upright(obj: &Object, d: f64) -> (Object, BlendId) {
    let edge = edge_between(obj, p3(1.0, 0.0, 0.0), p3(1.0, 0.0, 1.0));
    let (out, report) = obj
        .blend_edges(&spec(vec![edge], chamfer(d)))
        .unwrap_or_else(|e| panic!("chamfer {d}: {e:?}"));
    (out, report.blends[0])
}

/// The radius points stand at the x asked for: each leaves a vertex there
/// on the round's rail, at its radius back from the front wall.
fn assert_points_stand(obj: &Object, points: Points, what: &str) {
    for (x, r) in points {
        let want: Point3 = p3(x, r, 1.0);
        assert!(
            obj.vertices()
                .values()
                .any(|v| v.position.approx_eq(want, 1e-9)),
            "{what}: no rail vertex at {want:?}"
        );
    }
}

fn same(a: &Object, b: &Object) -> bool {
    kernel::same_geometry_for_test(a, b, kernel::tol::BLEND_VERIFY)
}

/// The chamfer first, the round on the shortened edge after it, and the two
/// blends' ids.
fn chamfer_then_round(points: Points) -> (Object, BlendId) {
    let (c, chamfered) = chamfer_upright(&unit_box(), 0.15);
    let (both, _) = round_front(&c, 0.85, points);
    assert_points_stand(&both, points, "as made");
    (both, chamfered)
}

fn removing_the_chamfer(points: Points) {
    let (both, chamfered) = chamfer_then_round(points);
    let (got, _) = both
        .remove_blend_for_test(chamfered)
        .unwrap_or_else(|e| panic!("remove: {e:?}"));
    assert_valid_solid(&got);
    assert_points_stand(&got, points, "after removing the chamfer");
    let (want, _) = round_front(&unit_box(), 1.0, points);
    assert!(
        same(&got, &want),
        "not the round alone with the same points"
    );
}

fn resizing_the_chamfer(points: Points, d: f64) {
    let (both, chamfered) = chamfer_then_round(points);
    let (got, _) = both
        .resize_blend_for_test(chamfered, &chamfer(d))
        .unwrap_or_else(|e| panic!("resize to {d}: {e:?}"));
    assert_valid_solid(&got);
    assert_points_stand(&got, points, "after resizing the chamfer");
    let (c, _) = chamfer_upright(&unit_box(), d);
    let (want, _) = round_front(&c, 1.0 - d, points);
    assert!(same(&got, &want), "not what chamfering {d} first makes");
}

fn chamfer_after_the_round(points: Points) {
    let (r, _) = round_front(&unit_box(), 1.0, points);
    let edge = edge_between(&r, p3(1.0, 0.0, 0.0), p3(1.0, 0.0, 0.95));
    let (got, _) = r
        .blend_edges(&spec(vec![edge], chamfer(0.15)))
        .unwrap_or_else(|e| panic!("chamfer after the round: {e:?}"));
    assert_valid_solid(&got);
    assert_points_stand(&got, points, "after the later chamfer");
    let (want, _) = chamfer_then_round(points);
    assert!(same(&got, &want), "not what chamfering first makes");
}

#[test]
fn reference_removing_a_chamfer_beside_a_plain_round_leaves_it_alone() {
    let (c, chamfered) = chamfer_upright(&unit_box(), 0.15);
    let edge = edge_between(&c, p3(0.0, 0.0, 1.0), p3(0.85, 0.0, 1.0));
    let plain = BlendProfile::Round {
        radius: 0.05,
        segments: 6,
    };
    let (both, _) = c.blend_edges(&spec(vec![edge], plain.clone())).unwrap();
    let (got, _) = both.remove_blend_for_test(chamfered).unwrap();
    let obj = unit_box();
    let edge = edge_between(&obj, p3(0.0, 0.0, 1.0), p3(1.0, 0.0, 1.0));
    let (want, _) = obj.blend_edges(&spec(vec![edge], plain)).unwrap();
    assert!(same(&got, &want));
}

/// What the specs below compare against builds today.
#[test]
fn reference_the_rounds_compared_against_build_with_their_points_in_place() {
    for points in [STEEP, GENTLE] {
        let (alone, _) = round_front(&unit_box(), 1.0, points);
        assert_valid_solid(&alone);
        assert_points_stand(&alone, points, "alone");
        for d in [0.1, 0.15, 0.2] {
            let (c, _) = chamfer_upright(&unit_box(), d);
            let (both, _) = round_front(&c, 1.0 - d, points);
            assert_valid_solid(&both);
            assert_points_stand(&both, points, "after a chamfer");
        }
    }
}

#[test]
fn removing_an_earlier_chamfer_keeps_steep_radius_points_where_they_stand() {
    removing_the_chamfer(STEEP);
}

#[test]
fn removing_an_earlier_chamfer_keeps_gentle_radius_points_where_they_stand() {
    removing_the_chamfer(GENTLE);
}

#[test]
fn shrinking_an_earlier_chamfer_keeps_steep_radius_points_where_they_stand() {
    resizing_the_chamfer(STEEP, 0.1);
}

#[test]
fn growing_an_earlier_chamfer_keeps_steep_radius_points_where_they_stand() {
    resizing_the_chamfer(STEEP, 0.2);
}

#[test]
fn resizing_an_earlier_chamfer_keeps_gentle_radius_points_where_they_stand() {
    resizing_the_chamfer(GENTLE, 0.1);
}

#[test]
fn a_chamfer_after_a_round_keeps_its_steep_radius_points_where_they_stand() {
    chamfer_after_the_round(STEEP);
}

#[test]
fn a_chamfer_after_a_round_keeps_its_gentle_radius_points_where_they_stand() {
    chamfer_after_the_round(GENTLE);
}
