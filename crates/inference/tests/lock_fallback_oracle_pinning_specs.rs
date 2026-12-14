//! Oracle specs: in perspective every non-degenerate station stays where
//! the ray really meets the lock line, and a closest approach behind the
//! eye resolves to the lock point nearest the eye (table 5), never `None`.

#![allow(clippy::disallowed_methods)] // test-only trig; never reaches the document

use inference::{
    ApertureMode, Axis, InferenceScene, PickRay, Snap, SnapLock, SnapQuery, SnapWeights,
};
use kernel::{Point3, Vec3};

fn locked(origin: Point3, direction: Vec3, anchor: Point3, lock: SnapLock) -> Option<Snap> {
    InferenceScene::new().resolve(&SnapQuery {
        weights: SnapWeights::default(),
        ray: PickRay { origin, direction },
        anchor: Some(anchor),
        lock: Some(lock),
        aperture: 0.08,
        aperture_mode: ApertureMode::Cone,
        constraint_plane: None,
        soft_axis_aperture_scale: None,
        off_plane_points: false,
        see_through_points: false,
    })
}

#[test]
fn perspective_ray_that_meets_the_line_keeps_its_station() {
    let eye = Point3::new(0.5, 0.0, 10.0);
    let anchor = Point3::ORIGIN;
    for h in [-40.0f64, -10.0] {
        let dir = (Point3::new(0.0, 0.0, h) - eye).normalized().unwrap();
        let s = locked(eye, dir, anchor, SnapLock::Axis(Axis::Z)).expect("resolves");
        assert!(
            s.position.approx_eq(Point3::new(0.0, 0.0, h), 1e-6),
            "h {h}: got {:?}",
            s.position
        );
    }
}

#[test]
fn direction_lock_in_perspective_keeps_its_station() {
    let eye = Point3::new(0.5, 0.0, 10.0);
    let h = -10.0;
    let dir = (Point3::new(0.0, 0.0, h) - eye).normalized().unwrap();
    let s = locked(
        eye,
        dir,
        Point3::ORIGIN,
        SnapLock::Direction(Vec3::new(0.0, 0.0, 1.0)),
    )
    .expect("resolves");
    assert!(
        s.position.approx_eq(Point3::new(0.0, 0.0, h), 1e-6),
        "{:?}",
        s.position
    );
}

/// Table 5, second case: anchor (0,0,1) is behind the eye relative to a
/// downward ray; an X lock's line y=0, z=1 passes behind the eye. The
/// answer is the lock point nearest the eye, (0,0,1), for both slants.
#[test]
fn table5_anchor_behind_the_eye_resolves_to_the_point_nearest_the_eye() {
    let eye = Point3::ORIGIN;
    let anchor = Point3::new(0.0, 0.0, 1.0);
    for x in [0.2f64, -0.2] {
        let dir = Vec3::new(x, 0.0, -1.0).normalized().unwrap();
        let s = locked(eye, dir, anchor, SnapLock::Axis(Axis::X))
            .unwrap_or_else(|| panic!("x {x}: a locked query is never None"));
        assert!(
            s.position.approx_eq(Point3::new(0.0, 0.0, 1.0), 1e-9),
            "x {x}: got {:?}",
            s.position
        );
    }
}
