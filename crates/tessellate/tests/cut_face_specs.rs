//! Tessellation of imported faces that a hole cuts into pieces: a slot clean
//! across a square, and a hole joined to the outline that overshoots the far
//! side by a hair. The triangles cover what is left of the face exactly
//! once, before and after the document is saved and opened again.

use kernel::{Document, ImportNode, ImportScene, MeshRecipe, NO_MATERIAL, Point3};

/// Relative error allowed on an area: the output buffers are `f32`.
const AREA_REL_TOL: f64 = 1e-5;

type P2 = (f64, f64);

/// One face at z = 0 over `points`, imported.
fn imported(points: &[P2], outer: Vec<usize>, holes: Vec<Vec<usize>>) -> Document {
    let recipe = MeshRecipe {
        name: "plate".to_string(),
        positions: points
            .iter()
            .map(|&(x, y)| Point3::new(x, y, 0.0))
            .collect(),
        faces: vec![outer],
        face_materials: vec![NO_MATERIAL],
        face_uv_frames: vec![None],
        face_holes: vec![holes],
        base_material: NO_MATERIAL,
        ..Default::default()
    };
    let mut doc = Document::new();
    let scene = ImportScene {
        materials: vec![],
        defs: vec![],
        roots: vec![ImportNode::Mesh(recipe)],
        guides: Vec::new(),
        tags: Vec::new(),
        camera: None,
        scenes: Vec::new(),
        section: None,
        view_style: None,
        extra: Default::default(),
        geo: None,
    };
    let (report, _) = doc.ingest(scene, Vec::new()).expect("ingests");
    assert!(report.skipped.is_empty());
    doc
}

/// The triangles `doc`'s one object is drawn with, in the plane.
fn drawn(doc: &Document) -> Vec<[P2; 3]> {
    let obj = doc.object(doc.visible_object_ids()[0]).expect("live");
    let mesh =
        tessellate::tessellate(obj, &kernel::MaterialPalette::default()).expect("tessellates");
    let at = |i: u32| {
        let i = i as usize * 3;
        (
            f64::from(mesh.positions[i]),
            f64::from(mesh.positions[i + 1]),
        )
    };
    mesh.indices
        .chunks(3)
        .map(|t| [at(t[0]), at(t[1]), at(t[2])])
        .collect()
}

fn area(t: &[P2; 3]) -> f64 {
    ((t[1].0 - t[0].0) * (t[2].1 - t[0].1) - (t[1].1 - t[0].1) * (t[2].0 - t[0].0)) / 2.0
}

fn covers(t: &[P2; 3], q: P2) -> bool {
    (0..3).all(|k| area(&[t[k], t[(k + 1) % 3], q]) > 0.0)
}

/// Whether `q` is on a side of `t`, or so near its line that rounding
/// decides: such a point says nothing about what covers it.
fn on_a_side(t: &[P2; 3], q: P2) -> bool {
    (0..3).any(|k| area(&[t[k], t[(k + 1) % 3], q]).abs() < 1e-5)
}

/// What is wrong with how `doc` draws, asked of its area and of a grid of
/// points, `inside` saying which the face holds.
fn wrong(doc: &Document, want: f64, inside: impl Fn(P2) -> bool) -> Option<String> {
    let tris = drawn(doc);
    let got: f64 = tris.iter().map(area).sum();
    if (got - want).abs() > AREA_REL_TOL * want.max(1.0) + 1e-2 {
        return Some(format!("area {got}, not {want}"));
    }
    for i in 0..23 {
        for j in 0..23 {
            // Off every line the shapes are drawn on.
            let q = (0.0871 + 0.17 * f64::from(i), 0.0913 + 0.17 * f64::from(j));
            if tris.iter().any(|t| on_a_side(t, q)) {
                continue;
            }
            let times = tris.iter().filter(|t| covers(t, q)).count();
            if times != usize::from(inside(q)) {
                return Some(format!("{q:?} is covered {times} times"));
            }
        }
    }
    None
}

