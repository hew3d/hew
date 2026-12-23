//! Specs for how splitting a pair of warped twin faces (two faces over the
//! same corners) affects the rest of the mesh's split: a pair search that
//! fails costs later faces nothing, and faces between the twins split as
//! they would one at a time.

use super::{SplitBudget, split_warped_import_faces};
use crate::math::Point3;

/// The triangles the split gives recipe face `face`, in output order.
fn pieces_of(positions: &[Point3], faces: &[Vec<usize>], face: usize) -> Vec<Vec<usize>> {
    let holes = vec![Vec::new(); faces.len()];
    let out = split_warped_import_faces(positions, faces, &holes)
        .split
        .expect("the mesh has a warped face");
    out.faces
        .iter()
        .zip(&out.origin)
        .filter(|&(_, &o)| o == face)
        .map(|(f, _)| f.clone())
        .collect()
}

/// An S-shaped 16-gon: two lobes joined by a corridor whose two
/// cross-chords, 0-9 and 1-8, are in every one of its 34848
/// triangulations. So two faces over it have no pair of splits without a
/// diagonal in common, and the pair search walks until its share of the
/// budget is gone. Corners 3 and 12 are lifted 5 mm.
const S_RING: [[f64; 2]; 16] = [
    [0.05, 0.0],
    [0.05, 0.6],
    [1.7, 0.8072],
    [2.1613, 1.2795],
    [2.0829, 1.8756],
    [1.509, 2.2608],
    [0.7616, 2.219],
    [0.2603, 1.7736],
    [-0.05, 0.6],
    [-0.05, 0.0],
    [-1.7, -0.2072],
    [-2.1613, -0.6795],
    [-2.0829, -1.2756],
    [-1.509, -1.6608],
    [-0.7616, -1.619],
    [-0.2603, -1.1736],
];

/// An irregular warped 10-gon far from the S ring (its own corners, 16 to
/// 25): its best-shaped split takes the exhaustive search, and the ear
/// clip it falls to without one splits it differently.
fn later_face(positions: &mut Vec<Point3>) -> Vec<usize> {
    const R: [f64; 10] = [1.0, 0.45, 0.9, 0.5, 1.1, 0.35, 0.95, 0.6, 1.05, 0.4];
    let base = positions.len();
    for (k, r) in R.iter().enumerate() {
        let a = std::f64::consts::TAU * (k as f64 + 0.13 * (k % 3) as f64) / 10.0;
        let z = if k == 2 || k == 7 { 0.006 } else { 0.0 };
        positions.push(Point3::new(
            10.0 + r * crate::trig::cos(a),
            r * crate::trig::sin(a),
            z,
        ));
    }
    (base..base + 10).collect()
}

fn s_twins() -> (Vec<Point3>, Vec<usize>, Vec<usize>) {
    let mut positions = Vec::new();
    let (a, b) = push_s_twins(&mut positions, 0.0);
    (positions, a, b)
}

/// Appends the S ring's corners, moved `dx` along x, and returns the twin
/// pair over them.
fn push_s_twins(positions: &mut Vec<Point3>, dx: f64) -> (Vec<usize>, Vec<usize>) {
    let base = positions.len();
    for (k, p) in S_RING.iter().enumerate() {
        let z = if k == 3 || k == 12 { 0.005 } else { 0.0 };
        positions.push(Point3::new(p[0] + dx, p[1], z));
    }
    let a: Vec<usize> = (base..base + 16).collect();
    let b: Vec<usize> = a.iter().rev().copied().collect();
    (a, b)
}

/// Diagonals (edges that are not ring edges) of a split.
fn diagonals(ring: &[usize], tris: &[Vec<usize>]) -> std::collections::BTreeSet<(usize, usize)> {
    let key = |a: usize, b: usize| if a < b { (a, b) } else { (b, a) };
    let ring_edges: std::collections::BTreeSet<_> = (0..ring.len())
        .map(|k| key(ring[k], ring[(k + 1) % ring.len()]))
        .collect();
    tris.iter()
        .flat_map(|t| (0..3).map(move |k| key(t[k], t[(k + 1) % 3])))
        .filter(|e| !ring_edges.contains(e))
        .collect()
}

#[test]
fn a_failed_twin_search_leaves_a_later_face_its_best_split() {
    let (mut positions, a, b) = s_twins();
    let later = later_face(&mut positions);
    let faces = vec![a.clone(), b.clone(), later.clone()];
    // The twins really have no disjoint pair: the second shares a diagonal.
    let ta = pieces_of(&positions, &faces, 0);
    let tb = pieces_of(&positions, &faces, 1);
    assert_eq!(ta.len(), 14);
    assert_eq!(tb.len(), 14);
    assert!(
        !diagonals(&a, &ta).is_disjoint(&diagonals(&b, &tb)),
        "the S ring's twins split with no shared diagonal"
    );
    // The later face splits as it does with the twins absent.
    let with_twins = pieces_of(&positions, &faces, 2);
    let alone = pieces_of(&positions, &[later], 0);
    assert_eq!(with_twins, alone);
}

