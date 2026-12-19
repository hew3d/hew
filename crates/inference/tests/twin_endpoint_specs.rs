//! Specs for the yielded Object edge on a detached sketch's ENDPOINT lying on
//! an Object edge (a partial twin: a Line from a box corner to the edge's
//! midpoint, then Esc). The audited behavior: the twin's endpoint outranks the
//! Object's OnEdge/Midpoint by kind, carries no provenance, and so gives a
//! draw no boundary. Ruled: a detached sketch's endpoint at a point on an
//! Object edge carries that edge in `yielded_object_edge`; the primary
//! provenance (kind, point, `source`, `sketch_source`) stays as it is today;
//! nothing else changes.
//!
//! `a_partial_twins_midpoint_that_beats_the_object_edge_carries_it` pins the
//! audit's probe and passes today. The endpoint specs marked "carries" fail
//! until the endpoint carries the record; the "carries nothing" ones pass today
//! and must keep passing.

#[path = "twin_tie_pins.rs"]
#[allow(dead_code)]
mod pins;

use inference::{ElementRef, InferenceScene, Snap, SnapKind};
use kernel::{Point3, SketchEdgeId};
use pins::*;

/// A ray from in front and above that strikes the point `at`.
fn toward(scene: &InferenceScene, at: Point3) -> Snap {
    snap_toward(scene, Point3::new(at.x, -4.0, 5.0), at)
}

fn assert_carries_edge(snap: &Snap) {
    let y = snap
        .yielded_object_edge
        .unwrap_or_else(|| panic!("the snap must carry the Object edge: {snap:?}"));
    assert!(matches!(y.element, ElementRef::Edge(_)), "{y:?}");
    assert_eq!(y.object, kernel::ObjectId::default());
}

/// Primary provenance of a sketch endpoint snap: a bare Endpoint, no source
/// and no sketch source, exactly as before the record existed.
fn assert_primary_is_bare_endpoint(snap: &Snap, at: Point3) {
    assert_eq!(snap.kind, SnapKind::Endpoint, "{snap:?}");
    assert!(snap.source.is_none(), "{snap:?}");
    assert!(snap.sketch_source.is_none(), "{snap:?}");
    assert!((snap.position - at).length() < 1e-9, "{snap:?}");
}

#[test]
fn a_partial_twins_midpoint_that_beats_the_object_edge_carries_it() {
    // Twin 0.2..0.5 on the top front edge; cursor at x = 0.3, near the twin's
    // midpoint (x = 0.35). The twin's Midpoint wins on kind rank and carries
    // the Object edge its OnEdge tie recorded.
    let scene = scene_with_twins(&[(1, Point3::new(0.2, 0.0, 1.0), Point3::new(0.5, 0.0, 1.0))]);
    let snap = ray_on_top_front_edge(&scene);
    assert_eq!(snap.kind, SnapKind::Midpoint, "{snap:?}");
    assert!((snap.position.x - 0.35).abs() < 1e-9, "{snap:?}");
    assert_eq!(snap.sketch_source.map(|s| s.0), Some(sid(1)), "{snap:?}");
    assert_carries_edge(&snap);
}

#[test]
fn a_twin_ending_at_the_edge_midpoint_carries_the_edge_at_that_endpoint() {
    let at = Point3::new(0.5, 0.0, 1.0);
    let scene = scene_with_twins(&[(1, Point3::new(0.0, 0.0, 1.0), at)]);
    let snap = toward(&scene, at);
    assert_primary_is_bare_endpoint(&snap, at);
    assert_carries_edge(&snap);
}

#[test]
fn a_twin_ending_mid_edge_carries_the_edge_at_that_endpoint() {
    let at = Point3::new(0.2, 0.0, 1.0);
    let scene = scene_with_twins(&[(1, at, Point3::new(0.5, 0.0, 1.0))]);
    let snap = toward(&scene, at);
    assert_primary_is_bare_endpoint(&snap, at);
    assert_carries_edge(&snap);
}

#[test]
fn a_twin_ending_at_a_corner_gives_the_object_vertex_and_carries_nothing() {
    let corner = Point3::new(1.0, 0.0, 1.0);
    let scene = scene_with_twins(&[(1, Point3::new(0.5, 0.0, 1.0), corner)]);
    let snap = toward(&scene, corner);
    assert_eq!(snap.kind, SnapKind::Endpoint, "{snap:?}");
    assert!(
        matches!(snap.source.map(|s| s.element), Some(ElementRef::Vertex(_))),
        "the Object vertex wins at a corner: {snap:?}"
    );
    assert!(snap.yielded_object_edge.is_none(), "{snap:?}");
}

#[test]
fn a_twin_ending_past_the_edge_end_carries_nothing_at_the_far_endpoint() {
    // 0.5..1.5: the endpoint at 1.5 lies off the cube.
    let far = Point3::new(1.5, 0.0, 1.0);
    let scene = scene_with_twins(&[(1, Point3::new(0.5, 0.0, 1.0), far)]);
    let snap = toward(&scene, far);
    assert_primary_is_bare_endpoint(&snap, far);
    assert!(snap.yielded_object_edge.is_none(), "{snap:?}");
}

#[test]
fn a_twin_one_micron_off_the_edge_carries_nothing_at_its_endpoint() {
    // 1 um away from the eye: beyond the tie's depth tolerance, so the
    // endpoint is not on the Object edge.
    let at = Point3::new(0.4, 1e-6, 1.0);
    let scene = scene_with_twins(&[(1, Point3::new(0.0, 1e-6, 1.0), at)]);
    let snap = snap_toward(&scene, Point3::new(0.4, -4.0, 5.0), at);
    assert_eq!(snap.kind, SnapKind::Endpoint, "{snap:?}");
    assert!(snap.yielded_object_edge.is_none(), "{snap:?}");
}

#[test]
fn an_ordinary_sketch_endpoint_on_an_object_edge_carries_nothing() {
    // Same geometry as the midpoint case, but the sketch is not detached.
    let at = Point3::new(0.5, 0.0, 1.0);
    let mut scene = InferenceScene::new();
    scene.add_object(
        kernel::ObjectId::default(),
        &unit_cube(),
        &kernel::Transform::IDENTITY,
    );
    scene.add_sketch(
        sid(1),
        &[(SketchEdgeId::default(), Point3::new(0.0, 0.0, 1.0), at)],
    );
    let snap = toward(&scene, at);
    assert!(snap.yielded_object_edge.is_none(), "{snap:?}");
}

#[test]
fn a_partial_twin_endpoint_off_every_object_edge_carries_nothing() {
    // On the top face, away from every cube edge.
    let at = Point3::new(0.8, 0.5, 1.0);
    let scene = scene_with_twins(&[(1, Point3::new(0.2, 0.5, 1.0), at)]);
    let snap = snap_toward(&scene, Point3::new(0.8, -4.0, 5.0), at);
    assert_primary_is_bare_endpoint(&snap, at);
    assert!(snap.yielded_object_edge.is_none(), "{snap:?}");
}
