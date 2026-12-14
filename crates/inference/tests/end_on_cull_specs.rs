//! Oracle specs (S37 review finding F1): an end-on locked resolve must not
//! let a collinear axis or guide candidate win at a ray-derived station.
//!
//! With a Z lock through an anchor that sits on the drawing Z axis (or on a
//! Z guide), the drawing-axis `OnAxis` candidate (and an `OnGuide`
//! candidate) lies ON the lock line. Its station is computed with the
//! unguarded `closest_point_on_line_to_ray`. On `main` that station equalled
//! the lock's directional fallback point, so the winner cull ("the candidate
//! IS the fallback point: ray, not geometry") removed it and the resolve
//! returned the anchor. The end-on guard (`lock_fallback_point`) makes the
//! fallback the anchor, the equality no longer holds, and the candidate wins
//! at a station that is pure sub-pixel noise: z about 9.5, 7, -10 (the
//! camera-plane height leaks into the answer).
//!
//! Expected answers (computed independently of the crate):
//! * Parallel projection, ray within 0.1 degree of the lock and passing
//!   within the on-anchor ring (0.25 x aperture = 0.02 m) of the anchor: the
//!   lock is seen end-on and the cursor is on the anchor's pixel, so the
//!   answer is the anchor. (On `main`, eye height 10, every row below
//!   returned the anchor: that is the regression this pins.)
//! * Perspective, eye on or beside the lock line: the answer is finite, on
//!   the lock line, and is either the anchor or the true closest lock point
//!   (closed form below), never a point at the camera-plane height.
//!
//! EXPECTED RED on 1f4fd498 (parallel rows); the exactly-parallel rows the
//! older spec files cover are green and are repeated here as a control.

use inference::{
    ApertureMode, Axis, InferenceScene, PickRay, Snap, SnapLock, SnapQuery, SnapWeights,
};
use kernel::{Guide, GuideId, GuideSpan, Point3, Vec3};

fn p(x: f64, y: f64, z: f64) -> Point3 {
    Point3::new(x, y, z)
}

fn resolve(
    scene: &InferenceScene,
    origin: Point3,
    direction: Vec3,
    anchor: Point3,
    lock: SnapLock,
    aperture: f64,
    mode: ApertureMode,
) -> Snap {
    scene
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

/// Scene with the drawing axes on (the default) and nothing else.
fn axes_scene() -> InferenceScene {
    InferenceScene::new()
}

/// Scene with the axes off and one infinite guide along Z through
/// `(0, 0, base_z)`: collinear with a Z lock through the origin, but
/// parameterized from a different point.
fn guide_scene(base_z: f64) -> InferenceScene {
    let mut s = InferenceScene::new();
    s.set_axes_enabled(false);
    s.add_guide(
        GuideId::default(),
        &Guide::Line {
            origin: p(0.0, 0.0, base_z),
            direction: Vec3::new(0.0, 0.0, 1.0),
            span: GuideSpan::INFINITE,
        },
    );
    s
}

/// A parallel-projection ray tilted `tilt_deg` off straight down (about the
/// X axis when `tilt_in_x`, else about Y), at camera-plane height `eye_z`,
/// passing at perpendicular distance `miss` from the origin, in the tilt
/// plane when `in_plane` (the direction that moves the ray's station along
/// the lock by `miss / tan(tilt)`: the leaking case), else across it.
fn parallel_ray(
    tilt_deg: f64,
    tilt_in_x: bool,
    eye_z: f64,
    miss: f64,
    in_plane: bool,
) -> (Point3, Vec3) {
    let t = tilt_deg.to_radians();
    let (s, c) = (kernel::trig::sin(t), kernel::trig::cos(t));
    let (dir, across, within) = if tilt_in_x {
        (
            Vec3::new(s, 0.0, -c),
            Vec3::new(0.0, 1.0, 0.0),
            Vec3::new(c, 0.0, s),
        )
    } else {
        (
            Vec3::new(0.0, s, -c),
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, c, s),
        )
    };
    let lateral = if in_plane { within } else { across };
    // The point of the ray at the camera plane, `miss` to the side of the
    // anchor's own pixel: anchor - dir * L + lateral * miss with L set so
    // the plane height is eye_z (the in-plane lateral has a small z part,
    // corrected below).
    let l = eye_z / c;
    let origin = Point3::ORIGIN - dir * l + lateral * miss;
    (origin, dir)
}

const TILTS: [f64; 3] = [0.03, 0.05, 0.09];
const MISSES: [f64; 5] = [0.0, 0.005, -0.005, 0.019, -0.019];
const EYE_Z: [f64; 2] = [10.0, 50.0];

fn check_parallel_rows(scene: &InferenceScene, what: &str) {
    let mut bad = Vec::new();
    for &tilt in &TILTS {
        for in_x in [true, false] {
            for &eye_z in &EYE_Z {
                for (&miss, in_plane) in MISSES.iter().flat_map(|m| [(m, true), (m, false)]) {
                    let (o, d) = parallel_ray(tilt, in_x, eye_z, miss, in_plane);
                    let s = resolve(
                        scene,
                        o,
                        d,
                        Point3::ORIGIN,
                        SnapLock::Axis(Axis::Z),
                        0.08,
                        ApertureMode::Cylinder,
                    );
                    let q = s.position;
                    let finite = q.x.is_finite() && q.y.is_finite() && q.z.is_finite();
                    let on_lock = q.x.abs() < 1e-9 && q.y.abs() < 1e-9;
                    if !(finite && on_lock && q.approx_eq(Point3::ORIGIN, 1e-6)) {
                        bad.push((tilt, in_x, eye_z, miss, in_plane, q.z, s.kind));
                    }
                }
            }
        }
    }
    assert!(
        bad.is_empty(),
        "{what}: end-on lock, cursor on the anchor's pixel must give the anchor; \
         (tilt deg, tilt in x, camera-plane z, miss, miss in tilt plane, z, kind): {bad:?}"
    );
}

