//! Executable specs: a huge finite lock direction or ray direction resolves
//! exactly like the same direction at ordinary length (finding T-F11).
//!
//! `Vec3::normalized` used to square its components, so a finite vector
//! above about 1e154 squared to infinity and normalized to the zero vector.
//! A `SnapLock::Direction` of `(1e200, 0, 0)` therefore became a zero locked
//! direction, and a huge ray direction a refused ray. The kernel now scales
//! such a vector by its largest component before normalizing, so the
//! direction survives. These specs pin the inference side of that: the same
//! direction at a huge magnitude gives the same snap, bit for bit, as at
//! ordinary length.

use inference::{
    ApertureMode, Axis, InferenceScene, PickRay, Snap, SnapLock, SnapQuery, SnapWeights,
};
use kernel::{Object, ObjectId, Point3, Transform, Vec3};

fn unit_cube() -> Object {
    Object::from_polygons(
        &[
            Point3::new(0.0, 0.0, 0.0),
            Point3::new(1.0, 0.0, 0.0),
            Point3::new(1.0, 1.0, 0.0),
            Point3::new(0.0, 1.0, 0.0),
            Point3::new(0.0, 0.0, 1.0),
            Point3::new(1.0, 0.0, 1.0),
            Point3::new(1.0, 1.0, 1.0),
            Point3::new(0.0, 1.0, 1.0),
        ],
        &[
            vec![0, 3, 2, 1],
            vec![4, 5, 6, 7],
            vec![0, 1, 5, 4],
            vec![1, 2, 6, 5],
            vec![2, 3, 7, 6],
            vec![3, 0, 4, 7],
        ],
    )
    .unwrap()
}

fn cube_scene() -> InferenceScene {
    let mut s = InferenceScene::new();
    s.add_object(ObjectId::default(), &unit_cube(), &Transform::IDENTITY);
    s
}

fn query(
    origin: Point3,
    direction: Vec3,
    anchor: Option<Point3>,
    lock: Option<SnapLock>,
) -> SnapQuery {
    SnapQuery {
        ray: PickRay { origin, direction },
        anchor,
        lock,
        aperture: 0.05,
        aperture_mode: ApertureMode::Cone,
        weights: SnapWeights::default(),
        constraint_plane: None,
        soft_axis_aperture_scale: None,
        off_plane_points: false,
        see_through_points: false,
    }
}

/// The observable identity of a snap: kind, position and locked direction.
type Observed = (inference::SnapKind, Point3, Option<Vec3>);

fn observe(s: &Snap) -> Observed {
    (s.kind, s.position, s.direction)
}

/// Resolves through the indexed and the linear resolver, requires them to
/// agree, and returns the observed snap (or `None`).
fn resolve_both(q: &SnapQuery) -> Option<Observed> {
    let scene = cube_scene();
    let indexed = scene.resolve(q).as_ref().map(observe);
    let linear = scene.resolve_linear(q).as_ref().map(observe);
    assert_eq!(indexed, linear, "indexed and linear resolvers disagree");
    indexed
}

/// Asserts a huge direction resolves exactly like its ordinary-length form,
/// and that the ordinary form does resolve (so the comparison means
/// something).
fn assert_same_as_unit(huge: &SnapQuery, unit: &SnapQuery, what: &str) {
    let unit_result = resolve_both(unit);
    assert!(
        unit_result.is_some(),
        "{what}: the ordinary-length query must resolve to compare against"
    );
    let huge_result = resolve_both(huge);
    assert_eq!(huge_result, unit_result, "{what}");
}

const DOWN: Vec3 = Vec3::new(0.0, 0.0, -1.0);

/// (1) A huge axis-aligned lock direction through an anchor resolves to the
/// same snap as a unit lock. Before the kernel fix the locked direction was
/// zero, and the snap came back at the anchor with direction (0,0,0).
#[test]
fn a_huge_x_lock_direction_resolves_like_a_unit_one() {
    let anchor = Some(Point3::new(0.2, 0.2, 0.0));
    // The ray drops straight onto the lock line y = 0.2, z = 0.
    let origin = Point3::new(0.7, 0.2, 5.0);
    let unit = query(
        origin,
        DOWN,
        anchor,
        Some(SnapLock::Direction(Vec3::new(1.0, 0.0, 0.0))),
    );
    let huge = query(
        origin,
        DOWN,
        anchor,
        Some(SnapLock::Direction(Vec3::new(1e200, 0.0, 0.0))),
    );
    assert_same_as_unit(&huge, &unit, "lock (1e200,0,0) vs (1,0,0)");
    let (_, _, dir) = resolve_both(&huge).expect("checked above");
    assert_eq!(
        dir,
        Some(Vec3::new(1.0, 0.0, 0.0)),
        "locked direction must be the unit x axis"
    );
}

