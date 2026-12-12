//! Equality of the live triangulation with the frozen copies in
//! `common/triangulate_frozen.rs`.
//!
//! The live code must equal `prefiltered` on every input: the same bridged
//! polygon, the same triangles in the same order, the same errors.
//!
//! `prefiltered` equals `pristine` on axis-aligned input. It does not on
//! every input: where collinear runs are oblique, rounding can make the
//! unfiltered predicates report a vertex or an edge far from the candidate
//! ear as blocking it (a phantom block). [`phantom_blocks`] pins such faces.
//! So the families here come in two kinds: the axis-aligned ones also assert
//! `prefiltered == pristine`; the rotated ones assert only live ==
//! `prefiltered`. Since `pristine` is no oracle there, `prefiltered` is
//! judged on those by `triangulate_validity::check` instead.

use crate::common::triangulate_frozen::{prefiltered, pristine};
use crate::common::triangulate_shapes::{self as shapes, Face};
use crate::common::triangulate_validity;
use kernel::triangulate::{
    Pt5, UnbridgeableHole, bridge_holes, ear_clip, ear_clip_reference, triangulate_face,
};
use kernel::{Point3, Vec3};
use proptest::prelude::*;

fn bits(poly: &Result<Vec<Pt5>, UnbridgeableHole>) -> Option<Vec<[u64; 5]>> {
    poly.as_ref()
        .ok()
        .map(|p| p.iter().map(|q| q.map(f64::to_bits)).collect())
}

/// Whether the two frozen copies are expected to agree on an input.
#[derive(Clone, Copy, PartialEq)]
enum Pristine {
    Same,
    MayDiffer,
}

/// `ear_clip` and `ear_clip_reference` on one polygon, all three copies.
fn assert_clip_equal(what: &str, poly: &[Pt5], pristine_too: Pristine) {
    let same = pristine_too == Pristine::Same;
    let want = prefiltered::ear_clip(poly);
    assert!(
        !same || want == pristine::ear_clip(poly),
        "{what}: prefiltered differs from pristine (ear_clip)"
    );
    assert!(
        ear_clip(poly) == want,
        "{what}: live differs from prefiltered (ear_clip)"
    );
    let want = prefiltered::ear_clip_reference(poly).0;
    assert!(
        !same || want == pristine::ear_clip_reference(poly).0,
        "{what}: prefiltered differs from pristine (ear_clip_reference)"
    );
    assert!(
        ear_clip_reference(poly).0 == want,
        "{what}: live differs from prefiltered (ear_clip_reference)"
    );
}

/// The whole path for a face on the plane with normal `n`: bridging, both
/// clippers, and `triangulate_face`.
fn assert_loops_equal(
    what: &str,
    outer: &[[f64; 3]],
    holes: &[Vec<[f64; 3]>],
    n: [f64; 3],
    pristine_too: Pristine,
) {
    let (u, v) = pristine::plane_basis(n);
    let vec3 = |a: [f64; 3]| Vec3::new(a[0], a[1], a[2]);
    let live = bridge_holes(outer, holes, vec3(u), vec3(v));
    let frozen = pristine::bridge_holes(outer, holes, u, v).map_err(|_| UnbridgeableHole);
    assert!(
        bits(&live) == bits(&frozen),
        "{what}: live bridged polygon differs"
    );
    if let Ok(poly) = &live {
        assert_clip_equal(what, poly, pristine_too);
    }
    // `triangulate_face` is the same two stages plus an index map: skip the
    // repeat on the very large faces.
    if outer.len() + holes.iter().map(Vec::len).sum::<usize>() > 3_000 {
        return;
    }

    let points = |r: &[[f64; 3]]| -> Vec<Point3> {
        r.iter().map(|p| Point3::new(p[0], p[1], p[2])).collect()
    };
    let live = triangulate_face(
        &points(outer),
        &holes.iter().map(|h| points(h)).collect::<Vec<_>>(),
        vec3(n),
    )
    .ok();
    let want = prefiltered::triangulate_face(outer, holes, n).ok();
    assert!(
        pristine_too == Pristine::MayDiffer
            || want == pristine::triangulate_face(outer, holes, n).ok(),
        "{what}: prefiltered differs from pristine (triangulate_face)"
    );
    assert!(
        live == want,
        "{what}: live differs from prefiltered (triangulate_face)"
    );
}

