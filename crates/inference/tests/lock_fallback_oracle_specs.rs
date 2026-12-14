//! Oracle specs for the lock fallback, pinned to the maintainer's ruled
//! table (end-on lock, parallel and perspective). Cases cited as
//! "table N" refer to that ruling:
//!
//! * 2: parallel projection, end-on band is 0.1 degree; outside it the
//!   nearest lock point, subject to the reach clamp, is returned.
//! * 3: parallel projection never applies a "behind the ray origin" test.
//! * 4: perspective, eye very close to the lock line, ray perpendicular:
//!   the anchor (end-on; the depth floor stands).
//! * 5: perspective, no lock point in front of the eye: the anchor, never
//!   `None`, never a point behind the eye.
//! * plus the audit's end-on specs (parallel stays at the anchor,
//!   perspective near-end-on and ground-level red lock never fall behind
//!   the eye).

#![allow(clippy::disallowed_methods)] // test-only trig; never reaches the document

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

fn p(x: f64, y: f64, z: f64) -> Point3 {
    Point3::new(x, y, z)
}

// ── Parallel projection, lock line exactly along the view ────────────

#[test]
fn end_on_lock_in_a_parallel_view_stays_at_the_anchor() {
    let anchor = p(1.0, 1.0, 0.0);
    let down = Vec3::new(0.0, 0.0, -1.0);
    for (cursor, eye_z) in [((1.5, 2.0), 10.0), ((0.0, 0.0), 10.0), ((1.5, 2.0), 50.0)] {
        let s = locked(
            p(cursor.0, cursor.1, eye_z),
            down,
            anchor,
            SnapLock::Axis(Axis::Z),
            0.08,
            ApertureMode::Cylinder,
        );
        assert!(
            s.position.approx_eq(anchor, 1e-9),
            "cursor {cursor:?}, z={eye_z}: got {:?}",
            s.position
        );
    }
}

#[test]
fn end_on_lock_in_a_parallel_front_view_stays_at_the_anchor() {
    let anchor = p(1.0, 0.0, 1.0);
    let along = Vec3::new(0.0, 1.0, 0.0);
    for lock in [SnapLock::Axis(Axis::Y), SnapLock::Direction(along)] {
        let s = locked(
            p(1.5, -9.99, 2.0),
            along,
            anchor,
            lock,
            0.08,
            ApertureMode::Cylinder,
        );
        assert!(
            s.position.approx_eq(anchor, 1e-9),
            "{lock:?}: got {:?}",
            s.position
        );
    }
}

// ── Table 2 and 3: the parallel band and the missing behind test ─────

/// z of the point of the line `anchor + t*Z` nearest the ray (closed form
/// for two skew lines, independent of the crate).
fn nearest_z(anchor: Point3, origin: Point3, dir: Vec3) -> f64 {
    let e = Vec3::new(0.0, 0.0, 1.0);
    let w = anchor - origin;
    let b = e.dot(dir);
    let t = (b * dir.dot(w) - e.dot(w)) / (1.0 - b * b);
    anchor.z + t
}

fn tilted_parallel(deg: f64) -> (Snap, Point3, Point3, Vec3) {
    let anchor = p(1.0, 1.0, 0.0);
    let th = deg.to_radians();
    let dir = Vec3::new(th.sin(), 0.0, -th.cos());
    let origin = p(1.5, 1.0, 10.0);
    let s = locked(
        origin,
        dir,
        anchor,
        SnapLock::Axis(Axis::Z),
        0.08,
        ApertureMode::Cylinder,
    );
    (s, anchor, origin, dir)
}

/// Table 2: inside 0.1 degree the lock is end-on and gives the anchor.
#[test]
fn table2_parallel_inside_the_band_returns_the_anchor() {
    let (s, anchor, _, _) = tilted_parallel(0.05);
    assert!(s.position.approx_eq(anchor, 1e-9), "got {:?}", s.position);
}

/// Table 2: outside 0.1 degree the nearest lock point, subject to the reach
/// clamp, is returned, for 0.5, 1, 2 and 2.9 degrees alike.
#[test]
fn table2_parallel_outside_the_band_returns_the_nearest_lock_point() {
    for deg in [0.5, 1.0, 2.0, 2.9] {
        let (s, anchor, origin, dir) = tilted_parallel(deg);
        // Ruling ultra-b54c011e (case 2): the nearest lock point is subject
        // to the existing reach clamp of the lock candidate (older than this
        // effort): |t| <= |anchor - origin| x MAX_AXIS_REACH_FACTOR (5, a
        // private constant of the crate, replicated here). At 0.5 degrees the
        // true nearest point is z = 10 + 0.5 cot(0.5 deg) = 67.2944, past the
        // bound |(-0.5,0,-10)| x 5 = 10.0125 x 5 = 50.0625, so the expected
        // z is 50.0625 (S37 returns about 50.06). At 1, 2 and 2.9 degrees the
        // true point (38.6, 24.3, 19.9) is inside the bound and unchanged.
        let reach = (anchor - origin).length() * 5.0;
        let z = nearest_z(anchor, origin, dir).clamp(anchor.z - reach, anchor.z + reach);
        assert!(
            z.abs() > 1.0,
            "{deg} deg: oracle must differ from the anchor"
        );
        assert!(
            (s.position.x - 1.0).abs() < 1e-9 && (s.position.y - 1.0).abs() < 1e-9,
            "{deg} deg: off the lock line: {:?}",
            s.position
        );
        assert!(
            (s.position.z - z).abs() < 1e-6,
            "{deg} deg: expected z={z}, got {:?}",
            s.position
        );
    }
}

