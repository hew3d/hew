//! Executable specs for the dry run of a tunnel wall offset
//! (`Document::push_pull_check`) whose grown rim meets a neighbor circle's
//! rim vertex on vertex. The offset would leave two coincident vertices in
//! two loops of one face, so it is blocked before the click, with the code
//! the click would refuse with.

use kernel::trig;
use std::f64::consts::PI;

use kernel::{Document, FaceId, KernelOp, ObjectId, Plane, Point3, PushPullError, SurfaceRef, tol};

use crate::face_arrangement_support::*;

/// Two circles on the top of a 2 x 2 x 1 box, each with a rim vertex on
/// the line between the centers, facing the other. `a` is tunneled.
struct Case {
    name: &'static str,
    a: (f64, f64, f64),
    b: (f64, f64, f64),
}

impl Case {
    /// The offset distance of `a`'s wall at which the two rim vertices
    /// meet (negative grows the hole).
    fn touch(&self) -> f64 {
        -(trig::hypot(self.b.0 - self.a.0, self.b.1 - self.a.1) - self.a.2 - self.b.2)
    }
}

fn cases() -> Vec<Case> {
    vec![
        Case {
            name: "along u",
            a: (0.6, 1.0, 0.3),
            b: (1.4, 1.0, 0.3),
        },
        Case {
            name: "against u",
            a: (1.4, 1.0, 0.3),
            b: (0.6, 1.0, 0.3),
        },
        Case {
            name: "unequal radii",
            a: (0.6, 1.0, 0.2),
            b: (1.3, 1.0, 0.4),
        },
        Case {
            name: "along v",
            a: (1.0, 0.6, 0.3),
            b: (1.0, 1.4, 0.3),
        },
        Case {
            name: "diagonal",
            a: (0.7, 0.7, 0.25),
            b: (1.3, 1.3, 0.25),
        },
    ]
}

fn planes() -> Vec<(&'static str, Plane)> {
    let through = |a: [f64; 3], b: [f64; 3]| {
        Plane::from_polygon(&[
            Point3::new(0.0, 0.0, 0.0),
            Point3::new(a[0], a[1], a[2]),
            Point3::new(b[0], b[1], b[2]),
        ])
        .expect("a plane")
    };
    vec![
        ("ground", ground()),
        ("vertical", through([1.0, 0.0, 0.0], [0.0, 0.0, 1.0])),
        ("skew", through([1.0, 0.2, 0.5], [-0.3, 1.0, 0.4])),
    ]
}

fn wall_face(w: &Wall, (cx, cy, r): (f64, f64, f64)) -> FaceId {
    let center = w.at(cx, cy);
    let n = w.plane.normal();
    w.obj()
        .faces()
        .iter()
        .find(|(_, f)| match f.surface {
            Some(SurfaceRef::Cylinder {
                axis_point, radius, ..
            }) => {
                let d = axis_point - center;
                (radius - r).abs() < 1e-9 && (d - n * d.dot(n)).length() < 1e-9
            }
            _ => false,
        })
        .map(|(id, _)| id)
        .expect("the tunnel's wall")
}

fn tunnel(doc: &mut Document, id: ObjectId, face: FaceId) -> ObjectId {
    let (results, _) = doc.push_pull_through(id, face, -1.0).expect("tunnel");
    results[0]
}

/// The box with both circles drawn and `a` tunneled (and `b` too when
/// `both`), with `a`'s wall.
fn scene(plane: Plane, case: &Case, both: bool) -> (Wall, FaceId) {
    let mut w = wall_of_box(plane, 2.0, 2.0, 1.0, |n| n);
    let phase = trig::atan2(case.b.1 - case.a.1, case.b.0 - case.a.0);
    let mut discs = Vec::new();
    for ((cx, cy, r), start) in [(case.a, phase), (case.b, phase)] {
        let ring = w.ring(cx, cy, r, 24, start);
        let g = w.circle_geom(cx, cy, r);
        let seed = face_at(&w, 0.05, 1.95);
        discs.push(draw_and_check(&mut w, seed, ring, Some(g)));
    }
    w.id = tunnel(&mut w.doc, w.id, discs[0]);
    if both {
        let disc = face_at(&w, case.b.0, case.b.1);
        w.id = tunnel(&mut w.doc, w.id, disc);
    }
    let wall = wall_face(&w, case.a);
    (w, wall)
}

