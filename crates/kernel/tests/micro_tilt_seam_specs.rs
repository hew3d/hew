//! Faces that cross at a tilt under a microradian still meet along a seam.
//! Every pair of faces is either coplanar or crossing: a slab and a prism
//! whose top crosses the slab's top face at a tiny tilt commit every boolean
//! with the analytic volume, wherever the pair sits.

use kernel::{BooleanOp, Object, Plane, Point3, Profile, Transform, Vec3};

/// The 10 x 10 x 1 m slab -5..5 x -5..5 x -1..0, moved by `o`.
fn slab(o: Vec3) -> Object {
    let p = |x: f64, y: f64, z: f64| Point3::new(x + o.x, y + o.y, z + o.z);
    let pts = vec![
        p(-5., -5., -1.),
        p(5., -5., -1.),
        p(5., 5., -1.),
        p(-5., 5., -1.),
    ];
    let plane = Plane::from_point_normal(pts[0], Vec3::new(0., 0., 1.)).unwrap();
    Object::from_extrusion(&Profile::new(plane, pts, vec![]).unwrap(), 1.0).unwrap()
}

/// Footprint x -2.5..2.5, y -2.5..2.7, bottom z = -0.5, flat top
/// z = -th * x: the top crosses the slab's top along x = 0 at tilt `th`.
/// Moved by `o`.
fn cutter(o: Vec3, th: f64) -> Object {
    let p = |x: f64, y: f64, z: f64| Point3::new(x + o.x, y + o.y, z + o.z);
    let pts = vec![
        p(-2.5, -2.5, -0.5),
        p(2.5, -2.5, -0.5),
        p(2.5, -2.5, -2.5 * th),
        p(-2.5, -2.5, 2.5 * th),
    ];
    let plane = Plane::from_point_normal(pts[0], Vec3::new(0., -1., 0.)).unwrap();
    Object::from_extrusion(&Profile::new(plane, pts, vec![]).unwrap(), -5.2).unwrap()
}

#[test]
fn faces_tilted_under_a_microradian_commit_every_boolean() {
    let mut bad = Vec::new();
    for o in [Vec3::new(0., 0., 0.), Vec3::new(3.7, -1.2, 0.4)] {
        for th in [1e-8, 1e-7, 5e-7, 9e-7, 2e-6] {
            let (a, b) = (slab(o), cutter(o, th));
            a.validate().unwrap();
            b.validate().unwrap();
            // The prism's part above the slab is 16.25 th m^3; it holds 13 m^3.
            let above = 16.25 * th;
            for (op, want) in [
                (BooleanOp::Union, 100.0 + above),
                (BooleanOp::Subtract, 87.0 + above),
                (BooleanOp::Intersect, 13.0 - above),
            ] {
                match Object::boolean(op, &a, &b, &Transform::IDENTITY) {
                    Ok(r) => {
                        if let Err(e) = r.validate() {
                            bad.push(format!("{o:?} {th:e} {op:?} invalid: {e:?}"));
                            continue;
                        }
                        let v = r.volume().unwrap();
                        // At 1e-8 the crossing's walls are 25 nm tall, under
                        // the smallest feature; the result may close them by
                        // bending the top those nanometers, which moves the
                        // volume by under a micrometer over a square meter.
                        if (v - want).abs() > 1e-6 {
                            bad.push(format!("{o:?} {th:e} {op:?} volume {v} want {want}"));
                        }
                    }
                    Err(e) => bad.push(format!("{o:?} {th:e} {op:?} {e:?}")),
                }
            }
        }
    }
    assert!(bad.is_empty(), "{bad:#?}");
}
