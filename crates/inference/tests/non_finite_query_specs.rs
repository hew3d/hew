//! Executable specs: a snap query carrying a non-finite number answers
//! "no snap" instead of panicking (DEVELOPMENT.md rule 3).
//!
//! The resolver already answers `None` for a zero-length ray direction.
//! A NaN or infinite ray origin, ray direction or anchor has no meaningful
//! answer either; before this, a NaN reached `f64::clamp` with a NaN bound
//! and panicked ("min > max, or either was NaN").

use inference::{ApertureMode, Axis, InferenceScene, PickRay, SnapLock, SnapQuery, SnapWeights};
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
    mode: ApertureMode,
) -> SnapQuery {
    SnapQuery {
        ray: PickRay { origin, direction },
        anchor,
        lock,
        aperture: 0.05,
        aperture_mode: mode,
        weights: SnapWeights::default(),
        constraint_plane: None,
        soft_axis_aperture_scale: None,
        off_plane_points: false,
        see_through_points: false,
    }
}

/// Runs the query through the indexed and the linear resolver, with and
/// without geometry, and requires "no snap" from each.
fn assert_no_snap(q: &SnapQuery, what: &str) {
    for (label, scene) in [("empty", InferenceScene::new()), ("cube", cube_scene())] {
        let indexed = scene.resolve(q);
        assert!(
            indexed.is_none(),
            "{what} ({label}, indexed): got {indexed:?}"
        );
        let linear = scene.resolve_linear(q);
        assert!(linear.is_none(), "{what} ({label}, linear): got {linear:?}");
    }
}

const DOWN: Vec3 = Vec3::new(0.0, 0.0, -1.0);
const ABOVE: Point3 = Point3::new(0.5, 0.5, 5.0);

#[test]
fn a_nan_ray_origin_is_no_snap() {
    for mode in [ApertureMode::Cone, ApertureMode::Cylinder] {
        assert_no_snap(
            &query(Point3::new(f64::NAN, 0.5, 5.0), DOWN, None, None, mode),
            &format!("NaN origin, {mode:?}"),
        );
    }
}

#[test]
fn an_infinite_ray_origin_is_no_snap() {
    assert_no_snap(
        &query(
            Point3::new(0.5, f64::INFINITY, 5.0),
            DOWN,
            None,
            None,
            ApertureMode::Cone,
        ),
        "infinite origin",
    );
}

#[test]
fn a_nan_ray_direction_is_no_snap() {
    for mode in [ApertureMode::Cone, ApertureMode::Cylinder] {
        assert_no_snap(
            &query(ABOVE, Vec3::new(f64::NAN, 0.0, -1.0), None, None, mode),
            &format!("NaN direction, {mode:?}"),
        );
    }
}

#[test]
fn an_infinite_ray_direction_is_no_snap() {
    assert_no_snap(
        &query(
            ABOVE,
            Vec3::new(0.0, f64::INFINITY, -1.0),
            None,
            None,
            ApertureMode::Cone,
        ),
        "infinite direction",
    );
}

#[test]
fn a_nan_anchor_is_no_snap_with_and_without_a_lock() {
    let anchor = Some(Point3::new(f64::NAN, 0.0, 0.0));
    for lock in [None, Some(SnapLock::Axis(Axis::X))] {
        assert_no_snap(
            &query(ABOVE, DOWN, anchor, lock, ApertureMode::Cone),
            &format!("NaN anchor, lock {lock:?}"),
        );
    }
}

#[test]
fn a_nan_lock_direction_is_no_snap() {
    assert_no_snap(
        &query(
            ABOVE,
            DOWN,
            Some(Point3::new(0.2, 0.2, 0.0)),
            Some(SnapLock::Direction(Vec3::new(f64::NAN, 0.0, 0.0))),
            ApertureMode::Cone,
        ),
        "NaN lock direction",
    );
}

#[test]
fn a_non_finite_aperture_is_no_snap() {
    for aperture in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        for mode in [ApertureMode::Cone, ApertureMode::Cylinder] {
            let mut q = query(ABOVE, DOWN, None, None, mode);
            q.aperture = aperture;
            assert_no_snap(&q, &format!("aperture {aperture}, {mode:?}"));
        }
    }
}

/// A constraint plane with a non-finite offset (built from a non-finite
/// point) answers no snap from both resolvers; a finite plane is unaffected
/// and still resolves.
#[test]
fn a_non_finite_constraint_plane_is_no_snap() {
    use kernel::Plane;
    let up = Vec3::new(0.0, 0.0, 1.0);
    for bad in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        let plane = Plane::from_point_normal(Point3::new(bad, 0.0, bad), up)
            .expect("a non-finite point still builds a plane");
        let mut q = query(ABOVE, DOWN, None, None, ApertureMode::Cone);
        q.constraint_plane = Some(plane);
        assert_no_snap(&q, &format!("constraint plane through {bad}"));
    }
}

#[test]
fn a_finite_constraint_plane_still_snaps() {
    use kernel::Plane;
    let top = Plane::from_point_normal(Point3::new(0.0, 0.0, 1.0), Vec3::new(0.0, 0.0, 1.0))
        .expect("plane");
    let mut q = query(ABOVE, DOWN, None, None, ApertureMode::Cone);
    q.constraint_plane = Some(top);
    let scene = cube_scene();
    let indexed = scene.resolve(&q);
    assert!(indexed.is_some(), "finite plane must still resolve");
    assert_eq!(
        indexed.map(|s| (s.kind, s.position)),
        scene.resolve_linear(&q).map(|s| (s.kind, s.position))
    );
}
