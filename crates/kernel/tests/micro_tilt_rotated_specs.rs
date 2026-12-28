//! Faces that cross at a micro-tilt meet along a seam that lies on both
//! planes, in any orientation. A slab and a prism whose top crosses the
//! slab's top at a tilt of a nanoradian to a microradian, the pair rotated
//! about a skew axis so no normal is exact: no seam point lands off its
//! face's plane, and every boolean should commit, validate, be watertight
//! and hold the analytic volume.

use kernel::{
    BooleanError, BooleanOp, Object, Plane, Point3, Profile, Transform, Vec3, WatertightState,
};

/// The pair's placement: a rotation about the origin, then a move.
struct Pose {
    rot: Transform,
    offset: Vec3,
}

impl Pose {
    fn point(&self, x: f64, y: f64, z: f64) -> Point3 {
        self.rot.apply_point(Point3::new(x, y, z)) + self.offset
    }

    fn normal(&self, x: f64, y: f64, z: f64) -> Vec3 {
        self.rot.apply_vector(Vec3::new(x, y, z))
    }
}

fn prism(pts: Vec<Point3>, n: Vec3, depth: f64) -> Object {
    let plane = Plane::from_point_normal(pts[0], n).unwrap();
    Object::from_extrusion(&Profile::new(plane, pts, vec![]).unwrap(), depth).unwrap()
}

/// The 10 x 10 x 1 m slab -5..5 x -5..5 x -1..0, placed by `pose`.
fn slab(pose: &Pose) -> Object {
    let p = |x, y, z| pose.point(x, y, z);
    prism(
        vec![
            p(-5., -5., -1.),
            p(5., -5., -1.),
            p(5., 5., -1.),
            p(-5., 5., -1.),
        ],
        pose.normal(0., 0., 1.),
        1.0,
    )
}

/// Footprint x -2.5..2.5, y -2.5..2.7, bottom z = -0.5, flat top z = -th x:
/// the top crosses the slab's top along x = 0 at tilt `th`. Placed by `pose`.
fn cutter(pose: &Pose, th: f64) -> Object {
    let p = |x, y, z| pose.point(x, y, z);
    prism(
        vec![
            p(-2.5, -2.5, -0.5),
            p(2.5, -2.5, -0.5),
            p(2.5, -2.5, -2.5 * th),
            p(-2.5, -2.5, 2.5 * th),
        ],
        pose.normal(0., -1., 0.),
        -5.2,
    )
}

/// The placements of the grids: a rotation axis, its angle, then a move.
type Placement = ((f64, f64, f64), f64, (f64, f64, f64));

const POSES: [Placement; 5] = [
    ((0.3, 0.5, 0.8), 2.1, (0., 0., 0.)),
    ((0.3, 0.5, 0.8), 0.7, (3.7, -1.2, 0.4)),
    ((1.0, 0.0, 0.0), 0.7, (0., 0., 0.)),
    ((-0.6, 0.2, 0.75), 1.3, (-12.5, 40.25, 7.0)),
    ((0.1, -0.9, 0.4), 4.0, (0.25, 0.5, -3.0)),
];

/// Every pose, tilt and op of the pair: a label, the result, and the
/// analytic volume.
fn cases() -> Vec<(String, Result<Object, BooleanError>, f64)> {
    cases_at(&[1e-9, 3e-9, 1e-8, 3e-8, 1e-7, 5e-7, 1e-6])
}

/// The cells of [`cases`] at the given tilts.
fn cases_at(tilts: &[f64]) -> Vec<(String, Result<Object, BooleanError>, f64)> {
    let mut out = Vec::new();
    for &((ax, ay, az), angle, (ox, oy, oz)) in &POSES {
        let offset = Vec3::new(ox, oy, oz);
        let pose = Pose {
            rot: Transform::rotation(Vec3::new(ax, ay, az), angle).unwrap(),
            offset,
        };
        for &th in tilts {
            let (a, b) = (slab(&pose), cutter(&pose, th));
            a.validate().unwrap();
            b.validate().unwrap();
            // The prism's part above the slab is 16.25 th m^3; it holds 13 m^3.
            let above = 16.25 * th;
            for (op, want) in [
                (BooleanOp::Union, 100.0 + above),
                (BooleanOp::Subtract, 87.0 + above),
                (BooleanOp::Intersect, 13.0 - above),
            ] {
                let tag =
                    format!("axis ({ax}, {ay}, {az}) {angle} rad at {offset:?}, {th:e} {op:?}");
                out.push((tag, Object::boolean(op, &a, &b, &Transform::IDENTITY), want));
            }
        }
    }
    out
}

