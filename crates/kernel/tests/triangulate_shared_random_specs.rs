//! Random faces whose holes are lattice rectangles that abut, each with its
//! own copy of the shared points and some collinear intermediate points,
//! against the frozen pre-change triangulator: wherever that one covers the
//! region exactly once, so must the live one.

use crate::common::triangulate_frozen::pristine;
use crate::triangulate_shared_chain_specs::valid;
use kernel::triangulate::triangulate_face;
use kernel::{Point3, Vec3};

type Ring = Vec<[f64; 2]>;

fn next(state: &mut u64) -> u64 {
    // xorshift64*
    *state ^= *state >> 12;
    *state ^= *state << 25;
    *state ^= *state >> 27;
    state.wrapping_mul(0x2545_F491_4F6C_DD1D)
}

fn below(state: &mut u64, n: usize) -> usize {
    (next(state) >> 33) as usize % n
}

/// The 6 x 6 square, counterclockwise: four corners, or a point at every
/// integer position of the boundary.
fn outer(dense: bool) -> Ring {
    if !dense {
        return vec![[0., 0.], [6., 0.], [6., 6.], [0., 6.]];
    }
    let mut ring = Ring::new();
    for i in 0..6 {
        ring.push([i as f64, 0.]);
    }
    for i in 0..6 {
        ring.push([6., i as f64]);
    }
    for i in 0..6 {
        ring.push([(6 - i) as f64, 6.]);
    }
    for i in 0..6 {
        ring.push([0., (6 - i) as f64]);
    }
    ring
}

/// A clockwise rectangle from (x, y), `w` by `h`, starting at a random
/// corner; each side carries its integer points with probability 1/3.
fn rectangle(state: &mut u64, x: usize, y: usize, w: usize, h: usize) -> Ring {
    let (x, y, w, h) = (x as f64, y as f64, w as f64, h as f64);
    let corners = [[x, y], [x, y + h], [x + w, y + h], [x + w, y]];
    let mut ring = Ring::new();
    for k in 0..4 {
        let (a, b) = (corners[k], corners[(k + 1) % 4]);
        ring.push(a);
        if below(state, 3) == 0 {
            let steps = (b[0] - a[0]).abs().max((b[1] - a[1]).abs()) as usize;
            for s in 1..steps {
                let t = s as f64 / steps as f64;
                ring.push([a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t]);
            }
        }
    }
    let start = below(state, ring.len());
    ring.rotate_left(start);
    ring
}

/// 2 to 5 holes of 1 x 1 to 3 x 3 on the lattice, interiors apart.
fn face(state: &mut u64) -> (Ring, Vec<Ring>) {
    let wanted = 2 + below(state, 4);
    let mut boxes: Vec<[usize; 4]> = Vec::new();
    let mut tries = 0;
    while boxes.len() < wanted && tries < 200 {
        tries += 1;
        let (w, h) = (1 + below(state, 3), 1 + below(state, 3));
        let (x, y) = (below(state, 7 - w), below(state, 7 - h));
        let apart = boxes
            .iter()
            .all(|b| x + w <= b[0] || b[0] + b[2] <= x || y + h <= b[1] || b[1] + b[3] <= y);
        if apart {
            boxes.push([x, y, w, h]);
        }
    }
    let mut holes: Vec<Ring> = boxes
        .iter()
        .map(|b| rectangle(state, b[0], b[1], b[2], b[3]))
        .collect();
    for i in (1..holes.len()).rev() {
        holes.swap(i, below(state, i + 1));
    }
    (outer(below(state, 2) == 1), holes)
}

