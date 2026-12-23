//! Specs for splitting two warped faces over the same ring (a twin pair,
//! such as a zero-thickness pillow of two coincident faces with opposite
//! winding). Each face's split must leave the other room: a diagonal both
//! splits use would carry four faces and the mesh would not build, although
//! the source mesh is manifold.

use kernel::{Document, ImportNode, ImportScene, MeshRecipe, Point3};
use proptest::prelude::*;

fn scene(meshes: Vec<MeshRecipe>) -> ImportScene {
    ImportScene {
        materials: vec![],
        defs: vec![],
        roots: meshes.into_iter().map(ImportNode::Mesh).collect(),
        guides: Vec::new(),
        tags: Vec::new(),
        camera: None,
        scenes: Vec::new(),
        section: None,
        view_style: None,
        extra: Default::default(),
        geo: None,
    }
}

fn recipe(name: &str, positions: Vec<Point3>, faces: Vec<Vec<usize>>) -> MeshRecipe {
    let n = faces.len();
    MeshRecipe {
        name: name.to_string(),
        positions,
        faces,
        face_materials: vec![kernel::NO_MATERIAL; n],
        face_uv_frames: vec![None; n],
        face_holes: vec![Vec::new(); n],
        base_material: kernel::NO_MATERIAL,
        tags: Vec::new(),
        extra: Default::default(),
    }
}

/// The two coincident 9-gons of a corpus part, in model meters: the
/// plane is x = 27859.04 and corners 1, 2 and 6 sit 3 to 4 mm off it
/// (single-precision rounding in the file). Corner 2 is reflex, and
/// corners 1, 2 and 6 are almost collinear.
fn pillow() -> MeshRecipe {
    const YZ: [[f64; 2]; 9] = [
        [2225.946, 16053.750],
        [2196.037, 16069.412],
        [2195.979, 17865.261],
        [1304.683, 16546.084],
        [849.080, 16802.147],
        [395.769, 24360.470],
        [2195.769, 24360.470],
        [6584.436, 24360.470],
        [6584.436, 16053.750],
    ];
    let off = |k: usize| match k {
        1 | 6 => -0.004,
        2 => -0.003,
        _ => 0.0,
    };
    let positions = (0..9)
        .map(|k| Point3::new(27859.04 + off(k), YZ[k][0], YZ[k][1]))
        .collect();
    recipe(
        "Pix",
        positions,
        vec![
            vec![8, 7, 6, 5, 4, 3, 2, 1, 0],
            vec![6, 7, 8, 0, 1, 2, 3, 4, 5],
        ],
    )
}

#[test]
fn a_warped_twin_pair_of_nine_gons_splits_into_a_closed_pillow() {
    let input = pillow();
    let mut doc = Document::new();
    let (r, _) = doc.ingest(scene(vec![pillow()]), vec![]).unwrap();
    let text = r
        .skipped
        .iter()
        .map(|s| format!("{}: {:?} {}", s.name, s.code, s.reason))
        .collect::<Vec<_>>()
        .join("; ");
    assert!(r.skipped.is_empty(), "skipped: {text}");
    assert_eq!(r.objects_created, 1);
    assert_eq!(r.faces_split, 2);
    assert_eq!(r.watertight, 1);
    let ids = doc.visible_object_ids();
    let obj = doc.object(ids[0]).unwrap();
    assert_eq!(obj.faces().len(), 14);
    assert_eq!(obj.vertices().len(), 9);
    for (_, v) in obj.vertices().iter() {
        assert!(input.positions.contains(&v.position), "point moved");
    }
}

// --- The general property -------------------------------------------------

/// Twice the signed area of `a b c`.
fn cross(a: [f64; 2], b: [f64; 2], c: [f64; 2]) -> f64 {
    (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])
}

/// Whether segments `a b` and `c d` cross at a point inside both.
fn segments_cross(a: [f64; 2], b: [f64; 2], c: [f64; 2], d: [f64; 2]) -> bool {
    (cross(a, b, c) > 0.0) != (cross(a, b, d) > 0.0)
        && (cross(c, d, a) > 0.0) != (cross(c, d, b) > 0.0)
}

/// Whether `q` is inside the polygon `p` (even-odd rule).
fn inside(p: &[[f64; 2]], q: [f64; 2]) -> bool {
    let n = p.len();
    let mut ins = false;
    for i in 0..n {
        let (a, b) = (p[i], p[(i + 1) % n]);
        if (a[1] > q[1]) != (b[1] > q[1]) {
            let x = a[0] + (q[1] - a[1]) / (b[1] - a[1]) * (b[0] - a[0]);
            if x > q[0] {
                ins = !ins;
            }
        }
    }
    ins
}