/// The seam of two faces at a micro-tilt is computed along the line of
/// their planes, whose direction carries an angular error of ~1e-16 over
/// the tilt. Every seam point must still lie on both planes within the
/// arrangement's tolerance: a point off them is `ArrangementFailed`.
#[test]
fn rotated_micro_tilt_seams_lie_on_both_planes() {
    let bad: Vec<String> = cases()
        .into_iter()
        .filter(|(_, r, _)| matches!(r, Err(BooleanError::ArrangementFailed)))
        .map(|(tag, _, _)| tag)
        .collect();
    assert!(
        bad.is_empty(),
        "{} seams off their planes: {bad:#?}",
        bad.len()
    );
}

#[test]
fn rotated_micro_tilts_commit_every_boolean() {
    let bad = failing_cells(cases());
    assert!(bad.is_empty(), "{} failures: {bad:#?}", bad.len());
}

/// Tilts under the parallel gate (1e-9 rad): the two tops are within
/// rounding of parallel and only nanometers apart over the prism, faces
/// that are almost coplanar. Every cell commits, validates, is watertight
/// and holds the analytic volume.
#[test]
fn rotated_sub_gate_tilts_commit_every_boolean() {
    let bad = failing_cells(cases_at(&[2e-10, 3e-10, 5e-10, 8e-10]));
    assert!(bad.is_empty(), "{} failures: {bad:#?}", bad.len());
}

/// Where the tilted top needs the move (3e-10 rad and up), the second
/// operand is what moves and the two faces come out as one flat face: the
/// flat volume, every vertex by the slab's top plane on it, and the slab's
/// own corners where they were, to the bit.
#[test]
fn rotated_sub_gate_tilts_come_out_flat() {
    let mut bad = Vec::new();
    for &((ax, ay, az), angle, (ox, oy, oz)) in &POSES {
        let pose = Pose {
            rot: Transform::rotation(Vec3::new(ax, ay, az), angle).unwrap(),
            offset: Vec3::new(ox, oy, oz),
        };
        for th in [3e-10, 5e-10, 8e-10] {
            let (a, b) = (slab(&pose), cutter(&pose, th));
            let up = pose.normal(0., 0., 1.);
            let top = a
                .faces()
                .values()
                .find(|f| f.plane.normal().dot(up) > 0.9)
                .unwrap()
                .plane;
            for (op, want) in [
                (BooleanOp::Union, 100.0),
                (BooleanOp::Subtract, 87.0),
                (BooleanOp::Intersect, 13.0),
            ] {
                let tag = format!("axis ({ax}, {ay}, {az}) {angle} rad, {th:e} {op:?}");
                let Ok(r) = Object::boolean(op, &a, &b, &Transform::IDENTITY) else {
                    bad.push(format!("{tag}: refused"));
                    continue;
                };
                let v = r.volume().unwrap();
                if (v - want).abs() > 1e-10 {
                    bad.push(format!("{tag}: volume {v} is not the flat {want}"));
                }
                let off = r.vertices().values().filter(|q| {
                    let d = top.signed_distance(q.position).abs();
                    d < 1e-6 && d > 1e-12
                });
                let off = off.count();
                if off > 0 {
                    bad.push(format!("{tag}: {off} vertices off the slab's top"));
                }
                // An Intersect keeps none of the slab's corners.
                if op != BooleanOp::Intersect {
                    let moved = a
                        .vertices()
                        .values()
                        .filter(|q| !r.vertices().values().any(|w| w.position == q.position));
                    let moved = moved.count();
                    if moved > 0 {
                        bad.push(format!("{tag}: {moved} corners of the slab moved"));
                    }
                }
            }
        }
    }
    assert!(bad.is_empty(), "{} failures: {bad:#?}", bad.len());
}

/// The cells that refuse, are invalid or open, or miss the volume bound.
fn failing_cells(cells: Vec<(String, Result<Object, BooleanError>, f64)>) -> Vec<String> {
    let mut bad = Vec::new();
    for (tag, r, want) in cells {
        match r {
            Ok(r) => {
                if let Err(e) = r.validate() {
                    bad.push(format!("{tag}: invalid {e:?}"));
                    continue;
                }
                if r.watertight() != WatertightState::Watertight {
                    bad.push(format!("{tag}: not watertight"));
                    continue;
                }
                let v = r.volume().unwrap();
                // At small tilts the crossing's walls are tens of nanometers
                // tall, under the smallest feature, and the tidy may close
                // them by moving points of a face. The bound, 1e-5 m^3, is
                // the maintainer's ruling: about the slab's 100 m^2 top
                // moved by 1e-7 m. It counts one face only, and half the
                // tidy's reach (`TIDY_REACH`, 2e-7 m); it is a ruling, not
                // a derived ceiling. The worst cell measured is 1.1e-6 off.
                let bound = 100.0 * 1e-7;
                if (v - want).abs() > bound {
                    bad.push(format!("{tag}: volume {v} want {want}"));
                }
            }
            Err(e) => bad.push(format!("{tag}: {e:?}")),
        }
    }
    bad
}

