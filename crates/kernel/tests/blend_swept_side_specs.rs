//! Executable specs for the sides of a lopsided blend that only builds as a
//! swept one.
//!
//! A chamfer of unequal setbacks with no side asked for takes its sides
//! from the edge. Whatever sides it was built with are the ones it keeps:
//! resizing it to its own profile changes nothing, and resizing it to
//! another gives what asking for that size in the first place gives.
//!
//! The fixture is a half-round post (radius 0.5 m, 1 m tall, its flat wall
//! at x = 0) joined to a 0.2 m cube that touches it only at the top of the
//! upright edge at y = 0.5, so that edge between the flat wall and the
//! curved one blends only as a swept blend.
//!
//! Lengths are meters.

use crate::common;

use common::curves::*;
use kernel::{
    BlendError, BlendId, BlendProfile, BlendSpec, BooleanOp, CornerStyle, EdgeId, Object,
    Transform, Vec3,
};

fn post_with_a_cube_at_the_top_corner() -> Object {
    let mut cube = box_xyz(0.2, 0.2, 0.2);
    cube.apply_transform(&Transform::translation(Vec3::new(-0.2, 0.5, 1.0)))
        .unwrap();
    Object::boolean(
        BooleanOp::Union,
        &d_post(0.5, 1.0, 24),
        &cube,
        &Transform::IDENTITY,
    )
    .unwrap()
}

fn upright(obj: &Object) -> EdgeId {
    edge_between(obj, p3(0.0, 0.5, 0.0), p3(0.0, 0.5, 1.0))
}

fn chamfer(a: f64, b: f64) -> BlendSpec {
    BlendSpec {
        pick: None,
        edges: Vec::new(),
        profile: BlendProfile::Chamfer {
            setback_a: a,
            setback_b: b,
        },
        primary: None,
        corners: CornerStyle::Default,
        stops: None,
        handles: Vec::new(),
    }
}

fn blended(obj: &Object, mut spec: BlendSpec) -> (Object, BlendId) {
    spec.edges = vec![upright(obj)];
    let (out, report) = obj.blend_edges(&spec).unwrap_or_else(|e| panic!("{e:?}"));
    assert_valid_solid(&out);
    (out, report.blends[0])
}

fn same(a: &Object, b: &Object) -> bool {
    kernel::same_geometry_for_test(a, b, kernel::tol::BLEND_VERIFY)
}

#[test]
fn reference_the_edge_blends_only_as_a_swept_blend_and_its_sides_differ() {
    let obj = post_with_a_cube_at_the_top_corner();
    let mut s = chamfer(0.06, 0.03);
    s.edges = vec![upright(&obj)];
    assert!(matches!(
        obj.blend_edges_catalog_only_for_test(&s, false).map(|_| ()),
        Err(BlendError::UnsupportedVertex { .. })
    ));
    let (built, _) = blended(&obj, chamfer(0.06, 0.03));
    let (swapped, _) = blended(&obj, chamfer(0.03, 0.06));
    assert!(!same(&built, &swapped));
}

fn resizing_keeps_the_sides(a: f64, b: f64) {
    let obj = post_with_a_cube_at_the_top_corner();
    let (built, id) = blended(&obj, chamfer(0.06, 0.03));
    let (got, _) = built
        .resize_blend_for_test(id, &chamfer(a, b).profile)
        .unwrap_or_else(|e| panic!("resize to ({a}, {b}): {e:?}"));
    assert_valid_solid(&got);
    let (want, _) = blended(&obj, chamfer(a, b));
    let (swapped, _) = blended(&obj, chamfer(b, a));
    assert!(
        same(&got, &want),
        "resized to ({a}, {b}) is not that chamfer; its sides swapped: {}",
        same(&got, &swapped)
    );
}

#[test]
fn resizing_a_swept_lopsided_chamfer_to_its_own_size_changes_nothing() {
    resizing_keeps_the_sides(0.06, 0.03);
}

#[test]
fn resizing_a_swept_lopsided_chamfer_keeps_its_sides() {
    resizing_keeps_the_sides(0.08, 0.04);
}

#[test]
fn removing_a_swept_lopsided_chamfer_gives_the_solid_back() {
    let obj = post_with_a_cube_at_the_top_corner();
    let (built, id) = blended(&obj, chamfer(0.06, 0.03));
    let (back, _) = built.remove_blend_for_test(id).unwrap();
    assert!(same(&back, &obj));
}
