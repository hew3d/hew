//! Shallow seams on large faces commit. A slab hundreds of meters across
//! and a small cutter whose bottom crosses the slab's top at a tiny angle
//! meet along one seam, and both faces' arrangements must place it at the
//! same points: computed about a point far from the seam, the two copies
//! drift apart at shallow angles and the result fails to weld. Every
//! rotation of the pair commits, with the expected volume.

use kernel::{BooleanOp, Object, Plane, Point3, Profile, Transform, Vec3};

fn prism(pts: Vec<Point3>, n: Vec3, depth: f64) -> Object {
    let plane = Plane::from_point_normal(pts[0], n).unwrap();
    Object::from_extrusion(&Profile::new(plane, pts, vec![]).unwrap(), depth).unwrap()
}

/// A slab of half-size `l`, 1 m thick, top at z = 0, and a 0.6 m cutter on
/// the origin whose bottom is tilted by `ang`; both built rotated by the
/// same rotation (about z by `rz`, then about x by `rx`).
fn failures(l: f64, ang: f64, rz: f64, rx: f64) -> Vec<String> {
    let rot = move |x: f64, y: f64, z: f64| {
        let (x, y) = (
            x * libm::cos(rz) - y * libm::sin(rz),
            x * libm::sin(rz) + y * libm::cos(rz),
        );
        let (y, z) = (
            y * libm::cos(rx) - z * libm::sin(rx),
            y * libm::sin(rx) + z * libm::cos(rx),
        );
        Point3::new(x, y, z)
    };
    let nrm = move |x: f64, y: f64, z: f64| rot(x, y, z) - rot(0., 0., 0.);
    let base = prism(
        vec![
            rot(-l, -l, -1.),
            rot(l, -l, -1.),
            rot(l, l, -1.),
            rot(-l, l, -1.),
        ],
        nrm(0., 0., 1.),
        1.0,
    );
    let z = |y: f64| ang * y;
    let cutter = prism(
        vec![
            rot(-0.3, -0.3, z(-0.3)),
            rot(0.3, -0.3, z(-0.3)),
            rot(0.3, 0.3, z(0.3)),
            rot(-0.3, 0.3, z(0.3)),
        ],
        nrm(0.0, -ang, 1.0),
        1.0,
    );
    base.validate().unwrap();
    cutter.validate().unwrap();
    let mut out = vec![];
    for op in [BooleanOp::Subtract, BooleanOp::Intersect, BooleanOp::Union] {
        match Object::boolean(op, &base, &cutter, &Transform::IDENTITY) {
            Ok(o) => {
                o.validate().unwrap();
                if op == BooleanOp::Intersect {
                    let v = o.volume().unwrap();
                    if (v - 0.027 * ang).abs() > 1e-2 * 0.027 * ang {
                        out.push(format!("{op:?} volume {v:e}"));
                    }
                }
            }
            Err(e) => out.push(format!("{op:?} {e:?}")),
        }
    }
    out
}

#[test]
fn shallow_seam_through_the_origin_on_large_faces_commits() {
    let mut bad = Vec::new();
    for (l, ang) in [
        (50.0, 5e-6),
        (100.0, 1e-5),
        (300.0, 1e-5),
        (300.0, 3e-5),
        (1000.0, 1e-4),
    ] {
        let mut n = 0;
        let mut sample = String::new();
        for k in 0..200 {
            let f = failures(l, ang, 0.1 + 0.2 * k as f64, 0.05 * (k % 7) as f64);
            if !f.is_empty() {
                n += 1;
                sample = format!("k={k}: {}", f.join("; "));
            }
        }
        eprintln!("l={l} ang={ang:e}: {n}/200 rotations fail {sample}");
        if n > 0 {
            bad.push((l, ang, n));
        }
    }
    assert!(bad.is_empty(), "{bad:?}");
}