/// The smallest cell of `rotated_micro_tilts_commit_every_boolean`: the
/// first pose at a tilt of 1e-7 rad. The slab's top, the prism's tilted top
/// and the prism's end cap meet at one corner. The slab-top/prism-top seam
/// and the slab-top/end-cap seam each computed that corner on their own,
/// and at this tilt the two copies landed about 7.5e-9 m apart (measured
/// while diagnosing), farther than the arrangement merges, so the slab
/// top's seams did not close and the weld was open. The spec checks the
/// consequence: every op commits, validates, is watertight and holds the
/// analytic volume.
#[test]
fn a_micro_tilted_corner_of_three_faces_is_one_point() {
    let pose = Pose {
        rot: Transform::rotation(Vec3::new(0.3, 0.5, 0.8), 2.1).unwrap(),
        offset: Vec3::new(0., 0., 0.),
    };
    let th = 1e-7;
    let (a, b) = (slab(&pose), cutter(&pose, th));
    let above = 16.25 * th;
    for (op, want) in [
        (BooleanOp::Union, 100.0 + above),
        (BooleanOp::Intersect, 13.0 - above),
        (BooleanOp::Subtract, 87.0 + above),
    ] {
        let r = Object::boolean(op, &a, &b, &Transform::IDENTITY)
            .unwrap_or_else(|e| panic!("{op:?} at a tilt of {th:e} rad refused: {e:?}"));
        r.validate().unwrap();
        assert_eq!(r.watertight(), WatertightState::Watertight);
        let v = r.volume().unwrap();
        assert!((v - want).abs() <= 1e-6, "{op:?}: volume {v}, want {want}");
    }
}

/// The third pose turns about x, so the prism top crosses the slab's top
/// exactly on the slab's midline, x = 0. The ray `interior_point` shoots
/// from the middle of the slab's edge runs along that seam, and its
/// half-way point lands a few nanometers from it: on the prism's top within
/// rounding, where inside and outside are a coin toss. The slab's outer
/// part was then kept by Intersect. Every op at these tilts must commit.
#[test]
fn a_micro_tilted_seam_along_a_faces_midline_classifies_both_sides() {
    let pose = Pose {
        rot: Transform::rotation(Vec3::new(1.0, 0.0, 0.0), 0.7).unwrap(),
        offset: Vec3::new(0., 0., 0.),
    };
    for th in [1e-9, 1e-8] {
        let (a, b) = (slab(&pose), cutter(&pose, th));
        let above = 16.25 * th;
        for (op, want) in [
            (BooleanOp::Union, 100.0 + above),
            (BooleanOp::Subtract, 87.0 + above),
            (BooleanOp::Intersect, 13.0 - above),
        ] {
            let r = Object::boolean(op, &a, &b, &Transform::IDENTITY)
                .unwrap_or_else(|e| panic!("{op:?} at a tilt of {th:e} rad refused: {e:?}"));
            r.validate().unwrap();
            assert_eq!(r.watertight(), WatertightState::Watertight);
            let v = r.volume().unwrap();
            assert!(
                (v - want).abs() <= 1e-6,
                "{op:?} at {th:e}: volume {v}, want {want}"
            );
        }
    }
}

/// A 10 x 10 x 1 m box and a 3.5 x 6 x 0.5 m prism hung from its top, the
/// prism's top tilted by a few 1e-10 rad so it crosses the box's top inside
/// the prism. Each face's coplanar test looks at one vertex of the other:
/// from the prism the box's far corner is over a nanometer off, from the box
/// the prism's corner is within one. Seaming the pair from one side only
/// left the weld open. Every vertex order of both tops, every op, commits.
/// Both tilts are under `SUB_GATE_SEAM_FLOOR`, so this spec does not reach the
/// band between the floor and the gate.
#[test]
fn a_sub_gate_tilt_seen_differently_from_each_face_commits() {
    fn rot(v: &[Point3], k: usize) -> Vec<Point3> {
        let mut o = v.to_vec();
        o.rotate_left(k);
        o
    }
    let mut bad = Vec::new();
    for (tilt, c) in [(3e-10, -2e-10), (-4e-10, 0.0)] {
        let z = |x: f64| tilt * x + c;
        for ka in 0..4 {
            for kb in 0..4 {
                let a = prism(
                    rot(
                        &[
                            Point3::new(-5., -5., 0.),
                            Point3::new(5., -5., 0.),
                            Point3::new(5., 5., 0.),
                            Point3::new(-5., 5., 0.),
                        ],
                        ka,
                    ),
                    Vec3::new(0., 0., 1.),
                    -1.0,
                );
                let b = prism(
                    rot(
                        &[
                            Point3::new(-0.5, -3., z(-0.5)),
                            Point3::new(3., -3., z(3.)),
                            Point3::new(3., 3., z(3.)),
                            Point3::new(-0.5, 3., z(-0.5)),
                        ],
                        kb,
                    ),
                    Vec3::new(-tilt, 0., 1.),
                    -0.5,
                );
                for (op, want) in [
                    (BooleanOp::Union, 100.0),
                    (BooleanOp::Subtract, 89.5),
                    (BooleanOp::Intersect, 10.5),
                ] {
                    let tag = format!("tilt {tilt:e} offset {c:e} orders {ka},{kb} {op:?}");
                    match Object::boolean(op, &a, &b, &Transform::IDENTITY) {
                        Ok(r) => {
                            if r.validate().is_err()
                                || r.watertight() != WatertightState::Watertight
                            {
                                bad.push(format!("{tag}: invalid or open"));
                            } else if (r.volume().unwrap() - want).abs() > 1e-6 {
                                bad.push(format!("{tag}: volume {:?}", r.volume()));
                            }
                        }
                        Err(e) => bad.push(format!("{tag}: {e:?}")),
                    }
                }
            }
        }
    }
    assert!(bad.is_empty(), "{} failures: {bad:#?}", bad.len());
}