/// The same check against the model's own axis lock, which the huge
/// direction must match too.
#[test]
fn a_huge_x_lock_direction_matches_the_axis_lock() {
    let anchor = Some(Point3::new(0.2, 0.2, 0.0));
    let origin = Point3::new(0.7, 0.2, 5.0);
    let axis = query(origin, DOWN, anchor, Some(SnapLock::Axis(Axis::X)));
    let huge = query(
        origin,
        DOWN,
        anchor,
        Some(SnapLock::Direction(Vec3::new(1e200, 0.0, 0.0))),
    );
    assert_same_as_unit(&huge, &axis, "lock (1e200,0,0) vs Axis::X");
}

/// (2) A huge diagonal lock direction, both components above the overflow
/// threshold, resolves like the same direction at ordinary length. The
/// ordinary-length vector is (1,1,0): it normalizes to the same unit vector.
#[test]
fn a_huge_diagonal_lock_direction_resolves_like_a_unit_one() {
    let anchor = Some(Point3::new(0.0, 0.0, 0.0));
    // The ray drops onto the diagonal line through the anchor at (0.6,0.6,0).
    let origin = Point3::new(0.6, 0.6, 5.0);
    let unit = query(
        origin,
        DOWN,
        anchor,
        Some(SnapLock::Direction(Vec3::new(1.0, 1.0, 0.0))),
    );
    let huge = query(
        origin,
        DOWN,
        anchor,
        Some(SnapLock::Direction(Vec3::new(1e300, 1e300, 0.0))),
    );
    assert_same_as_unit(&huge, &unit, "lock (1e300,1e300,0) vs (1,1,0)");
}

/// (3) A ray direction scaled by 1e200 resolves like the unit ray. The
/// origin sits above the cube's top vertex at (1,1,1), so both resolve to
/// that endpoint.
#[test]
fn a_ray_direction_scaled_by_1e200_resolves_like_the_unit_ray() {
    let origin = Point3::new(1.0, 1.0, 5.0);
    let unit = query(origin, DOWN, None, None);
    let huge = query(origin, Vec3::new(0.0, 0.0, -1e200), None, None);
    assert_same_as_unit(&huge, &unit, "ray direction -1e200 z vs -1 z");
}

/// A huge ray direction along a diagonal, with a huge lock too, still
/// resolves like the ordinary-length query.
#[test]
fn a_huge_ray_and_a_huge_lock_together_resolve_like_unit_ones() {
    let anchor = Some(Point3::new(0.0, 0.0, 0.0));
    let origin = Point3::new(0.6, 0.6, 5.0);
    let unit = query(
        origin,
        DOWN,
        anchor,
        Some(SnapLock::Direction(Vec3::new(1.0, 1.0, 0.0))),
    );
    let huge = query(
        origin,
        Vec3::new(0.0, 0.0, -1e200),
        anchor,
        Some(SnapLock::Direction(Vec3::new(1e300, 1e300, 0.0))),
    );
    assert_same_as_unit(&huge, &unit, "huge ray and huge lock");
}

/// (4) A truly infinite lock direction is still refused: no snap, from both
/// resolvers, with and without geometry.
#[test]
fn an_infinite_lock_direction_is_still_no_snap() {
    let anchor = Some(Point3::new(0.2, 0.2, 0.0));
    for bad in [f64::INFINITY, f64::NEG_INFINITY] {
        let q = query(
            Point3::new(0.7, 0.2, 5.0),
            DOWN,
            anchor,
            Some(SnapLock::Direction(Vec3::new(bad, 0.0, 0.0))),
        );
        for (label, scene) in [("empty", InferenceScene::new()), ("cube", cube_scene())] {
            assert!(
                scene.resolve(&q).is_none(),
                "lock {bad} ({label}, indexed) must be no snap"
            );
            assert!(
                scene.resolve_linear(&q).is_none(),
                "lock {bad} ({label}, linear) must be no snap"
            );
        }
    }
}
