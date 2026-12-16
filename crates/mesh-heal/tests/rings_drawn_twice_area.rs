//! A face is "one outline drawn twice" only when its outer ring and its
//! hole trace each other AND enclose the same area. Vertices lying on the
//! other ring's boundary are not enough: a ring that shares the outer's
//! corners but turns back along an edge, or a frame narrower than the
//! tracing tolerance, still covers something, and that face is kept.
//!
//! A face that is drawn twice but has no face left on either rim has
//! nothing to join: it is reported as left out, not as joined.
use kernel::{Point3, Transform, rings_trace_each_other, tol, trig};
use mesh_heal::heal_mesh_keeping_faces_reported;
use mesh_heal::holes::RingsDrawnTwice;

type Shape = (Vec<Point3>, Vec<Vec<usize>>, Vec<Vec<Vec<usize>>>);

type Healed = (
    Vec<Vec<usize>>,
    Vec<u32>,
    Vec<Vec<Vec<usize>>>,
    RingsDrawnTwice,
);

/// Heals with each face labelled 7 + its index.
fn heal(positions: &[Point3], faces: &[Vec<usize>], holes: &[Vec<Vec<usize>>]) -> Healed {
    let labels: Vec<u32> = (0..faces.len() as u32).map(|i| 7 + i).collect();
    let uvs: Vec<Vec<[f64; 2]>> = vec![Vec::new(); faces.len()];
    let (_, f, l, _, h, report) = heal_mesh_keeping_faces_reported(
        positions,
        faces,
        &labels,
        &uvs,
        holes,
        &Transform::IDENTITY,
    );
    (f, l, h, report)
}

fn pts(ids: &[usize], positions: &[Point3]) -> Vec<Point3> {
    ids.iter().map(|&i| positions[i]).collect()
}

/// Outer (0,0),(10,0),(0,10); hole (0,0),(10,0),(0,10),(5,5) on the same
/// corners. (5,5) sits on the hypotenuse, so every vertex of each ring is
/// on the other's boundary, yet the face covers area 25 of the outer's 50.
fn shared_corner_hole(reverse_hole: bool) -> Shape {
    let p = |x: f64, y: f64| Point3::new(x, y, 0.0);
    let positions = vec![p(0.0, 0.0), p(10.0, 0.0), p(0.0, 10.0), p(5.0, 5.0)];
    let mut hole = vec![0, 1, 2, 3];
    if reverse_hole {
        hole.reverse();
    }
    (positions, vec![vec![0, 1, 2]], vec![vec![hole]])
}

#[test]
fn a_hole_on_the_outer_corners_enclosing_less_does_not_trace_it() {
    for reverse in [false, true] {
        let (positions, faces, holes) = shared_corner_hole(reverse);
        let outer = pts(&faces[0], &positions);
        let hole = pts(&holes[0][0], &positions);
        assert!(
            !rings_trace_each_other(&outer, &hole, tol::IMPORT_PLANE_DIST),
            "reverse {reverse}: area 50 and area 25 are not one outline"
        );
    }
}

#[test]
fn a_face_whose_hole_shares_its_corners_but_encloses_less_is_kept() {
    for reverse in [false, true] {
        let (positions, faces, holes) = shared_corner_hole(reverse);
        let (f, l, h, report) = heal(&positions, &faces, &holes);
        assert!(report.is_empty(), "reverse {reverse}: {report:?}");
        assert_eq!(f.len(), 1, "reverse {reverse}: the area-25 face stays");
        assert_eq!(l, vec![7]);
        assert_eq!(h[0].len(), 1, "reverse {reverse}: its hole stays");
    }
}

/// A 100 mm square plate with a square hole inset by `inset` on every
/// side, sharing no vertex with the outer ring.
fn frame(inset: f64) -> Shape {
    let p = |x: f64, y: f64| Point3::new(x, y, 0.0);
    let s = 0.1;
    let (a, b) = (inset, s - inset);
    let positions = vec![
        p(0.0, 0.0),
        p(s, 0.0),
        p(s, s),
        p(0.0, s),
        p(a, a),
        p(b, a),
        p(b, b),
        p(a, b),
    ];
    (
        positions,
        vec![vec![0, 1, 2, 3]],
        vec![vec![vec![4, 7, 6, 5]]],
    )
}

#[test]
fn a_frame_narrower_than_the_tracing_tolerance_is_kept() {
    // 0.3 mm and 0.02 mm wide: every corner is within 1 mm of the other
    // ring, but the frame covers real area.
    for inset in [0.0003, 0.00002] {
        let (positions, faces, holes) = frame(inset);
        let (f, _, h, report) = heal(&positions, &faces, &holes);
        assert!(report.is_empty(), "inset {inset}: {report:?}");
        assert_eq!(f.len(), 1, "inset {inset}: the frame stays");
        assert_eq!(h[0].len(), 1, "inset {inset}: with its hole");
    }
}

#[test]
fn a_frame_thinner_than_the_making_tolerance_is_still_one_outline() {
    // 0.002 mm apart is below tol::MAKING: never a reason to keep the
    // face as a separate sheet. Nothing stands on either rim, so it is
    // left out.
    let (positions, faces, holes) = frame(0.000002);
    let (f, _, _, report) = heal(&positions, &faces, &holes);
    assert_eq!(
        report,
        RingsDrawnTwice {
            joined: Vec::new(),
            left_out: vec![7]
        }
    );
    assert!(f.is_empty());
}

/// One 8-gon face, radius 10 mm, whose hole is the same 8-gon turned half
/// a step: one outline drawn twice, with no other face anywhere.
#[test]
fn a_lone_face_drawn_twice_is_left_out_not_joined() {
    let (n, r) = (8usize, 0.010);
    let mut positions = Vec::new();
    for t in [0.0, 22.5] {
        for k in 0..n {
            let a = (t + 360.0 * k as f64 / n as f64).to_radians();
            positions.push(Point3::new(r * trig::cos(a), r * trig::sin(a), 0.0));
        }
    }
    let faces = vec![(0..n).collect::<Vec<_>>()];
    let holes = vec![vec![(n..2 * n).rev().collect::<Vec<_>>()]];
    assert!(rings_trace_each_other(
        &pts(&faces[0], &positions),
        &pts(&holes[0][0], &positions),
        tol::IMPORT_PLANE_DIST
    ));
    let (f, _, _, report) = heal(&positions, &faces, &holes);
    assert_eq!(
        report,
        RingsDrawnTwice {
            joined: Vec::new(),
            left_out: vec![7]
        },
        "nothing was spliced, so nothing was joined"
    );
    assert!(f.is_empty());
}