/// [`cutter`] with its top tilted about the line x = `x0` in place of
/// x = 0: z = -th (x - x0).
fn cutter_off_midline(pose: &Pose, th: f64, x0: f64) -> Object {
    let p = |x, y, z| pose.point(x, y, z);
    let z = |x: f64| -th * (x - x0);
    prism(
        vec![
            p(-2.5, -2.5, -0.5),
            p(2.5, -2.5, -0.5),
            p(2.5, -2.5, z(2.5)),
            p(-2.5, -2.5, z(-2.5)),
        ],
        pose.normal(0., -1., 0.),
        -5.2,
    )
}

/// Off-midline cells known to refuse for a different defect, listed
/// strictly: a listed cell that starts to commit fails the spec, so it is
/// taken off the list. None now: the cells past the snap's bound, at
/// x0 = 2.5 and tilts of 1e-8 and 1e-7 rad, all commit.
const OFF_MIDLINE_RESIDUAL: &[&str] = &[];

/// The grid with its tilt line off the slab's midline, at x0 = 2.5 (the
/// prism's own edge) and x0 = 5 (the prism's top wholly above the slab,
/// the planes meeting outside it). Every cell outside
/// [`OFF_MIDLINE_RESIDUAL`] commits, validates, is watertight and holds
/// the analytic volume; every listed one fails.
#[test]
fn off_midline_tilts_commit_every_boolean() {
    let mut cells = Vec::new();
    for &((ax, ay, az), angle, (ox, oy, oz)) in &POSES {
        let pose = Pose {
            rot: Transform::rotation(Vec3::new(ax, ay, az), angle).unwrap(),
            offset: Vec3::new(ox, oy, oz),
        };
        for x0 in [2.5f64, 5.0] {
            for th in [2e-10, 3e-10, 5e-10, 8e-10, 1e-9, 1e-8, 1e-7] {
                let (a, b) = (slab(&pose), cutter_off_midline(&pose, th, x0));
                // The prism's volume above the slab's top (x < x0) and the
                // part it lacks below it (x > x0).
                let wedge = |lo: f64, hi: f64| {
                    if hi <= lo {
                        0.0
                    } else {
                        th * 5.2 * (x0 * (hi - lo) - (hi * hi - lo * lo) / 2.0)
                    }
                };
                let above = wedge(-2.5, x0.min(2.5));
                let below = -wedge(x0.max(-2.5), 2.5);
                for (op, want) in [
                    (BooleanOp::Union, 100.0 + above),
                    (BooleanOp::Subtract, 87.0 + below),
                    (BooleanOp::Intersect, 13.0 - below),
                ] {
                    let tag = format!("x0 {x0} axis ({ax}, {ay}, {az}) {angle} rad, {th:e} {op:?}");
                    cells.push((tag, Object::boolean(op, &a, &b, &Transform::IDENTITY), want));
                }
            }
        }
    }
    let failed = failing_cells(cells);
    let listed = |f: &str| {
        OFF_MIDLINE_RESIDUAL
            .iter()
            .find(|r| f.starts_with(&format!("{r}:")))
    };
    let unexpected: Vec<&String> = failed.iter().filter(|f| listed(f).is_none()).collect();
    let healed: Vec<&&str> = OFF_MIDLINE_RESIDUAL
        .iter()
        .filter(|r| !failed.iter().any(|f| f.starts_with(&format!("{r}:"))))
        .collect();
    assert!(
        unexpected.is_empty() && healed.is_empty(),
        "{} failures: {unexpected:#?}\nlisted but passing: {healed:#?}",
        unexpected.len()
    );
}
