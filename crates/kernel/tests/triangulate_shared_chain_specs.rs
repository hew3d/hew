//! Holes that abut in a chain, sharing whole edges (each with its own copy
//! of the shared vertices), in a 5 x 5 square. Two four-hole instances, each
//! under 240 plane frames (in-plane turns of 3 degrees at two tilts, which
//! change the basis the bridging sorts by) and all 24 hole orders: 11,520
//! faces. A triangulation is right when it covers the region exactly once
//! (area 19, no overlap, no triangle over a hole): `triangulate_validity`.

use crate::common::triangulate_frozen::pristine;
use crate::common::triangulate_validity;
use kernel::triangulate::triangulate_face;
use kernel::{Point3, Vec3};

type Ring = Vec<[f64; 2]>;

/// Outer square 0..5, then the holes of each instance (clockwise).
fn instances() -> [(&'static str, Vec<Ring>); 2] {
    let ring = |r: [[f64; 2]; 4]| r.to_vec();
    [
        (
            "A B C D",
            vec![
                ring([[1., 4.], [2., 4.], [2., 3.], [1., 3.]]),
                ring([[4., 2.], [2., 2.], [2., 3.], [4., 3.]]),
                ring([[2., 2.], [1., 2.], [1., 3.], [2., 3.]]),
                ring([[3., 1.], [1., 1.], [1., 2.], [3., 2.]]),
            ],
        ),
        (
            "B D A C",
            vec![
                ring([[2., 2.], [2., 3.], [4., 3.], [4., 2.]]),
                ring([[1., 2.], [3., 2.], [3., 1.], [1., 1.]]),
                ring([[2., 3.], [1., 3.], [1., 4.], [2., 4.]]),
                ring([[2., 2.], [1., 2.], [1., 3.], [2., 3.]]),
            ],
        ),
    ]
}

/// The first instance with D's top running on past C's corner, from
/// (0.5, 2): C's third shared edge ends mid-edge of D, a T-junction with no
/// vertex of D at (1, 2).
fn t_junction_instance() -> (&'static str, Vec<Ring>) {
    let (_, mut holes) = instances().into_iter().next().unwrap();
    holes[3] = vec![[3., 1.], [0.5, 1.], [0.5, 2.], [3., 2.]];
    ("A B C D-long", holes)
}

fn permutations() -> Vec<[usize; 4]> {
    let mut all = Vec::new();
    for a in 0..4 {
        for b in (0..4).filter(|&b| b != a) {
            for c in (0..4).filter(|&c| c != a && c != b) {
                let d = 6 - a - b - c;
                all.push([a, b, c, d]);
            }
        }
    }
    all
}

/// (in-plane turn, tilt) in radians: 120 turns at each of two tilts.
fn frames() -> Vec<(f64, f64)> {
    let step = std::f64::consts::TAU / 120.0;
    [0.0, 0.3]
        .iter()
        .flat_map(|&tilt| (0..120).map(move |k| (k as f64 * step, tilt)))
        .collect()
}

/// Whether the result of one triangulator on one face is valid.
pub(crate) fn valid(
    result: Result<Vec<[usize; 3]>, impl std::fmt::Debug>,
    flat: &[[f64; 2]],
    outer: usize,
    holes: &[Ring],
) -> Result<(), String> {
    let tris = result.map_err(|e| format!("refused: {e:?}"))?;
    let corners: Vec<[[f64; 2]; 3]> = tris.iter().map(|t| t.map(|i| flat[i])).collect();
    let lift = |r: &[[f64; 2]]| -> Vec<[f64; 3]> { r.iter().map(|p| [p[0], p[1], 0.0]).collect() };
    let holes: Vec<Vec<[f64; 3]>> = holes.iter().map(|h| lift(h)).collect();
    triangulate_validity::check(&lift(&flat[..outer]), &holes, &corners)
}

/// A label, then the frozen and the live verdicts.
type Case = (String, Result<(), String>, Result<(), String>);

/// Every case of the sweep.
fn sweep() -> Vec<Case> {
    sweep_of(instances())
}

fn sweep_of(sets: impl IntoIterator<Item = (&'static str, Vec<Ring>)>) -> Vec<Case> {
    let outer2: Ring = vec![[0., 0.], [5., 0.], [5., 5.], [0., 5.]];
    let mut out = Vec::new();
    for (name, set) in sets {
        for (turn, tilt) in frames() {
            let (st, ct) = (libm::sin(turn), libm::cos(turn));
            let (sl, cl) = (libm::sin(tilt), libm::cos(tilt));
            let lift = |p: [f64; 2]| -> [f64; 3] {
                let (x, y) = (p[0] * ct - p[1] * st, p[0] * st + p[1] * ct);
                [x, y * cl, y * sl]
            };
            let normal = [0.0, -sl, cl];
            for order in permutations() {
                let holes: Vec<Ring> = order.iter().map(|&h| set[h].clone()).collect();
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
                    &holes,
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
                    &holes,
                );
                let label = format!(
                    "{name} turn {:.0} deg tilt {tilt} order {order:?}",
                    turn.to_degrees()
                );
                out.push((label, before, after));
            }
        }
    }
    out
}

/// Main's triangulator, frozen as `pristine`, is the floor: wherever it
/// covers the region exactly, so must the live one.
#[test]
fn shared_chain_never_regresses_main() {
    let all = sweep();
    let regressed: Vec<String> = all
        .iter()
        .filter(|(_, before, after)| before.is_ok() && after.is_err())
        .map(|(label, _, after)| format!("{label}: {}", after.as_ref().unwrap_err()))
        .collect();
    println!(
        "{} cases, pristine valid {}, live valid {}",
        all.len(),
        all.iter().filter(|c| c.1.is_ok()).count(),
        all.iter().filter(|c| c.2.is_ok()).count()
    );
    assert!(
        regressed.is_empty(),
        "{} of {} cases valid on main and invalid now:\n{}",
        regressed.len(),
        all.len(),
        regressed.join("\n")
    );
}

/// A chain whose last shared edge ends at a T-junction: the position test
/// that closes the fills tier sees no vertex there. Same sweep, one
/// instance: 240 frames x 24 orders = 5,760 faces.
#[test]
fn shared_chain_ending_at_a_t_junction_never_regresses_main() {
    let all = sweep_of([t_junction_instance()]);
    assert_eq!(all.len(), 5_760);
    let regressed: Vec<String> = all
        .iter()
        .filter(|(_, before, after)| before.is_ok() && after.is_err())
        .map(|(label, _, after)| format!("{label}: {}", after.as_ref().unwrap_err()))
        .collect();
    println!(
        "{} cases, pristine valid {}, live valid {}",
        all.len(),
        all.iter().filter(|c| c.1.is_ok()).count(),
        all.iter().filter(|c| c.2.is_ok()).count()
    );
    assert!(
        regressed.is_empty(),
        "{} of {} cases valid on main and invalid now:\n{}",
        regressed.len(),
        all.len(),
        regressed.join("\n")
    );
}

/// The whole class: every case is valid.
#[test]
#[ignore = "faces whose holes abut in a chain still come out wrong in some frames and orders (3,192 of 11,520 cases)"]
fn shared_chain_is_always_valid() {
    let all = sweep();
    let wrong: Vec<String> = all
        .iter()
        .filter(|c| c.2.is_err())
        .map(|(label, _, after)| format!("{label}: {}", after.as_ref().unwrap_err()))
        .collect();
    assert!(
        wrong.is_empty(),
        "{} of {} cases wrong:\n{}",
        wrong.len(),
        all.len(),
        wrong.join("\n")
    );
}

/// The three holes of the shared-edge family in a 10 x 10 square (meeting at
/// (5, 5), the first sharing an edge with the second and the second with
/// the third), plus a triangle touching the second's far corner (2, 8) at
/// one point and nothing else. Every order of the four holes with every
/// start vertex of each: 24 x 4^3 x 3 = 4,608 faces per triangle.
fn point_touch_cases(triangle: [[f64; 2]; 3]) -> Vec<String> {
    let outer: Vec<[f64; 2]> = vec![[0., 0.], [10., 0.], [10., 10.], [0., 10.]];
    let holes: [Vec<[f64; 2]>; 4] = [
        vec![[5., 5.], [5., 8.], [8., 8.], [8., 5.]],
        vec![[5., 5.], [2., 5.], [2., 8.], [5., 8.]],
        vec![[5., 5.], [5., 2.], [2., 2.], [2., 5.]],
        triangle.to_vec(),
    ];
    let lift = |r: &[[f64; 2]]| -> Vec<[f64; 3]> { r.iter().map(|p| [p[0], p[1], 0.0]).collect() };
    let point = |p: &[f64; 3]| Point3::new(p[0], p[1], p[2]);
    let mut wrong = Vec::new();
    let mut cases = 0;
    for order in permutations() {
        for starts in 0..4usize.pow(3) * 3 {
            let start = [starts % 4, starts / 4 % 4, starts / 16 % 4, starts / 64 % 3];
            let turned: Vec<Vec<[f64; 2]>> = order
                .iter()
                .map(|&h| {
                    let ring = &holes[h];
                    (0..ring.len())
                        .map(|i| ring[(i + start[h]) % ring.len()])
                        .collect()
                })
                .collect();
            let flat: Vec<[f64; 2]> = outer
                .iter()
                .chain(turned.iter().flatten())
                .copied()
                .collect();
            let result = triangulate_face(
                &lift(&outer).iter().map(point).collect::<Vec<_>>(),
                &turned
                    .iter()
                    .map(|h| lift(h).iter().map(point).collect())
                    .collect::<Vec<_>>(),
                Vec3::new(0.0, 0.0, 1.0),
            );
            cases += 1;
            if let Err(why) = valid(result, &flat, outer.len(), &turned) {
                wrong.push(format!("order {order:?} starts {start:?}: {why}"));
            }
        }
    }
    assert_eq!(cases, 4_608);
    wrong
}

/// A fourth hole that only touches a corner of the chain at one point is no
/// reason to give up the shared-wedge fill: the gate must not close on a
/// point touch.
#[test]
fn a_point_touch_elsewhere_keeps_the_shared_chain_valid() {
    let mut report = Vec::new();
    for triangle in [
        [[2., 8.], [0.5, 9.], [2., 9.]],
        [[2., 8.], [0., 9.], [0.5, 9.5]],
    ] {
        let wrong = point_touch_cases(triangle);
        println!("{triangle:?}: {} of 4608 wrong", wrong.len());
        if !wrong.is_empty() {
            report.push(format!(
                "{triangle:?}: {} of 4608 wrong, first: {}",
                wrong.len(),
                wrong[0]
            ));
        }
    }
    assert!(report.is_empty(), "{}", report.join("\n"));
}