fn assert_face_equal(what: &str, face: &Face, pristine_too: Pristine) {
    assert_loops_equal(
        what,
        &face.outer,
        &face.holes,
        [0.0, 0.0, 1.0],
        pristine_too,
    );
}

/// Every axis-aligned shape family at about `n` vertices.
fn assert_shapes_equal(n: usize, seed: u64) {
    let cases: [(&str, Face); 11] = [
        ("circle", shapes::circle(n)),
        ("star", shapes::star(n)),
        ("comb", shapes::comb(n)),
        ("rect with hole", shapes::rect_with_hole(n)),
        ("circle with hole r=10", shapes::circle_with_hole(n, 10.0)),
        ("circle with hole r=0.05", shapes::circle_with_hole(n, 0.05)),
        ("hole grid", shapes::hole_grid(n)),
        ("lattice wall", shapes::lattice_wall_seeded(n, seed)),
        ("touching holes", shapes::touching_holes(n)),
        ("crescent", shapes::crescent(n)),
        ("flat arc", shapes::flat_arc(n)),
    ];
    for (name, face) in &cases {
        assert_face_equal(&format!("{name} n={n} seed={seed}"), face, Pristine::Same);
    }
}

/// The families whose collinear runs turn oblique under an angle.
fn turned_families(n: usize, angle: f64, seed: u64) -> [(&'static str, Face); 4] {
    [
        ("lattice wall", shapes::lattice_wall_seeded(n, seed)),
        ("comb", shapes::comb(n)),
        ("hole grid", shapes::hole_grid(n)),
        ("touching holes", shapes::touching_holes(n)),
    ]
    .map(|(name, face)| (name, face.rotated(angle)))
}

fn assert_rotated_shapes_equal(n: usize, angle: f64, seed: u64, pristine_too: Pristine) {
    for (name, face) in &turned_families(n, angle, seed) {
        assert_face_equal(
            &format!("rotated {name} n={n} angle={angle:?} seed={seed}"),
            face,
            pristine_too,
        );
    }
}

/// `prefiltered`, both clippers, covers `face` exactly once.
fn assert_prefiltered_valid(what: &str, face: &Face) {
    let (u, v) = pristine::plane_basis([0.0, 0.0, 1.0]);
    let poly = pristine::bridge_holes(&face.outer, &face.holes, u, v).expect("bridgeable");
    for (clipper, tris) in [
        ("ear_clip", prefiltered::ear_clip(&poly)),
        (
            "ear_clip_reference",
            prefiltered::ear_clip_reference(&poly).0,
        ),
    ] {
        let corners: Vec<[[f64; 2]; 3]> = tris
            .iter()
            .map(|t| t.map(|i| [poly[i][0], poly[i][1]]))
            .collect();
        if let Err(why) = triangulate_validity::check(&face.outer, &face.holes, &corners) {
            panic!("{what}: prefiltered {clipper} is not valid: {why}");
        }
    }
}

fn assert_turned_families_valid(n: usize, angle: f64, seed: u64) {
    for (name, face) in &turned_families(n, angle, seed) {
        assert_prefiltered_valid(
            &format!("rotated {name} n={n} angle={angle:?} seed={seed}"),
            face,
        );
    }
}

/// The check itself: one half of a square twice over has the square's area
/// and every centroid inside, and is still no triangulation.
#[test]
fn validity_check_rejects_an_overlap_hidden_by_a_gap() {
    let square = [
        [0.0, 0.0, 0.0],
        [2.0, 0.0, 0.0],
        [2.0, 2.0, 0.0],
        [0.0, 2.0, 0.0],
    ];
    let lower = [[0.0, 0.0], [2.0, 0.0], [2.0, 2.0]];
    let upper = [[0.0, 0.0], [2.0, 2.0], [0.0, 2.0]];
    assert_eq!(
        triangulate_validity::check(&square, &[], &[lower, upper]),
        Ok(())
    );
    let why = triangulate_validity::check(&square, &[], &[lower, lower]).expect_err("overlap");
    assert!(why.contains("overlap"), "{why}");
}

#[test]
fn prefiltered_is_valid_where_it_departs_from_pristine() {
    for (what, face) in &phantom_blocks() {
        assert_prefiltered_valid(what, face);
    }
}

#[test]
fn prefiltered_is_valid_on_turned_shapes_at_ten_thousand_vertices() {
    assert_turned_families_valid(10_000, 0.7, 1);
}

/// Faces on which a rounding error decides what the unfiltered predicates
/// cut: `(what, face)`. The two frozen copies disagree on each, and both
/// results cover the face.
fn phantom_blocks() -> [(&'static str, Face); 4] {
    [
        ("comb", shapes::comb(38).rotated(451.0 * 0.01)),
        ("hole grid", shapes::hole_grid(72).rotated(171.0 * 0.01)),
        (
            "lattice wall",
            shapes::lattice_wall_seeded(40, 10).rotated(214.0 * 0.01),
        ),
        (
            "touching holes",
            shapes::touching_holes(81).rotated(416.0 * 0.01),
        ),
    ]
}

#[test]
fn phantom_blocks_separate_the_frozen_copies() {
    let (u, v) = pristine::plane_basis([0.0, 0.0, 1.0]);
    for (what, face) in &phantom_blocks() {
        let poly = pristine::bridge_holes(&face.outer, &face.holes, u, v).expect("bridgeable");
        assert!(
            pristine::ear_clip(&poly) != prefiltered::ear_clip(&poly),
            "{what}: the case no longer shows a phantom block"
        );
        // Either way the triangles cover the region.
        let signed = |i: usize, j: usize, k: usize| {
            let (a, b, c) = (poly[i], poly[j], poly[k]);
            0.5 * ((b[3] - a[3]) * (c[4] - a[4]) - (c[3] - a[3]) * (b[4] - a[4]))
        };
        let area = |t: &[[usize; 3]]| t.iter().map(|t| signed(t[0], t[1], t[2])).sum::<f64>();
        let (a, b) = (
            area(&pristine::ear_clip(&poly)),
            area(&prefiltered::ear_clip(&poly)),
        );
        assert!((a - b).abs() <= 1e-9 * a.abs(), "{what}: areas {a} and {b}");
    }
}

#[test]
fn phantom_blocks_equal_prefiltered() {
    for (what, face) in &phantom_blocks() {
        assert_face_equal(what, face, Pristine::MayDiffer);
    }
}

#[test]
fn shapes_at_ten_thousand_vertices_equal_the_frozen_copies() {
    assert_shapes_equal(10_000, 1);
}

#[test]
fn rotated_shapes_at_ten_thousand_vertices_equal_the_frozen_copies() {
    assert_rotated_shapes_equal(10_000, 0.7, 1, Pristine::Same);
}

#[test]
fn touching_holes_bridge() {
    // The family must be more than a vacuous error-equals-error case.
    let face = shapes::touching_holes(400);
    let (u, v) = pristine::plane_basis([0.0, 0.0, 1.0]);
    assert!(pristine::bridge_holes(&face.outer, &face.holes, u, v).is_ok());
}

/// How many of `tris` are ears the clipper treated as slivers: the apex
/// within `POINT_MERGE` of the chord, by `must_containment_test`'s own
/// expression. An ear emitted so, before any forced removal, went through
/// the sliver branch.
fn sliver_ears(poly: &[Pt5], tris: &[[usize; 3]]) -> usize {
    tris.iter()
        .filter(|t| {
            let [a, b, c] = t.map(|i| [poly[i][3], poly[i][4]]);
            let chord = kernel::trig::hypot(c[0] - a[0], c[1] - a[1]);
            let area = 0.5 * ((b[0] - a[0]) * (c[1] - a[1]) - (c[0] - a[0]) * (b[1] - a[1]));
            area > 0.0 && area <= 0.5 * kernel::tol::POINT_MERGE * chord
        })
        .count()
}

#[test]
fn flat_arc_takes_the_sliver_branch_and_equals_the_frozen_copies() {
    let (u, v) = pristine::plane_basis([0.0, 0.0, 1.0]);
    for n in [16, 200, 3_000] {
        let face = shapes::flat_arc(n);
        let poly = pristine::bridge_holes(&face.outer, &face.holes, u, v).expect("no holes");
        let tris = ear_clip(&poly);
        // A ring that clips to the end never forced a removal.
        assert_eq!(tris.len(), poly.len() - 2, "n={n}");
        let slivers = sliver_ears(&poly, &tris);
        assert!(
            slivers > 0,
            "n={n}: no sliver ear, the family misses the branch"
        );
        assert_face_equal(&format!("flat arc n={n}"), &face, Pristine::Same);
    }
}

/// A weakly simple ring, pinched at (1, 5).
const PINCHED: [[f64; 2]; 9] = [
    [0.0, 0.0],
    [1.0, 1.0],
    [2.0, 4.0],
    [1.0, 5.0],
    [0.0, 5.0],
    [0.0, 1.0],
    [5.0, 1.0],
    [1.0, 5.0],
    [0.0, 4.0],
];

/// A ring on which a full pass finds no ear, nothing is degenerate and a
/// split diagonal exists.
fn pinched_ring() -> Vec<Pt5> {
    PINCHED.iter().map(|&[x, y]| [x, y, 0.0, x, y]).collect()
}

#[test]
fn pinched_ring_taking_the_split_fallback_equals_the_frozen_copies() {
    assert_clip_equal("pinched ring", &pinched_ring(), Pristine::Same);
}

/// The faces the existing triangulation tests pin.
#[test]
fn existing_regression_faces_equal_the_frozen_copies() {
    let rect = |x0: f64, y0: f64, x1: f64, y1: f64| {
        vec![[x0, y0, 0.0], [x0, y1, 0.0], [x1, y1, 0.0], [x1, y0, 0.0]]
    };
    let wall = |w: f64, h: f64, holes: &[[f64; 4]]| Face {
        outer: vec![[0.0, 0.0, 0.0], [w, 0.0, 0.0], [w, h, 0.0], [0.0, h, 0.0]],
        holes: holes.iter().map(|&[a, b, c, d]| rect(a, b, c, d)).collect(),
    };
    for s in [1.0, 7.3, 11.8] {
        let holes = [
            [3.0 * s, 0.6 * s, 3.3 * s, 1.2 * s],
            [2.1 * s, 0.9 * s, 2.7 * s, 1.8 * s],
        ];
        assert_face_equal(
            "lattice wall",
            &wall(3.6 * s, 2.1 * s, &holes),
            Pristine::Same,
        );
    }
    let g = |k: u32| 0.3 * k as f64;
    assert_face_equal(
        "0.3-grid wall",
        &wall(
            6.0,
            3.0,
            &[
                [g(1), g(4), g(8), g(6)],
                [3.0 + g(1), g(1), 3.0 + g(4), g(2)],
            ],
        ),
        Pristine::Same,
    );
    assert_face_equal(
        "four-window wall",
        &wall(
            4.0,
            1.0,
            &[
                [0.05, 0.12446618964663819, 0.55, 0.55],
                [1.05, 0.14478665682206163, 1.7634160442433584, 0.55],
                [2.05, 0.3269601368586668, 2.55, 0.55],
                [3.05, 0.31892744386251753, 3.55, 0.55],
            ],
        ),
        Pristine::Same,
    );
    let circle64 = |cx: f64, cy: f64, r: f64| -> Vec<[f64; 3]> {
        (0..64)
            .map(|i| {
                let a = -(i as f64) * std::f64::consts::TAU / 64.0;
                [
                    cx + r * kernel::trig::cos(a),
                    cy + r * kernel::trig::sin(a),
                    0.0,
                ]
            })
            .collect()
    };
    let vents: Vec<_> = (0..2)
        .flat_map(|row| (0..16).map(move |col| (row, col)))
        .map(|(row, col)| circle64(0.01 + col as f64 * 0.02, 0.04 + row as f64 * 0.08, 0.007))
        .collect();
    assert_loops_equal(
        "vent grid",
        &wall(0.32, 0.16, &[]).outer,
        &vents,
        [0.0, 0.0, 1.0],
        Pristine::Same,
    );
    assert_loops_equal(
        "vertex snap",
        &wall(0.34, 0.1, &[]).outer,
        &[circle64(0.325, 0.03, 0.007), circle64(0.30, 0.08, 0.007)],
        [0.0, 0.0, 1.0],
        Pristine::Same,
    );
    assert_loops_equal(
        "non-rightmost shared vertex",
        &[[0.0, 0.0, 0.0], [5.0, -0.5, 0.0], [10.0, 0.0, 0.0]],
        &[vec![[4.7, -0.2, 0.0], [5.0, -0.5, 0.0], [5.3, -0.2, 0.0]]],
        [0.0, 0.0, 1.0],
        Pristine::Same,
    );
    assert_loops_equal(
        "point-touching rosette",
        &wall(10.0, 10.0, &[]).outer,
        &[
            vec![
                [5.0, 1.0, 0.0],
                [5.0, 2.0, 0.0],
                [8.0, 5.0, 0.0],
                [5.0, 8.0, 0.0],
                [5.0, 9.0, 0.0],
                [9.0, 5.0, 0.0],
            ],
            vec![
                [5.0, 2.0, 0.0],
                [2.0, 5.0, 0.0],
                [5.0, 8.0, 0.0],
                [5.0, 5.0, 0.0],
            ],
        ],
        [0.0, 0.0, 1.0],
        Pristine::Same,
    );
}

/// Polygons on a small integer grid: duplicate points, collinear runs and
/// self-crossings, which drive every no-ear fallback.
fn arb_grid_polygon(
    angle: impl Strategy<Value = f64>,
    scale: impl Strategy<Value = f64>,
) -> impl Strategy<Value = Vec<Pt5>> {
    (
        prop::collection::vec((0u32..5, 0u32..5), 4..48),
        angle,
        scale,
    )
        .prop_map(|(pts, angle, scale)| {
            let (c, s) = (kernel::trig::cos(angle), kernel::trig::sin(angle));
            pts.into_iter()
                .map(|(i, j)| {
                    let (x, y) = (i as f64 * scale, j as f64 * scale);
                    let (x, y) = (x * c - y * s, x * s + y * c);
                    [x, y, 0.0, x, y]
                })
                .collect()
        })
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(2048))]

    /// Whole-number coordinates, where every predicate is exact.
    #[test]
    fn grid_polygons_equal_the_frozen_copies(
        poly in arb_grid_polygon(Just(0.0), prop_oneof![Just(1.0), Just(1000.0)]),
    ) {
        assert_clip_equal("grid polygon", &poly, Pristine::Same);
    }

    #[test]
    fn turned_grid_polygons_equal_prefiltered(
        poly in arb_grid_polygon(
            prop_oneof![Just(0.0), 0.0f64..std::f64::consts::TAU],
            prop_oneof![Just(0.001), Just(0.3), Just(1.0), Just(1000.0)],
        ),
    ) {
        assert_clip_equal("turned grid polygon", &poly, Pristine::MayDiffer);
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(2048))]

    #[test]
    fn prefiltered_is_valid_on_small_turned_shapes(
        n in 16usize..200,
        angle in 0.0f64..std::f64::consts::TAU,
        seed in any::<u64>(),
    ) {
        assert_turned_families_valid(n, angle, seed);
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(12))]

    #[test]
    fn prefiltered_is_valid_on_large_turned_shapes(
        n in 200usize..=3000,
        angle in 0.0f64..std::f64::consts::TAU,
        seed in any::<u64>(),
    ) {
        assert_turned_families_valid(n, angle, seed);
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]

    /// Small and mid sizes, many cases.
    #[test]
    fn small_shapes_equal_the_frozen_copies(n in 16usize..200, seed in any::<u64>()) {
        assert_shapes_equal(n, seed);
    }

    #[test]
    fn small_rotated_shapes_equal_prefiltered(
        n in 16usize..200,
        angle in 0.0f64..std::f64::consts::TAU,
        seed in any::<u64>(),
    ) {
        assert_rotated_shapes_equal(n, angle, seed, Pristine::MayDiffer);
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(6))]

    /// Past the size at which an index starts rebuilding itself.
    #[test]
    fn large_shapes_equal_the_frozen_copies(n in 200usize..=3000, seed in any::<u64>()) {
        assert_shapes_equal(n, seed);
    }

    #[test]
    fn large_rotated_shapes_equal_prefiltered(
        n in 200usize..=3000,
        angle in 0.0f64..std::f64::consts::TAU,
        seed in any::<u64>(),
    ) {
        assert_rotated_shapes_equal(n, angle, seed, Pristine::MayDiffer);
    }
}
