//! A face whose outer ring and one hole ring are one circle drawn twice:
//! two cylinders of one radius with their
//! facets out of phase, joined by a face that covers nothing. The healer
//! removes the face and splices the two rims into one ring on each wall, so
//! the shell stays closed; no vertex moves and none is added.
//!
//! The rule runs on the repairing read (`heal_mesh_keeping_faces`), not on
//! the as-written read. The properties hold across radii, side counts,
//! turns and small centre offsets whose rings stay within
//! `tol::IMPORT_PLANE_DIST` of each other.
use std::collections::BTreeMap;

use kernel::{Point3, Transform, rings_trace_each_other, tol, trig};
use mesh_heal::{heal_mesh_as_written, heal_mesh_keeping_faces};
use proptest::prelude::*;

struct Shape {
    positions: Vec<Point3>,
    faces: Vec<Vec<usize>>,
    holes: Vec<Vec<Vec<usize>>>,
    /// Index of the face drawn as one circle twice.
    ring_face: usize,
}

/// A lower `n`-gon cylinder (radius `r`, z 0 to 1 r-ish), the ring face at
/// its top whose hole is the rim of an upper cylinder turned by `turn`
/// degrees and shifted by `(dx, dy)`, and the upper cylinder with its cap.
/// With `upper` false the upper cylinder is not there.
fn shape(n: usize, r: f64, turn: f64, dx: f64, dy: f64, upper: bool) -> Shape {
    let h = r;
    let mut positions = Vec::new();
    for (z, t, sx, sy) in [
        (0.0, 0.0, 0.0, 0.0),
        (h, 0.0, 0.0, 0.0),
        (h, turn, dx, dy),
        (2.0 * h, turn, dx, dy),
    ] {
        for k in 0..n {
            let a = (t + 360.0 * k as f64 / n as f64).to_radians();
            positions.push(Point3::new(r * trig::cos(a) + sx, r * trig::sin(a) + sy, z));
        }
    }
    let at = |base: usize, k: usize| base + k % n;
    let mut faces: Vec<Vec<usize>> = Vec::new();
    let mut holes: Vec<Vec<Vec<usize>>> = Vec::new();
    let mut push = |f: Vec<usize>, hs: Vec<Vec<usize>>| {
        faces.push(f);
        holes.push(hs);
    };
    push((0..n).rev().collect(), Vec::new());
    for k in 0..n {
        push(
            vec![at(0, k), at(0, k + 1), at(n, k + 1), at(n, k)],
            Vec::new(),
        );
    }
    let ring_face = n + 1;
    push((n..2 * n).collect(), vec![(2 * n..3 * n).rev().collect()]);
    if upper {
        for k in 0..n {
            push(
                vec![
                    at(2 * n, k),
                    at(2 * n, k + 1),
                    at(3 * n, k + 1),
                    at(3 * n, k),
                ],
                Vec::new(),
            );
        }
        push((3 * n..4 * n).collect(), Vec::new());
    }
    Shape {
        positions,
        faces,
        holes,
        ring_face,
    }
}

type Healed = (Vec<Point3>, Vec<Vec<usize>>, Vec<Vec<Vec<usize>>>);

fn heal(s: &Shape) -> Healed {
    let mats = vec![0u32; s.faces.len()];
    let uvs: Vec<Vec<[f64; 2]>> = vec![Vec::new(); s.faces.len()];
    let (p, f, _, _, h) = heal_mesh_keeping_faces(
        &s.positions,
        &s.faces,
        &mats,
        &uvs,
        &s.holes,
        &Transform::IDENTITY,
    );
    (p, f, h)
}

/// Every directed edge of every ring (outer and holes) occurs once, and so
/// does its reverse: a closed, consistently turned shell.
fn is_closed(faces: &[Vec<usize>], holes: &[Vec<Vec<usize>>]) -> bool {
    let mut dir: BTreeMap<(usize, usize), usize> = BTreeMap::new();
    for (fi, f) in faces.iter().enumerate() {
        let hs = holes.get(fi).map(Vec::as_slice).unwrap_or(&[]);
        for lp in std::iter::once(f).chain(hs) {
            for k in 0..lp.len() {
                *dir.entry((lp[k], lp[(k + 1) % lp.len()])).or_default() += 1;
            }
        }
    }
    dir.iter()
        .all(|(&(a, b), &c)| c == 1 && dir.get(&(b, a)) == Some(&1))
}

fn same_positions(a: &[Point3], b: &[Point3]) -> bool {
    a.len() == b.len()
        && a.iter().all(|p| {
            b.iter().any(|q| {
                (p.x - q.x).abs() < 1e-12 && (p.y - q.y).abs() < 1e-12 && (p.z - q.z).abs() < 1e-12
            })
        })
}

