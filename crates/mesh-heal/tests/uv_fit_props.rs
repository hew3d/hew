//! Properties of `fit_uv_frame_approx`: corner UVs of an in-plane texture
//! placement are reproduced for planar and slightly off-planar faces, the
//! fit is scale invariant, and sliver triangles keep their digits.
#![allow(clippy::disallowed_methods)]

use kernel::{Point3, Vec3};
use mesh_heal::uv::fit_uv_frame_approx;
use proptest::prelude::*;

fn unit(v: Vec3) -> Vec3 {
    v * (1.0 / v.length())
}

/// An orthonormal frame (`x`, `y`, `n`) from two angles.
fn frame(theta: f64, phi: f64) -> (Vec3, Vec3, Vec3) {
    let n = Vec3::new(phi.sin() * theta.cos(), phi.sin() * theta.sin(), phi.cos());
    let helper = if n.z.abs() < 0.9 {
        Vec3::new(0.0, 0.0, 1.0)
    } else {
        Vec3::new(1.0, 0.0, 0.0)
    };
    let x = unit(helper.cross(n));
    let y = n.cross(x);
    (x, y, n)
}

fn uvs_of(pts: &[Point3], n: Vec3, s: Vec3, t: Vec3, u0: f64, v0: f64) -> Vec<[f64; 2]> {
    let flat = |v: Vec3| v - n * v.dot(n);
    let (s, t) = (flat(s), flat(t));
    pts.iter()
        .map(|p| {
            let p = p.to_vec();
            [s.dot(p) + u0, t.dot(p) + v0]
        })
        .collect()
}

fn miss(pts: &[Point3], uvs: &[[f64; 2]]) -> f64 {
    let (f, _) = fit_uv_frame_approx(pts, uvs).expect("a frame");
    pts.iter()
        .zip(uvs)
        .map(|(&p, uv)| {
            let g = f.apply(p);
            (g[0] - uv[0]).abs().max((g[1] - uv[1]).abs())
        })
        .fold(0.0, f64::max)
}

/// A convex quad-ish ring in the plane, `lift` off the plane at each corner.
fn ring(
    o: Vec3,
    x: Vec3,
    y: Vec3,
    n: Vec3,
    (w, h): (f64, f64),
    first: f64,
    lift: [f64; 5],
) -> Vec<Point3> {
    let at = |a: f64, b: f64, l: f64| {
        let p = o + x * a + y * b + n * l;
        Point3::new(p.x, p.y, p.z)
    };
    vec![
        at(0.0, 0.0, lift[0]),
        at(first, 0.0, lift[1]),
        at(w, 0.0, lift[2]),
        at(w, h, lift[3]),
        at(0.0, h, lift[4]),
    ]
}