fn assert_blocked_at_the_touch(both: bool) {
    let mut wrong = Vec::new();
    for (plane_name, plane) in planes() {
        for case in cases() {
            let (w, wall) = scene(plane, &case, both);
            let bytes = w.doc.save();
            let verdict = w.doc.push_pull_check(w.id, wall, case.touch());
            if verdict != Err(PushPullError::NonManifoldResult) {
                wrong.push(format!("{plane_name} / {}: {verdict:?}", case.name));
            }
            assert_eq!(w.doc.save(), bytes, "the check changed the document");
        }
    }
    assert!(wrong.is_empty(), "not blocked:\n{}", wrong.join("\n"));
}

#[test]
fn an_offset_to_the_rim_touch_is_blocked_before_the_click() {
    assert_blocked_at_the_touch(false);
}

#[test]
fn an_offset_to_the_touch_between_two_tunnels_is_blocked_before_the_click() {
    assert_blocked_at_the_touch(true);
}

#[test]
fn an_offset_short_of_the_touch_is_checked_ok_and_commits() {
    for both in [false, true] {
        for (plane_name, plane) in planes() {
            for case in cases() {
                let what = format!("{plane_name} / {} / both={both}", case.name);
                let (mut w, wall) = scene(plane, &case, both);
                let d = case.touch() + 0.01;
                assert_eq!(w.doc.push_pull_check(w.id, wall, d), Ok(()), "{what}");
                w.doc
                    .apply_object_op(
                        w.id,
                        KernelOp::PushPull {
                            face: wall,
                            distance: d,
                        },
                    )
                    .unwrap_or_else(|e| panic!("{what}: refused {e:?}"));
                w.obj().validate().expect("validates");
            }
        }
    }
}

#[test]
fn an_offset_clearly_past_the_touch_is_refused_untouched() {
    for both in [false, true] {
        for (plane_name, plane) in planes() {
            for case in cases() {
                let what = format!("{plane_name} / {} / both={both}", case.name);
                let (mut w, wall) = scene(plane, &case, both);
                let bytes = w.doc.save();
                let out = w.doc.apply_object_op(
                    w.id,
                    KernelOp::PushPull {
                        face: wall,
                        distance: case.touch() - 0.05,
                    },
                );
                assert!(out.is_err(), "{what}: committed");
                assert_eq!(w.doc.save(), bytes, "{what}: touched");
            }
        }
    }
}

/// Two circles that already share one rim vertex are a legal point touch:
/// offsetting a tunnel elsewhere on the face stays accepted.
#[test]
fn an_offset_beside_circles_sharing_a_vertex_stays_accepted() {
    for d in [0.02, -0.02] {
        let mut w = wall_of_box(ground(), 2.0, 2.0, 1.0, |n| n);
        let a = (0.6, 0.6, 0.2);
        let ring = w.ring(a.0, a.1, a.2, 24, 0.0);
        let seed = face_at(&w, 0.05, 1.95);
        let g = w.circle_geom(a.0, a.1, a.2);
        let disc = draw_and_check(&mut w, seed, ring, Some(g));
        let b = w.ring(1.2, 1.4, 0.2, 24, 0.0);
        let mut c = w.ring(1.6, 1.4, 0.2, 24, PI);
        c[0] = b[0];
        assert!((c[0] - w.at(1.4, 1.4)).length() < tol::POINT_MERGE);
        for (ring, cx) in [(b, 1.2), (c, 1.6)] {
            let g = w.circle_geom(cx, 1.4, 0.2);
            let seed = face_at(&w, 0.05, 1.95);
            draw_and_check(&mut w, seed, ring, Some(g));
        }
        w.id = tunnel(&mut w.doc, w.id, disc);
        let wall = wall_face(&w, a);
        assert_eq!(w.doc.push_pull_check(w.id, wall, d), Ok(()), "d={d}");
        w.doc
            .apply_object_op(
                w.id,
                KernelOp::PushPull {
                    face: wall,
                    distance: d,
                },
            )
            .unwrap_or_else(|e| panic!("d={d}: refused {e:?}"));
        w.obj().validate().expect("validates");
    }
}
