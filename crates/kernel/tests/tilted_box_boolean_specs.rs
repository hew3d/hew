//! Booleans of two boxes of the same height, one turned about a line along
//! one of its bottom edges or beside it. The turned box's bottom edge lies
//! in the other's bottom face without reaching across it, and at a tiny
//! angle the two tops cross within a hair of its top edge. Every op
//! commits, at every angle, with the volume of the exact overlap.

use kernel::{BooleanOp, Object, Plane, Point3, Profile, Transform, Vec3, WatertightState};

/// The angles, radians; each is run both ways.
const ANGLES: [f64; 8] = [8.7e-7, 1e-6, 1e-5, 1e-4, 1e-3, 0.01, 0.1, 0.5];

/// The box `x0..x0+2`, `y0..y0+depth`, `0..1` with its corners turned by
/// `th` about the line `y = hinge`, `z = 0`.
fn turned(x0: f64, y0: f64, depth: f64, hinge: f64, th: f64) -> Object {
    let turn = |[y, z]: [f64; 2]| {
        let [py, pz] = turn(y, z, hinge, th);
        Point3::new(x0, py, pz)
    };
    let ring: Vec<Point3> = [[y0, 0.0], [y0 + depth, 0.0], [y0 + depth, 1.0], [y0, 1.0]]
        .map(turn)
        .to_vec();
    let plane = Plane::from_point_normal(ring[0], Vec3::new(1.0, 0.0, 0.0)).unwrap();
    Object::from_extrusion(&Profile::new(plane, ring, vec![]).unwrap(), 2.0).unwrap()
}

/// `(y, z)` turned by `th` about `(hinge, 0)`.
fn turn(y: f64, z: f64, hinge: f64, th: f64) -> [f64; 2] {
    let (s, c) = kernel::trig::sin_cos(th);
    let d = y - hinge;
    [hinge + d * c - z * s, d * s + z * c]
}

/// The area the still box's side `0..depth_a` by `0..1` shares with the
/// turned box's side: the turned quadrilateral clipped by the four sides of
/// the still one. Uses none of the kernel.
fn shared_area(depth_a: f64, hinge: f64, th: f64) -> f64 {
    let mut poly: Vec<[f64; 2]> = [[1.0, 0.0], [3.0, 0.0], [3.0, 1.0], [1.0, 1.0]]
        .map(|[y, z]| turn(y, z, hinge, th))
        .to_vec();
    // Each side as (axis, sign, limit): keep sign * (p[axis] - limit) >= 0.
    for (axis, sign, limit) in [
        (0, 1.0, 0.0),
        (0, -1.0, depth_a),
        (1, 1.0, 0.0),
        (1, -1.0, 1.0),
    ] {
        let d = |p: [f64; 2]| sign * (p[axis] - limit);
        let mut out = Vec::new();
        for i in 0..poly.len() {
            let (p, q) = (poly[i], poly[(i + 1) % poly.len()]);
            if d(p) >= 0.0 {
                out.push(p);
            }
            if (d(p) >= 0.0) != (d(q) >= 0.0) {
                let t = d(p) / (d(p) - d(q));
                out.push([p[0] + (q[0] - p[0]) * t, p[1] + (q[1] - p[1]) * t]);
            }
        }
        poly = out;
    }
    (0..poly.len())
        .map(|i| {
            let (p, q) = (poly[i], poly[(i + 1) % poly.len()]);
            0.5 * (p[0] * q[1] - q[0] * p[1])
        })
        .sum()
}

/// Every op at every angle about `hinge`, the still box `depth_a` deep:
/// the cells that refuse, are invalid or open, fall into pieces or miss
/// the volume.
fn failing(depth_a: f64, hinge: f64) -> Vec<String> {
    let a = turned(0.0, 0.0, depth_a, 0.0, 0.0);
    let mut bad = Vec::new();
    for th in ANGLES.iter().flat_map(|&t| [t, -t]) {
        let b = turned(1.0, 1.0, 2.0, hinge, th);
        let shared = shared_area(depth_a, hinge, th); // times 1 m along x
        let whole = 2.0 * depth_a;
        for (op, first, second, want) in [
            (BooleanOp::Union, &a, &b, whole + 4.0 - shared),
            (BooleanOp::Union, &b, &a, whole + 4.0 - shared),
            (BooleanOp::Subtract, &a, &b, whole - shared),
            (BooleanOp::Subtract, &b, &a, 4.0 - shared),
            (BooleanOp::Intersect, &a, &b, shared),
            (BooleanOp::Intersect, &b, &a, shared),
        ] {
            let which = if std::ptr::eq(first, &a) {
                "a, b"
            } else {
                "b, a"
            };
            let tag = format!("depth {depth_a} hinge {hinge} angle {th:e} {op:?}({which})");
            match Object::boolean(op, first, second, &Transform::IDENTITY) {
                Err(e) => bad.push(format!("{tag}: {e:?}")),
                Ok(r) => {
                    if let Err(e) = r.validate() {
                        bad.push(format!("{tag}: invalid {e:?}"));
                    } else if r.watertight() != WatertightState::Watertight {
                        bad.push(format!("{tag}: open"));
                    } else if (r.volume().unwrap() - want).abs() > 1e-6 {
                        // The tidy may move a 2 m by 2 m face by its reach,
                        // 0.2 um.
                        bad.push(format!("{tag}: volume {} not {want}", r.volume().unwrap()));
                    }
                }
            }
        }
    }
    bad
}

fn assert_all_commit(depth_a: f64, hinges: &[f64]) {
    let bad: Vec<String> = hinges.iter().flat_map(|&h| failing(depth_a, h)).collect();
    assert!(bad.is_empty(), "{} failures: {bad:#?}", bad.len());
}

