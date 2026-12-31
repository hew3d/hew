// Test-only, outside the determinism-critical kernel scope.
#![allow(clippy::disallowed_methods)]

//! A face whose outer ring and hole are one circle drawn twice with
//! different side counts (a 24-gon and a 48-gon of one radius) covers
//! next to nothing, and its hole may run outside its outer ring. The first
//! read must not hand the kernel a face it forbids (`validate.rs`: a hole
//! outside its outer boundary), must not refuse the file, and must not
//! drop the face silently: the shape opens closed when the two rims can
//! be joined, else the face is named in a warning.
//!
//! The file is built with Skpwright, as in `diag_loosesplit.rs`: two
//! coaxial cylinders of one radius with `lo` and `hi` sides, the face at
//! the shared rim holding the lower rim as its outer ring and the upper
//! rim as its hole. Where a vertex of one rim sits on one of the other,
//! the file holds one vertex, as SketchUp does.

use std::collections::BTreeSet;

use kernel::{Document, ImportNode, MeshRecipe, WatertightState};
use skpwright::{Mesh, MeshEdge, MeshFace, StreamDocument};

/// A face: its outer loop, its holes and its normal.
type FaceSpec = (Vec<u32>, Vec<Vec<u32>>, [f64; 3]);

const RADIUS: f64 = 0.008;
const Z: [f64; 3] = [0.0, 0.034, 0.068];

/// The index of the vertex at `p`, added when the mesh has none there.
fn vertex(m: &mut Mesh, p: [f64; 3]) -> u32 {
    let same = |q: &[f64; 3]| (0..3).all(|i| (q[i] - p[i]).abs() < 1e-12);
    if let Some(i) = m.vertices.iter().position(same) {
        return i as u32;
    }
    m.vertices.push(p);
    (m.vertices.len() - 1) as u32
}

fn ring(m: &mut Mesh, sides: usize, z: f64, turn: f64) -> Vec<u32> {
    (0..sides)
        .map(|k| {
            let a = (turn + 360.0 * k as f64 / sides as f64).to_radians();
            vertex(m, [RADIUS * a.cos(), RADIUS * a.sin(), z])
        })
        .collect()
}

fn twin_mesh(lo: usize, hi: usize, turn_deg: f64) -> Mesh {
    let mut m = Mesh::default();
    let bottom = ring(&mut m, lo, Z[0], 0.0);
    let lower_rim = ring(&mut m, lo, Z[1], 0.0);
    let upper_rim = ring(&mut m, hi, Z[1], turn_deg);
    let top = ring(&mut m, hi, Z[2], turn_deg);

    let mut faces: Vec<FaceSpec> = Vec::new();
    faces.push((
        bottom.iter().rev().copied().collect(),
        Vec::new(),
        [0.0, 0.0, -1.0],
    ));
    for k in 0..lo {
        let j = (k + 1) % lo;
        faces.push((
            vec![bottom[k], bottom[j], lower_rim[j], lower_rim[k]],
            Vec::new(),
            [0.0; 3],
        ));
    }
    faces.push((
        lower_rim.clone(),
        vec![upper_rim.iter().rev().copied().collect()],
        [0.0, 0.0, 1.0],
    ));
    for k in 0..hi {
        let j = (k + 1) % hi;
        faces.push((
            vec![upper_rim[k], upper_rim[j], top[j], top[k]],
            Vec::new(),
            [0.0; 3],
        ));
    }
    faces.push((top.clone(), Vec::new(), [0.0, 0.0, 1.0]));

    let mut seen = BTreeSet::new();
    for (outer, holes, mut normal) in faces {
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
        if normal == [0.0; 3] {
            let c = outer.iter().fold([0.0; 2], |s, &v| {
                [
                    s[0] + m.vertices[v as usize][0],
                    s[1] + m.vertices[v as usize][1],
                ]
            });
            let l = c[0].hypot(c[1]);
            normal = [c[0] / l, c[1] / l, 0.0];
        }
        m.faces.push(MeshFace {
            outer,
            holes,
            normal,
            ..Default::default()
        });
    }
    m
}

fn twin_file(lo: usize, hi: usize, turn_deg: f64) -> Vec<u8> {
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
    model.geometry[run].mesh = twin_mesh(lo, hi, turn_deg);
    model.geometry[run].curves.clear();
    StreamDocument::from_model(&model, skpwright::Release::R2017)
        .unwrap()
        .write()
}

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

/// Opens the file and checks it: no refusal, no face the kernel forbids
/// (a debug build panics in `validate.rs` on one), and the shape opens as
/// closed Objects. The face drawn twice is either kept as written (the
/// kernel accepts it) or removed and named in a warning, never dropped
/// silently. Returns whether it was kept.
fn opens_closed(lo: usize, hi: usize, turn_deg: f64) -> bool {
    let case = format!("outer {lo} sides, hole {hi} sides, turned {turn_deg} degrees");
    let read = skp_import::import(&twin_file(lo, hi, turn_deg)).unwrap();
    let kept = meshes(&read.scene.roots)
        .iter()
        .any(|m| m.face_holes.iter().any(|h| !h.is_empty()));
    let warned = read.warnings.iter().any(|w| w.contains("drawn twice"));
    assert!(
        kept || warned,
        "{case}: a face left out is named: {:?}",
        read.warnings
    );
    let mut doc = Document::new();
    doc.ingest(read.scene, read.textures_missing)
        .unwrap_or_else(|e| panic!("{case}: the open is refused: {e:?}"));
    let mut closed = Vec::new();
    for n in doc.top_level_nodes() {
        for id in doc.leaf_objects_under(n) {
            closed.push(doc.object(id).unwrap().watertight() == WatertightState::Watertight);
        }
    }
    assert!(!closed.is_empty(), "{case}: something opens");
    assert!(
        closed.iter().all(|&c| c),
        "{case}: the shape opens closed ({closed:?}); warnings {:?}",
        read.warnings
    );
    kept
}

/// The 48-gon hole grazes outside the 24-gon by its sagitta, well inside
/// an imported face's planarity tolerance: the kernel takes the face as
/// written.
#[test]
fn a_24_gon_rim_with_a_48_gon_hole_of_one_circle_opens_closed() {
    opens_closed(24, 48, 0.0);
}

#[test]
fn a_48_gon_rim_with_a_24_gon_hole_of_one_circle_opens_closed() {
    opens_closed(48, 24, 0.0);
}

/// Turned, the 48-gon hole crosses the 24-gon rim: the kernel forbids the
/// face, so it is removed and its rims joined.
#[test]
fn a_24_gon_rim_with_a_turned_48_gon_hole_opens_closed() {
    assert!(!opens_closed(24, 48, 3.75));
}

/// The same with the roles turned round: a 48-gon rim with a turned
/// 24-gon hole.
#[test]
fn a_48_gon_rim_with_a_turned_24_gon_hole_opens_closed() {
    opens_closed(48, 24, 3.75);
}
