//! A face whose two rings are one circle drawn twice must not stop a solid
//! from being one closed Object.
//!
//! The corpus file `Bead_Spinner_-_Spindel.skp` holds two coaxial cylinders
//! of one radius whose 48-gon facets are out of phase by about 3.95 degrees,
//! joined by a face whose outer ring is one cylinder's rim and whose hole is
//! the other's. The two rings cross and lie at most 0.017 mm apart (the
//! 48-gon's sagitta, above `tol::MAKING`, below `tol::IMPORT_PLANE_DIST`).
//! The face covers nothing, and the kernel forbids it (`validate.rs`: a hole
//! outside its outer boundary; a debug build panics). The first read of a
//! file must settle it: the face is removed, the two rims are spliced into
//! one ring so the walls on each side still meet, no vertex moves, and the
//! read reports it as it reports a hole drawn twice.
//!
//! The file is built with Skpwright and read through `skp_import::import`
//! (the repairing first-read path); every assertion about the read mesh is
//! made BEFORE `ingest`, so a build that still hands the face to the kernel
//! fails on an assertion instead of panicking in `validate.rs`. The first
//! test is the control (an ordinary holed face, which passes).

use std::collections::BTreeSet;

use kernel::{
    Document, ImportNode, ImportScene, MeshExtra, MeshRecipe, NO_MATERIAL, NodeId, Point3,
    WatertightState,
};
use skp_export::{Target, WriteEnv, export};
use skpwright::{Mesh, MeshEdge, MeshFace, StreamDocument};

fn env() -> WriteEnv {
    WriteEnv {
        unix_time: 1_800_000_000,
        seed: 5,
    }
}

/// A square ring prism: a 4 by 4 block, 1 high, with a 2 by 2 hole through
/// it. Its top and bottom faces each carry the hole.
fn ring_prism() -> Document {
    prism()
}

fn prism() -> Document {
    let p = Point3::new;
    let mut positions = vec![
        p(0., 0., 0.),
        p(4., 0., 0.),
        p(4., 4., 0.),
        p(0., 4., 0.),
        p(0., 0., 1.),
        p(4., 0., 1.),
        p(4., 4., 1.),
        p(0., 4., 1.),
        p(1., 1., 0.),
        p(3., 1., 0.),
        p(3., 3., 0.),
        p(1., 3., 0.),
        p(1., 1., 1.),
        p(3., 1., 1.),
        p(3., 3., 1.),
        p(1., 3., 1.),
    ];
    // Scale to millimeters-ish so no tolerance gets in the way.
    for q in &mut positions {
        *q = p(q.x * 0.01, q.y * 0.01, q.z * 0.01);
    }
    let faces: Vec<Vec<usize>> = vec![
        vec![4, 5, 6, 7],
        vec![0, 3, 2, 1],
        vec![0, 1, 5, 4],
        vec![1, 2, 6, 5],
        vec![2, 3, 7, 6],
        vec![3, 0, 4, 7],
        vec![8, 12, 13, 9],
        vec![9, 13, 14, 10],
        vec![10, 14, 15, 11],
        vec![11, 15, 12, 8],
    ];
    let mut face_holes = vec![Vec::new(); faces.len()];
    face_holes[0] = vec![vec![12, 15, 14, 13]];
    face_holes[1] = vec![vec![8, 9, 10, 11]];
    let n = faces.len();
    let recipe = MeshRecipe {
        name: "Model".to_string(),
        positions,
        faces,
        face_materials: vec![NO_MATERIAL; n],
        face_uv_frames: vec![None; n],
        face_holes,
        base_material: NO_MATERIAL,
        tags: vec![Vec::new()],
        extra: MeshExtra::default(),
    };
    let mut d = Document::new();
    d.ingest(
        ImportScene {
            materials: Vec::new(),
            defs: Vec::new(),
            roots: vec![ImportNode::Mesh(recipe)],
            guides: Vec::new(),
            tags: Vec::new(),
            camera: None,
            scenes: Vec::new(),
            section: None,
            view_style: None,
            extra: Default::default(),
            geo: None,
        },
        Vec::new(),
    )
    .unwrap();
    d
}

/// Every Object of a document, loose or inside groups, with its face count.
fn objects(doc: &Document) -> Vec<usize> {
    fn walk(doc: &Document, n: NodeId, out: &mut Vec<usize>) {
        match n {
            NodeId::Object(o) => out.push(doc.object(o).unwrap().faces().iter().count()),
            NodeId::Group(g) => {
                for m in doc.group_members(g).unwrap() {
                    walk(doc, m, out);
                }
            }
            NodeId::Instance(_) => {}
        }
    }
    let mut v = Vec::new();
    for n in doc.top_level_nodes() {
        walk(doc, n, &mut v);
    }
    v
}

