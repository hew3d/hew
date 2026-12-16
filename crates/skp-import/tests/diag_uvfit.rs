//! The UV frame fitted to a face's corner UVs must be the face's in-plane
//! texture placement: SketchUp measures a placement in the face plane only,
//! so its corner UVs are an exact affine function of the in-plane position.
//!
//! `mesh_heal::uv::fit_uv_frame_approx` builds its basis from the first
//! edge (`p1 - p0`) without removing that edge's component along the face
//! normal, and solves the normal equations about the first corner. On a
//! face a few hundredths of a millimeter off planar with a short first
//! edge, the fitted frame carries a large slope along the normal (so the
//! UV it draws at the off-plane corners moves), and on a sliver triangle
//! the squared conditioning costs it digits. Each save then reads a frame
//! a little different from the one written, and the corner UVs drift by
//! 1e-6 to 1e-3 with the geometry unchanged.
#![allow(clippy::disallowed_methods)]

use kernel::{Point3, Vec3};
use mesh_heal::uv::fit_uv_frame_approx;

fn newell(pts: &[Point3]) -> Vec3 {
    let mut n = Vec3::new(0.0, 0.0, 0.0);
    for i in 0..pts.len() {
        let (c, d) = (pts[i], pts[(i + 1) % pts.len()]);
        n = n + Vec3::new(
            (c.y - d.y) * (c.z + d.z),
            (c.z - d.z) * (c.x + d.x),
            (c.x - d.x) * (c.y + d.y),
        );
    }
    n * (1.0 / n.length())
}

/// The corner UVs SketchUp gives a face: an affine function of the corner's
/// position projected into the face plane (`s`, `t` are in-plane).
fn in_plane_uvs(pts: &[Point3], s: Vec3, t: Vec3, u0: f64, v0: f64) -> Vec<[f64; 2]> {
    let n = newell(pts);
    let flat = |v: Vec3| v - n * v.dot(n);
    let (s, t) = (flat(s), flat(t));
    pts.iter()
        .map(|p| {
            let p = p.to_vec();
            [s.dot(p) + u0, t.dot(p) + v0]
        })
        .collect()
}

fn worst_corner_miss(pts: &[Point3], uvs: &[[f64; 2]]) -> f64 {
    let (frame, _) = fit_uv_frame_approx(pts, uvs).expect("a frame");
    pts.iter()
        .zip(uvs)
        .map(|(&p, uv)| {
            let got = frame.apply(p);
            (got[0] - uv[0]).abs().max((got[1] - uv[1]).abs())
        })
        .fold(0.0, f64::max)
}

/// Five corners 20 micrometers off planar, the first edge 90 micrometers
/// long: the frame must stay in the plane and reproduce the corner UVs.
#[test]
fn a_fitted_frame_is_in_the_face_plane_when_corners_are_slightly_off_plane() {
    // A face standing in a plane at 58 m, tile about 0.15 m.
    let o = Point3::new(58.2454, -8.8569, 56.9463);
    // In-plane axes (0.8, 0.6, 0) and (0, 0, 1); the plane's normal is
    // (0.6, -0.8, 0), and `h` is a height off the plane.
    let at = |x: f64, y: f64, h: f64| {
        Point3::new(o.x + 0.8 * x + 0.6 * h, o.y + 0.6 * x - 0.8 * h, o.z + y)
    };
    // Rectangle-ish ring in the (x, y) plane with heights up to 20 um.
    let pts = vec![
        at(0.0, 0.0, 0.0),
        at(0.00009, 0.0, 2.0e-5),
        at(1.0, 0.0, 0.0),
        at(1.0, 0.7, 1.5e-5),
        at(0.0, 0.7, 0.0),
    ];
    let uvs = in_plane_uvs(
        &pts,
        Vec3::new(6.4, -1.4, 0.4),
        Vec3::new(-1.6, -34.4, -114.6),
        361.5,
        7169.0,
    );
    let (frame, _) = fit_uv_frame_approx(&pts, &uvs).expect("a frame");
    let n = newell(&pts);
    let lean = frame.s.dot(n).abs().max(frame.t.dot(n).abs());
    assert!(
        lean < 1e-6,
        "the fitted frame leans {lean:e} per meter out of the face plane"
    );
    let miss = worst_corner_miss(&pts, &uvs);
    assert!(miss < 1e-9, "a corner's UV is off by {miss:e}");
}

/// A sliver triangle (a 32 micrometer edge beside a 7 m one) at 40 m, UV
/// about -50: the fit must reproduce the corner UVs, not lose digits to
/// the conditioning.
#[test]
fn a_fitted_frame_reproduces_the_corner_uvs_of_a_sliver_triangle() {
    let pts = vec![
        Point3::new(29.4917843817485, 39.71664614606963, 19.477769948418825),
        Point3::new(29.491755423561308, 39.71663584869718, 19.477778818006072),
        Point3::new(27.886633635907938, 34.93364755503963, 24.253228961030878),
    ];
    let uvs = in_plane_uvs(
        &pts,
        Vec3::new(-1.6381726797, -0.0890963793, 0.0),
        Vec3::new(0.0832393649, -1.5300536226, 1.5606699256),
        1.2026780695,
        -7.0,
    );
    let miss = worst_corner_miss(&pts, &uvs);
    assert!(miss < 1e-7, "a corner's UV is off by {miss:e}");
}
