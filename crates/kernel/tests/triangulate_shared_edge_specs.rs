//! Holes of one face that share an edge as well as a corner, each with its
//! own copy of the shared vertices (doubled vertices at the same
//! coordinates, so the validator's vertex-id check does not see them).
//! The triangulation must cover the face's region exactly once.

use crate::common::triangulate_validity;
use kernel::triangulate::triangulate_face;
use kernel::{Point3, Vec3};

/// A 10 × 10 square with three holes of 9 m² meeting at (5, 5): the first
/// shares the edge (5, 5)–(5, 8) with the second, and the second shares
/// (5, 5)–(2, 5) with the third. Every order of the holes with every start
/// vertex of each: 6 × 4³ = 384 cases.
#[test]
fn holes_sharing_an_edge_triangulate_exactly_once_in_every_rotation() {
    let p = |x: f64, y: f64| Point3::new(x, y, 0.0);
    let outer = [p(0., 0.), p(10., 0.), p(10., 10.), p(0., 10.)];
    let holes = [
        [p(5., 5.), p(5., 8.), p(8., 8.), p(8., 5.)],
        [p(5., 5.), p(2., 5.), p(2., 8.), p(5., 8.)],
        [p(5., 5.), p(5., 2.), p(2., 2.), p(2., 5.)],
    ];
    let orders = [
        [0, 1, 2],
        [0, 2, 1],
        [1, 0, 2],
        [1, 2, 0],
        [2, 0, 1],
        [2, 1, 0],
    ];
    let normal = Vec3::new(0.0, 0.0, 1.0);
    let flat = |r: &[Point3]| -> Vec<[f64; 3]> { r.iter().map(|p| [p.x, p.y, p.z]).collect() };
    let mut cases = 0;
    let mut wrong = Vec::new();
    for order in orders {
        for turns in 0..64usize {
            let turn = [turns % 4, turns / 4 % 4, turns / 16];
            let turned: Vec<Vec<Point3>> = order
                .iter()
                .map(|&h| (0..4).map(|i| holes[h][(i + turn[h]) % 4]).collect())
                .collect();
            let all: Vec<Point3> = outer
                .iter()
                .chain(turned.iter().flatten())
                .copied()
                .collect();
            let tris = triangulate_face(&outer, &turned, normal).expect("bridgeable");
            let corners: Vec<[[f64; 2]; 3]> = tris
                .iter()
                .map(|t| t.map(|i| [all[i].x, all[i].y]))
                .collect();
            let hole_loops: Vec<Vec<[f64; 3]>> = turned.iter().map(|h| flat(h)).collect();
            cases += 1;
            if let Err(why) = triangulate_validity::check(&flat(&outer), &hole_loops, &corners) {
                wrong.push(format!("order {order:?} turns {turn:?}: {why}"));
            }
        }
    }
    assert_eq!(cases, 384);
    assert!(
        wrong.is_empty(),
        "{} of {cases} wrong:\n{}",
        wrong.len(),
        wrong.join("\n")
    );
}