#[test]
fn a_solid_with_a_holed_face_stays_one_object_through_a_whole_export() {
    let doc = ring_prism();
    assert_eq!(objects(&doc), [10], "the open builds one solid");
    for target in [
        Target::Release(skpwright::Release::R2017),
        Target::ByContent,
    ] {
        let out = export(&doc, target, env()).unwrap();
        let back = skp_import::import(&out.bytes).unwrap();
        let mut d2 = Document::new();
        d2.ingest(back.scene, back.textures_missing).unwrap();
        assert_eq!(objects(&d2), [10], "{target:?}");
    }
}

/// Sides of the bead's circle, its radius (meters) and the turn of the
/// second cylinder's facets (degrees).
const SIDES: usize = 48;
const RADIUS: f64 = 0.008;
const TURN_DEG: f64 = 3.95;
/// Heights of the bottom cap, the shared rim and the top cap.
const Z: [f64; 3] = [0.0, 0.034, 0.068];

/// The corpus shape: a 48-gon cylinder below the shared rim, a second one
/// above it turned by `TURN_DEG`, and the face at the rim whose outer ring
/// is the lower rim and whose hole is the upper one. With `upper_walls`
/// false the upper cylinder has no walls and no cap, so nothing can meet
/// the upper rim: the join cannot close.
///
fn circle_twice_mesh(upper_walls: bool) -> Mesh {
    let n = SIDES as u32;
    let ring = |z: f64, turn: f64| -> Vec<[f64; 3]> {
        (0..SIDES)
            .map(|k| {
                let a = (turn + 360.0 * k as f64 / SIDES as f64).to_radians();
                [
                    RADIUS * kernel::trig::cos(a),
                    RADIUS * kernel::trig::sin(a),
                    z,
                ]
            })
            .collect()
    };
    let mut m = Mesh::default();
    // 0: lower bottom, n: lower rim, 2n: upper rim, 3n: upper top.
    for (z, turn) in [(Z[0], 0.0), (Z[1], 0.0), (Z[1], TURN_DEG), (Z[2], TURN_DEG)] {
        m.vertices.extend(ring(z, turn));
    }
    let at = |base: u32, k: u32| base + k % n;
    type Face = (Vec<u32>, Vec<Vec<u32>>, [f64; 3]);
    let mut faces: Vec<Face> = Vec::new();
    // Bottom cap, facing down.
    faces.push(((0..n).rev().collect(), Vec::new(), [0.0, 0.0, -1.0]));
    for k in 0..n {
        let (b, t) = (0, n);
        // Outward quads around the lower cylinder.
        faces.push((
            vec![at(b, k), at(b, k + 1), at(t, k + 1), at(t, k)],
            Vec::new(),
            [0.0, 0.0, 0.0],
        ));
    }
    // The face drawn as one circle twice: lower rim outside (counter
    // clockwise from above), upper rim as its hole (clockwise).
    faces.push((
        (n..2 * n).collect(),
        vec![(2 * n..3 * n).rev().collect()],
        [0.0, 0.0, 1.0],
    ));
    if upper_walls {
        for k in 0..n {
            faces.push((
                vec![
                    at(2 * n, k),
                    at(2 * n, k + 1),
                    at(3 * n, k + 1),
                    at(3 * n, k),
                ],
                Vec::new(),
                [0.0, 0.0, 0.0],
            ));
        }
        faces.push(((3 * n..4 * n).collect(), Vec::new(), [0.0, 0.0, 1.0]));
    }
    let mut seen = BTreeSet::new();
    for (outer, holes, normal) in faces {
        for lp in std::iter::once(&outer).chain(holes.iter()) {
            for k in 0..lp.len() {
                let (a, b) = (lp[k], lp[(k + 1) % lp.len()]);
                if seen.insert((a.min(b), a.max(b))) {
                    m.edges.push(MeshEdge {
                        v0: a,
                        v1: b,
                        ..Default::default()
                    });
                }
            }
        }
        m.faces.push(MeshFace {
            outer,
            holes,
            normal,
            ..Default::default()
        });
    }
    // Wall faces carry their outward horizontal normal.
    for f in &mut m.faces {
        if f.normal == [0.0, 0.0, 0.0] {
            let c = f.outer.iter().fold([0.0; 2], |s, &v| {
                [
                    s[0] + m.vertices[v as usize][0],
                    s[1] + m.vertices[v as usize][1],
                ]
            });
            let l = kernel::trig::hypot(c[0], c[1]);
            f.normal = [c[0] / l, c[1] / l, 0.0];
        }
    }
    m
}

