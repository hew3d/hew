//! Executable specs: the directional fallback of a locked resolve when the
//! locked line runs along (or nearly along) the pick ray
//! (DEVELOPMENT.md rule 3).
//!
//! With nothing under the cursor, a locked resolve returns the locked
//! line's point nearest the ray. When the lock line is seen end-on that
//! point says nothing about the cursor: under a parallel projection every
//! point of the line sits under the anchor's own pixel, and under a
//! perspective projection a cursor past the line's vanishing point aims at
//! no point of it in front of the eye. The answer must still be a station
//! the cursor can be indicating.

use inference::{
    ApertureMode, Axis, InferenceScene, PickRay, Snap, SnapLock, SnapQuery, SnapWeights,
};
use kernel::{Point3, Vec3};

fn locked(
    origin: Point3,
    direction: Vec3,
    anchor: Point3,
    lock: SnapLock,
    aperture: f64,
    mode: ApertureMode,
) -> Snap {
    InferenceScene::new()
        .resolve(&SnapQuery {
            weights: SnapWeights::default(),
            ray: PickRay { origin, direction },
            anchor: Some(anchor),
            lock: Some(lock),
            aperture,
            aperture_mode: mode,
            constraint_plane: None,
            soft_axis_aperture_scale: None,
            off_plane_points: false,
            see_through_points: false,
        })
        .expect("an anchored lock always resolves")
}

// ── Parallel projection, lock line exactly along the view ────────────

/// Parallel Top view, blue lock, anchor at (1,1,0), cursor half a metre off
/// the anchor over empty ground. Every point of the blue line through the
/// anchor projects onto the anchor's pixel, so the cursor indicates zero
/// displacement along the lock: the answer is the anchor, exactly as for a
/// cursor on the anchor. The ray's own origin (the camera's near plane) must
/// not set the height.
#[test]
fn end_on_lock_in_a_parallel_view_stays_at_the_anchor() {
    let anchor = Point3::new(1.0, 1.0, 0.0);
    let down = Vec3::new(0.0, 0.0, -1.0);
    for (cursor, eye_z) in [((1.5, 2.0), 10.0), ((0.0, 0.0), 10.0), ((1.5, 2.0), 50.0)] {
        let s = locked(
            Point3::new(cursor.0, cursor.1, eye_z),
            down,
            anchor,
            SnapLock::Axis(Axis::Z),
            0.08,
            ApertureMode::Cylinder,
        );
        assert!(
            s.position.approx_eq(anchor, 1e-9),
            "cursor {cursor:?}, camera plane z={eye_z}: an end-on lock gives the anchor, got {:?}",
            s.position
        );
    }
}

/// The same for a Front view with a green lock, and for a direction lock
/// along the view.
#[test]
fn end_on_lock_in_a_parallel_front_view_stays_at_the_anchor() {
    let anchor = Point3::new(1.0, 0.0, 1.0);
    let along = Vec3::new(0.0, 1.0, 0.0);
    for lock in [SnapLock::Axis(Axis::Y), SnapLock::Direction(along)] {
        let s = locked(
            Point3::new(1.5, -9.99, 2.0),
            along,
            anchor,
            lock,
            0.08,
            ApertureMode::Cylinder,
        );
        assert!(
            s.position.approx_eq(anchor, 1e-9),
            "{lock:?}: an end-on lock gives the anchor, got {:?}",
            s.position
        );
    }
}

// ── Perspective, lock line nearly along the ray ──────────────────────

/// Perspective Top view from (0,0,10), blue lock through an anchor at
/// (5,0,0), empty scene. The blue line's downward vanishing point is the
/// screen centre. A cursor just left of centre (ray slope a < 0) is past
/// that vanishing point: no point of the lock line in front of the eye is
/// under it, and the nearest-point construction lands ABOVE the eye
/// (z = +55.9, clamped), behind the camera. A cursor just right of centre
/// gets z = -55.9. Whatever the fallback returns there, it must be a point
/// in front of the eye; a station behind the camera is never one the
/// cursor indicates.
#[test]
fn near_end_on_lock_in_perspective_never_falls_back_behind_the_eye() {
    let eye = Point3::new(0.0, 0.0, 10.0);
    let anchor = Point3::new(5.0, 0.0, 0.0);
    let mut behind = Vec::new();
    for a in [0.3, 0.1, 0.01, -0.01, -0.1, -0.3] {
        let dir = Vec3::new(a, 0.0, -1.0).normalized().unwrap();
        let s = locked(
            eye,
            dir,
            anchor,
            SnapLock::Axis(Axis::Z),
            0.01,
            ApertureMode::Cone,
        );
        let depth = (s.position - eye).dot(dir);
        if depth <= 0.0 {
            behind.push((a, s.position.z));
        }
    }
    assert!(
        behind.is_empty(),
        "locked fallback behind the eye for (ray slope, z): {behind:?}"
    );
}

/// An eye-height camera yawed 25 degrees off red, red lock through the
/// origin: sweeping the cursor across the red axis's vanishing point (yaw
/// 0) must not hand back a point behind the camera either.
#[test]
fn ground_level_red_lock_never_falls_back_behind_the_eye() {
    let eye = Point3::new(-10.0, -14.0, 1.7);
    let mut behind = Vec::new();
    for yaw in [30.0f64, 15.0, 5.0, 1.0, -1.0, -5.0] {
        let h = yaw.to_radians();
        let dir = Vec3::new(kernel::trig::cos(h), kernel::trig::sin(h), -0.02)
            .normalized()
            .unwrap();
        let s = locked(
            eye,
            dir,
            Point3::ORIGIN,
            SnapLock::Axis(Axis::X),
            0.01,
            ApertureMode::Cone,
        );
        let depth = (s.position - eye).dot(dir);
        if depth <= 0.0 {
            behind.push((yaw, s.position.x));
        }
    }
    assert!(
        behind.is_empty(),
        "locked fallback behind the eye for (yaw, x): {behind:?}"
    );
}