proptest! {
    #[test]
    fn planar_corners_are_reproduced(
        theta in 0.0f64..std::f64::consts::TAU, phi in 0.1f64..3.0,
        ox in -100.0f64..100.0, oy in -100.0f64..100.0, oz in -100.0f64..100.0,
        w in 0.05f64..5.0, h in 0.05f64..5.0, first in 0.05f64..1.0,
        s in prop::array::uniform3(-5.0f64..5.0),
        t in prop::array::uniform3(-5.0f64..5.0),
        u0 in -50.0f64..50.0, v0 in -50.0f64..50.0,
    ) {
        let (x, y, n) = frame(theta, phi);
        let pts = ring(Vec3::new(ox, oy, oz), x, y, n, (w, h), first * w, [0.0; 5]);
        let uvs = uvs_of(&pts, n, Vec3::new(s[0], s[1], s[2]), Vec3::new(t[0], t[1], t[2]), u0, v0);
        prop_assert!(miss(&pts, &uvs) < 1e-8);
    }

    #[test]
    fn off_planar_corners_stay_in_plane_and_are_reproduced(
        theta in 0.0f64..std::f64::consts::TAU, phi in 0.1f64..3.0,
        ox in -100.0f64..100.0, oy in -100.0f64..100.0, oz in -100.0f64..100.0,
        first in 1e-5f64..1e-3,
        lift in prop::array::uniform5(-2e-5f64..2e-5),
        s in prop::array::uniform3(-5.0f64..5.0),
        t in prop::array::uniform3(-5.0f64..5.0),
        u0 in -50.0f64..50.0, v0 in -50.0f64..50.0,
    ) {
        let (x, y, n) = frame(theta, phi);
        let pts = ring(Vec3::new(ox, oy, oz), x, y, n, (1.0, 0.7), first, lift);
        let nn = {
            let mut a = Vec3::new(0.0, 0.0, 0.0);
            for i in 0..pts.len() {
                let (c, d) = (pts[i], pts[(i + 1) % pts.len()]);
                a = a + Vec3::new(
                    (c.y - d.y) * (c.z + d.z),
                    (c.z - d.z) * (c.x + d.x),
                    (c.x - d.x) * (c.y + d.y),
                );
            }
            unit(a)
        };
        let uvs = uvs_of(&pts, nn, Vec3::new(s[0], s[1], s[2]), Vec3::new(t[0], t[1], t[2]), u0, v0);
        let (f, _) = fit_uv_frame_approx(&pts, &uvs).expect("a frame");
        prop_assert!(f.s.dot(nn).abs() < 1e-6 && f.t.dot(nn).abs() < 1e-6);
        prop_assert!(miss(&pts, &uvs) < 1e-8);
    }

    #[test]
    fn the_fit_is_scale_invariant(
        theta in 0.0f64..std::f64::consts::TAU, phi in 0.1f64..3.0,
        k in 0.01f64..100.0,
        s in prop::array::uniform3(-5.0f64..5.0),
        t in prop::array::uniform3(-5.0f64..5.0),
        u0 in -5.0f64..5.0, v0 in -5.0f64..5.0,
    ) {
        let (x, y, n) = frame(theta, phi);
        let base = ring(Vec3::new(1.0, 2.0, 3.0), x, y, n, (1.0, 0.7), 0.4, [0.0; 5]);
        let scaled: Vec<Point3> =
            base.iter().map(|p| Point3::new(p.x * k, p.y * k, p.z * k)).collect();
        let sv = Vec3::new(s[0], s[1], s[2]);
        let tv = Vec3::new(t[0], t[1], t[2]);
        // The same UVs on the scaled face: gradients shrink by `k`.
        let uvs = uvs_of(&base, n, sv, tv, u0, v0);
        let (f1, _) = fit_uv_frame_approx(&base, &uvs).expect("a frame");
        let (f2, _) = fit_uv_frame_approx(&scaled, &uvs).expect("a frame");
        for (a, b) in [(f1.s, f2.s), (f1.t, f2.t)] {
            prop_assert!(((a - b * k).length()) < 1e-8 * (1.0 + a.length()));
        }
        prop_assert!(miss(&scaled, &uvs) < 1e-8);
    }

    #[test]
    fn slivers_keep_their_digits(
        theta in 0.0f64..std::f64::consts::TAU, phi in 0.1f64..3.0,
        ox in -50.0f64..50.0, oy in -50.0f64..50.0, oz in -50.0f64..50.0,
        tiny in 1e-5f64..1e-3, far in 1.0f64..10.0, skew in 0.0f64..1.0,
        s in prop::array::uniform3(-2.0f64..2.0),
        t in prop::array::uniform3(-2.0f64..2.0),
        u0 in -50.0f64..50.0, v0 in -50.0f64..50.0,
    ) {
        let (x, y, n) = frame(theta, phi);
        let o = Vec3::new(ox, oy, oz);
        let at = |a: f64, b: f64| { let p = o + x * a + y * b; Point3::new(p.x, p.y, p.z) };
        let pts = vec![at(0.0, 0.0), at(tiny, tiny * 0.3), at(far, far * skew)];
        let uvs = uvs_of(&pts, n, Vec3::new(s[0], s[1], s[2]), Vec3::new(t[0], t[1], t[2]), u0, v0);
        prop_assert!(miss(&pts, &uvs) < 1e-7);
    }
}