fn circle_twice_file(upper_walls: bool) -> (Vec<u8>, Vec<[f64; 3]>) {
    let path = std::path::PathBuf::from(
        std::env::var_os("CARGO_MANIFEST_DIR").expect("run the tests through cargo"),
    )
    .join("../skp-import/tests/fixtures/box.skp");
    let mut model = skpwright::Model::parse(&std::fs::read(path).unwrap()).unwrap();
    let run = model
        .geometry
        .iter()
        .position(|r| r.def_index.is_none())
        .unwrap();
    let mesh = circle_twice_mesh(upper_walls);
    let positions = mesh.vertices.clone();
    model.geometry[run].mesh = mesh;
    model.geometry[run].curves.clear();
    let bytes = StreamDocument::from_model(&model, skpwright::Release::R2017)
        .unwrap()
        .write();
    (bytes, positions)
}

/// The mesh recipes among the scene's roots, groups looked into.
fn meshes(nodes: &[ImportNode]) -> Vec<&MeshRecipe> {
    let mut out = Vec::new();
    for n in nodes {
        match n {
            ImportNode::Mesh(m) => out.push(m),
            ImportNode::Group { children, .. } => out.extend(meshes(children)),
            _ => {}
        }
    }
    out
}

/// Every Object of a document: its face count and whether it is watertight.
fn objects_closed(doc: &Document) -> Vec<(usize, bool)> {
    let mut v = Vec::new();
    for n in doc.top_level_nodes() {
        for id in doc.leaf_objects_under(n) {
            let o = doc.object(id).unwrap();
            v.push((
                o.faces().iter().count(),
                o.watertight() == WatertightState::Watertight,
            ));
        }
    }
    v
}

#[test]
fn a_face_drawn_as_one_circle_twice_stays_one_closed_object() {
    let (bytes, input) = circle_twice_file(true);
    let faces_in = 2 * SIDES + 3;
    let read = skp_import::import(&bytes).unwrap();

    // The read, before any Object exists (a build that still keeps the face
    // fails here, on an assertion, and never reaches `validate.rs`).
    let ms = meshes(&read.scene.roots);
    assert_eq!(ms.len(), 1, "one mesh");
    let m = ms[0];
    assert!(
        m.face_holes.iter().all(|h| h.is_empty()),
        "the face whose rings are one circle drawn twice is removed, not kept with a hole"
    );
    assert_eq!(m.faces.len(), faces_in - 1, "only that face is gone");
    // Both rims are one ring on each side: no wall keeps just its own rim.
    let rim_vertices = |face: &Vec<usize>| face.len();
    let spliced = m.faces.iter().filter(|f| rim_vertices(f) > 4).count();
    assert!(
        spliced >= SIDES,
        "the walls gained the other rim's vertices ({spliced} faces have more than 4 corners)"
    );
    // No vertex moved, none added, none lost.
    assert_eq!(m.positions.len(), input.len());
    for q in &input {
        let near = m.positions.iter().any(|p| {
            (p.x - q[0]).abs() < 1e-9 && (p.y - q[1]).abs() < 1e-9 && (p.z - q[2]).abs() < 1e-9
        });
        assert!(near, "input vertex {q:?} is present and unmoved");
    }
    // Reported like a hole drawn twice (rule 4: never silent).
    assert!(
        read.warnings.iter().any(|w| w.contains("drawn twice")),
        "the read reports it: {:?}",
        read.warnings
    );

    let mut doc = Document::new();
    doc.ingest(read.scene, read.textures_missing).unwrap();
    assert_eq!(objects_closed(&doc), [(faces_in - 1, true)], "the open");
    for target in [
        Target::Release(skpwright::Release::R2017),
        Target::ByContent,
    ] {
        let out = export(&doc, target, env()).unwrap();
        let back = skp_import::import(&out.bytes).unwrap();
        let mut d2 = Document::new();
        d2.ingest(back.scene, back.textures_missing).unwrap();
        assert_eq!(objects_closed(&d2), [(faces_in - 1, true)], "{target:?}");
    }
}

/// The join cannot close the seam (nothing stands on the upper rim): the
/// face is left out and listed, and the part opens as an open Object.
#[test]
fn a_circle_drawn_twice_with_nothing_on_its_far_rim_is_left_out_and_reported() {
    let (bytes, _) = circle_twice_file(false);
    let read = skp_import::import(&bytes).unwrap();
    let ms = meshes(&read.scene.roots);
    assert_eq!(ms.len(), 1, "one mesh");
    assert!(
        ms[0].face_holes.iter().all(|h| h.is_empty()),
        "the face is left out, not kept with a hole"
    );
    assert_eq!(ms[0].faces.len(), SIDES + 1, "cap and walls remain");
    assert!(
        read.warnings
            .iter()
            .any(|w| w.contains("drawn twice") || w.contains("left out")),
        "the read reports it: {:?}",
        read.warnings
    );
    let mut doc = Document::new();
    doc.ingest(read.scene, read.textures_missing).unwrap();
    assert_eq!(objects_closed(&doc), [(SIDES + 1, false)]);
}