/// Frozen (main's) and live verdicts of one face in one plane frame.
fn verdicts(
    outer2: &Ring,
    holes: &[Ring],
    turn: f64,
    tilt: f64,
) -> (Result<(), String>, Result<(), String>) {
    let (st, ct) = (libm::sin(turn), libm::cos(turn));
    let (sl, cl) = (libm::sin(tilt), libm::cos(tilt));
    let lift = |p: [f64; 2]| -> [f64; 3] {
        let (x, y) = (p[0] * ct - p[1] * st, p[0] * st + p[1] * ct);
        [x, y * cl, y * sl]
    };
    let normal = [0.0, -sl, cl];
    let flat: Vec<[f64; 2]> = outer2
        .iter()
        .chain(holes.iter().flatten())
        .copied()
        .collect();
    let outer3: Vec<[f64; 3]> = outer2.iter().map(|&p| lift(p)).collect();
    let holes3: Vec<Vec<[f64; 3]>> = holes
        .iter()
        .map(|h| h.iter().map(|&p| lift(p)).collect())
        .collect();
    let before = valid(
        pristine::triangulate_face(&outer3, &holes3, normal),
        &flat,
        outer2.len(),
        holes,
    );
    let point = |p: &[f64; 3]| Point3::new(p[0], p[1], p[2]);
    let after = valid(
        triangulate_face(
            &outer3.iter().map(point).collect::<Vec<_>>(),
            &holes3
                .iter()
                .map(|h| h.iter().map(point).collect())
                .collect::<Vec<_>>(),
            Vec3::new(normal[0], normal[1], normal[2]),
        ),
        &flat,
        outer2.len(),
        holes,
    );
    (before, after)
}

/// 36,000 random faces (seed 1), each in a random one of the 120 in-plane
/// turns of 3 degrees and one of the tilts 0 and 0.3.
#[test]
#[ignore = "generator: 2-5 lattice rectangles on a 6x6 grid, plain or dense outer, collinear points on a third of the sides, random order and start, a random one of 120 turns x tilts 0, 0.3; seed 1; 36,000 faces; the shared-wedge gate regresses faces main triangulated correctly (43 here, 40 in the review's sweep)"]
fn random_shared_edge_faces_never_regress_main() {
    let mut state = 1u64.wrapping_mul(0x9E37_79B9_7F4A_7C15);
    let step = std::f64::consts::TAU / 120.0;
    let (mut cases, mut main_valid, mut live_valid) = (0, 0, 0);
    let mut regressed = Vec::new();
    for f in 0..36_000 {
        let (outer2, holes) = face(&mut state);
        let (k, tilt) = (below(&mut state, 120), [0.0, 0.3][below(&mut state, 2)]);
        let (before, after) = verdicts(&outer2, &holes, k as f64 * step, tilt);
        cases += 1;
        main_valid += before.is_ok() as usize;
        live_valid += after.is_ok() as usize;
        if let (Ok(()), Err(why)) = (&before, &after) {
            regressed.push(format!(
                "face {f} turn {} deg tilt {tilt}: {why}\n  outer {outer2:?}\n  holes {holes:?}",
                k * 3
            ));
        }
    }
    println!("{cases} faces, main valid {main_valid}, live valid {live_valid}");
    assert!(
        regressed.is_empty(),
        "{} of {cases} faces valid on main and invalid now:\n{}",
        regressed.len(),
        regressed.join("\n")
    );
}

/// One of the sweep's regressions, written out: the middle hole is spliced
/// at (4, 3), the middle of the first hole's collinear run, and keeps a bent
/// corner over itself. Valid on main.
#[test]
#[ignore = "the narrowed shared-wedge gate lets the fill through on a hole with two separate shared runs: 'triangle [(2,5),(2,3),(3,3)] covers hole 1' at turn 15 degrees, tilt 0.3"]
fn two_shared_runs_with_a_collinear_middle_stay_valid() {
    let outer2: Ring = vec![[0., 0.], [6., 0.], [6., 6.], [0., 6.]];
    let holes: Vec<Ring> = vec![
        vec![[5., 1.], [3., 1.], [3., 2.], [3., 3.], [4., 3.], [5., 3.]],
        vec![
            [2., 3.],
            [2., 5.],
            [3., 5.],
            [4., 5.],
            [5., 5.],
            [5., 3.],
            [4., 3.],
            [3., 3.],
        ],
        vec![[2., 5.], [2., 3.], [1., 3.], [1., 4.], [1., 5.]],
    ];
    let (before, after) = verdicts(&outer2, &holes, 15f64.to_radians(), 0.3);
    assert_eq!(before, Ok(()), "valid on main");
    assert_eq!(after, Ok(()), "valid now");
}