/// Every triangulation of the simple polygon `p`, each as a bit set over
/// its interior diagonals, found by brute force and independently of the
/// split's own search: a triangulation is any n - 3 interior diagonals of
/// which no two cross. A diagonal is interior when it crosses no polygon
/// edge and its midpoint is inside. Corners are in general position (the
/// caller checks), so touching cases do not arise.
fn triangulations(p: &[[f64; 2]]) -> Vec<u64> {
    let n = p.len();
    let mut diags: Vec<(usize, usize)> = Vec::new();
    for i in 0..n {
        for j in i + 2..n {
            if i == 0 && j == n - 1 {
                continue;
            }
            let hits_edge = (0..n).any(|e| {
                let f = (e + 1) % n;
                ![i, j].contains(&e)
                    && ![i, j].contains(&f)
                    && segments_cross(p[i], p[j], p[e], p[f])
            });
            let mid = [(p[i][0] + p[j][0]) / 2.0, (p[i][1] + p[j][1]) / 2.0];
            if !hits_edge && inside(p, mid) {
                diags.push((i, j));
            }
        }
    }
    let crosses = |x: (usize, usize), y: (usize, usize)| {
        x.0 != y.0
            && x.0 != y.1
            && x.1 != y.0
            && x.1 != y.1
            && segments_cross(p[x.0], p[x.1], p[y.0], p[y.1])
    };
    let mut out = Vec::new();
    // Every set of pairwise non-crossing diagonals of size n - 3.
    fn grow(
        from: usize,
        chosen: &mut Vec<usize>,
        need: usize,
        diags: &[(usize, usize)],
        crosses: &dyn Fn((usize, usize), (usize, usize)) -> bool,
        out: &mut Vec<u64>,
    ) {
        if chosen.len() == need {
            out.push(chosen.iter().fold(0, |m, &d| m | 1 << d));
            return;
        }
        for d in from..diags.len() {
            if chosen.iter().all(|&c| !crosses(diags[c], diags[d])) {
                chosen.push(d);
                grow(d + 1, chosen, need, diags, crosses, out);
                chosen.pop();
            }
        }
    }
    grow(0, &mut Vec::new(), n - 3, &diags, &crosses, &mut out);
    out
}

/// Whether two triangulations of the ring share no diagonal.
fn disjoint_pair_exists(p: &[[f64; 2]]) -> bool {
    let t = triangulations(p);
    t.iter().any(|a| t.iter().any(|b| a & b == 0))
}

/// Whether no three corners of `p` are within a margin of collinear, so
/// the brute force and the split (which works on the lifted ring's
/// projection) cannot disagree on a touching case.
fn general_position(p: &[[f64; 2]]) -> bool {
    let n = p.len();
    (0..n).all(|i| (i + 1..n).all(|j| (j + 1..n).all(|k| cross(p[i], p[j], p[k]).abs() > 1e-3)))
}

/// A star-shaped ring of `radii.len()` corners about the origin, angles
/// spread evenly and jittered, some corners lifted off the plane.
fn twin_case(radii: &[f64], jitter: &[f64], lift: &[f64], rot: usize) -> Option<MeshRecipe> {
    let n = radii.len();
    let step = std::f64::consts::TAU / n as f64;
    let p2: Vec<[f64; 2]> = (0..n)
        .map(|k| {
            let a = step * (k as f64 + jitter[k]);
            [
                radii[k] * kernel::trig::cos(a),
                radii[k] * kernel::trig::sin(a),
            ]
        })
        .collect();
    if !general_position(&p2) || !disjoint_pair_exists(&p2) {
        return None;
    }
    let positions = (0..n)
        .map(|k| Point3::new(p2[k][0], p2[k][1], lift[k]))
        .collect();
    let a: Vec<usize> = (0..n).collect();
    let b: Vec<usize> = (0..n).map(|k| (rot + n - k) % n).collect();
    Some(recipe("twin", positions, vec![a, b]))
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]

    /// Two warped faces over the same corners, one the reverse of the
    /// other, whose ring has a pair of triangulations with no diagonal in
    /// common (by the brute force above): the split builds watertight, with
    /// no edge carrying more than two faces, and every corner stays where it
    /// was.
    #[test]
    fn warped_twins_split_with_no_shared_diagonal(
        n in 4usize..=9,
        radii in prop::collection::vec(0.3f64..1.0, 9),
        jitter in prop::collection::vec(-0.35f64..0.35, 9),
        lift in prop::collection::vec(prop_oneof![Just(0.0), 0.003f64..0.006], 9),
        rot in 0usize..9,
    ) {
        let lift: Vec<f64> = lift[..n].to_vec();
        prop_assume!(lift.iter().any(|&z| z != 0.0));
        let mesh = twin_case(&radii[..n], &jitter[..n], &lift, rot % n);
        prop_assume!(mesh.is_some());
        let mesh = mesh.unwrap();
        let positions = mesh.positions.clone();
        let mut doc = Document::new();
        let (r, _) = doc.ingest(scene(vec![mesh]), vec![]).unwrap();
        let skipped: Vec<(&str, &str)> =
            r.skipped.iter().map(|s| (s.code, s.reason.as_str())).collect();
        prop_assert!(skipped.is_empty(), "skipped: {:?}", skipped);
        // A ring flat to the gate is not split (it builds as it is); only
        // cases that split count toward the run.
        prop_assume!(r.faces_split != 0);
        prop_assert_eq!(r.faces_split, 2);
        prop_assert_eq!(r.objects_created, 1);
        prop_assert_eq!(r.watertight, 1);
        let ids = doc.visible_object_ids();
        let obj = doc.object(ids[0]).unwrap();
        prop_assert_eq!(obj.faces().len(), 2 * (n - 2));
        for (_, v) in obj.vertices().iter() {
            prop_assert!(positions.contains(&v.position), "point moved");
        }
    }
}