/// Both rings started at every corner: how the document draws as imported,
/// and once reopened.
fn check(name: &str, points: &[P2], outer: &[usize], holes: &[Vec<usize>]) -> Vec<String> {
    let ring_area = |ids: &[usize]| -> f64 {
        (1..ids.len() - 1)
            .map(|k| area(&[points[ids[0]], points[ids[k]], points[ids[k + 1]]]))
            .sum()
    };
    let in_ring = |ids: &[usize], q: P2| {
        (0..ids.len()).fold(false, |odd, k| {
            let (a, b) = (points[ids[k]], points[ids[(k + 1) % ids.len()]]);
            let crosses =
                (a.1 > q.1) != (b.1 > q.1) && q.0 < a.0 + (q.1 - a.1) * (b.0 - a.0) / (b.1 - a.1);
            odd != crosses
        })
    };
    let want = ring_area(outer) + holes.iter().map(|h| ring_area(h)).sum::<f64>();
    let inside = |q: P2| in_ring(outer, q) && !holes.iter().any(|h| in_ring(h, q));
    let mut bad = Vec::new();
    for turn in 0..outer.len() {
        for hole_turn in 0..holes.iter().map(Vec::len).max().unwrap_or(1) {
            let mut outer = outer.to_vec();
            outer.rotate_left(turn);
            let holes: Vec<Vec<usize>> = holes
                .iter()
                .map(|h| {
                    let mut h = h.clone();
                    let n = h.len();
                    h.rotate_left(hole_turn % n);
                    h
                })
                .collect();
            let doc = imported(points, outer, holes);
            if let Some(e) = wrong(&doc, want, inside) {
                bad.push(format!("{name}, turned {turn} and {hole_turn}: {e}"));
            }
            let doc = Document::load(&doc.save()).expect("the saved document reopens");
            if let Some(e) = wrong(&doc, want, inside) {
                bad.push(format!(
                    "{name}, turned {turn} and {hole_turn}, reopened: {e}"
                ));
            }
        }
    }
    bad
}

const SQUARE: [P2; 4] = [(0.0, 0.0), (4.0, 0.0), (4.0, 4.0), (0.0, 4.0)];

/// The square with a slot from its bottom side to its top one, the slot's
/// corners on the outline.
fn slotted(overshoot: f64) -> Vec<P2> {
    vec![
        (0.0, 0.0),
        (1.0, 0.0),
        (3.0, 0.0),
        (4.0, 0.0),
        (4.0, 4.0),
        (3.0, 4.0 + overshoot),
        (1.0, 4.0 + overshoot),
        (0.0, 4.0),
    ]
}

#[test]
fn a_slot_clean_across_a_square_draws_the_two_strips_beside_it() {
    let points = slotted(0.0);
    let bad = check(
        "slot",
        &points,
        &[0, 1, 2, 3, 4, 5, 6, 7],
        &[vec![2, 1, 6, 5]],
    );
    assert!(bad.is_empty(), "{}: {bad:#?}", bad.len());
}

#[test]
fn a_band_between_whole_sides_draws_the_two_corners_beside_it() {
    let points = [&SQUARE[..], &[(1.0, 2.0), (3.0, 2.0)]].concat();
    let bad = check("band", &points, &[0, 1, 2, 3], &[vec![1, 0, 4, 3, 2, 5]]);
    assert!(bad.is_empty(), "{}: {bad:#?}", bad.len());
}

#[test]
fn a_hole_touching_every_side_at_a_point_draws_the_four_corners() {
    let points = [
        &SQUARE[..],
        &[(2.0, 0.0), (4.0, 2.0), (2.0, 4.0), (0.0, 2.0)],
    ]
    .concat();
    let bad = check(
        "diamond",
        &points,
        &[0, 4, 1, 5, 2, 6, 3, 7],
        &[vec![7, 6, 5, 4]],
    );
    assert!(bad.is_empty(), "{}: {bad:#?}", bad.len());
}

#[test]
fn a_slot_whose_far_corners_are_no_points_of_the_outline_draws_right() {
    // The near side is a run of the outline, the far one lies on its edge.
    let bad = check(
        "slot, far corners loose",
        &slotted(0.0),
        &[0, 1, 2, 3, 4, 7],
        &[vec![2, 1, 6, 5]],
    );
    assert!(bad.is_empty(), "{}: {bad:#?}", bad.len());
}

