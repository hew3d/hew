//! Spec: the code a skipped mesh carries does not depend on which other
//! faces happened to split. `split_too_complex` only when every warped
//! face left unsplit was left for want of work allowance, and only when
//! the allowance refused work on that face itself; any face that fails
//! for a geometric reason keeps `non_planar_face`.

use kernel::{Document, ImportNode, ImportScene, MeshRecipe, Point3};

fn scene(m: MeshRecipe) -> ImportScene {
    ImportScene {
        materials: vec![],
        defs: vec![],
        roots: vec![ImportNode::Mesh(m)],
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

/// Faces with their holes, appended into one recipe.
#[derive(Default)]
struct Mesh {
    pos: Vec<Point3>,
    faces: Vec<Vec<usize>>,
    holes: Vec<Vec<Vec<usize>>>,
}

impl Mesh {
    fn ring(&mut self, pts: Vec<Point3>) -> Vec<usize> {
        let base = self.pos.len();
        let n = pts.len();
        self.pos.extend(pts);
        (base..base + n).collect()
    }
    fn face(&mut self, ring: Vec<usize>, holes: Vec<Vec<usize>>) {
        self.faces.push(ring);
        self.holes.push(holes);
    }
    fn recipe(self) -> MeshRecipe {
        let n = self.faces.len();
        MeshRecipe {
            name: "mesh".to_string(),
            positions: self.pos,
            faces: self.faces,
            face_materials: vec![kernel::NO_MATERIAL; n],
            face_uv_frames: vec![None; n],
            face_holes: self.holes,
            base_material: kernel::NO_MATERIAL,
            tags: Vec::new(),
            extra: Default::default(),
        }
    }
}

/// A warped comb of `n` points (reflex corners all along it) at height
/// `z0`: about 5,000 points exhaust the mesh's allowance.
fn comb(n: usize, z0: f64) -> Vec<Point3> {
    let teeth = n / 2;
    let z = |k: usize| z0 + 0.01 * (k % 3) as f64;
    let mut pts: Vec<Point3> = (0..teeth)
        .map(|k| Point3::new(k as f64 * 0.01, 0.0, z(k)))
        .collect();
    for k in (0..teeth).rev() {
        let y = if k % 2 == 0 { 1.0 } else { 0.1 };
        pts.push(Point3::new(k as f64 * 0.01, y, z(k)));
    }
    pts
}

/// A warped pentagram (self-crossing, so no split along its own points)
/// centered at `(cx, 0)`.
fn pentagram(cx: f64) -> Vec<Point3> {
    (0..5)
        .map(|k| {
            let a = std::f64::consts::TAU * (2 * k) as f64 / 5.0;
            Point3::new(
                cx + kernel::trig::cos(a),
                kernel::trig::sin(a),
                0.01 * (k % 2) as f64,
            )
        })
        .collect()
}

/// A small quad warped 5 mm, which the split always cuts.
fn warped_quad(cx: f64) -> Vec<Point3> {
    vec![
        Point3::new(cx, 5.0, 0.0),
        Point3::new(cx + 1.0, 5.0, 0.0),
        Point3::new(cx + 1.0, 6.0, 0.005),
        Point3::new(cx, 6.0, 0.0),
    ]
}

fn codes(m: MeshRecipe) -> Vec<String> {
    let mut doc = Document::new();
    let (r, _) = doc.ingest(scene(m), vec![]).unwrap();
    assert_eq!(r.objects_created, 0, "the mesh must be skipped");
    r.skipped.iter().map(|s| s.code.to_string()).collect()
}

fn pentagram_and_comb(with_quad: bool) -> MeshRecipe {
    let mut m = Mesh::default();
    let p = m.ring(pentagram(-10.0));
    m.face(p, vec![]);
    let c = m.ring(comb(5000, 2.0));
    m.face(c, vec![]);
    if with_quad {
        let q = m.ring(warped_quad(20.0));
        m.face(q, vec![]);
    }
    m.recipe()
}

/// X1: an unsplittable face beside a face the allowance ran out on is
/// still "not flat": a larger allowance would not open the mesh.
#[test]
fn a_geometric_failure_beside_a_budget_one_is_non_planar_face() {
    assert_eq!(codes(pentagram_and_comb(false)), ["non_planar_face"]);
}

/// X1: the same, with an unrelated face that splits: same code.
#[test]
fn the_code_does_not_depend_on_an_unrelated_face_splitting() {
    assert_eq!(codes(pentagram_and_comb(true)), ["non_planar_face"]);
}

/// The budget face alone, with or without an unrelated face that splits.
#[test]
fn a_budget_failure_alone_is_split_too_complex_either_way() {
    for with_quad in [false, true] {
        let mut m = Mesh::default();
        let c = m.ring(comb(5000, 2.0));
        m.face(c, vec![]);
        if with_quad {
            let q = m.ring(warped_quad(20.0));
            m.face(q, vec![]);
        }
        assert_eq!(
            codes(m.recipe()),
            ["split_too_complex"],
            "with_quad {with_quad}"
        );
    }
}

/// X2: a holed face too large for the general triangulation, whose every
/// outer-to-hole chord another face already uses, so no bridge exists.
/// The allowance only chose the cheaper path; the face fails for want of
/// a bridge, not of work, so it is "not flat".
#[test]
fn a_holed_face_with_no_free_bridge_is_non_planar_face() {
    const N: usize = 8000;
    let mut m = Mesh::default();
    let outer = m.ring(
        (0..N)
            .map(|k| {
                let t = std::f64::consts::TAU * k as f64 / N as f64;
                Point3::new(
                    10.0 * kernel::trig::cos(t),
                    10.0 * kernel::trig::sin(t),
                    0.01 * kernel::trig::cos(2.0 * t),
                )
            })
            .collect(),
    );
    let hole = m.ring(vec![
        Point3::new(-1.0, -1.0, 0.0),
        Point3::new(-1.0, 1.0, 0.0),
        Point3::new(1.0, 1.0, 0.0),
    ]);
    m.face(outer.clone(), vec![hole.clone()]);
    // Each outer point joined to every hole point by other faces.
    for &a in &outer {
        m.face(vec![a, hole[0], hole[1]], vec![]);
        m.face(vec![a, hole[1], hole[2]], vec![]);
    }
    assert_eq!(codes(m.recipe()), ["non_planar_face"]);
}