fn check(s: &Shape) {
    let faces_in = s.faces.len();
    let outer: Vec<Point3> = s.faces[s.ring_face]
        .iter()
        .map(|&i| s.positions[i])
        .collect();
    let hole: Vec<Point3> = s.holes[s.ring_face][0]
        .iter()
        .map(|&i| s.positions[i])
        .collect();
    assert!(
        rings_trace_each_other(&outer, &hole, tol::IMPORT_PLANE_DIST),
        "premise: the rings trace each other"
    );
    let (p, f, h) = heal(s);
    assert_eq!(f.len(), faces_in - 1, "the face is gone, nothing else");
    assert!(h.iter().all(|x| x.is_empty()), "no face keeps a hole ring");
    assert!(is_closed(&f, &h), "the shell is closed");
    assert!(
        same_positions(&s.positions, &p),
        "every input position present and unmoved, none added"
    );
    // Both rims are on both sides: each wall around the shared rim holds
    // more than its four corners.
    let n = s.positions.len() / 4;
    let longer = f.iter().filter(|x| x.len() > 4).count();
    assert!(
        longer >= n,
        "walls gained the other rim's vertices ({longer})"
    );
    // Healing twice equals healing once.
    let again = {
        let mats = vec![0u32; f.len()];
        let uvs: Vec<Vec<[f64; 2]>> = vec![Vec::new(); f.len()];
        let (p2, f2, _, _, h2) =
            heal_mesh_keeping_faces(&p, &f, &mats, &uvs, &h, &Transform::IDENTITY);
        (p2, f2, h2)
    };
    assert_eq!(again, (p, f, h), "healing twice equals healing once");
}

#[test]
fn the_beads_circle_drawn_twice_is_joined() {
    // 48 sides, 8 mm, turned 3.95 degrees: 0.017 mm apart.
    check(&shape(48, 0.008, 3.95, 0.0, 0.0, true));
}

#[test]
fn two_prisms_of_one_radius_turned_half_a_step_are_joined() {
    // 8 sides, half a step (22.5 degrees): the other ring's vertices sit
    // mid-edge, 0.76 mm off the straight chord at 10 mm.
    check(&shape(8, 0.010, 22.5, 0.0, 0.0, true));
}

#[test]
fn the_as_written_read_leaves_the_face_alone() {
    let s = shape(48, 0.008, 3.95, 0.0, 0.0, true);
    let mats = vec![0u32; s.faces.len()];
    let uvs: Vec<Vec<[f64; 2]>> = vec![Vec::new(); s.faces.len()];
    let (_, f, _, _, h) = heal_mesh_as_written(
        &s.positions,
        &s.faces,
        &mats,
        &uvs,
        &s.holes,
        &Transform::IDENTITY,
    );
    assert_eq!(f.len(), s.faces.len(), "a run Hew built is read as written");
    assert!(h.iter().any(|x| !x.is_empty()));
}

/// The control: an ordinary holed face (a 4 by 4 block with a 2 by 2 hole
/// through it) is unchanged and its holes stay.
#[test]
fn an_ordinary_holed_face_is_unchanged() {
    let p = Point3::new;
    let mut positions = Vec::new();
    for z in [0.0, 0.01] {
        for (x, y) in [
            (0., 0.),
            (4., 0.),
            (4., 4.),
            (0., 4.),
            (1., 1.),
            (3., 1.),
            (3., 3.),
            (1., 3.),
        ] {
            positions.push(p(x * 0.01, y * 0.01, z));
        }
    }
    // Vertices 0..8 bottom (outer 0..4, hole 4..8), 8..16 top.
    let faces: Vec<Vec<usize>> = vec![
        vec![8, 9, 10, 11],
        vec![0, 3, 2, 1],
        vec![0, 1, 9, 8],
        vec![1, 2, 10, 9],
        vec![2, 3, 11, 10],
        vec![3, 0, 8, 11],
        vec![4, 12, 13, 5],
        vec![5, 13, 14, 6],
        vec![6, 14, 15, 7],
        vec![7, 15, 12, 4],
    ];
    let mut holes = vec![Vec::new(); faces.len()];
    holes[0] = vec![vec![12, 15, 14, 13]];
    holes[1] = vec![vec![4, 5, 6, 7]];
    let s = Shape {
        positions,
        faces,
        holes,
        ring_face: 0,
    };
    let (pos, f, h) = heal(&s);
    assert_eq!(f.len(), 10);
    assert_eq!(h.iter().filter(|x| !x.is_empty()).count(), 2);
    assert!(same_positions(&s.positions, &pos));
    assert!(is_closed(&f, &h));
    let again = {
        let mats = vec![0u32; f.len()];
        let uvs: Vec<Vec<[f64; 2]>> = vec![Vec::new(); f.len()];
        let (p2, f2, _, _, h2) =
            heal_mesh_keeping_faces(&pos, &f, &mats, &uvs, &h, &Transform::IDENTITY);
        (p2, f2, h2)
    };
    assert_eq!(again, (pos, f, h));
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(48))]

    /// Radii 2 mm to 100 mm, 12, 24 or 48 sides, the turn between 0.3 and
    /// 0.7 of a step (the rings cross), the second cylinder shifted by up
    /// to a tenth of the sagitta. The rings stay within the tracing
    /// tolerance whenever they are drawn.
    #[test]
    fn a_circle_drawn_twice_is_joined_at_any_radius_turn_and_offset(
        n in prop::sample::select(vec![12usize, 24, 48]),
        r_mm in 2.0f64..100.0,
        turn_frac in 0.3f64..0.7,
        off_frac in 0.0f64..0.1,
        off_dir in 0.0f64..360.0,
    ) {
        let r = r_mm * 1e-3;
        let step = 360.0 / n as f64;
        let sagitta = r * (1.0 - trig::cos(std::f64::consts::PI / n as f64));
        prop_assume!(sagitta + off_frac * sagitta < 0.9 * tol::IMPORT_PLANE_DIST);
        let (dx, dy) = (
            off_frac * sagitta * trig::cos(off_dir.to_radians()),
            off_frac * sagitta * trig::sin(off_dir.to_radians()),
        );
        let s = shape(n, r, turn_frac * step, dx, dy, true);
        check(&s);
    }
}