#[test]
fn a_joined_hole_overshooting_the_far_side_by_a_hair_draws_right() {
    let mut bad = Vec::new();
    for over in [1e-9, 1e-8, 1e-7, 1e-6, 1e-5, 1e-4, 9e-4] {
        bad.extend(check(
            &format!("square overshoot {over}"),
            &slotted(over),
            &[0, 1, 2, 3, 4, 7],
            &[vec![2, 1, 6, 5]],
        ));
        let points = [&SQUARE[..], &[(1.0, 0.0), (3.0, 0.0), (2.0, 4.0 + over)]].concat();
        bad.extend(check(
            &format!("pointed overshoot {over}"),
            &points,
            &[0, 4, 5, 1, 2, 3],
            &[vec![5, 4, 6]],
        ));
    }
    assert!(bad.is_empty(), "{}: {bad:#?}", bad.len());
}

const SIDE: usize = 4;

/// The outline of a set of cells of the [`SIDE`]-wide lattice, clockwise,
/// through every lattice point on it; `None` unless it is one simple loop.
fn outline(cells: &[bool]) -> Option<Vec<usize>> {
    let id = |x: usize, y: usize| y * (SIDE + 1) + x;
    let mut next = std::collections::BTreeMap::new();
    let has = |x: usize, y: usize| x < SIDE && y < SIDE && cells[y * SIDE + x];
    let mut edges = 0;
    for y in 0..SIDE {
        for x in (0..SIDE).filter(|&x| has(x, y)) {
            for (beside, a, b) in [
                (
                    y.checked_sub(1).is_some_and(|y| has(x, y)),
                    id(x + 1, y),
                    id(x, y),
                ),
                (
                    x.checked_sub(1).is_some_and(|x| has(x, y)),
                    id(x, y),
                    id(x, y + 1),
                ),
                (has(x, y + 1), id(x, y + 1), id(x + 1, y + 1)),
                (has(x + 1, y), id(x + 1, y + 1), id(x + 1, y)),
            ] {
                if !beside {
                    edges += 1;
                    next.insert(a, b);
                }
            }
        }
    }
    let first = *next.keys().next()?;
    let mut ring = vec![first];
    while next[ring.last()?] != first {
        // Where two cells meet at a corner alone, one edge out of it replaced
        // the other, and the walk may circle without meeting its start.
        if ring.len() == edges {
            return None;
        }
        ring.push(next[ring.last()?]);
    }
    (ring.len() == edges).then_some(ring)
}

proptest::proptest! {
    #![proptest_config(proptest::prelude::ProptestConfig::with_cases(256))]

    /// A hole grown cell by cell on a lattice, which may run along any of
    /// the face's sides, any number of times.
    #[test]
    fn a_hole_of_any_shape_draws_exactly_what_it_leaves(
        start in 0usize..SIDE * SIDE,
        grow in proptest::collection::vec(0usize..SIDE * SIDE, 0..60),
        turn in 0usize..32,
    ) {
        let mut cells = vec![false; SIDE * SIDE];
        cells[start] = true;
        for c in grow {
            let (x, y) = (c % SIDE, c / SIDE);
            let beside = (x > 0 && cells[c - 1])
                || (x + 1 < SIDE && cells[c + 1])
                || (y > 0 && cells[c - SIDE])
                || (y + 1 < SIDE && cells[c + SIDE]);
            cells[c] |= beside;
        }
        let left = cells.iter().filter(|&&c| !c).count();
        let hole = outline(&cells);
        proptest::prop_assume!(left > 0 && hole.is_some());
        let mut hole = hole.unwrap();
        let mut outer = outline(&[true; SIDE * SIDE]).unwrap();
        outer.reverse();
        let (n, m) = (outer.len(), hole.len());
        outer.rotate_left(turn % n);
        hole.rotate_left(turn % m);
        // The points no loop runs through go: the builder refuses them.
        let mut used: Vec<usize> = outer.iter().chain(&hole).copied().collect();
        used.sort_unstable();
        used.dedup();
        let points: Vec<P2> = used
            .iter()
            .map(|&i| ((i % (SIDE + 1)) as f64, (i / (SIDE + 1)) as f64))
            .collect();
        let local = |ring: Vec<usize>| -> Vec<usize> {
            ring.iter().map(|i| used.binary_search(i).unwrap()).collect()
        };
        let doc = imported(&points, local(outer), vec![local(hole)]);
        let inside = |q: P2| !cells[q.1 as usize * SIDE + q.0 as usize];
        proptest::prop_assert_eq!(wrong(&doc, left as f64, inside), None);
        let doc = Document::load(&doc.save()).expect("the saved document reopens");
        proptest::prop_assert_eq!(wrong(&doc, left as f64, inside), None);
    }
}