/// Control: exactly parallel view, every offset: the anchor. Green on the
/// tip and on main.
#[test]
fn control_exactly_parallel_gives_the_anchor() {
    let scene = axes_scene();
    for &eye_z in &EYE_Z {
        for &miss in &MISSES {
            let (o, d) = parallel_ray(0.0, true, eye_z, miss, false);
            let s = resolve(
                &scene,
                o,
                d,
                Point3::ORIGIN,
                SnapLock::Axis(Axis::Z),
                0.08,
                ApertureMode::Cylinder,
            );
            assert!(
                s.position.approx_eq(Point3::ORIGIN, 1e-9),
                "eye z {eye_z}, miss {miss}: got {:?}",
                s.position
            );
        }
    }
}

/// F1 core: the drawing Z axis is collinear with the Z lock.
#[test]
fn end_on_lock_does_not_leak_through_a_collinear_drawing_axis() {
    check_parallel_rows(&axes_scene(), "OnAxis candidate (drawing Z axis)");
}

/// F1, guide variant: an infinite Z guide through the anchor.
#[test]
fn end_on_lock_does_not_leak_through_a_collinear_guide() {
    check_parallel_rows(&guide_scene(0.0), "OnGuide candidate (guide at the anchor)");
}

/// F1, guide variant with the guide parameterized from elsewhere on the
/// line (the cull must not depend on the guide's own origin).
#[test]
fn end_on_lock_does_not_leak_through_a_collinear_guide_with_a_far_origin() {
    check_parallel_rows(&guide_scene(7.0), "OnGuide candidate (guide origin 7 m up)");
}

/// F1 at the app's own Top-view tilt (0.057 degrees = 1e-3 rad) with the
/// cursor a hair beside the axis pixel: the refuters' headline row (z = 9.5
/// at 0.0005 off, 7.0 at 0.003 off, -10 at 0.02 off on the tip).
#[test]
fn end_on_lock_at_the_app_top_view_tilt_stays_at_the_anchor() {
    let scene = axes_scene();
    let mut bad = Vec::new();
    for off in [0.0, -0.0005, -0.003, -0.01, 0.003] {
        // Ray starts (off, 0, 10), direction tilted 1e-3 rad in x.
        let t = 1e-3f64;
        let d = Vec3::new(kernel::trig::sin(t), 0.0, -kernel::trig::cos(t));
        let s = resolve(
            &scene,
            p(off, 0.0, 10.0),
            d,
            Point3::ORIGIN,
            SnapLock::Axis(Axis::Z),
            0.08,
            ApertureMode::Cylinder,
        );
        // The ray passes the anchor's height at x = off + 10*tan(t), well
        // inside the 0.02 on-anchor ring for every `off` listed.
        if !s.position.approx_eq(Point3::ORIGIN, 1e-9) {
            bad.push((off, s.position.z, s.kind));
        }
    }
    assert!(bad.is_empty(), "(off, z, kind): {bad:?}");
}

// ── Perspective, eye on or beside the lock line ──────────────────────

/// z of the point of the Z line through `anchor` nearest the ray, closed
/// form for two skew lines (independent of the crate).
fn nearest_z(anchor: Point3, origin: Point3, dir: Vec3) -> f64 {
    let e = Vec3::new(0.0, 0.0, 1.0);
    let w = anchor - origin;
    let b = e.dot(dir);
    let t = (b * dir.dot(w) - e.dot(w)) / (1.0 - b * b);
    anchor.z + t
}

/// Perspective Top view: eye (ex, 0, 10) beside (or on) the Z line through
/// the origin, rays within 1e-3 .. 1e-6 rad of the lock. The answer is
/// finite, on the lock line, and is the anchor or the true nearest lock
/// point in front of the eye with depth of at least 1 m; it is never a point
/// at the eye's own height (z about 10) with sub-metre depth.
#[test]
fn perspective_near_parallel_ray_does_not_leak_the_eye_height() {
    let eye_z = 10.0;
    for scene in [axes_scene(), guide_scene(0.0)] {
        let mut bad = Vec::new();
        for ex in [0.0, 1e-4, 1e-3, 0.01] {
            for a in [1e-3, 1e-4, 1e-6, 0.0, -1e-6, -1e-4, -1e-3] {
                // Aim relative to straight down; a is the x slope.
                let eye = p(ex, 0.0, eye_z);
                let dir = Vec3::new(a, 0.0, -1.0).normalized().unwrap();
                let s = resolve(
                    &scene,
                    eye,
                    dir,
                    Point3::ORIGIN,
                    SnapLock::Axis(Axis::Z),
                    0.01,
                    ApertureMode::Cone,
                );
                let q = s.position;
                let finite = q.x.is_finite() && q.y.is_finite() && q.z.is_finite();
                let on_lock = q.x.abs() < 1e-9 && q.y.abs() < 1e-9;
                let depth = (q - eye).dot(dir);
                let is_anchor = q.approx_eq(Point3::ORIGIN, 1e-9);
                let nz = nearest_z(Point3::ORIGIN, eye, dir);
                let is_nearest = (q.z - nz).abs() < 1e-6 && depth >= 1.0;
                if !(finite && on_lock && (is_anchor || is_nearest)) {
                    bad.push((ex, a, q.z, depth));
                }
            }
        }
        assert!(
            bad.is_empty(),
            "(eye x, slope, z, depth) not the anchor nor the nearest lock point: {bad:?}"
        );
    }
}