/// Table 3: origin (1.05,1,10), ray 30 degrees off the lock. The nearest
/// lock point (z about 10.087) lies above the origin, and a parallel
/// projection has no "behind the origin": that point is returned.
#[test]
fn table3_parallel_never_applies_a_behind_the_origin_test() {
    let anchor = p(1.0, 1.0, 0.0);
    let th = 30.0f64.to_radians();
    let dir = Vec3::new(th.sin(), 0.0, -th.cos());
    let origin = p(1.05, 1.0, 10.0);
    let z = nearest_z(anchor, origin, dir);
    assert!(z > 10.0 && (z - 10.0866).abs() < 1e-3, "oracle z={z}");
    let s = locked(
        origin,
        dir,
        anchor,
        SnapLock::Axis(Axis::Z),
        0.08,
        ApertureMode::Cylinder,
    );
    assert!(
        (s.position.x - 1.0).abs() < 1e-9 && (s.position.y - 1.0).abs() < 1e-9,
        "off the lock line: {:?}",
        s.position
    );
    assert!(
        (s.position.z - z).abs() < 1e-6,
        "expected the nearest point z={z}, got {:?}",
        s.position
    );
}

// ── Perspective, lock line nearly along the ray ──────────────────────

#[test]
fn near_end_on_lock_in_perspective_never_falls_back_behind_the_eye() {
    let eye = p(0.0, 0.0, 10.0);
    let anchor = p(5.0, 0.0, 0.0);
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
        if (s.position - eye).dot(dir) <= 0.0 {
            behind.push((a, s.position.z));
        }
    }
    assert!(
        behind.is_empty(),
        "behind the eye for (slope, z): {behind:?}"
    );
}

#[test]
fn ground_level_red_lock_never_falls_back_behind_the_eye() {
    let eye = p(-10.0, -14.0, 1.7);
    let mut behind = Vec::new();
    for yaw in [30.0f64, 15.0, 5.0, 1.0, -1.0, -5.0] {
        let h = yaw.to_radians();
        let dir = Vec3::new(h.cos(), h.sin(), -0.02).normalized().unwrap();
        let s = locked(
            eye,
            dir,
            Point3::ORIGIN,
            SnapLock::Axis(Axis::X),
            0.01,
            ApertureMode::Cone,
        );
        if (s.position - eye).dot(dir) <= 0.0 {
            behind.push((yaw, s.position.x));
        }
    }
    assert!(behind.is_empty(), "behind the eye for (yaw, x): {behind:?}");
}

// ── Table 4: eye very close to the lock line, ray perpendicular ──────

#[test]
fn table4_eye_near_the_lock_line_returns_the_anchor() {
    // Ruling ultra-b54c011e (case 4): a lock line through (within 1/1000 of
    // the anchor distance of) the eye projects to a single point, end-on in
    // perspective too: the answer is the anchor (the depth floor stands).
    let eye = Point3::ORIGIN;
    let dir = Vec3::new(1.0, 0.0, 0.0);
    for anchor in [p(0.009, 10.0, 0.0), p(0.001, 1.0, 0.0)] {
        let s = locked(
            eye,
            dir,
            anchor,
            SnapLock::Axis(Axis::Y),
            0.01,
            ApertureMode::Cone,
        );
        assert!(
            s.position.approx_eq(anchor, 1e-9),
            "anchor {anchor:?}: expected the anchor, got {:?}",
            s.position
        );
    }
}

// ── Table 5: closest approach behind the eye ─────────────────────────

/// Ruling ultra-b54c011e (case 5): in perspective, when no point of the lock
/// line lies in front of the eye for this pointer position, the answer is the
/// anchor: never `None`, never a point behind the eye. Eye at the origin, ray
/// +x, Y lock through (-5,10,0): the lock line x=-5 lies wholly behind the
/// eye, so the anchor (-5,10,0) is the answer.
#[test]
fn table5_no_lock_point_in_front_of_the_eye_is_the_anchor() {
    let anchor = p(-5.0, 10.0, 0.0);
    let s = locked(
        Point3::ORIGIN,
        Vec3::new(1.0, 0.0, 0.0),
        anchor,
        SnapLock::Axis(Axis::Y),
        0.01,
        ApertureMode::Cone,
    );
    assert!(s.position.approx_eq(anchor, 1e-9), "got {:?}", s.position);
}
