//! Executable specs for where a closed Follow Me puts its seam when the
//! profile sits on a tangent joint between a straight and an arc.
//!
//! A full closed sweep does not depend on where the seam falls, so a
//! profile on a tangent joint, centered or not, sweeps like the same
//! section mid-straight. A partial sweep from the joint walks the way the
//! app's drag preview does: a positive stop (profile normal +X) goes into
//! the arc. These specs cover the kernel side only; the preview's own
//! direction is checked in the app tests.

use kernel::trig;
use kernel::{CurveGeom, Object, Plane, Point3, Profile, Vec3, WatertightState};

const N: usize = 12;

fn p(x: f64, y: f64, z: f64) -> Point3 {
    Point3::new(x, y, z)
}

/// A stadium of two straights and two semicircles of `n` facets, listed
/// starting `shift` vertices further along.
fn stadium(n: usize, shift: usize) -> (Vec<Point3>, Vec<Option<CurveGeom>>) {
    let pi = std::f64::consts::PI;
    let right = Some(CurveGeom {
        center: p(1.0, 0.5, 0.0),
        radius: 0.5,
    });
    let left = Some(CurveGeom {
        center: p(-1.0, 0.5, 0.0),
        radius: 0.5,
    });
    let mut pts = vec![p(-1.0, 0.0, 0.0), p(1.0, 0.0, 0.0)];
    let mut curves = vec![None];
    for i in 1..n {
        let a = -pi / 2.0 + pi * i as f64 / n as f64;
        curves.push(right);
        pts.push(p(1.0 + 0.5 * trig::cos(a), 0.5 + 0.5 * trig::sin(a), 0.0));
    }
    curves.push(right);
    pts.push(p(1.0, 1.0, 0.0));
    curves.push(None);
    pts.push(p(-1.0, 1.0, 0.0));
    for i in 1..n {
        let a = pi / 2.0 + pi * i as f64 / n as f64;
        curves.push(left);
        pts.push(p(-1.0 + 0.5 * trig::cos(a), 0.5 + 0.5 * trig::sin(a), 0.0));
    }
    curves.push(left);
    let m = pts.len();
    (
        (0..m).map(|i| pts[(i + shift) % m]).collect(),
        (0..m).map(|i| curves[(i + shift) % m]).collect(),
    )
}

/// A rectangle on the plane x = `x`, spanning y0..y1 and z 0..zh.
fn section(x: f64, y0: f64, y1: f64, zh: f64) -> Profile {
    let ring = vec![p(x, y0, 0.0), p(x, y1, 0.0), p(x, y1, zh), p(x, y0, zh)];
    let plane = Plane::from_point_normal(ring[0], Vec3::new(1.0, 0.0, 0.0)).unwrap();
    Profile::new(plane, ring, vec![]).unwrap()
}

fn volume(o: &Object) -> f64 {
    let mut v = 0.0;
    for f in o.faces().keys() {
        let ring: Vec<Point3> = o.loop_positions(o.faces()[f].outer_loop).collect();
        for i in 1..ring.len() - 1 {
            v += ring[0]
                .to_vec()
                .dot(ring[i].to_vec().cross(ring[i + 1].to_vec()))
                / 6.0;
        }
    }
    v
}

fn max_x(o: &Object) -> f64 {
    o.vertices()
        .values()
        .map(|v| v.position.x)
        .fold(f64::MIN, f64::max)
}

fn assert_sound(o: &Object) {
    o.validate().expect("the sweep validates");
    assert_eq!(o.watertight(), WatertightState::Watertight);
}

// T-F6: a coarse arc tangent to a straight joint (3 facets per half).
#[test]
fn full_closed_sweep_at_a_coarse_tangent_joint_succeeds() {
    let (path, curves) = stadium(3, 0);
    let profile = section(1.0, 0.4, 0.45, 0.05);
    let o = Object::from_follow_me(&profile, &path, true, &curves).unwrap_or_else(|e| {
        panic!("a full closed sweep at a tangent joint should succeed, got {e:?}")
    });
    assert_sound(&o);
    assert_eq!(o.faces().len(), 36);
}

// T-F2: a profile centered on the joint sweeps like the same section
// mid-straight, whatever the listing.
#[test]
fn full_closed_sweep_centered_on_a_tangent_joint_matches_mid_straight() {
    for shift in [0usize, 1, 5] {
        let (path, curves) = stadium(N, shift);
        let mid = Object::from_follow_me(&section(0.5, -0.05, 0.05, 0.1), &path, true, &curves)
            .expect("mid-straight sweeps");
        let joint = Object::from_follow_me(&section(1.0, -0.05, 0.05, 0.1), &path, true, &curves)
            .unwrap_or_else(|e| panic!("shift {shift}: joint sweep refused: {e:?}"));
        assert_sound(&joint);
        let (want, got) = (volume(&mid), volume(&joint));
        assert!(
            (got - want).abs() < 1e-9,
            "shift {shift}: volume {got} != {want}"
        );
    }
}

// T-F2, partial variant: the seam stays at the joint and the sweep builds.
#[test]
fn partial_sweep_centered_on_a_tangent_joint_builds() {
    for shift in [0usize, 1, 5] {
        let (path, curves) = stadium(N, shift);
        let profile = section(1.0, -0.05, 0.05, 0.1);
        let o = Object::from_follow_me_to(&profile, &path, true, &curves, 0.4)
            .unwrap_or_else(|e| panic!("shift {shift}: centered partial sweep refused: {e:?}"));
        assert_sound(&o);
    }
}

// T-F1: a partial sweep from the joint with a positive stop (profile
// normal +X) goes into the arc, as the drag preview does, for either side
// of the path and any listing. Kernel side only.
#[test]
fn partial_sweep_from_a_tangent_joint_goes_into_the_previewed_arc() {
    let mut failures = Vec::new();
    for (y0, y1) in [(0.05, 0.15), (-0.15, -0.05)] {
        for shift in [0usize, 1, 5] {
            let (path, curves) = stadium(N, shift);
            let profile = section(1.0, y0, y1, 0.1);
            match Object::from_follow_me_to(&profile, &path, true, &curves, 0.4) {
                Ok(o) => {
                    o.validate().expect("validates");
                    if max_x(&o) < 1.2 {
                        failures.push(format!("y[{y0},{y1}] shift {shift}: stays on the straight"));
                    }
                }
                Err(e) => failures.push(format!("y[{y0},{y1}] shift {shift}: {e:?}")),
            }
        }
    }
    assert!(
        failures.is_empty(),
        "+0.4 should sweep into the arc: {failures:?}"
    );
}