/// Twin pairs that have no disjoint pair of splits, many in one mesh: their
/// searches together spend at most one allowance (the size of the faces'
/// exhaustive share), later pairs split one at a time once it is gone, and
/// a face after them still splits as it does alone.
#[test]
fn failed_twin_searches_share_one_bounded_allowance() {
    let mut positions = Vec::new();
    let mut faces = Vec::new();
    for k in 0..6 {
        let (a, b) = push_s_twins(&mut positions, 10.0 * k as f64);
        faces.push(a);
        faces.push(b);
    }
    let later = later_face(&mut positions);
    faces.push(later.clone());
    let holes = vec![Vec::new(); faces.len()];
    let outcome = split_warped_import_faces(&positions, &faces, &holes);
    let corners: usize = faces.iter().map(Vec::len).sum();
    let allowance = SplitBudget::for_corners(corners).exhaustive_left;
    assert!(outcome.pair_spent > 0, "no pair search ran");
    assert!(
        outcome.pair_spent <= allowance,
        "pair searches spent {} of {allowance}",
        outcome.pair_spent
    );
    for k in 0..6 {
        let ta = pieces_of(&positions, &faces, 2 * k);
        let tb = pieces_of(&positions, &faces, 2 * k + 1);
        assert_eq!((ta.len(), tb.len()), (14, 14));
        assert!(!diagonals(&faces[2 * k], &ta).is_disjoint(&diagonals(&faces[2 * k + 1], &tb)));
    }
    let with_twins = pieces_of(&positions, &faces, 12);
    let alone = pieces_of(&positions, &[later], 0);
    assert_eq!(with_twins, alone);
}

/// After a failed pair search the earlier twin's diagonals are in use
/// again, so the later twin's ear clip and a quad over S-ring corners 1 to
/// 4 listed after the pair split as they do one face at a time (pinned as
/// the parent commit gives them). Leaving the earlier twin's diagonals out
/// of use lets the later twin take its chord 2-4.
#[test]
fn a_failed_pair_search_leaves_the_edges_in_use_as_they_were() {
    let (positions, a, b) = s_twins();
    let quad = vec![1, 2, 3, 4];
    let faces = vec![a.clone(), b.clone(), quad.clone()];
    let da = diagonals(&a, &pieces_of(&positions, &faces, 0));
    let db = diagonals(&b, &pieces_of(&positions, &faces, 1));
    let dq = diagonals(&quad, &pieces_of(&positions, &faces, 2));
    let set = |d: &[(usize, usize)]| d.iter().copied().collect::<std::collections::BTreeSet<_>>();
    assert_eq!(da, set(&PIN_A));
    assert_eq!(db, set(&PIN_B));
    assert_eq!(dq, set(&PIN_Q));
}

const PIN_A: [(usize, usize); 13] = [
    (0, 9),
    (1, 7),
    (1, 8),
    (1, 9),
    (2, 4),
    (2, 5),
    (2, 6),
    (2, 7),
    (9, 15),
    (10, 12),
    (10, 13),
    (10, 14),
    (10, 15),
];
const PIN_B: [(usize, usize); 13] = [
    (0, 8),
    (0, 9),
    (0, 11),
    (1, 3),
    (1, 8),
    (3, 5),
    (3, 6),
    (3, 7),
    (3, 8),
    (9, 11),
    (11, 13),
    (11, 14),
    (11, 15),
];
const PIN_Q: [(usize, usize); 1] = [(2, 4)];

/// A warped hexagon twin pair, with a warped quad over corners 1 to 4
/// listed between the twins. Every face here has a split that avoids every
/// edge in use when the faces are split one at a time in index order, so
/// the outcome must be that one: the quad takes the chord 2-4 and the later
/// twin avoids it. (Splitting the pair before the quad gives the twin 2-4
/// and the quad 1-3.) Pinned as the parent commit gives it; the diagonals,
/// face by face, fix every triangle.
#[test]
fn faces_between_twins_split_in_index_order() {
    let positions: Vec<Point3> = [
        [0.8147, 0.0004, 0.006],
        [0.1965, 0.8391, 0.006],
        [-0.3268, 0.5598, 0.0],
        [-0.8428, -0.2221, 0.006],
        [-0.6239, -0.7135, 0.0],
        [0.3733, -0.9133, 0.006],
    ]
    .iter()
    .map(|p| Point3::new(p[0], p[1], p[2]))
    .collect();
    let faces = vec![
        vec![0, 1, 2, 3, 4, 5],
        vec![1, 2, 3, 4],
        vec![5, 4, 3, 2, 1, 0],
    ];
    let holes = vec![Vec::new(); faces.len()];
    let out = split_warped_import_faces(&positions, &faces, &holes)
        .split
        .expect("warped");
    assert_eq!(out.split, 3);
    assert_eq!(out.origin, vec![0, 0, 0, 0, 1, 1, 2, 2, 2, 2]);
    assert_eq!(
        out.diagonals,
        vec![[0, 2], [0, 3], [0, 4], [2, 4], [1, 5], [2, 5], [3, 5]]
    );
}
