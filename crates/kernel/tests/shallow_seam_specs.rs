//! Booleans whose faces cross at a shallow dihedral angle commit wherever
//! the solids sit. The seam where two face planes meet is the same line
//! however the pair is translated, so a result that commits with the seam
//! through the world origin must commit, with the same volume, anywhere
//! else in a model of ordinary size.

use kernel::{BooleanOp, Object, Plane, Point3, Profile, Transform, Vec3};

fn prism(pts: Vec<Point3>, n: Vec3, depth: f64) -> Object {
    let plane = Plane::from_point_normal(pts[0], n).unwrap();
    Object::from_extrusion(&Profile::new(plane, pts, vec![]).unwrap(), depth).unwrap()
}

/// A 10 x 10 x 1 m slab, built directly at `o` (no transform).
fn slab(o: Vec3) -> Object {
    let p = |x: f64, y: f64, z: f64| Point3::new(x + o.x, y + o.y, z + o.z);
    prism(
        vec![
            p(0., 0., 0.),
            p(10., 0., 0.),
            p(10., 10., 0.),
            p(0., 10., 0.),
        ],
        Vec3::new(0., 0., 1.),
        1.0,
    )
}

/// Footprint x 2.5..7.5, y 2.5..7.7, bottom z = 0.5, flat top
/// z = 1 + s * (5 - x): the top crosses the slab's top face along x = 5
/// at slope `s`.
fn wedge(o: Vec3, s: f64) -> Object {
    let p = |x: f64, y: f64, z: f64| Point3::new(x + o.x, y + o.y, z + o.z);
    prism(
        vec![
            p(2.5, 2.5, 0.5),
            p(7.5, 2.5, 0.5),
            p(7.5, 2.5, 1.0 - 2.5 * s),
            p(2.5, 2.5, 1.0 + 2.5 * s),
        ],
        Vec3::new(0., -1., 0.),
        -5.2,
    )
}

/// Every refusal or wrong volume of Union, Subtract and Intersect of the
/// slab and the wedge at `o` with slope `s`.
fn slab_wedge_failures(o: Vec3, s: f64) -> Vec<String> {
    let (a, b) = (slab(o), wedge(o, s));
    a.validate().unwrap();
    b.validate().unwrap();
    // The wedge's volume inside the slab (z 0.5..1).
    let overlap = 13.0 - 16.25 * s;
    let mut bad = Vec::new();
    for (op, want) in [
        (BooleanOp::Union, 100.0 + 13.0 - overlap),
        (BooleanOp::Subtract, 100.0 - overlap),
        (BooleanOp::Intersect, overlap),
    ] {
        let at = format!("offset ({}, {}, {}) slope {s:e} {op:?}", o.x, o.y, o.z);
        match Object::boolean(op, &a, &b, &Transform::IDENTITY) {
            Ok(r) => {
                r.validate().unwrap();
                let v = r.volume().unwrap();
                if (v - want).abs() > 1e-6 {
                    bad.push(format!("{at}: volume off by {:e}", v - want));
                }
            }
            Err(e) => bad.push(format!("{at}: refused {e:?}")),
        }
    }
    bad
}

/// Control: with the seam through the world origin, every slope commits.
#[test]
fn shallow_seam_through_the_origin_commits() {
    let mut bad = Vec::new();
    for s in [1e-3, 3e-4, 3e-5] {
        bad.extend(slab_wedge_failures(Vec3::new(-5., -5., -1.), s));
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

/// The same pair a few metres from the origin commits too.
#[test]
fn shallow_seam_near_the_origin_commits() {
    let mut bad = Vec::new();
    for s in [3e-4, 3e-5] {
        bad.extend(slab_wedge_failures(Vec3::new(0., 0., 0.), s));
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

/// Tens to thousands of metres out, modest slopes (down to a 1 degree
/// slope at 5 km) commit.
#[test]
fn shallow_seam_away_from_the_origin_commits() {
    let mut bad = Vec::new();
    for (o, s) in [
        (Vec3::new(20., 20., 0.), 1e-3),
        (Vec3::new(100., 0., 0.), 1e-3),
        (Vec3::new(50., 50., 0.), 2e-3),
        (Vec3::new(5000., 5000., 0.), 0.01745),
    ] {
        bad.extend(slab_wedge_failures(o, s));
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

/// A unit cube, and a cutter whose bottom is the plane z = 1 tilted by
/// `ang` about the x axis, piercing the cube's top along y = 0.5: the
/// subtract leaves a shallow wedge pocket of volume 0.027 * ang.
fn tilted_pocket_failure(off: Vec3, ang: f64) -> Option<String> {
    let p = |x: f64, y: f64, z: f64| Point3::new(x + off.x, y + off.y, z + off.z);
    let base = prism(
        vec![p(0., 0., 0.), p(1., 0., 0.), p(1., 1., 0.), p(0., 1., 0.)],
        Vec3::new(0., 0., 1.),
        1.0,
    );
    let z = |y: f64| 1.0 + ang * (y - 0.5);
    let cutter = prism(
        vec![
            p(0.2, 0.2, z(0.2)),
            p(0.8, 0.2, z(0.2)),
            p(0.8, 0.8, z(0.8)),
            p(0.2, 0.8, z(0.8)),
        ],
        Vec3::new(0.0, -ang, 1.0),
        1.0,
    );
    let at = format!("offset ({}, {}, {}) tilt {ang:e}", off.x, off.y, off.z);
    match Object::boolean(BooleanOp::Subtract, &base, &cutter, &Transform::IDENTITY) {
        Ok(r) => {
            r.validate().unwrap();
            let v = r.volume().unwrap();
            let want = 1.0 - 0.027 * ang;
            ((v - want).abs() > 1e-9).then(|| format!("{at}: volume off by {:e}", v - want))
        }
        Err(e) => Some(format!("{at}: refused {e:?}")),
    }
}

/// Control: with the seam near the world origin, small tilts commit.
#[test]
fn tilted_cutter_pocket_with_seam_through_the_origin_commits() {
    let bad: Vec<String> = [1e-5, 1e-4, 3e-4, 1e-3]
        .into_iter()
        .filter_map(|ang| tilted_pocket_failure(Vec3::new(-0.5, -0.5, -1.0), ang))
        .collect();
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

/// The same pocket in the unit cube at the origin, and 10 m away.
#[test]
fn tilted_cutter_pocket_commits_wherever_it_sits() {
    let mut bad = Vec::new();
    for ang in [1e-5, 1e-4, 2e-4] {
        bad.extend(tilted_pocket_failure(Vec3::new(0., 0., 0.), ang));
    }
    for ang in [1e-4, 1e-3] {
        bad.extend(tilted_pocket_failure(Vec3::new(10., 10., 0.), ang));
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}