#[test]
fn a_box_turned_about_its_own_edge_commits_every_boolean() {
    assert_all_commit(2.0, &[1.0]);
}

#[test]
fn a_box_turned_about_the_other_boxs_edge_commits_every_boolean() {
    assert_all_commit(2.0, &[0.0, 2.0]);
}

#[test]
fn a_box_turned_about_a_line_a_millimeter_off_its_edge_commits_every_boolean() {
    assert_all_commit(2.0, &[0.999, 1.001]);
}

#[test]
fn a_deeper_box_whose_middle_misses_the_turned_edge_commits_every_boolean() {
    assert_all_commit(2.3, &[0.0, 0.999, 1.0, 1.001, 2.0]);
}

/// One cell of the deeper box turned a microradian about a line a
/// millimeter past its edge: the op commits with the exact overlap.
fn assert_deeper_microradian_cell(op: BooleanOp, turned_first: bool) {
    let (depth_a, hinge, th) = (2.3, 1.001, -1e-6);
    let a = turned(0.0, 0.0, depth_a, 0.0, 0.0);
    let b = turned(1.0, 1.0, 2.0, hinge, th);
    let shared = shared_area(depth_a, hinge, th); // times 1 m along x
    let want = match (op, turned_first) {
        (BooleanOp::Intersect, _) => shared,
        (BooleanOp::Subtract, true) => 4.0 - shared,
        (BooleanOp::Subtract, false) => 2.0 * depth_a - shared,
        (BooleanOp::Union, _) => 2.0 * depth_a + 4.0 - shared,
    };
    let (first, second) = if turned_first { (&b, &a) } else { (&a, &b) };
    let r = Object::boolean(op, first, second, &Transform::IDENTITY)
        .unwrap_or_else(|e| panic!("{op:?}, turned box first {turned_first}: {e:?}"));
    r.validate().unwrap();
    assert_eq!(r.watertight(), WatertightState::Watertight);
    let v = r.volume().unwrap();
    assert!((v - want).abs() <= 1e-6, "volume {v} not {want}");
}

#[test]
fn a_box_turned_a_microradian_loses_a_deeper_box() {
    assert_deeper_microradian_cell(BooleanOp::Subtract, true);
}

#[test]
fn a_deeper_box_meets_a_box_turned_a_microradian() {
    assert_deeper_microradian_cell(BooleanOp::Intersect, false);
}

#[test]
fn a_box_turned_a_microradian_meets_a_deeper_box() {
    assert_deeper_microradian_cell(BooleanOp::Intersect, true);
}

/// A bar with a square section, standing on one of its long edges in the
/// middle of the still box's top: the two share a line and nothing else.
#[test]
fn a_bar_balanced_on_a_face_unions_as_two_pieces() {
    let a = turned(0.0, 0.0, 2.0, 0.0, 0.0);
    for (x0, x1) in [(0.5, 1.5), (-1.0, 3.0), (0.0, 2.0), (1.0, 3.0)] {
        let ring = [[1.0, 1.0], [1.5, 1.5], [1.0, 2.0], [0.5, 1.5]]
            .map(|[y, z]| Point3::new(x0, y, z))
            .to_vec();
        let plane = Plane::from_point_normal(ring[0], Vec3::new(1.0, 0.0, 0.0)).unwrap();
        let bar =
            Object::from_extrusion(&Profile::new(plane, ring, vec![]).unwrap(), x1 - x0).unwrap();
        for (p, q) in [(&a, &bar), (&bar, &a)] {
            let r = Object::boolean_product(BooleanOp::Union, p, q, &Transform::IDENTITY)
                .unwrap_or_else(|e| panic!("bar {x0}..{x1}: {e:?}"));
            r.validate().unwrap();
            let pieces = r.split_solids();
            assert_eq!(pieces.len(), 2, "bar {x0}..{x1}");
            for s in &pieces {
                assert_eq!(s.watertight(), WatertightState::Watertight);
                assert_eq!(s.faces().len(), 6, "bar {x0}..{x1}");
            }
            let v: f64 = pieces.iter().map(|s| s.volume().unwrap()).sum();
            assert!((v - 4.0 - 0.5 * (x1 - x0)).abs() < 1e-9, "bar {x0}..{x1}");
        }
    }
}

/// One solid that would touch itself along an edge is not two pieces, and
/// no solid with four faces on one edge is valid: still refused.
#[test]
fn a_union_that_would_touch_itself_along_an_edge_is_still_refused() {
    // A hook in plan (a base, a right arm, a top bar reaching back to
    // x = 1) and a box on the base whose far corner meets the bar's end.
    let ring = [
        [0.0, 0.0],
        [3.0, 0.0],
        [3.0, 3.0],
        [1.0, 3.0],
        [1.0, 2.0],
        [2.0, 2.0],
        [2.0, 1.0],
        [0.0, 1.0],
    ];
    let plan = |ring: &[[f64; 2]]| {
        let pts: Vec<Point3> = ring.iter().map(|&[x, y]| Point3::new(x, y, 0.0)).collect();
        let plane = Plane::from_point_normal(pts[0], Vec3::new(0.0, 0.0, 1.0)).unwrap();
        Object::from_extrusion(&Profile::new(plane, pts, vec![]).unwrap(), 1.0).unwrap()
    };
    let hook = plan(&ring);
    let block = plan(&[[0.0, 1.0], [1.0, 1.0], [1.0, 2.0], [0.0, 2.0]]);
    assert_eq!(
        Object::boolean(BooleanOp::Union, &hook, &block, &Transform::IDENTITY).unwrap_err(),
        kernel::BooleanError::DegenerateContact
    );
}
